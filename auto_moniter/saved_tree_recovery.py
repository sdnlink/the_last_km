"""Run an approved historical check for the blocked verification assignment."""

import hashlib
import os
import re
import shlex
import time

from auto_moniter import candidate_checks, check_git_tree, recovery_wait
from auto_moniter.directions import Directions
from auto_moniter.live import LiveOutput
from auto_moniter.run_storage import open_log
from auto_moniter.providers import PreparedCommand
from auto_moniter.redaction import redact
from auto_moniter.runlog import clipped
from auto_moniter.storage import write_json
from auto_moniter.verification import outcome
from auto_moniter.workspace import workspace_fingerprint

FILE = 'verification-recovery.json'


def capture(monitor, conflict):
    """Persist the block at the validation boundary, including when it is in the backlog."""
    from auto_moniter.verification_baseline import valid_conflict

    if not monitor.config.referee or not valid_conflict(conflict):
        return {}
    task = next((row for row in (monitor.function_plan or {}).get('tasks', [])
                 if row['id'] == conflict['task_id'] and row.get('kind') == 'verification'), None)
    if not task or task['delivery_scope'] != 'function':
        return {}
    checks = []
    for index, command in enumerate(monitor.config.checks, 1):
        check_id = f'check:{index}'
        if check_id not in task['check_ids'] or check_id in task.get('publication_check_ids', []):
            continue
        args = check_git_tree.registered_runner(monitor.config.cwd, command)
        if not _immutable(args):
            continue
        checks.append({'check_id': check_id, 'git_tree': args.git_tree[0], 'test_blob': args.test_blob,
                       'command_digest': candidate_checks.digest(command)})
    # Older runs recorded a separately approved check before it entered the plan.
    # Keep that proof on its original tree and require all checks of the new round.
    history = {}
    if not checks:
        directions = monitor.directions.messages()
        for _, _, binding in select({'tasks': [task]}, monitor.function_tasks.accepted, monitor.config.checks,
                                    monitor.config.cwd, directions, reason=None):
            receipt = _saved_receipt(monitor.run_dir, binding)
            if receipt.get('status') == 'passed' and receipt.get('exit_code') == 0:
                history.setdefault(binding['check_id'], binding)
    record = {'version': 1, 'conflict': conflict, 'task_digest': candidate_checks.digest(task),
              'plan_digest': candidate_checks.digest(monitor.function_plan), 'checks': checks,
              'configured_checks': candidate_checks.digest(monitor.config.checks),
              'cycle': len(monitor.requirement_cycles) + 1,
              'inputs': recovery_wait.inputs(monitor.run_dir), 'executor': 'watcher', 'reviewer': 'reviewer'}
    if len(history) == 1:
        record['historical_receipt'] = next(iter(history.values()))
    write_json(monitor.run_dir / FILE, record, durable=True)
    monitor._event('verification_recovery_registered', **conflict, checks=[row['check_id'] for row in checks])
    return record


def _immutable(args):
    return bool(args and len(args.git_tree) == 1 and args.test_blob
                and args.setup_revision is None and args.observations is None)


def _current_record(monitor, tree, *, check_inputs=True):
    from auto_moniter.verification_baseline import valid_conflict

    record = monitor.directions.read(FILE)
    conflict = record.get('conflict') or {}
    if (record.get('version') != 1 or not valid_conflict(conflict) or conflict['current_tree'] != tree
            or check_inputs and record.get('inputs') != recovery_wait.inputs(monitor.run_dir)
            or record.get('configured_checks') != candidate_checks.digest(monitor.config.checks)
            or record.get('cycle') != len(monitor.requirement_cycles) + 1):
        return {}
    return record


def registered(monitor, tree):
    record = _current_record(monitor, tree)
    return record if record.get('plan_digest') == candidate_checks.digest(monitor.function_plan) else {}


