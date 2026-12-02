"""Resume pending task lifecycle actions after a control-plane restart."""

from pathlib import Path
import time

from auto_monitor import dispatch_inputs, dispatch_preflight, field_executors, field_handoff, recovery_wait, referee_wait
from auto_monitor import requirement_context, requirement_coverage, stop_incident
from auto_monitor.control import read_control
from auto_monitor.directions import Directions
from auto_monitor.redaction import redact
from auto_monitor.storage import write_json
from console import review_authorization, runtime_authorization


def presentation(run, status, control):
    if status not in {'queued', 'stopped', 'interrupted', 'action_required', 'recovery_failed', 'budget_exceeded'} or control in {'pause', 'stop'}:
        return {}
    from console.tasks import read_json

    wait = read_json(run / recovery_wait.FILE)
    try:
        if not wait and status == 'action_required':
            prerequisite = Directions(run).read(referee_wait.FILE)
            if prerequisite:
                return {key: prerequisite[key] for key in (
                    'condition', 'owner', 'missing', 'detail', 'task_id', 'tree', 'evidence_needed', 'trigger')
                        if key in prerequisite}
        if not wait or not matches(run, wait, _state(run)):
            return {}
    except (OSError, ValueError):
        return {}
    return {key: wait[key] for key in ('action', 'condition', 'retry_at', 'attempts', 'blocked', 'error', 'phase') if key in wait}


def _state(run):
    return Directions(run).read('state.json', 32 * 1024 * 1024)


def matches(run, wait, state):
    if wait.get('condition') == 'dispatch_preflight' and dispatch_preflight.waiting(run, state):
        return True  # Authorized input registration can change while waiting.
    if (wait.get('condition') == 'project_dependencies' and state.get('status') == 'action_required'
            and state.get('summary') == wait.get('detail')):
        # New instructions can arrive while an upstream task is still pending.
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

    if wait.get('condition') == 'reviewer_report':
        wait = {**wait, 'retry_at': time.time() + 15}
    wait = recovery_wait.starting(run, {**wait, 'action': action}, state)
    try:
        if wait.get('condition') == 'reviewer_report':
            store.action(meta['id'], action, {'review_authorization': wait['authorization']})
        else:
            store.action(meta['id'], action)
    except (OSError, TaskError) as exc:
        error = redact(str(exc))
        if isinstance(exc, OSError) or exc.retryable or exc.status == 503:
            recovery_wait.retry(run, wait, error)
        else:
            write_json(run / recovery_wait.FILE, {**wait, 'blocked': True, 'error': error}, durable=True)
        if action == 'start':
            store._save({**meta, 'error': error})


