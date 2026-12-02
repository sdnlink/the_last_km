"""Reclaim regenerable Cargo incremental data at an idle Worker boundary."""
from pathlib import Path
import shutil

from auto_monitor.quota import tree_bytes


def evidence_paths(state, records=()):
    messages = [state.get('worker_report') or {}]
    messages.extend(row.get('watcher_result', {}).get('protocol', {})
                    for row in (state.get('routing') or {}).get('records', []))
    messages.extend(getattr(row, 'watcher_result', {}).get('protocol', {}) for row in records)
    paths = set()
    for message in messages:
        for result in message.get('execution_results', []):
            for name in [result.get('stdout'), result.get('stderr'), *result.get('artifacts', [])]:
                if isinstance(name, str) and Path(name).is_absolute():
                    paths.add(Path(name))
        for name in message.get('evidence', []):
            if isinstance(name, str) and Path(name).is_absolute():
                paths.add(Path(name))
    return paths


def trim_incremental(run, size, limit, *, protected=()):
    """Keep binaries, dependency objects, logs and all declared evidence intact."""
    cache = run / 'worker-cache'
    removed = []
    if size < limit * 4 // 5 or cache.is_symlink() or not cache.is_dir():
        return size, removed
    for target_name in ('target', 'cargo-target'):
        target = cache / target_name
        if target.is_symlink() or not target.is_dir():
            continue
        # Cargo can put profiles directly below target or below a target triple.
        profiles = [target]
        profiles.extend(path for path in target.iterdir()
                        if path.is_dir() and not path.is_symlink() and path.name not in ('debug', 'release'))
        for parent in profiles:
            for profile_name in ('debug', 'release'):
                profile = parent / profile_name
                incremental = profile / 'incremental'
                if (profile.is_symlink() or incremental.is_symlink() or not incremental.is_dir()
                        or any(path == incremental or path.is_relative_to(incremental) for path in protected)):
                    continue
                reclaimed = tree_bytes(incremental)
                if not reclaimed:
                    continue
                shutil.rmtree(incremental)
                removed.append(str(incremental.relative_to(run)))
                size = max(0, size - reclaimed)
                if size < limit * 4 // 5:
                    return size, removed
    return size, removed


def ready_to_resume(run, state):
    """Check/trim an idle checkpoint without racing a newly launched Watcher."""
    from auto_monitor.directions import Directions
    from auto_monitor.workspace import LockError, file_lock

    limit = (state.get('usage') or {}).get('max_run_bytes', 0)
    if not limit:
        return True
    try:
        with file_lock(run / 'supervisor.lock'):
            size = tree_bytes(run)
            journal = Directions(run).read('protocol-pipeline.json', 16*1024*1024)
            if state.get('pipeline_mode') == 'protocol':
                size, _ = trim_incremental(run, size, limit, protected=evidence_paths(journal))
            return size < limit
    except LockError:
        return False
