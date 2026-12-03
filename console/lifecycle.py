"""Resume protocol lifecycle waits after a control-plane or supervisor restart."""
from pathlib import Path

from auto_monitor import recovery_wait, stop_incident
from auto_monitor.control import read_control
from auto_monitor.directions import Directions
from auto_monitor.redaction import redact
from auto_monitor.storage import write_json
from console import runtime_authorization


def presentation(run, status, control):
    if status not in {'queued', 'stopped', 'interrupted', 'action_required', 'recovery_failed', 'budget_exceeded'} or control in {'pause', 'stop'}:
        return {}
    from console.tasks import read_json
    wait = read_json(run / recovery_wait.FILE)
    try:
        if not wait or not matches(run, wait, _state(run)):
            return {}
    except (OSError, ValueError):
        return {}
    return {key: wait[key] for key in ('action', 'condition', 'retry_at', 'attempts', 'blocked', 'error', 'phase') if key in wait}


def _state(run):
    return Directions(run).read('state.json', 32 * 1024 * 1024)


def matches(run, wait, state):
    if (wait.get('condition') == 'project_dependencies' and state.get('status') == 'action_required'
            and state.get('summary') == wait.get('detail')):
        return True
    if wait.get('inputs') and wait['inputs'] != recovery_wait.inputs(run):
        return False
    if wait.get('checkpoint') and wait['checkpoint'] == recovery_wait.checkpoint(
            run, legacy='inputs' not in wait, include_checks=wait.get('checkpoint_version') == 2, state=state):
        return True
    if wait.get('phase') == 'prepared':
        if wait.get('progress') != recovery_wait.progress(run, state):
            return False
        if state.get('status') == wait['terminal_status']:
            return state.get('summary') == wait['detail']
        report = Directions(run).read('report.json', 32 * 1024 * 1024)
        return (state.get('status') == 'running' and report.get('status') == wait['terminal_status']
                and report.get('summary') == wait['detail'])
    if wait.get('phase') in {'starting', 'adopted'}:
        if wait.get('action') == 'start' and not state:
            return True
        return (state.get('status') == 'running'
                and (wait.get('progress') == recovery_wait.progress(run, state)
                     or wait.get('action') == 'start' and not (state.get('usage') or {}).get('agent_calls')))
    return not wait.get('checkpoint')


def launch(store, meta, run, wait, state, action):
    from console.tasks import TaskError
    wait = recovery_wait.starting(run, {**wait, 'action': action}, state)
    try:
        store.action(meta['id'], action)
    except (OSError, TaskError) as exc:
        error = redact(str(exc))
        if isinstance(exc, OSError) or exc.retryable or exc.status == 503:
            recovery_wait.retry(run, wait, error)
        else:
            write_json(run / recovery_wait.FILE, {**wait, 'blocked': True, 'error': error}, durable=True)
        if action == 'start':
            store._save({**meta, 'error': error})


def recover(store, meta, run):
    from console.tasks import read_json
    wait = recovery_wait.available(run)
    intent_file = run / recovery_wait.FILE
    if not wait and meta.get('auto_start_pending') and not intent_file.exists():
        wait = {'action': 'start', 'condition': 'startup', 'detail': ''}
    if read_control(run / 'control.json').get('action') in ('stop', 'pause'):
        return bool(wait)
    state = _state(run)
    if wait and not matches(run, wait, state):
        wait = {}
    previous = read_json(intent_file)
    if not wait and previous and matches(run, previous, state):
        return False  # Preserve retry backoff and explicit blocked results.
    if not wait and state.get('status') == 'running':
        wait = {'action': 'resume', 'condition': 'orphaned_monitor', 'detail': '', 'phase': 'orphaned'}
    if not wait and runtime_authorization.available(store, meta, state):
        wait = {'action': 'resume', 'condition': 'authorized_runtime', 'detail': state['summary'],
                'authorization': meta['runtime_resume_authorization']['binding']}
    if not wait and state.get('referee', {}).get('enabled') is not True:
        return False
    view = store._view(meta, {}, include_details=False)
    if view['status'] in {'running', 'starting', 'paused'}:
        return bool(wait)
    if not wait:
        if (state.get('referee', {}).get('enabled') is not True
                or view['status'] not in stop_incident.STATUSES | {'interrupted'}
                or 'resume' not in view['actions']):
            return False
        wait = {'action': 'resume', 'condition': 'referee_incident', 'detail': view.get('summary', '')}
    action, condition = wait.get('action'), wait.get('condition')
    if condition == 'agent_storage':
        from auto_monitor.quota import agent_roots, tree_bytes
        limit = (state.get('usage') or {}).get('max_agent_state_bytes', 0)
        if limit and sum(tree_bytes(path) for path in agent_roots()) >= limit:
            return True
    if condition == 'run_storage':
        from auto_monitor.worker_cache import ready_to_resume
        if not ready_to_resume(run, state):
            return True
    if condition == 'main_merge':
        from auto_monitor.main_merge import ready
        plan=Directions(run).read('protocol-pipeline.json',16*1024*1024).get('main_merge') or {}
        if not ready(Path(state['cwd']),plan):
            return True
    if condition == 'project_dependencies':
        from auto_monitor.project_workspace import ProjectWorkspace
        project = ProjectWorkspace.open(Path(state['cwd']), run)
        if not project:
            return False
        project.observe(force=True)
        if project.waiting():
            return True
    if view['status'] == 'interrupted' and state.get('status') == 'running':
        action, expected = 'resume', True
    elif action == 'start' and condition == 'startup':
        expected = view['status'] == 'queued'
    elif action == 'resume' and condition == 'session_cleanup':
        expected = view['status'] == 'recovery_failed' and bool(wait.get('checkpoint'))
    elif action == 'resume' and condition in {'model_transport', 'project_dependencies','main_merge'}:
        expected = view['status'] == 'action_required'
    elif action == 'resume' and condition in {'agent_storage', 'run_storage'}:
        expected = view['status'] == 'budget_exceeded' and wait.get('detail') == state.get('summary')
    elif action == 'resume' and condition == 'authorized_runtime':
        expected = (view['status'] == 'budget_exceeded' and runtime_authorization.available(store, meta, state)
                    and wait.get('authorization') == meta['runtime_resume_authorization']['binding'])
    elif action == 'resume' and condition == 'guardian_crash':
        expected = (view['status'] in {'stopped', 'interrupted'}
                    and read_json(run / 'guardian.json').get('status') == 'restart_limit')
    elif action == 'resume' and condition == 'referee_incident':
        expected = view['status'] in stop_incident.STATUSES | {'stopped', 'interrupted'}
    else:
        return False
    if not expected or action not in view['actions']:
        return False
    launch(store, meta, run, wait, state, action)
    return True
