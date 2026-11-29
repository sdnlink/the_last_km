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
from auto_moniter.storage import write_json
from auto_moniter.verification import outcome
from auto_moniter.workspace import workspace_fingerprint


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
                   and set(task['depends_on']) <= accepted_ids and _mentions(reason, task['id'])]
    for direction in reversed(directions):
        request = direction['text']
        for task in assignments:
            if not _mentions(request, task['id']):
                continue
            for index, command in enumerate(checks, 1):
                check_id = f'check:{index}'
                if not (_mentions(request, check_id) and _mentions(reason, check_id)):
                    continue
                args = check_git_tree.registered_runner(workspace, command)
                if (args and len(args.git_tree) == 1 and args.test_blob
                        and args.setup_revision is None and args.observations is None
                        and _mentions(request, args.git_tree[0]) and _mentions(reason, args.git_tree[0])):
                    yield task, command, {'task_id': task['id'], 'task_digest': candidate_checks.digest(task),
                                         'check_id': check_id, 'git_tree': args.git_tree[0],
                                         'test_blob': args.test_blob, 'command_digest': candidate_checks.digest(command),
                                         'direction_id': direction['id']}


def resume(monitor, reason):
    if not (monitor.config.referee and monitor._function_gate and reason):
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
    inputs = recovery_wait.inputs(monitor.run_dir)
    key = candidate_checks.digest(binding)
    name = f'saved-tree-check-{key}.json'
    saved = Directions(monitor.run_dir).read(name)
    log = monitor.run_dir / f'saved-tree-check-{key}.log'
    if (saved.get('binding') == binding and saved.get('log_sha256')
            and saved['log_sha256'] == _log_digest(log)):
        return [{**saved, 'receipt': name}]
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
               + redact(result.stdout) + '\n' + redact(result.stderr))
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
    return [{**receipt, 'receipt': name}]
