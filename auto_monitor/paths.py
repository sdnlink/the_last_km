"""Private monitor state, outside the project's normal writable tree."""

import hashlib
import os
from datetime import datetime, timezone
from pathlib import Path


PROJECT_STATE = '.auto-monitor'
LEGACY_PROJECT_STATE = '.auto-moniter'
PROJECT_STATE_NAMES = (PROJECT_STATE, LEGACY_PROJECT_STATE)
WORKER_ARTIFACTS = '.worker-execution'
PROJECT_RUNTIME_NAMES = (*PROJECT_STATE_NAMES, WORKER_ARTIFACTS, 'execution_cache')
PROJECT_STATE_EXCLUDES = tuple(':(exclude)' + name for name in PROJECT_RUNTIME_NAMES)


def console_data_dir(cwd: Path) -> Path:
    current, legacy = (cwd / name / 'console' for name in PROJECT_STATE_NAMES)
    # A catalog keeps its absolute run paths and process lock across upgrades.
    return current if (current / 'console.lock').exists() or (current / 'tasks').is_dir() or not legacy.is_dir() else legacy


def project_workspace_lock(cwd: Path) -> Path:
    legacy = cwd / LEGACY_PROJECT_STATE / 'workspace.lock'
    return legacy if legacy.exists() or legacy.is_symlink() else cwd / PROJECT_STATE / 'workspace.lock'


def history_directory(cwd: Path, key: str) -> Path:
    legacy = cwd / LEGACY_PROJECT_STATE / 'history' / key
    return legacy if legacy.exists() or legacy.is_symlink() else cwd / PROJECT_STATE / 'history' / key


def state_root() -> Path:
    return Path(os.environ.get("AUTO_MONITER_STATE_DIR", str(Path(os.environ.get("XDG_STATE_HOME", str(Path.home() / ".local/state"))) / "auto-moniter"))).expanduser().resolve()


def default_run_dir(cwd: Path) -> Path:
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    return project_runs_dir(cwd) / stamp


def project_runs_dir(cwd: Path) -> Path:
    project = hashlib.sha256(os.fsencode(cwd.resolve())).hexdigest()[:20]
    return state_root() / project / "runs"


def private_directory(path: Path) -> None:
    path.mkdir(parents=True, exist_ok=True, mode=0o700)
    path.chmod(0o700)


def workspace_lock(cwd: Path) -> Path:
    project = hashlib.sha256(os.fsencode(cwd.resolve())).hexdigest()[:20]
    return state_root() / "locks" / (project + ".lock")