def refresh(monitor, tree):
    """Rebind a recorded conflict to updated input only after rechecking its saved baseline."""
    from auto_moniter import verification_baseline

    previous = monitor.directions.read(FILE)
    conflict = previous.get('conflict')
    if not verification_baseline.valid_conflict(conflict):
        return {}
    task = next((row for row in (monitor.function_plan or {}).get('tasks', [])
                 if row['id'] == conflict['task_id'] and row.get('kind') == 'verification'), None)
    if (not task or monitor._assignment_repository_conflict(task)
            or previous.get('task_digest') != candidate_checks.digest(task)):
        return {}
    try:
        verification_baseline.validate_candidate(monitor.run_dir, monitor.config.cwd, task, tree,
            cycle=len(monitor.requirement_cycles) + 1, after_round=monitor._verification_attempt_boundary())
    except verification_baseline.CandidateChanged as exc:
        return capture(monitor, exc.binding)
    except ValueError:
        pass
    return {}


def historical_receipt(monitor, record, task):
    binding = record.get('historical_receipt')
    if not binding:
        return {}
    for _, command, approved in select({'tasks': [task]}, monitor.function_tasks.accepted, monitor.config.checks,
                                       monitor.config.cwd, monitor.directions.messages(), reason=None):
        if approved == binding and command not in getattr(monitor, '_check_aliases', {}):
            saved = _saved_receipt(monitor.run_dir, binding)
            if saved.get('status') == 'passed' and saved.get('exit_code') == 0:
                return saved
    return {}


def replacement_id(task_id, tree):
    return task_id[:45] + '-verify-' + tree[:10]


def _mentions(text, token):
    return bool(re.search(r'(?<![A-Za-z0-9_.:-])' + re.escape(token) + r'(?![A-Za-z0-9_.:-])', text))


def _log_digest(path):
    try:
        with open_log(path) as (stream, _, _):
            return hashlib.file_digest(stream, 'sha256').hexdigest()
    except OSError:
        return None


def select(plan, accepted, checks, workspace, directions, reason):
    """Resolve the task and check from the approved queue and user instructions."""
    accepted_ids = {row['task']['id'] for row in accepted}
    assignments = [task for task in (plan or {}).get('tasks', [])
                   if task.get('kind') == 'verification' and task.get('delivery_scope') == 'function'
                   and task['id'] not in accepted_ids
                   and set(task['depends_on']) <= accepted_ids and (reason is None or _mentions(reason, task['id']))]
    for direction in reversed(directions):
        request = direction['text']
        for task in assignments:
            if not _mentions(request, task['id']):
                continue
            for index, command in enumerate(checks, 1):
                check_id = f'check:{index}'
                if not (_mentions(request, check_id) and (reason is None or _mentions(reason, check_id))):
                    continue
                args = check_git_tree.registered_runner(workspace, command)
                if (_immutable(args)
                        and _mentions(request, args.git_tree[0])
                        and (reason is None and _mentions(task['inputs'], args.git_tree[0])
                             or reason is not None and _mentions(reason, args.git_tree[0]))):
                    yield task, command, {'task_id': task['id'], 'task_digest': candidate_checks.digest(task),
                                         'check_id': check_id, 'git_tree': args.git_tree[0],
                                         'test_blob': args.test_blob, 'command_digest': candidate_checks.digest(command),
                                         'direction_id': direction['id']}


def resume(monitor, reason=''):
    if not (monitor.config.referee and monitor._function_gate):
        return []
    tree = workspace_fingerprint(monitor.config.cwd, ignore_dir=monitor.run_dir)
    record = registered(monitor, tree)
    if record:
        return _resume_registered(monitor, record)
    if (monitor.run_dir / FILE).is_file():
        return []  # A stale structured record cannot authorize a prose-based retry.
    if not reason:
        return []
    choices = {}
    for task, command, binding in select(monitor.function_plan, monitor.function_tasks.accepted,
                                          monitor.config.checks, monitor.config.cwd,
                                          monitor.directions.messages(), reason):
        if not (task['id'] in monitor.config.quality_policy.get('operator_preflights', [])
                or monitor._assignment_repository_conflict(task) or monitor._missing_dispatch_inputs(task)
                or command in getattr(monitor, '_check_aliases', {})):
            choices.setdefault((task['id'], binding['check_id']), (task, command, binding))
    if len(choices) != 1:
        return []
    task, command, binding = next(iter(choices.values()))
    receipt = _execute(monitor, task, command, binding)
    return [receipt] if receipt else []


