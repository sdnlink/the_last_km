"""Workspace facts the supervisor checks itself."""

from __future__ import annotations

import hashlib
import os
import subprocess
from contextlib import contextmanager
from pathlib import Path
from typing import Iterator
from auto_monitor.paths import PROJECT_RUNTIME_NAMES


_IGNORED_PARTS = {
    ".git",
    *PROJECT_RUNTIME_NAMES,
    "__pycache__",
    "node_modules",
    ".venv",
    "dist",
    "build",
    ".next",
    "coverage",
    "target",
}


def snapshot_fingerprint(cwd: Path, snapshot: dict[str, str]) -> str:
    """Fingerprint an already read boundary snapshot without rereading files."""
    digest = hashlib.sha256()
    for name in sorted(snapshot, key=Path):
        token = snapshot[name]
        if token == "unreadable":
            raise PermissionError(f"Cannot fingerprint unreadable workspace file: {name}")
        digest.update(str(Path(name).relative_to(cwd)).encode("utf-8"))
        digest.update(b"\0")
        digest.update(token.encode("ascii"))
        digest.update(b"\0")
    return digest.hexdigest()


def workspace_paths(cwd: Path, *, ignore_dir: Path | None = None) -> Iterator[Path]:
    """Select the same source paths as snapshots, without hashing their contents."""
    yield from _workspace_files(cwd, ignore_dir)


def workspace_fingerprint(cwd: Path, *, ignore_dir: Path | None = None) -> str:
    digest = hashlib.sha256()
    for path in sorted(_workspace_files(cwd, ignore_dir)):
        try:
            token = _file_token(path)
        except FileNotFoundError:
            continue
        digest.update(str(path.relative_to(cwd)).encode("utf-8"))
        digest.update(b"\0")
        digest.update(token.encode("ascii"))
        digest.update(b"\0")
    return digest.hexdigest()


def file_snapshot(cwd: Path, *, ignore_dir: Path | None = None) -> dict[str, str]:
    snapshot: dict[str, str] = {}
    for path in _workspace_files(cwd.resolve(), ignore_dir):
        try:
            snapshot[str(path)] = _file_token(path)
        except FileNotFoundError:
            continue
        except PermissionError:
            snapshot[str(path)] = "unreadable"
    return snapshot


def _file_token(path: Path) -> str:
    if path.is_symlink():
        return "symlink:" + hashlib.sha256(os.fsencode(os.readlink(path))).hexdigest()
    digest = hashlib.sha256()
    digest.update((path.stat().st_mode & 0o777).to_bytes(4, "big"))
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _git_ignored_paths(cwd: Path) -> set[Path]:
    """Ask Git for ignored roots so os.walk can prune generated directories."""
    try:
        result = subprocess.run(
            ["git", "ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z", "--", "."],
            cwd=cwd, capture_output=True, check=False, timeout=10,
        )
    except (OSError, subprocess.TimeoutExpired):
        return set()
    if result.returncode:
        return set()
    return {cwd / os.fsdecode(name).rstrip("/") for name in result.stdout.split(b"\0") if name}


def _workspace_files(cwd: Path, ignore_dir: Path | None = None) -> Iterator[Path]:
    ignored_paths = _git_ignored_paths(cwd)
    for parent, directories, files in os.walk(cwd, followlinks=False):
        root = Path(parent)
        for name in list(directories):
            path = root / name
            if path in ignored_paths or _ignored(path, ignore_dir, cwd=cwd):
                directories.remove(name)
            elif path.is_symlink():
                directories.remove(name)
                yield path
        for name in files:
            path = root / name
            if path not in ignored_paths and not _ignored(path, ignore_dir, cwd=cwd) and (path.is_symlink() or path.is_file()):
                yield path


def _ignored(path: Path, ignore_dir: Path | None = None, *, cwd: Path | None = None) -> bool:
    if ignore_dir is not None:
        try:
            path.absolute().relative_to(ignore_dir.absolute())
            return True
        except ValueError:
            pass
    parts = path.relative_to(cwd).parts if cwd is not None else path.parts
    return bool(set(parts) & _IGNORED_PARTS)


@contextmanager
def file_lock(path: Path) -> Iterator[None]:
    path.parent.mkdir(parents=True, exist_ok=True)
    handle = path.open("a+", encoding="utf-8")
    try:
        import fcntl

        fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError as exc:
        handle.close()
        raise LockError(f"another supervisor holds {path}") from exc
    except ImportError:
        pass
    handle.seek(0)
    handle.truncate()
    handle.write(str(os.getpid()))
    handle.flush()
    try:
        yield
    finally:
        try:
            import fcntl

            fcntl.flock(handle.fileno(), fcntl.LOCK_UN)
        except ImportError:
            pass
        handle.close()


class LockError(RuntimeError):
    pass