def _input_ready(run, state, condition):
    if condition == 'delivery_readiness':
        marker = recovery_wait.cleanup_marker(run, state)
        return marker and dispatch_inputs.delivery_ready(run, state, marker)
    directions = Directions(run)
    wait = directions.read(dispatch_inputs.WAIT_FILE)
    if state.get('status') == 'running':
        # A prepared or adopted checkpoint still carries the original wait binding.
        state = {**state, 'status': 'action_required', 'summary': wait.get('summary')}
    return dispatch_inputs.ready(wait, state, Path(state['cwd']).resolve(),
                                 [row['id'] for row in directions.messages()], run=run)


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
    if not wait and (authorization := review_authorization.available(store, meta, state)):
        previous = read_json(intent_file)
        if previous and matches(run, previous, state):
            return False  # Keep the same checkpoint's backoff or blocked result.
        wait = {'action': 'resume', 'condition': 'reviewer_report', 'detail': state['summary'],
                'authorization': authorization}
    if not wait and state.get('status') == 'running':
        previous = read_json(intent_file)
        if previous and matches(run, previous, state):
            return False  # Keep the backoff or failure recorded for this checkpoint.
        condition = 'delivery_cleanup' if recovery_wait.cleanup_marker(run, state) else 'orphaned_monitor'
        wait = {'action': 'resume', 'condition': condition, 'detail': '', 'phase': 'orphaned'}
    if not wait and runtime_authorization.available(store, meta, state):
        previous = read_json(intent_file)
        grant = meta['runtime_resume_authorization']['binding']
        if (previous.get('condition') == 'authorized_runtime' and previous.get('authorization') == grant
                and matches(run, previous, state)):
            return False
        wait = {'action': 'resume', 'condition': 'authorized_runtime', 'detail': state['summary'],
                'authorization': grant}
    if not wait:
        if state.get('status') not in stop_incident.STATUSES or state.get('referee', {}).get('enabled') is not True:
            return False
        previous = read_json(intent_file)
        if previous and matches(run, previous, state):
            return False  # Keep retries and explicit waits bound to this checkpoint.
    view = store._view(meta, {}, include_details=False)
    if view['status'] in {'running', 'starting', 'paused'}:
        return bool(wait)
    if not wait and view['status'] == 'action_required' and 'resume' in view['actions']:
        prerequisite = Directions(run).read(referee_wait.FILE)
        if prerequisite and referee_wait.changed(run, state, store.data_dir, prerequisite):
            wait = {'action': 'resume', 'condition': 'referee_prerequisite', 'detail': prerequisite['detail']}
    if not wait or wait.get('condition') == 'guardian_crash':
        if 'resume' not in view['actions'] and view['status'] not in {'failed', 'stalled'}:
            return False
        if not wait and field_handoff.read(run) and store._field_handoff_view(run, state):
            return False  # Its dedicated receipt and Referee routing remains authoritative.
        guardian = read_json(run / 'guardian.json') if wait and wait.get('condition') == 'guardian_crash' else None
        incident = stop_incident.capture(run, state, view['status'], guardian=guardian)
        if not incident and not wait:
            return False
        if incident:
            write_json(run / stop_incident.FILE, incident, durable=True)
            wait = {'action': 'resume', 'condition': 'referee_incident', 'detail': incident['summary']}
            if 'resume' not in view['actions']:
                view = store._view(meta, {}, include_details=False)
        elif guardian and state.get('referee', {}).get('enabled') is True:
            return True  # This crash incident has already been diagnosed.
    action = wait.get('action')
    condition = wait.get('condition')
    if condition == 'agent_storage':
        from auto_monitor.quota import agent_roots, tree_bytes

        limit = (state.get('usage') or {}).get('max_agent_state_bytes', 0)
        if limit and sum(tree_bytes(path) for path in agent_roots()) >= limit:
            return True
    if condition == 'run_storage':
        from auto_monitor.worker_cache import ready_to_resume
        if not ready_to_resume(run, state):
            return True
    if condition in {'delivery_readiness', 'dispatch_inputs'} and not _input_ready(run, state, condition):
        return condition == 'delivery_readiness' and bool(wait.get('checkpoint'))
    if condition == 'project_dependencies':
        from auto_monitor.project_workspace import ProjectWorkspace

        project = ProjectWorkspace.open(Path(state['cwd']), run)
        if not project:
            return False
        project.observe(force=True)
        if project.waiting():
            return True
    if condition == 'external_assignment':
        from auto_monitor import assignment_delivery

        task = (state.get('function_tasks') or {}).get('current') or {}
        if not task:
            return True
        links = state.get('assignment_deliveries')
        if assignment_delivery.linked_status(links, task['id'], run) != 'done':
            failure = (assignment_delivery.linked_failure(links, task['id'], run)
                       if state.get('referee', {}).get('enabled') is True else {})
            if not failure or read_json(run / assignment_delivery.FAILURE_FILE).get('key') == failure['key']:
                return True
    if condition == 'dispatch_preflight' and state.get('status') == 'action_required':
        if not dispatch_preflight.waiting(run, state):
            return False
        task = state['function_tasks']['current']
        if dispatch_preflight.problems(task, Path(state['cwd']), run, state.get('checks', [])):
            return True
    if condition == 'publication_resolution':
        from auto_monitor.publication_merge import pending_resolution

        try:
            resolution = pending_resolution(run, (state.get('git_history') or {}).get('candidate', {}))
        except (OSError, ValueError):
            return True
        if not resolution or resolution == wait.get('seen_resolution'):
            return True
    if (view['status'] == 'interrupted' and state.get('status') == 'running'
            and wait.get('phase') in {'prepared', 'starting', 'adopted', 'orphaned'}):
        # A launched supervisor can die after writing its running checkpoint.
        action, expected = 'resume', True
    elif action == 'start' and condition == 'startup':
        expected = view['status'] == 'queued'
    elif action == 'resume' and condition == 'delivery_cleanup':
        expected = view['status'] == 'recovery_failed' and (run / 'delivery-cleanup.json').is_file()
    elif action == 'resume' and condition in {'referee_cleanup', 'session_cleanup'}:
        expected = view['status'] == 'recovery_failed' and bool(wait.get('checkpoint'))
    elif action == 'resume' and condition == 'reviewer_report':
        authorization = review_authorization.available(store, meta, state)
        if not authorization:
            return False
        wait = {**wait, 'authorization': authorization}
        expected = view['status'] == 'action_required'
    elif action == 'resume' and condition == 'model_transport':
        expected = (view['status'] == 'action_required'
                    and (wait.get('checkpoint') or view.get('summary') == wait.get('detail')))
    elif action == 'resume' and condition in {'check_environment', 'publication_resolution', 'referee_prerequisite'}:
        expected = view['status'] == 'action_required'
    elif action == 'resume' and condition in {'project_dependencies', 'external_assignment', 'dispatch_preflight'}:
        expected = view['status'] == 'action_required'
    elif action == 'resume' and condition in {'agent_storage', 'run_storage'}:
        expected = view['status'] == 'budget_exceeded' and wait.get('detail') == state.get('summary')
    elif action == 'resume' and condition == 'authorized_runtime':
        expected = (view['status'] == 'budget_exceeded' and runtime_authorization.available(store, meta, state)
                    and wait.get('authorization') == meta['runtime_resume_authorization']['binding'])
    elif action == 'resume' and condition in {'delivery_readiness', 'dispatch_inputs'}:
        expected = view['status'] == 'action_required'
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