def _resume_registered(monitor, record):
    task = next((row for row in monitor.function_plan['tasks']
                 if row['id'] == record['conflict']['task_id']), None)
    accepted_ids = {row['task']['id'] for row in monitor.function_tasks.accepted}
    if (not task or candidate_checks.digest(task) != record['task_digest'] or task['id'] in accepted_ids
            or task['id'] in monitor.config.quality_policy.get('operator_preflights', [])
            or monitor.project and (monitor.project.waiting() or monitor.project.needs_review)
            or set(task['depends_on']) - accepted_ids or monitor._assignment_repository_conflict(task)
            or monitor._missing_dispatch_inputs(task)):
        return []
    catalog = {f'check:{i}': command for i, command in enumerate(monitor.config.checks, 1)}
    selected = []
    for entry in record['checks']:
        command = catalog.get(entry['check_id'], '')
        args = check_git_tree.registered_runner(monitor.config.cwd, command)
        if (entry['check_id'] not in task['check_ids']
                or entry['check_id'] in task.get('publication_check_ids', [])
                or entry['command_digest'] != candidate_checks.digest(command) or not _immutable(args)
                or (entry['git_tree'], entry['test_blob']) != (args.git_tree[0], args.test_blob)
                or command in getattr(monitor, '_check_aliases', {})):
            return []
        binding = _binding(record, entry)
        selected.append((command, binding))
    receipts = []
    for command, binding in selected:
        if receipt := _execute(monitor, task, command, binding):
            receipts.append(receipt)
    return receipts


def _binding(record, entry):
    return {**entry, 'task_id': record['conflict']['task_id'], 'task_digest': record['task_digest'],
            'recovery_digest': candidate_checks.digest(record)}


def _saved_receipt(run, binding):
    key = candidate_checks.digest(binding)
    name = f'saved-tree-check-{key}.json'
    saved = Directions(run).read(name)
    log = run / f'saved-tree-check-{key}.log'
    if (saved.get('binding') == binding and saved.get('log_sha256')
            and saved.get('log') == log.name and saved['log_sha256'] == _log_digest(log)):
        return {**saved, 'receipt': name}
    return {}


def retained_checks(monitor, context):
    """Carry over only exact immutable checks for the reissued assignment."""
    task = context['task'] or {}
    if task.get('kind') != 'verification' or task['delivery_scope'] != 'function':
        return {}
    record = _current_record(monitor, context['tree'])
    if not record:
        return {}
    original = record['conflict']['task_id']
    if (task['id'] != replacement_id(original, context['tree'])
            or candidate_checks.digest({**task, 'id': original}) != record['task_digest']):
        return {}
    receipts = {}
    commands = {candidate_checks.digest(command): command for command in context['commands']}
    for entry in record['checks']:
        command = commands.get(entry['command_digest'])
        if (not command or command in getattr(monitor, '_check_aliases', {})
                or entry['check_id'] not in task['check_ids']
                or entry['check_id'] in task.get('publication_check_ids', [])):
            continue
        saved = _saved_receipt(monitor.run_dir, _binding(record, entry))
        if saved.get('status') == 'passed' and saved.get('exit_code') == 0:
            receipts[command] = saved
    return receipts


def reissued_history(monitor, task, tree):
    if not task or task.get('kind') != 'verification':
        return {}
    # Newly submitted requirements can require planning again. The historical
    # receipt remains usable as evidence when its original authorization still matches.
    record = _current_record(monitor, tree, check_inputs=False)
    binding = record.get('historical_receipt')
    if not binding or task['id'] != replacement_id(binding['task_id'], tree):
        return {}
    original = {**task, 'id': binding['task_id']}
    if candidate_checks.digest(original) != record['task_digest']:
        return {}
    return historical_receipt(monitor, record, original)


