"""Durable handoff from a stopped Watcher to the Referee."""

from auto_monitor import candidate_checks, recovery_wait
from auto_monitor.directions import Directions


FILE = 'stop-incident.json'
STATUSES = {'failed', 'action_required', 'blocked', 'stalled', 'recovery_failed'}
FAULTS = ('NameError:', 'AttributeError:', 'TypeError:', 'ImportError:', 'Cannot resume checkpoint',
          'Guardian restart limit', 'Invalid saved referee decision')


def scope(state):
    task = (state.get('function_tasks') or {}).get('current')
    return candidate_checks.digest([state.get('cwd'), task, state.get('checks'), state.get('dispatch_directions'),
                                    state.get('requirement_revision'), state.get('business_update_count')])


def pending(run, state):
    incident = Directions(run).read(FILE)
    return bool(state.get('referee', {}).get('enabled') is True and incident.get('phase') == 'pending'
                and incident.get('scope') == scope(state) and incident.get('inputs') == recovery_wait.inputs(run))
