# AM-CONTRACT FLOW-25: 只按真实检查结果与规则交接。 验收 FLOW2。
"""Coordinator-owned command checks; role reports never grant this approval."""
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile

from auto_monitor import candidate_checks, controller_environment
from auto_monitor.check_git_tree import registered_runner
from auto_monitor.check_environment import source_aliases, source_root
from auto_monitor.providers import PreparedCommand, ProviderError
from auto_monitor.redaction import redact
from auto_monitor.storage import write_json
from auto_monitor.workspace import file_snapshot, snapshot_fingerprint
from auto_monitor.workflow_routes import transition


def commands(host, *, merge=False):
    task = host.function_tasks.current
    selected = host._assignment_check_commands(task) if task else list(host.config.checks)
    if merge and task:
        return list(dict.fromkeys([*host._acceptance_commands(True, [task['module_id']], task=task), *selected]))
    return selected


def context(host, state, *, merge=False):
    plan = state['main_merge'] if merge else state
    source = Path(plan['source_directory']) if merge else host.config.cwd
    snapshot = file_snapshot(source, ignore_dir=host.run_dir)
    fingerprint = snapshot_fingerprint(source, snapshot)
    expected = snapshot_fingerprint(source, plan['source_snapshot']) if merge else state['candidate_id']
    if fingerprint != expected:
        raise ValueError('控制器检查的源码与已提交候选不一致，请保留现场并重新提交候选。')
    return {'round': state['round'], 'stage': 'merge' if merge else 'implementation',
            'task': host.function_tasks.current, 'candidate_id': plan['candidate_id'],
            'input_revision': state['input_revision'], 'source': str(source),
            'fingerprint': fingerprint, 'commands': commands(host, merge=merge),
            'check_timeout_s': host.config.check_timeout_s,
            'check_source_aliases': host.config.check_source_aliases or []}


def _receipt_root(host, receipt):
    name = receipt.get('directory', '')
    path = host.run_dir / name
    base = host.run_dir / 'controller-checks'
    if path.parent != base or path.is_symlink() or base.is_symlink():
        return None
    return path


def verified(host, state, *, merge=False):
    plan = state['main_merge'] if merge else state
    if (plan.get('worker_report') or {}).get('action') != 'submit':
        return False
    receipt = state.get('controller_checks', {}).get('merge' if merge else 'implementation')
    if not isinstance(receipt, dict) or receipt.get('executor') != 'controller':
        return False
    root = _receipt_root(host, receipt)
    return (root is not None and receipt.get('passed') is True
            and candidate_checks.valid(receipt, root, context(host, state, merge=merge)))


def require(host, state, *, merge=False):
    if not verified(host, state, merge=merge):
        raise ValueError('缺少绑定当前候选的控制器通过回执，不能审核通过、登记验收或发布。')


def _copy_source(source, destination, snapshot):
    for name in snapshot:
        path = Path(name)
        copied = destination / path.relative_to(source)
        copied.parent.mkdir(parents=True, exist_ok=True)
        if path.is_symlink():
            copied.symlink_to(os.readlink(path), target_is_directory=path.is_dir())
        else:
            shutil.copy2(path, copied)
    actual = file_snapshot(destination)
    if ({str(Path(name).relative_to(destination)): token for name, token in actual.items()}
            != {str(Path(name).relative_to(source)): token for name, token in snapshot.items()}):
        raise ValueError('控制器源码副本与候选不一致，未执行检查。')


def _command(host, command, source, scratch, git_environment):
    # Generated local runners use an absolute --project. Rebind that structured
    # argument to the verified copy without textual replacement in shell code.
    if registered_runner(host.config.cwd, command) is not None:
        argv = shlex.split(command)
        argv[argv.index('--project') + 1] = str(source)
        command = shlex.join(argv)
    if shlex.split(command)[:1] == ['git']:
        # Scope these variables to this Git invocation. Exporting them to a
        # test runner would hijack every temporary repository its tests create.
        command = ' '.join(f'{key}={shlex.quote(value)}' for key, value in git_environment.items()) + ' ' + command
    binary = shutil.which('bwrap')
    if not binary:
        raise ProviderError('控制器检查需要 Bubblewrap；未隔离时不执行检查。')
    cache = host.run_dir / 'controller-cache'
    cache.mkdir(exist_ok=True)
    if cache.is_symlink():
        raise ValueError('控制器编译缓存不能是符号链接。')
    return PreparedCommand([binary, '--die-with-parent', '--unshare-pid',
        '--ro-bind', '/', '/', '--proc', '/proc', '--dev', '/dev',
        '--bind', str(scratch), str(scratch), '--bind', str(cache), str(cache), '--chdir', str(source),
        '--', '/bin/sh', '-c', command])


