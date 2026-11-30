"""Durable handoff from a stopped Watcher to the Referee."""

import re

from auto_monitor import candidate_checks, recovery_wait
from auto_monitor.directions import Directions
from auto_monitor.redaction import redact
from auto_monitor.storage import write_json


FILE = 'stop-incident.json'
STATUSES = {'failed', 'action_required', 'blocked', 'stalled', 'recovery_failed'}
FAULTS = ('NameError:', 'AttributeError:', 'TypeError:', 'ImportError:', 'Cannot resume checkpoint',
          'Guardian restart limit', 'Invalid saved referee decision')


def scope(state):
    task = (state.get('function_tasks') or {}).get('current')
    return candidate_checks.digest([state.get('cwd'), task, state.get('checks'), state.get('dispatch_directions'),
                                    state.get('requirement_revision'), state.get('business_update_count')])


def capture(run, state, status, *, guardian=None):
    if state.get('referee', {}).get('enabled') is not True:
        return {}
    summary = str((guardian or {}).get('reason') or state.get('summary') or '')
    if (not guardian and status not in STATUSES or not summary
            or summary.startswith(('Referee waiting for prerequisite:', 'Stopped: Referee waiting for prerequisite:'))):
        return {}
    usage = state.get('usage') or {}
    if any(usage.get(limit) and (usage.get(used) or 0) >= usage[limit] for used, limit in (
            ('agent_calls', 'max_agent_calls'), ('elapsed_s', 'max_runtime_s'))):
        return {}
    directions = Directions(run)
    previous = directions.read(FILE)
    invocation = state.get('last_invocation') or {}
    checkpoint_scope = scope(state)
    tree = state.get('tree', '')
    normalized = re.sub(r'\b\d+(?=-(?:worker|reviewer|check-))|(?<=round )\d+', '#', redact(summary)).strip()
    key = candidate_checks.digest([checkpoint_scope, tree, status, invocation.get('role'), normalized])
    inputs = recovery_wait.inputs(run)
    if previous.get('key') == key and previous.get('inputs') == inputs:
        return previous if previous.get('phase') == 'pending' else {}
    if previous.get('scope') == checkpoint_scope and invocation.get('role') == 'referee':
        return {}  # A Referee conclusion cannot start a new diagnosis by itself.
    task = (state.get('function_tasks') or {}).get('current') or {}
    artifact = 'guardian.json' if guardian else next((name for name in ('resume-error.json', 'report.json')
                                                      if (run / name).is_file()), 'state.json')
    try:
        original = guardian or (state if artifact == 'state.json' else directions.read(artifact, 32 * 1024 * 1024))
    except (OSError, ValueError, RecursionError):
        original = {}
    try:
        check = directions.read('acceptance-results.json', 4 * 1024 * 1024)
    except (OSError, ValueError, RecursionError):
        check = {}
    checks = [{field: row[field] for field in ('status', 'exit_code', 'log') if field in row}
              for row in (check.get('checks') or []) if isinstance(row, dict)][-20:]
    fault = next((pattern for pattern in FAULTS if summary.startswith(pattern)), '')
    if guardian:
        fault = 'Guardian restart limit'
    return {'key': key, 'scope': checkpoint_scope, 'inputs': inputs, 'phase': 'pending', 'status': status,
            'summary': redact(summary)[:4000], 'artifact': artifact, 'task_id': task.get('id', ''),
            'original': {key: redact(original[key])[:4000] for key in ('status', 'reason', 'summary', 'error', 'updated_at')
                         if isinstance(original.get(key), str)},
            'tree': tree, 'round': invocation.get('round'), 'role': invocation.get('role', ''),
            'checks': checks, 'monitor_fault': fault, 'usage': {key: usage.get(key) for key in (
                'agent_calls', 'max_agent_calls', 'elapsed_s', 'max_runtime_s')}}


def finish(run, incident, action):
    write_json(run / FILE, {**incident, 'phase': 'handled', 'action': action}, durable=True)


def pending(run, state):
    incident = Directions(run).read(FILE)
    return bool(state.get('referee', {}).get('enabled') is True and incident.get('phase') == 'pending'
                and incident.get('scope') == scope(state) and incident.get('inputs') == recovery_wait.inputs(run))


def evolution_issue(incident):
    if not incident.get('monitor_fault') or not re.fullmatch(r'[a-f0-9]{64}', incident.get('key', '')):
        raise ValueError('自我改进须关联可追溯的监督器异常。')
    return {'kind': incident['monitor_fault'], 'summary': incident['summary'], 'artifact': incident['artifact'],
            'incident': incident['key']}
