"""Retain task evidence while reclaiming regenerable execution data."""
from contextlib import ExitStack
from datetime import datetime, timezone
import json
import hashlib
import os
from pathlib import Path
import re
import shutil
import tarfile
import tempfile
import time

from auto_monitor.locking import workspace_lease
from auto_monitor.quota import tree_bytes
from auto_monitor.retention import _check_mounts
from auto_monitor.storage import write_json
from auto_monitor.worker_artifacts import directory as artifact_directory
from auto_monitor.worker_cache import directory as cache_directory, build_layout
from auto_monitor.workspace import file_lock, workspace_paths

TEMPORARY = {'tmp', 'temp', '__pycache__', '.pytest_cache', 'node_modules', 'browser-profile'}


def _cache_bytes(root):
    """Cargo hardlinks executables into deps; count actual disk use once."""
    seen, total = set(), 0
    for parent, dirs, files in os.walk(root, followlinks=False):
        dirs[:] = [name for name in dirs if not (Path(parent)/name).is_symlink()]
        for name in files:
            path = Path(parent)/name
            if path.is_symlink():
                continue
            info = path.stat()
            key = (info.st_dev, info.st_ino)
            if key not in seen:
                seen.add(key)
                total += info.st_blocks*512
    return total


def _read(path):
    if path.is_symlink():
        raise ValueError('清理元数据不能通过符号链接读取。')
    try:
        value = json.loads(path.read_text())
        return value if isinstance(value, dict) else {}
    except FileNotFoundError:
        return {}


def _references(value, base, seen=None):
    """Only explicit evidence references reserve execution artifacts."""
    paths = set()
    seen = seen if seen is not None else set()
    if isinstance(value, dict):
        for key, item in value.items():
            if key in {'artifacts', 'stdout', 'stderr', 'evidence'}:
                for name in item if isinstance(item, list) else [item]:
                    if not isinstance(name, str):
                        continue
                    identity = (key == 'artifacts', name, None if name.startswith('/') else base)
                    if identity in seen:
                        continue
                    seen.add(identity)
                    names = [name, *re.findall(r'`([^`]+)`', name)]
                    names.extend(re.findall(r'/[^\s`\"，；。]+', name))
                    for text in names:
                        if not text.strip() or text in ('.', './'):
                            continue
                        path = Path(text)
                        if '..' in path.parts or '\n' in text:
                            continue
                        path = path if path.is_absolute() else base / path
                        try:
                            if path.is_dir() and key != 'artifacts':
                                continue
                            if path.exists() and not path.is_symlink():
                                paths.add(path.absolute())
                        except OSError:
                            continue  # A report can contain prose instead of a filename.
            elif isinstance(item, (dict, list)):
                paths.update(_references(item, base, seen))
    elif isinstance(value, list):
        for item in value:
            paths.update(_references(item, base, seen))
    return paths


