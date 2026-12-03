"""Worker execution data belongs to the task project, outside console runs."""
from pathlib import Path

from auto_monitor.paths import WORKER_ARTIFACTS
from auto_monitor.worker_cache import project_directory, migrate_directory

LOCATION_FILE = 'worker-execution-location.json'


def directory(cwd, run):
    return project_directory(cwd, run, Path(WORKER_ARTIFACTS)/Path(run).name, LOCATION_FILE)


def prepare(cwd, run):
    return migrate_directory(run, 'worker-execution', directory(cwd, run), LOCATION_FILE)


def readable_directory(cwd, run):
    """Old completed runs remain readable without migrating them on a GET."""
    from auto_monitor.directions import Directions
    archive = Path(run).resolve() / 'delivery-evidence'
    cleanup = Directions(Path(run)).read('workspace-cleanup.json')
    if cleanup.get('status') in ('prepared', 'removed') and archive.is_dir() and not archive.is_symlink():
        return archive
    legacy = Path(run).resolve()/'worker-execution'
    if not cwd:
        return legacy
    root = directory(cwd, run)
    if not root.exists() and legacy.is_dir() and not legacy.is_symlink():
        return legacy
    return root


def relocate_context(state, cwd, run):
    old = Path(run).resolve()/'worker-execution'
    root = directory(cwd, run)
    for key in ('execution_root', 'execution_source', 'worker_report_root'):
        if not state.get(key):
            continue
        try:
            relative = Path(state[key]).relative_to(old)
        except ValueError:
            continue
        if '..' not in relative.parts:
            state[key] = str(root/relative)
