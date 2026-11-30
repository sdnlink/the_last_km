"""Bind an operator's approval to the task's runtime budget and model inputs."""

from pathlib import Path

from auto_monitor import candidate_checks, recovery_wait
from auto_monitor.cli import _parse_duration, build_parser


def runtime_stop(state):
    return (state.get('status') == 'budget_exceeded'
            and 'runtime budget' in (state.get('summary') or '').lower())


def binding(meta, state, arguments):
    return candidate_checks.digest({
        'task_id': meta['id'],
        'workspace': str(Path(state['cwd']).resolve()),
        'launch': arguments,
        'providers': state.get('provider_config'),
        'requirement': state.get('requirement_revision'),
        'checks': state.get('checks'),
        'quality_policy': state.get('quality_policy'),
        'inputs': recovery_wait.inputs(Path(meta['run_dir'])),
    })


def available(store, meta, state):
    grant = meta.get('runtime_resume_authorization')
    if not grant or not meta.get('managed') or not runtime_stop(state):
        return False
    from console.tasks import TaskError

    try:
        arguments = store._resume_args(meta, state)
    except TaskError:
        return False
    limit = _parse_duration(build_parser().parse_args(arguments).max_runtime)
    usage = state['usage']
    return (limit == grant['max_runtime_s'] and limit > max(usage['max_runtime_s'], usage['elapsed_s'])
            and (not usage['max_agent_calls'] or usage['agent_calls'] < usage['max_agent_calls'])
            and grant['binding'] == binding(meta, state, arguments))