def collect_deferred_handoffs(store, meta, run):
    from auto_monitor.workspace import workspace_fingerprint

    directions = Directions(run)
    with directions.lock():
        state = directions.read('state.json', 32 * 1024 * 1024)
        if (not state.get('function_plan') or read_control(run / 'control.json').get('action') in {'stop', 'pause'}):
            return set()
        tree = None
        ready = set()
        for filename, value in field_handoff.saved_handoffs(run):
            if tree is None:
                tree = workspace_fingerprint(Path(state['cwd']), ignore_dir=run)
            checkpoint = field_handoff.deferred_state(run, state, value, tree=tree)
            historical = checkpoint is None
            if historical:
                checkpoint = field_handoff.deferred_state(run, state, value, historical=True)
            if not checkpoint:
                continue
            if not historical:
                value = field_handoff.collect_internal(run, checkpoint, value, filename=filename)
            if not field_handoff.ready(value):
                if historical:
                    value = store._collect_field_results(meta, run, checkpoint, value, filename=filename, existing_only=True)
                else:
                    waiting = field_executors.bind(store, meta, run, value, filename=filename)
                    value = store._collect_field_results(meta, run, checkpoint, value, executor_waiting=waiting, filename=filename)
                    store._dispatch_handoff_tasks(meta, value, filename=filename)
                    if not field_handoff.ready(value):
                        store._route_browser_failure(meta, run, value, filename=filename, resume=False,
                                                     referee_enabled=(state.get('referee') or {}).get('enabled') is True)
                        value = field_handoff.read(run, filename)
            if historical and field_handoff.ready(value) and value.get('resume', {}).get('status') != 'stale':
                field_handoff.update_resume(run, value, 'stale', filename=filename,
                    error='该回执仍归原候选。新候选须重新核对受影响的验收项。')
            if not historical and field_handoff.actionable(value):
                ready.add(value['binding']['task_id'])
        return ready


def ready_deferred_handoff(run, state):
    from auto_monitor.workspace import workspace_fingerprint

    current = (state.get('function_tasks') or {}).get('current') or {}
    if ((current.get('kind') != 'verification' and not dispatch_preflight.waiting(run, state))
            or current.get('delivery_scope') == 'requirement'):
        return False
    tree = workspace_fingerprint(Path(state['cwd']), ignore_dir=run)
    limited = (state.get('requirements_review') or {}).get('limited_dispatch')
    if limited and (limited['tree'] != tree or limited.get('checks') != requirement_context.checks_digest(state.get('checks', []))):
        return False
    approved = requirement_coverage.approved_task_digests(limited)
    accepted = {row['task']['id'] for row in state['function_tasks'].get('accepted', [])}
    for _, value in field_handoff.saved_handoffs(run):
        if field_handoff.actionable(value):
            checkpoint = field_handoff.deferred_state(run, state, value, tree=tree)
            if (checkpoint and set(checkpoint['function_tasks']['current']['depends_on']) <= accepted
                    and (not limited or approved.get(value['binding']['task_id'])
                         == value['binding']['task_sha256'])):
                return True
    return False


def wake_for_deferred_handoff(store, meta, run, state, view, value, ready):
    current = (state.get('function_tasks') or {}).get('current') or {}
    active = value.get('binding', {}).get('task_id') == current.get('id')
    if (ready and 'resume' in view['actions'] and (not active or not field_handoff.actionable(value))
            and ready_deferred_handoff(run, state)):
        store.action(meta['id'], 'resume', {'deferred_handoff': True})
        return True
    return False
