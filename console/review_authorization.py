"""One approved resume of a checked candidate after a reviewer format failure."""

from pathlib import Path

from auto_monitor import candidate_checks
from auto_monitor.agent_settings import read_settings
from auto_monitor.cli import _parse_duration, build_parser
from auto_monitor.control import read_control
from auto_monitor.directions import Directions
from auto_monitor.workspace import workspace_fingerprint
from console.runtime_authorization import binding


def records(state):
    rows = state.get('rounds')
    return rows if isinstance(rows, list) else state.get('records') or []


def candidate(state, run):
    if state.get('workflow') != 'review-first' or not state.get('function_gate'):
        return None
    task = (state.get('function_tasks') or {}).get('current') or {}
    if not task.get('id') or not state.get('tree'):
        return None
    worker = next((item for item in reversed(records(state)) if item.get('role') == 'worker'
                   and item.get('task_id') == task['id']), {})
    receipt = (worker.get('watcher_result') or {}).get('candidate_checks') or {}
    context = receipt.get('context') or {}
    submitted = (worker.get('task_status') == 'done'
                 or task.get('kind') == 'verification' and worker.get('task_status') == 'incomplete')
    if (not worker or worker.get('tree') != state['tree'] or not submitted
            or any(worker.get(key) for key in ('failure', 'interruption', 'timed_out', 'exit_code'))
            or context.get('task') != task or context.get('tree') != worker['tree']
            or context.get('configured_checks') != state.get('checks')
            or context.get('provider_config') != state.get('provider_config')
            or context.get('direction_ids') != [item['id'] for item in Directions(run).messages()]
            or not receipt.get('passed') or not candidate_checks.valid(receipt, run, context)):
        return None
    return {'round': worker['index'], 'tree': worker['tree'], 'task_id': task['id'], 'checks': receipt['digest']}


def format_stop(state):
    rows = records(state)
    latest = rows[-1] if rows else {}
    return (state.get('status') == 'action_required' and 'invalid conclusion:' in (state.get('summary') or '')
            and latest.get('role') == 'reviewer' and latest.get('tree') == state.get('tree')
            and (latest.get('failure') or '').startswith('invalid conclusion:'))


def fingerprint(store, meta, state):
    run = Path(meta['run_dir'])
    provider = state.get('provider_config') or {}
    if not provider.get('reviewer') or provider.get('no_review'):
        return None
    if read_control(run / 'control.json').get('action') in {'pause', 'stop'}:
        return None
    target = candidate(state, run)
    if not target:
        return None
    if state.get('status') != 'running' and records(state)[-1].get('index') != target['round']:
        return None
    cwd = Path(state['cwd']).resolve()
    if cwd != Path(meta['cwd']).resolve() or workspace_fingerprint(cwd, ignore_dir=run) != target['tree']:
        return None
    arguments = store._resume_args(meta, state)
    plan = build_parser().parse_args(arguments)
    usage = state['usage']
    limit = _parse_duration(plan.max_runtime)
    if (limit and usage['elapsed_s'] >= limit
            or plan.max_agent_calls and usage['agent_calls'] >= plan.max_agent_calls):
        return None
    profiles = read_settings(store.agents.path).get('agents', {})
    roles = {row['name'] for key in ('worker', 'reviewer') if (row := provider.get(key))}
    return candidate_checks.digest([target, binding(meta, state, arguments),
                                    {role: profiles.get(role, {}) for role in roles}])


def available(store, meta, state):
    grant = meta.get('review_resume_authorization')
    if not grant or grant.get('used') or not format_stop(state):
        return ''
    from console.tasks import TaskError

    try:
        key = fingerprint(store, meta, state)
    except (TaskError, OSError, ValueError, KeyError, TypeError):
        return ''
    return key if key and key == grant.get('binding') else ''
