"""Record operator prerequisites and detect changes without granting acceptance."""

import os
from pathlib import Path

from auto_moniter import browser_execution, candidate_checks, field_executors, field_handoff, recovery_wait
from auto_moniter.directions import Directions
from auto_moniter.redaction import redact
from auto_moniter.storage import write_json


FILE = 'referee-prerequisite.json'


def configuration(workspace, executor_dir, browser_file):
    """Fingerprint the registrations applicable to this workspace."""
    return candidate_checks.digest([
        [row for row in field_executors._entries(executor_dir) if Path(row['workspace']).resolve() == workspace]
        if executor_dir else [],
        browser_execution.cases(browser_file, workspace) if browser_file else {},
    ])


def save(run, workspace, context, decision):
    executor_dir = os.environ.get(field_executors.ENV)
    browser_file = os.environ.get(browser_execution.ENV)
    handoff = field_handoff.read(run)
    current_id = (context['task'] or {}).get('id', '')
    conflict = context.get('candidate_conflict') or {}
    prerequisite = decision.get('prerequisite') or {}
    task_id = conflict.get('task_id') or prerequisite.get('task_id') or current_id
    binding = handoff.get('binding') or {}
    if (binding.get('task_id'), binding.get('tree')) != (task_id, context['tree']):
        handoff = {}
    token = configuration_token(workspace, Path(executor_dir) if executor_dir else None,
                                Path(browser_file) if browser_file else None)
    record = {'task_id': task_id, 'tree': context['tree'], 'inputs': recovery_wait.inputs(run),
              'checks': candidate_checks.digest(context['checks']), 'configuration': token,
              'handoff_revision': handoff.get('revision', ''),
              'missing': [{'id': item['id'], 'detail': redact(item.get('evidence_needed') or item['title']),
                           'owner': redact(item.get('owner') or '执行器管理员')}
                          for item in handoff.get('items', []) if not item.get('receipt')],
              'detail': redact(decision['instructions']),
              'owner': redact(prerequisite.get('owner', '任务或执行环境管理员')),
              'condition': 'execution_registration_or_approved_input'}
    if prerequisite:
        record['trigger'] = prerequisite['trigger']
        record['evidence_needed'] = redact(prerequisite['evidence_needed'])
        record['directions'] = candidate_checks.digest(Directions(run).messages())
        if task_id == current_id and task_id:
            record['task_sha256'] = candidate_checks.digest(context['task'])
        elif task_id in context.get('pending_assignments', {}):
            record['task_sha256'] = context['pending_assignments'][task_id]
    if task_id != current_id:
        record['current_task_id'] = current_id
    if conflict:
        record['candidate_conflict'] = conflict
    write_json(run / FILE, record, durable=True)


def configuration_token(workspace, executor_dir, browser_file):
    try:
        return configuration(workspace, executor_dir, browser_file)
    except (OSError, ValueError):
        return ''


def changed(run, state, data_dir, wait):
    if wait.get('task_sha256') and wait['tree'] != state.get('tree'):
        return False
    task = (state.get('function_tasks') or {}).get('current') or {}
    if wait.get('current_task_id', wait.get('task_id')) != task.get('id', ''):
        return False
    if wait.get('task_id') != task.get('id', ''):
        task = next((row for row in (state.get('function_plan') or {}).get('tasks', [])
                     if row['id'] == wait['task_id']), None)
        if task is None:
            return False
    if wait.get('task_sha256') and candidate_checks.digest(task) != wait['task_sha256']:
        return False
    trigger = wait.get('trigger')
    if trigger is None and wait['inputs'] != recovery_wait.inputs(run):
        return True
    if trigger == 'user_input_changed' and wait['directions'] != candidate_checks.digest(Directions(run).messages()):
        return True
    if trigger in (None, 'checks_changed') and wait['checks'] != candidate_checks.digest(state.get('checks', [])):
        return True
    if wait['handoff_revision'] or trigger not in (None, 'registration_changed'):
        # The field collector owns dispatch and receipt validation for this wait.
        return False
    token = configuration_token(Path(state['cwd']), data_dir, data_dir / browser_execution.CONFIG)
    return bool(token and token != wait['configuration'])