def _git_environment(source):
    # Git-only checks inspect the actual candidate using read-only metadata.
    # A subproject must retain its repository root instead of treating the
    # copied subdirectory as an entire repository. No Git write is permitted.
    try:
        result = subprocess.run(['git', '-C', str(source), 'rev-parse', '--absolute-git-dir',
                                 '--show-toplevel'], capture_output=True, text=True, timeout=10)
    except (OSError, subprocess.TimeoutExpired):
        return {}
    paths = result.stdout.splitlines()
    return {'GIT_DIR': paths[0], 'GIT_WORK_TREE': paths[1]} if result.returncode == 0 and len(paths) == 2 else {}


def preflight(host, state, records, *, merge=False):
    configured = commands(host, merge=merge) or any(row.get('checks') for row in host.modules.items.values())
    error = controller_environment.problem(host) if configured else ''
    if error:
        from auto_monitor.protocol_pipeline import _persist
        state.update(phase='wait', resume_phase=state['phase'], controller_environment=error)
        _persist(host, state, records)
        return False
    state.pop('controller_environment', None)
    return True


def _save(host, state, records, root, binding, results, changed=False, passed=False, error='', kind='pending'):
    receipt = candidate_checks.create(root, binding, {'checks': list(results), 'source_changed': changed}, passed)
    receipt.update(executor='controller', directory=str(root.relative_to(host.run_dir)), error=error, failure_kind=kind)
    receipt['digest'] = candidate_checks.digest({key: value for key, value in receipt.items() if key != 'digest'})
    write_json(root / 'receipt.json', receipt, durable=True)
    state.setdefault('controller_checks', {})[binding['stage']] = receipt
    from auto_monitor.protocol_pipeline import _persist
    _persist(host, state, records)
    return receipt


def _retained(host, state, binding):
    receipt = state.get('controller_checks', {}).get(binding['stage'])
    if (not isinstance(receipt, dict) or receipt.get('executor') != 'controller'
            or receipt.get('source_changed') or receipt.get('failure_kind') == 'environment'):
        return {}, None
    root = _receipt_root(host, receipt)
    if root is None:
        return {}, None
    return candidate_checks.retained_results(receipt, root, binding), root


def _changed(source, copied, snapshot, run):
    actual = file_snapshot(copied)
    return (any(actual.get(str(copied / Path(name).relative_to(source))) != token
                for name, token in snapshot.items())
            or file_snapshot(source, ignore_dir=run) != snapshot)


def run(host, state, *, merge=False):
    """Run in a private copy; stdout and receipts are outside the writable mount.

    Each attempt gets new files. A crash can repeat a check, but never reuse a
    partial receipt or turn Worker-reported success into controller approval.
    """
    binding = context(host, state, merge=merge)
    plan = state['main_merge'] if merge else state
    if (plan.get('worker_report') or {}).get('action') != 'submit':
        raise ValueError('当前 Worker 尚未提交 submit，不能执行候选检查。')
    source = Path(binding['source'])
    snapshot = file_snapshot(source, ignore_dir=host.run_dir)
    base = host.run_dir / 'controller-checks'
    base.mkdir(exist_ok=True)
    if base.is_symlink():
        raise ValueError('控制器检查目录不能是符号链接。')
    root = Path(tempfile.mkdtemp(prefix=f"{state['round']:03d}-{binding['stage']}-", dir=base))
    scratch = root / 'scratch'
    copied = scratch / 'source'
    copied.mkdir(parents=True)
    retained, previous_root = _retained(host, state, binding)
    previous_receipt = state.get('controller_checks', {}).get(binding['stage'], {})
    results = []
    changed = False
    error = ''
    try:
        environment_error = controller_environment.problem(host) if binding['commands'] else ''
        if environment_error:
            raise ProviderError(environment_error)
        _copy_source(source, copied, snapshot)
        git_environment = _git_environment(source)
        aliases = source_aliases(host.config.check_source_aliases or [], host.config.checks)
        for index, command in enumerate(binding['commands'], 1):
            host._process_control()
            host._check_budget()
            if host._stop:
                break
            name = f"{state['round']:03d}-check-{index:03d}.log"
            if command in retained:
                previous = retained[command]
                content = candidate_checks.verified_log(previous_root / previous['log'], previous_receipt['logs'][previous['log']])
                with (root / name).open('xb') as log:
                    log.write(content)
                    log.flush()
                    os.fsync(log.fileno())
                results.append({**previous, 'log': name,
                                'reused_from': str(previous_root / previous['log'])})
                _save(host, state, host._records, root, binding, results)
                continue
            prepared = _command(host, command, copied, scratch, git_environment)
            environment = {'AUTO_MONITOR_EXECUTION_ROOT': str(scratch), 'TMPDIR': str(scratch),
                'AUTO_MONITOR_SOURCE_ROOT': str(source), 'CARGO_TARGET_DIR': str(host.run_dir / 'controller-cache'),
                'PYTHONDONTWRITEBYTECODE': '1'}
            if command in aliases:
                alias_index, label = aliases[command]
                environment['FRONTEND_ROOT'] = str(source_root(scratch, copied, alias_index, label))
            try:
                result = host._run_command(prepared, copied,
                    timeout_s=host.config.check_timeout_s, should_stop=host._should_stop,
                    detect_input_requests=False, max_output_bytes=host.config.max_output_bytes,
                    memory_bytes=host.config.memory_bytes, file_bytes=host.config.file_bytes,
                    on_child=host._remember_child, heartbeat=host._heartbeat,
                    heartbeat_note=f"controller checks: {index}", environment=environment)
            finally:
                host._forget_child(completed=True)
            with (root / name).open('x', encoding='utf-8') as log:
                log.write(redact(json.dumps({'command': command, 'exit_code': result.exit_code,
                    'timed_out': result.timed_out, 'interruption': result.interruption,
                    'stdout': result.stdout, 'stderr': result.stderr}, ensure_ascii=False)))
                log.flush()
                os.fsync(log.fileno())
            passed = result.exit_code == 0 and not result.timed_out and not result.interruption
            results.append({'command': redact(command), 'status': 'passed' if passed else 'failed',
                            'exit_code': result.exit_code, 'log': name})
            changed |= _changed(source, copied, snapshot, host.run_dir)
            _save(host, state, host._records, root, binding, results, changed)
        host._check_budget()
    except (OSError, ValueError, ProviderError) as exc:
        error = str(exc)
    changed |= file_snapshot(source, ignore_dir=host.run_dir) != snapshot
    passed = (not error and not changed and not host._stop
              and len(results) == len(binding['commands'])
              and all(row['status'] == 'passed' for row in results))
    kind = 'environment' if error else 'interrupted' if host._stop else '' if passed else 'check'
    _save(host, state, host._records, root, binding, results, changed, passed, error, kind)
    host._event('controller_checks_completed', stage=binding['stage'], passed=passed,
                candidate_id=binding['candidate_id'], receipt=str(root / 'receipt.json'))
    return passed


