"""Hierarchical leases: ancestors shared, selected workspace exclusive."""
from contextlib import ExitStack, contextmanager
import hashlib
import os
import subprocess
from pathlib import Path

from auto_monitor.paths import workspace_lock, state_root
from auto_monitor.workspace import LockError


def lease_directories():
    """Writable lock rendezvous only; never grant access to project contents."""
    paths = (Path('/tmp') / f'auto-moniter-leases-{os.getuid()}', state_root() / 'locks')
    for path in paths:
        path.mkdir(mode=0o700, parents=True, exist_ok=True)
        info = path.lstat()
        unsafe_mode = info.st_mode & (0o077 if path == paths[0] else 0o022)
        if path.is_symlink() or not path.is_dir() or info.st_uid != os.getuid() or unsafe_mode:
            raise LockError('Unsafe workspace lease directory: ' + str(path))
    return paths


def workspace_root(cwd: Path) -> Path:
    cwd = cwd.resolve()
    try:
        result = subprocess.run(['git', '-C', str(cwd), 'rev-parse', '--show-toplevel'],
                                capture_output=True, text=True, timeout=5)
        if result.returncode == 0:
            return Path(result.stdout.strip()).resolve()
    except (OSError, subprocess.TimeoutExpired):
        pass
    return cwd


def workspaces_overlap(left: Path, right: Path) -> bool:
    left, right = workspace_root(left), workspace_root(right)
    return left.is_relative_to(right) or right.is_relative_to(left)


@contextmanager
def workspace_lease(cwd: Path, *, read_only=False):
    import fcntl
    root = workspace_root(cwd)
    # State directories can differ between consoles. A per-user rendezvous in
    # /tmp keeps those instances mutually exclusive too; never unlink lock files.
    shared = Path('/tmp') / f'auto-moniter-leases-{os.getuid()}'
    if not read_only:
        shared.mkdir(mode=0o700, exist_ok=True)
    try:
        info = shared.lstat()
    except FileNotFoundError:
        if not read_only:
            raise
    else:
        if shared.is_symlink() or not shared.is_dir() or info.st_uid != os.getuid() or info.st_mode & 0o077:
            raise LockError('Unsafe shared workspace lease directory')
    with ExitStack() as stack:
        for path in [*reversed(root.parents), root]:
            key = hashlib.sha256(os.fsencode(path)).hexdigest()
            for lock in (shared / (key + '.lock'), workspace_lock(path)):
                if lock.is_symlink() or (lock.exists() and not lock.is_file()):
                    raise LockError('Unsafe workspace lease: ' + str(lock))
                if not read_only:
                    lock.parent.mkdir(parents=True, exist_ok=True)
                try:
                    handle = stack.enter_context(lock.open('r' if read_only else 'a+'))
                except FileNotFoundError:
                    if not read_only:
                        raise
                    continue
                try:
                    fcntl.flock(handle, (fcntl.LOCK_EX if path == root else fcntl.LOCK_SH) | fcntl.LOCK_NB)
                except BlockingIOError as exc:
                    raise LockError(f'Another supervisor owns an overlapping workspace: {root}') from exc
        yield
