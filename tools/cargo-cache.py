#!/usr/bin/env python3
"""Prune superseded Cargo generations; preserve dependency graphs and never race Cargo."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess


@contextlib.contextmanager
def execution_lease(target, exclusive=False):
    """Cargo releases its build lock before tests finish; keep their binaries leased."""
    target.mkdir(parents=True, exist_ok=True)
    path = target / '.auto-monitor-cargo-lease'
    if path.is_symlink():
        raise RuntimeError('Cargo 运行租约不能是符号链接')
    with path.open('a+b') as handle:
        windows = None
        try:
            if os.name == 'nt':
                import ctypes
                from ctypes import wintypes
                import msvcrt
                class Overlapped(ctypes.Structure):
                    _fields_ = [('Internal', ctypes.c_size_t), ('InternalHigh', ctypes.c_size_t),
                                ('Offset', wintypes.DWORD), ('OffsetHigh', wintypes.DWORD), ('hEvent', wintypes.HANDLE)]
                kernel = ctypes.WinDLL('kernel32', use_last_error=True)
                kernel.LockFileEx.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.DWORD, wintypes.DWORD, wintypes.DWORD, ctypes.POINTER(Overlapped)]
                kernel.LockFileEx.restype = wintypes.BOOL
                kernel.UnlockFileEx.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.DWORD, wintypes.DWORD, ctypes.POINTER(Overlapped)]
                kernel.UnlockFileEx.restype = wintypes.BOOL
                raw = msvcrt.get_osfhandle(handle.fileno())
                overlapped = Overlapped()
                # Shared executions coexist; cleanup requests a nonblocking exclusive lease.
                if not kernel.LockFileEx(raw, 3 if exclusive else 0, 0, 1, 0, ctypes.byref(overlapped)):
                    raise ctypes.WinError(ctypes.get_last_error())
                windows = (kernel, raw, overlapped)
            else:
                import fcntl
                fcntl.flock(handle.fileno(), (fcntl.LOCK_EX | fcntl.LOCK_NB) if exclusive else fcntl.LOCK_SH)
        except OSError:
            raise RuntimeError('Cargo 验证仍在运行，已跳过清理：' + str(target))
        try:
            yield
        finally:
            if windows is not None:
                kernel, raw, overlapped = windows
                kernel.UnlockFileEx(raw, 0, 1, 0, ctypes.byref(overlapped))


@contextlib.contextmanager
def active_execution_leases(profile):
    with contextlib.ExitStack() as stack:
        # Target triples and nested desktop targets can share an outer target.
        for target in profile.parents:
            if (target / '.auto-monitor-cargo-lease').exists():
                stack.enter_context(execution_lease(target, exclusive=True))
        yield


@contextlib.contextmanager
def cargo_lock(profile):
    lock = profile / '.cargo-lock'
    if lock.is_symlink():
        raise RuntimeError('Cargo 锁不能是符号链接')
    with lock.open('a+b') as handle:
        try:
            if os.name == 'nt':
                import msvcrt
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            raise RuntimeError('Cargo 正在使用此目录，已跳过清理：' + str(profile))
        yield


def size(path):
    if path.is_symlink():
        return 0
    if path.is_dir():
        return sum(size(child) for child in path.iterdir())
    return path.stat().st_size


def plan(profile, workspace):
    fingerprints = profile / '.fingerprint'
    deps = profile / 'deps'
    if not fingerprints.is_dir() or not deps.is_dir():
        return [], '没有 Cargo 依赖缓存'
    if fingerprints.is_symlink() or deps.is_symlink():
        raise RuntimeError('Cargo 缓存目录不能是符号链接')
    nodes, hashes, roots = {}, {}, {}
    for directory in fingerprints.iterdir():
        if not directory.is_dir() or directory.is_symlink():
            continue
        for file in directory.glob('*.json'):
            if file.is_symlink():
                continue
            try:
                value = json.loads(file.read_text())
                raw = file.with_suffix('').read_text().strip()
                if len(raw) != 16:
                    continue
                fingerprint = int.from_bytes(bytes.fromhex(raw), 'little')
                if not isinstance(value.get('deps'), list):
                    continue
            except (OSError, ValueError, TypeError):
                continue
            node = str(file)
            artifact_hash = directory.name.rsplit('-', 1)[-1]
            # Check-only metadata and linkable libraries remain independently reusable.
            linked = any(deps.glob('*-' + artifact_hash + '.rlib')) or any(deps.glob('*-' + artifact_hash + '.so')) or any(deps.glob('*-' + artifact_hash + '.dylib')) or any(deps.glob('*-' + artifact_hash + '.dll'))
            executable = any(path.is_file() for path in deps.glob('*-' + artifact_hash)) or any(deps.glob('*-' + artifact_hash + '.exe'))
            kind = 'linked' if linked else 'executable' if executable else 'metadata'
            nodes[node] = (directory, value, artifact_hash)
            hashes.setdefault(fingerprint, []).append(node)
            package = directory.name.rsplit('-', 1)[0]
            if package in workspace:
                key = (package, file.stem, str(value.get('target')), value.get('features'), kind, value.get('compile_kind'))
                previous = roots.get(key)
                if previous is None or file.stat().st_mtime_ns > Path(previous).stat().st_mtime_ns:
                    roots[key] = node
    if not roots:
        return [], '没有可核对的工作区依赖根，保留 deps'
    validity = {}
    def reusable(node, visiting=None):
        if node in validity:
            return validity[node]
        visiting = set() if visiting is None else visiting
        if node in visiting:
            return False
        visiting.add(node)
        valid = True
        for dependency in nodes[node][1]['deps']:
            if not isinstance(dependency, list) or len(dependency) < 4 or dependency[3] not in hashes:
                valid = False
                break
            if not all(reusable(child, visiting.copy()) for child in hashes[dependency[3]]):
                valid = False
                break
        validity[node] = valid
        return valid
    # A root whose dependency fingerprints no longer exist is already stale to Cargo.
    # Keep every valid current graph; never delete an artifact still referenced by one.
    valid_roots = [node for node in roots.values() if reusable(node)]
    if not valid_roots:
        return [], '依赖指纹不完整，保留 deps'
    retained, pending = set(), list(valid_roots)
    while pending:
        node = pending.pop()
        if node in retained:
            continue
        retained.add(node)
        for dependency in nodes[node][1]['deps']:
            pending.extend(hashes[dependency[3]])
    retained_dirs = {nodes[node][0] for node in retained}
    obsolete = {directory for directory, _, _ in nodes.values()} - retained_dirs
    stale_hashes = {directory.name.rsplit('-', 1)[-1] for directory in obsolete}
    candidates = []
    pattern = re.compile(r'^.+-([a-f0-9]{16})(?:\..*)?$')
    for path in deps.iterdir():
        match = pattern.fullmatch(path.name)
        if match and match.group(1) in stale_hashes and path.is_file() and not path.is_symlink():
            candidates.append(path)
    candidates.extend(sorted(obsolete))
    return candidates, '保留 {} 个当前构建根及 {} 个依赖节点'.format(len(roots), len(retained))


def clean(profile, workspace, apply=False, incremental=True):
    if profile.is_symlink():
        raise RuntimeError('Cargo 构建目录不能是符号链接')
    if not profile.is_dir():
        return {'profile': str(profile), 'removed_bytes': 0, 'reclaimable_bytes': 0, 'reason': '目录不存在'}
    with active_execution_leases(profile), cargo_lock(profile):
        candidates, reason = plan(profile, workspace)
        temp = profile / 'incremental'
        if incremental and temp.is_dir() and not temp.is_symlink():
            candidates.append(temp)
        count, total = len(candidates), sum(size(path) for path in candidates)
        if apply:
            for path in candidates:
                if path.is_dir():
                    shutil.rmtree(path)
                else:
                    path.unlink()
        return {'profile': str(profile), 'candidates': count, 'reclaimable_bytes': total,
                'removed_bytes': total if apply else 0, 'reason': reason}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--target-dir', type=Path)
    parser.add_argument('--apply', action='store_true')
    parser.add_argument('--keep-incremental', action='store_true')
    parser.add_argument('--manifest-path', type=Path, default=Path(__file__).resolve().parent.parent / 'Cargo.toml')
    args = parser.parse_args()
    metadata = json.loads(subprocess.check_output(['cargo', 'metadata', '--offline', '--no-deps', '--format-version=1', '--manifest-path', str(args.manifest_path)]))
    workspace = {row['name'] for row in metadata['packages'] if row['id'] in metadata['workspace_members']}
    target = args.target_dir or Path(metadata['target_directory'])
    if target.is_symlink():
        raise RuntimeError('target 目录不能是符号链接')
    profiles = [target / 'debug']
    if target.is_dir():
        profiles.extend(path / 'debug' for path in target.iterdir() if path.is_dir() and not path.is_symlink() and (path / 'debug/.fingerprint').is_dir())
    receipts = []
    for profile in profiles:
        try:
            receipts.append(clean(profile, workspace, args.apply, not args.keep_incremental))
        except RuntimeError as error:
            receipts.append({'profile': str(profile), 'skipped': True, 'reason': str(error), 'removed_bytes': 0})
    print(json.dumps({'applied': args.apply, 'removed_bytes': sum(row['removed_bytes'] for row in receipts), 'profiles': receipts}, ensure_ascii=False, indent=2))


if __name__ == '__main__':
    main()