def cleanup(cwd, run, state=None, *, apply=False, final=False,
            shared_cache_limit=8*1024**3, shared_cache_idle_s=86400):
    """Called with the run's writer lock held and all its roles idle."""
    cwd, run = Path(cwd).resolve(), Path(run).resolve()
    state = state if state is not None else _read(run / 'protocol-pipeline.json')
    root = artifact_directory(cwd, run)
    seen = set()
    protected = _references(state, Path(state.get('execution_root') or root), seen)
    for manifest in run.glob('*-worker-execution.json'):
        data = _read(manifest)
        protected.update(_references(data, root / str(data.get('round', '')), seen))
    for manifest in run.glob('*-main-merge.json'):
        data = _read(manifest)
        protected.update(_references(data, Path(data.get('execution_root') or root), seen))
    for name in ('state.json', 'report.json', 'handoff.json', 'field-handoff.json'):
        protected.update(_references(_read(run / name), root, seen))
    active = set()
    if not final:
        phase = state.get('phase', 'execute')
        if phase == 'wait':
            phase = state.get('resume_phase') or 'execute'
        if phase in ('execute', 'review', 'publish', 'recover'):
            for key in ('execution_root', 'execution_source', 'worker_report_root'):
                if state.get(key):
                    active.add(Path(state[key]).absolute())
        merge = state.get('main_merge') or {}
        if phase.startswith('merge_'):
            active.update(Path(merge[key]).absolute() for key in ('source_directory', 'execution_root') if merge.get(key))
    protected.update(active)
    shared_cache = cache_directory(cwd, run)
    shared_targets = {Path(value) for value in build_layout(cwd, run).values()}
    shared_targets.update({shared_cache/'target', shared_cache/'container-target', shared_cache/'cargo-target'})
    profiles = shared_cache/'profiles'
    if profiles.is_dir() and not profiles.is_symlink():
        shared_targets.update(path/name for path in profiles.iterdir() if path.is_dir() and not path.is_symlink()
                              for name in ('target','container-target'))
    bases = (root, shared_cache, cwd / 'execution_cache', cwd / 'target')
    protected = {path for path in protected if any(path.is_relative_to(base) for base in bases)}
    candidates = []
    for base in bases:
        if not base.is_dir() or base.is_symlink():
            continue
        for parent, dirs, files in os.walk(base, followlinks=False):
            path = Path(parent)
            dirs[:] = [name for name in dirs if name != '.git' and not (path / name).is_symlink()]
            # A historical receipt can name the entire round directory. That
            # preserves evidence, not every regenerable build underneath it.
            # Only active execution roots reserve their complete subtree.
            if any(path == item or path.is_relative_to(item) for item in active):
                dirs.clear()
                continue
            cargo = ('CACHEDIR.TAG' in files or '.rustc_info.json' in files) and (
                (path / 'debug/.fingerprint').is_dir() or (path / 'release/.fingerprint').is_dir()
                or 'CACHEDIR.TAG' in files and (path / 'debug').is_dir())
            cargo = cargo or ((path in shared_targets or path.name in ('target', 'execution_cache', 'cache', 'cargo-target', 'container-target'))
                              and any((path / profile / 'deps').is_dir() and (path / profile / '.fingerprint').is_dir()
                                      for profile in ('debug', 'release')))
            if cargo or path.name in TEMPORARY:
                candidates.append(path)
                dirs.clear()
    # Per-round builds are disposable; the bounded project cache is reused by
    # subsequent rounds. Deleting it after every report forces cold rebuilds.
    warm = []
    if not final:
        marker = shared_cache/'.last-used'
        touched = marker.stat().st_mtime if marker.is_file() and not marker.is_symlink() else 0
        for path in candidates:
            if path in shared_targets and path.name not in TEMPORARY:
                warm.append((max(touched, path.stat().st_mtime), path))
    retained_cache_bytes = 0
    for used, path in sorted(warm, key=lambda row:(row[0],row[1].stat().st_mtime), reverse=True):
        amount = _cache_bytes(path)
        if time.time()-used < shared_cache_idle_s and retained_cache_bytes+amount <= shared_cache_limit:
            candidates.remove(path)
            retained_cache_bytes += amount
    result = {'at': datetime.now(timezone.utc).isoformat(), 'removed': [], 'bytes': 0,
              'retained': sorted(str(path) for path in protected)}
    def prune(path, retained):
        if path in retained:
            return
        if path.is_symlink():
            return
        descendants = {item for item in retained if item.is_relative_to(path)}
        if path.is_dir() and descendants:
            for child in path.iterdir():
                prune(child, descendants)
            return
        amount = tree_bytes(path) if path.is_dir() else path.stat().st_size
        result['removed'].append(str(path))
        result['bytes'] += amount
        if apply:
            _check_mounts(path)
            if path.is_dir():
                shutil.rmtree(path)
            else:
                path.unlink()
    for path in candidates:
        if not path.is_relative_to(cwd) or path == cwd or any(p.is_symlink() for p in [path, *path.parents]):
            raise ValueError('清理路径必须位于当前任务项目的真实目录中。')
        prune(path, {item for item in protected if item.is_relative_to(path)})
    if apply and result['removed']:
        old = _read(run / 'runtime-cleanup.json')
        result['total_bytes'] = old.get('total_bytes', 0) + result['bytes']
        write_json(run / 'runtime-cleanup.json', result, durable=True)
    return result


def maintain(host, state):
    child = getattr(host, '_child', None)
    if getattr(host, '_protocol_role_active', False) or child is not None and child.poll() is None:
        return
    # A new Worker round marks a completed turn boundary. Retain the current
    # execution and review roots, including interrupted or captured invocations.
    boundary = host._next_round
    if boundary == getattr(host, '_runtime_cleanup_boundary', None):
        return
    host._runtime_cleanup_boundary = boundary
    try:
        result = cleanup(host.config.cwd, host.run_dir, state, apply=True)
        if result['removed']:
            host._event('runtime_artifacts_cleaned', bytes=result['bytes'], paths=len(result['removed']))
    except (OSError, ValueError) as exc:
        host._event('runtime_cleanup_deferred', reason=str(exc))