def reuse_check(run, receipt, command, index, number, log_attempt):
    """Publish the verified output under the ordinary per-round check name."""
    try:
        with open_log(run / receipt['log']) as (stream, _, _):
            content = stream.read(128 * 1024 + 1)
    except OSError:
        return None
    if len(content) > 128 * 1024 or hashlib.sha256(content).hexdigest() != receipt['log_sha256']:
        return None
    attempt = f'-attempt-{log_attempt:03d}' if log_attempt else ''
    path = run / f'{index:03d}-check-{number:02d}{attempt}.log'
    if path.is_symlink():
        return None
    path.write_bytes(content)
    return {'command': redact(command), 'status': 'passed', 'exit_code': 0,
            'timed_out': False, 'interruption': '', 'log': path.name, 'reused_from': receipt['log']}


def _execute(monitor, task, command, binding):
    inputs = recovery_wait.inputs(monitor.run_dir)
    if saved := _saved_receipt(monitor.run_dir, binding):
        return saved
    key = candidate_checks.digest(binding)
    name = f'saved-tree-check-{key}.json'
    log = monitor.run_dir / f'saved-tree-check-{key}.log'
    monitor._process_control()
    if monitor._stop:
        return []
    monitor._check_budget()
    before = workspace_fingerprint(monitor.config.cwd, ignore_dir=monitor.run_dir)
    monitor._event('saved_tree_check_started', task_id=task['id'], check_id=binding['check_id'],
                   git_tree=binding['git_tree'])
    note = f'round {monitor._next_round}: saved tree acceptance check'
    live = LiveOutput(monitor.run_dir, 'check', monitor._next_round, '保存候选补验')
    started = time.monotonic()
    result = None
    try:
        result = monitor._run_command(
            PreparedCommand(shlex.split(command)), monitor.config.cwd,
            timeout_s=monitor.config.check_timeout_s, detect_input_requests=False,
            should_stop=monitor._should_stop, on_child=monitor._remember_child,
            max_output_bytes=monitor.config.max_output_bytes, memory_bytes=monitor.config.memory_bytes,
            file_bytes=monitor.config.file_bytes, heartbeat=monitor._heartbeat, heartbeat_note=note,
            on_output=live.feed)
    finally:
        live.close()
        monitor._forget_child(completed=result is not None)
        monitor._record_stage_elapsed('checks', time.monotonic() - started)
    content = (f'$ {redact(command)}\n'
               f'exit={result.exit_code} timed_out={result.timed_out} interruption={result.interruption or "-"}\n'
               + clipped(redact(result.stdout), 16000) + '\n' + clipped(redact(result.stderr), 8000))
    log.unlink(missing_ok=True)
    with log.open('x', encoding='utf-8') as stream:
        stream.write(content)
        stream.flush()
        os.fsync(stream.fileno())
    status = outcome(result)
    if (status == 'passed' and (
            f"git_tree={binding['git_tree']} exit_code=0 source_verified=true" not in result.stdout.splitlines()
            or workspace_fingerprint(monitor.config.cwd, ignore_dir=monitor.run_dir) != before)):
        status = 'check_failed'
    receipt = {'binding': binding, 'status': status, 'exit_code': result.exit_code,
               'log': log.name, 'log_sha256': hashlib.sha256(content.encode()).hexdigest()}
    if monitor._stop or recovery_wait.inputs(monitor.run_dir) != inputs:
        return []
    write_json(monitor.run_dir / name, receipt, durable=True)
    monitor._event('saved_tree_check_finished', task_id=task['id'], check_id=binding['check_id'],
                   git_tree=binding['git_tree'], status=status, log=log.name, receipt=name)
    return {**receipt, 'receipt': name}