def advance(host, state, records, *, merge=False):
    """Durably enter CHECKING before a command, including on legacy resumes."""
    from auto_monitor.protocol_pipeline import _persist
    checking = 'merge_checking' if merge else 'checking'
    following = state['phase'] if state['phase'] != checking else 'merge_review' if merge else 'review'
    if verified(host, state, merge=merge):
        state['phase'] = transition(checking, 'Tool', 'pass', following)
        return True
    state['phase'] = checking
    _persist(host, state, records)
    if run(host, state, merge=merge):
        state.pop('controller_environment', None)
        state['phase'] = transition(checking, 'Tool', 'pass', following)
        _persist(host, state, records)
        return True
    receipt = state['controller_checks']['merge' if merge else 'implementation']
    if receipt['failure_kind'] in ('environment', 'interrupted'):
        state.update(phase=transition(checking, 'Tool', 'blocked', 'wait'), resume_phase=checking,
                     controller_environment=('控制器检查准备未完成，修复环境后使用 --resume 继续当前候选：' + receipt['error']
                                             if receipt['error'] else '控制器检查已中断，恢复后继续尚未通过的检查。'))
        _persist(host, state, records)
        return False
    state.pop('controller_environment', None)
    requests = ['控制器检查未通过，请核对原始回执并修复：' + receipt['directory'] + '/receipt.json']
    if merge:
        state['main_merge']['requests'] = requests
        state['main_merge'].pop('reviewer_report', None)
    state.update(phase=transition(checking, 'Tool', 'reject', 'merge_execute' if merge else 'execute'),
                 requests=requests)
    key = candidate_checks.digest([len(host.requirement_cycles), host.function_tasks.current['id']])
    entry = state.setdefault('controller_failures', {}).setdefault(key, {'total': 0})
    signature = candidate_checks.digest([receipt['context']['stage'], receipt['context']['fingerprint'],
                                         receipt['context']['commands']])
    repeated = entry.get('signature') == signature
    entry.update(total=entry['total'] + 1, signature=signature)
    if entry['total'] >= 3:
        state['controller_human'] = '同一派单控制器检查累计失败三次，请由人工核对需求、候选及检查日志。'
        state['phase'] = transition(checking, 'Tool', 'reject', 'wait')
    elif repeated:
        state.update(phase=transition(checking, 'Tool', 'reject', 'recover'),
                     failed_stage='merge_execute' if merge else 'execute',
                     error='同一候选重复未通过控制器检查，须由 Referee 裁决，不能继续自动返工。')
    _persist(host, state, records)
    return False