def completed_workspace(run):
    """Archive delivery artifacts and remove an inactive managed worktree."""
    from auto_monitor.health import read_run_snapshot
    from auto_monitor.project_workspace import git
    run = Path(run).resolve()
    manifest = _read(run / 'project-workspace.json')
    if not manifest or not (run / 'state.json').is_file():
        return {}
    receipt_path = run / 'workspace-cleanup.json'
    receipt = _read(receipt_path)
    if receipt.get('status') == 'removed':
        return receipt
    snapshot = read_run_snapshot(run)
    if not snapshot['finished'] or snapshot['state'].get('status') != 'done':
        return {}
    cwd, source = Path(manifest['target_root']), Path(manifest['source_root'])
    if not cwd.exists():
        if receipt.get('status') != 'prepared':
            return {}
        receipt.update(status='removed', removed_at=datetime.now(timezone.utc).isoformat())
        write_json(receipt_path, receipt, durable=True)
        return receipt
    if cwd.is_symlink() or cwd == source or run.is_relative_to(cwd):
        raise ValueError('任务工作副本位置无效，清理已保留现场。')
    with ExitStack() as locks:
        for name in ('guardian.lock', 'supervisor.lock'):
            locks.enter_context(file_lock(run / name))
        locks.enter_context(workspace_lease(cwd))
        locks.enter_context(workspace_lease(source))
        if git(cwd, 'symbolic-ref', '-q', 'HEAD') != manifest['branch']:
            raise ValueError('工作副本分支已变化，清理已保留现场。')
        head = git(cwd, 'rev-parse', 'HEAD')
        target = git(source, 'rev-parse', '--verify', manifest['source_ref'])
        state = _read(run / 'state.json')
        delivered = (state.get('git_history') or {}).get('business_head', {})
        if delivered != {'ref': manifest['branch'], 'commit': head}:
            return {}
        if state.get('auto_merge_main') and git(source, 'merge-base', target, head) != head:
            return {}  # Delivery must already be available on the original branch.
        _check_mounts(cwd)
        retained = cleanup(cwd, run, apply=True, final=True)['retained']
        artifacts = artifact_directory(Path(manifest['cwd']), run)
        archive = run / 'delivery-evidence'
        if artifacts.is_dir():
            with tempfile.TemporaryDirectory(prefix='.delivery-evidence-', dir=run) as staging:
                prepared = Path(staging) / 'evidence'
                shutil.copytree(artifacts, prepared, symlinks=True,
                                ignore=shutil.ignore_patterns('.git'))
                if archive.is_symlink():
                    raise ValueError('证据归档目录不能是符号链接。')
                if archive.exists():
                    shutil.rmtree(archive)
                prepared.replace(archive)
        history = cwd / '.auto-monitor/history'
        if history.is_dir():
            shutil.copytree(history, run / 'delivery-history', dirs_exist_ok=True)
        # Preserve remaining source files, including unrelated drafts, together
        # with the original staging index before removing the managed checkout.
        temporary = run / 'delivery-source.tar.gz.tmp'
        with tarfile.open(temporary, 'w:gz') as output:
            for path in workspace_paths(cwd, ignore_dir=run):
                output.add(path, arcname=path.relative_to(cwd).as_posix(), recursive=False)
            # Explicit evidence may live in an excluded build/cache directory.
            # Preserve those files too before the worktree is removed.
            archived = set()
            for path in sorted(map(Path, retained), key=lambda item: len(item.parts)):
                if not path.is_relative_to(cwd) or path.is_relative_to(artifacts):
                    continue
                if path.resolve() != path:
                    raise ValueError('缓存证据通过符号链接访问，清理已保留现场。')
                if any(path.is_relative_to(parent) for parent in archived):
                    continue
                output.add(path, arcname=path.relative_to(cwd).as_posix())
                archived.add(path)
            index = Path(git(cwd, 'rev-parse', '--git-path', 'index'))
            if not index.is_absolute():
                index = cwd / index
            if index.is_file():
                output.add(index, arcname='.git-index', recursive=False)
        temporary.replace(run / 'delivery-source.tar.gz')
        with tarfile.open(run / 'delivery-source.tar.gz') as verified:
            for member in verified:
                if member.isfile():
                    with verified.extractfile(member) as file:
                        while file.read(1024 * 1024):
                            pass
        receipt = {'status': 'prepared', 'cwd': str(cwd), 'repository': manifest['source_cwd'],
                   'commit': head, 'evidence': str(archive), 'source_archive': str(run / 'delivery-source.tar.gz'),
                   'prepared_at': datetime.now(timezone.utc).isoformat()}
        write_json(receipt_path, receipt, durable=True)
        nested = [Path(line[9:]) for line in git(source, 'worktree', 'list', '--porcelain').splitlines()
                  if line.startswith('worktree ') and Path(line[9:]).is_relative_to(cwd) and Path(line[9:]) != cwd]
        for path in sorted(nested, key=lambda item: len(item.parts), reverse=True):
            # Retain detached merge commits even if no business branch contains them.
            commit = git(path, 'rev-parse', 'HEAD')
            key = hashlib.sha256(str(path).encode()).hexdigest()[:20]
            git(source, 'update-ref', 'refs/auto-moniter-evidence/' + key, commit)
            git(source, 'worktree', 'remove', '--force', str(path))
        git(source, 'worktree', 'remove', '--force', str(cwd))
        receipt.update(status='removed', removed_at=datetime.now(timezone.utc).isoformat())
        write_json(receipt_path, receipt, durable=True)
        return receipt


def finish_cleanup(run):
    try:
        return completed_workspace(run)
    except (OSError, ValueError, RuntimeError) as exc:
        from auto_monitor.events import record
        record(Path(run), 'workspace_cleanup_deferred', reason=str(exc))
        return {}
