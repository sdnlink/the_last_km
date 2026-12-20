# AM-CONTRACT ENTRY-01: 从确切的 CLI 程序生成原生角色配置。 验收 ENTRY1。
# AM-CONTRACT ENTRY-02: 保持以秒计的授权限制。 验收 ENTRY1。
# AM-CONTRACT ENTRY-03: 将可表达的旧命令参数转成原生任务配置。 验收 ENTRY1。
# AM-CONTRACT ENTRY-04: 用原生演进控制器执行或预览。 验收 ENTRY3。
# AM-CONTRACT ENTRY-05: 启动同一原生 Web 和任务存储。 验收 ENTRY2。
"""Installed command adapters for the native controller."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from auto_monitor import native_handoff
from auto_monitor.modules import definitions
from auto_monitor.providers import ProviderError, resolve_provider
from auto_monitor.storage import write_json


def role(provider, model, effort='', backend='', *, mode='', reviewer=False):
    if provider == 'command':
        raise ValueError('自定义旧命令需用 --native-task 配置 adapter 的 {context} 与 {report} 接口')
    try:
        resolved = resolve_provider(
            provider, paseo_backend=backend, mode=mode,
            role='reviewer' if reviewer else 'worker',
        )
    except ProviderError as error:
        raise ValueError(str(error)) from error
    if getattr(resolved, 'settings_path', None):
        raise ValueError('请在原生任务数据目录配置 Agent 连接，或用 --native-task 指定原生角色')
    if mode and not reviewer:
        raise ValueError('原生 Worker 由任务控制器设置权限，请使用默认 Worker 模式')
    program = shutil.which(resolved.binary)
    if not program:
        raise ValueError(f'找不到 {provider} 执行器 {resolved.binary}')
    result = {'provider': resolved.name, 'program': str(Path(program).absolute()),
              'model': model, 'reasoning_effort': effort or ''}
    if resolved.name == 'paseo':
        result['backend'] = resolved.backend
    return result


def seconds(value):
    from auto_monitor.cli import _parse_duration

    total = _parse_duration(value)
    if int(total) != total:
        raise ValueError(f'原生控制器要求整秒预算，无法精确保留 {value!r}')
    return int(total)


def run_options(args, requirement):
    incompatible = {
        '--git-history=off': args.git_history == 'off',
        '--no-auto-merge-main': args.auto_merge_main is False,
        '--no-function-dispatch': args.function_dispatch is False,
        '--max-rounds': args.max_rounds,
        '--keep-rounds': args.keep_rounds is not None,
        '--check-timeout': args.check_timeout is not None,
        '--assignment-workspace': args.assignment_workspace,
        '--assignment-delivery': args.assignment_delivery,
        '--assignment-contracts': args.assignment_contracts,
        '--check-source-alias': args.check_source_alias,
        '--exec/--resume-exec': args.exec or args.resume_exec,
        '--reviewer-exec/--reviewer-resume-exec': args.reviewer_exec or args.reviewer_resume_exec,
        '--extra-arg/--reviewer-extra-arg': args.extra_arg or args.reviewer_extra_arg,
    }
    changed = [name for name, value in incompatible.items() if value]
    if changed:
        raise ValueError('以下参数无法自动转换：' + '、'.join(changed)
                         + '。请改用原生任务配置，或为旧任务显式指定 --legacy。')
    if not args.reviewer:
        raise ValueError('pass --reviewer PROVIDER; independent review is required.')
    if (args.mode and args.paseo_mode) or (args.reviewer_mode and args.reviewer_paseo_mode):
        raise ValueError('同一角色只能指定一个模式参数')
    if not requirement.strip():
        raise ValueError('需求不能为空；请提供需求文本、文件或标准输入')
    cwd = args.cwd.expanduser().resolve()
    if not cwd.is_dir():
        raise ValueError(f'项目目录不存在：{cwd}')
    if args.git_history == 'required':
        inspected = subprocess.run(['git', '-C', str(cwd), 'rev-parse', '--show-toplevel'],
                                   text=True, capture_output=True)
        if inspected.returncode != 0 or Path(inspected.stdout.strip()).resolve() != cwd:
            raise ValueError('--git-history required 需要 Git 仓库根目录')
    worker = role(args.provider, args.model, args.reasoning_effort, args.paseo_backend,
                  mode=args.mode or args.paseo_mode)
    reviewer = role(args.reviewer, args.reviewer_model, args.reviewer_reasoning_effort,
                    args.reviewer_paseo_backend or args.paseo_backend,
                    mode=args.reviewer_mode or args.reviewer_paseo_mode, reviewer=True)
    for config, isolation in ((worker, args.worker_isolation), (reviewer, args.review_isolation)):
        if isolation == 'strict' and (config['provider'] == 'paseo' or sys.platform not in ('linux', 'darwin')):
            raise ValueError('严格文件隔离需要 Linux 或 macOS 上的直接 CLI 执行器')
    if worker['provider'] == 'paseo' and (args.protect or args.memory_bytes or args.file_bytes):
        raise ValueError('受保护路径及进程资源限制需要直接 CLI，Paseo daemon 不适用')
    agent = {'cwd': str(cwd), 'task_type': args.task_type or 'code', 'requirement': requirement,
             'worker': worker, 'reviewer': reviewer, 'auto_merge': True,
             'protected_paths': args.protect, 'checks': {
                 f'check:{index}': value for index, value in enumerate(args.check, 1)
             }}
    if args.referee:
        agent['referee'] = {**reviewer, 'model': args.referee_model or reviewer['model'],
                            'reasoning_effort': args.referee_reasoning_effort or reviewer['reasoning_effort']}
    if args.accept:
        agent['requirement'] += '\n\n[附加验收要求]\n' + args.accept
    if args.modules:
        agent['modules'] = definitions(json.loads(args.modules.expanduser().read_text(encoding='utf-8')))
    if args.quality_policy:
        policy = json.loads(args.quality_policy.expanduser().read_text(encoding='utf-8'))
        if not isinstance(policy, dict) or policy.keys() - {'max_tokens', 'max_cost_usd'}:
            raise ValueError('请把质量策略中的需求、冻结测试和检查条件写入原生任务配置')
        agent.update(policy)
    if args.max_agent_calls:
        agent['max_agent_calls'] = args.max_agent_calls
    runtime = seconds(args.max_runtime)
    if runtime:
        agent['max_runtime_seconds'] = runtime
    for value, field in ((args.turn_timeout, 'turn_timeout_seconds'),
                         (args.idle_timeout, 'idle_timeout_seconds'),
                         (args.retry_delay, 'retry_delay_seconds')):
        if value is not None:
            agent[field] = seconds(value)
    if args.max_output_bytes:
        agent['max_output_bytes'] = args.max_output_bytes
    for value, field in ((args.memory_bytes, 'memory_mb'),
                         (args.file_bytes, 'file_size_mb'),
                         (args.max_run_bytes, 'max_storage_mb'),
                         (args.max_history_bytes, 'max_history_mb'),
                         (args.max_agent_state_bytes, 'max_agent_state_mb')):
        if value:
            limit, remainder = divmod(value, 1024 * 1024)
            if remainder:
                raise ValueError(f'原生资源限制 {field} 须为整 MiB')
            agent[field] = limit
    name = next(line.strip() for line in requirement.splitlines() if line.strip())
    return {'agent': agent, 'name': name[:100]}


def evolve(args):
    if args.recover or args.new_session:
        raise ValueError('旧演进会话须先从历史检查点处理交付；原生演进使用原 JSON 和数据目录续接')
    if not args.native_task and not args.plan_only:
        raise ValueError('运行原生演进须使用 --native-task 指定原生演进配置')
    if args.native_task:
        config = json.loads(args.native_task.expanduser().read_text(encoding='utf-8'))
        if not isinstance(config, dict):
            raise ValueError('原生演进配置须为 JSON 对象')
        defaults = (Path.cwd(), 'codex', 'claude', '', '', None, None)
        given = (args.cwd, args.provider, args.reviewer, args.model, args.reviewer_model,
                 args.max_agent_calls, args.max_runtime)
        if given != defaults:
            raise ValueError('使用原生演进 JSON 时，请在 JSON 内配置工作区、角色和预算')
    else:
        config = {'name': '演进预览', 'agent': {
            'cwd': str(args.cwd.expanduser().resolve()),
            'requirement': '核对当前源码及历史故障后规划下一轮演进',
            'worker': role(args.provider, args.model),
            'reviewer': role(args.reviewer, args.reviewer_model, reviewer=True),
            'max_agent_calls': 20 if args.max_agent_calls is None else args.max_agent_calls,
            'max_runtime_seconds': seconds('1h' if args.max_runtime is None else args.max_runtime),
            'auto_merge': True,
        }}
    with tempfile.TemporaryDirectory(prefix='auto-monitor-evolve-input-') as temporary:
        path = Path(temporary) / 'task.json'
        write_json(path, config, mode=0o600)
        command = [native_handoff.binary('auto-monitor-cli'), 'evolve', '--file', str(path),
                   '--cycles', str(args.cycles)]
        if args.plan_only:
            command.append('--plan-only')
        if args.native_data_dir:
            command.extend(('--data-dir', str(args.native_data_dir.expanduser().resolve())))
        for root in args.evidence_root:
            command.extend(('--evidence-root', str(root.expanduser().resolve())))
        return subprocess.run(command).returncode


def console(argv=None):
    from auto_monitor.paths import console_data_dir

    parser = argparse.ArgumentParser(description='Auto Monitor 原生 Web 控制台')
    parser.add_argument('--port', type=int, default=8765)
    parser.add_argument('--cwd', type=Path, default=Path.cwd())
    parser.add_argument('--data-dir', type=Path)
    parser.add_argument('--runs-dir', type=Path, action='append', default=[])
    parser.add_argument('--legacy', action='store_true', help='启动 Python 兼容控制台')
    args = parser.parse_args(argv)
    try:
        cwd = args.cwd.expanduser().resolve()
        if not 0 <= args.port <= 65535 or not cwd.is_dir():
            raise ValueError('项目目录须存在，端口须为 0–65535')
        legacy_data = (args.data_dir or console_data_dir(cwd)).expanduser().resolve()
        legacy_catalog = args.data_dir is not None and (
            (legacy_data / 'console.lock').exists() or (legacy_data / 'tasks').is_dir()
        )
        if args.legacy or args.runs_dir or legacy_catalog:
            from console.server import main

            print('使用兼容的 Python 控制台。可在原生控制台导入这些任务。', file=sys.stderr)
            options = ['--cwd', str(cwd), '--port', str(args.port), '--data-dir', str(legacy_data)]
            for root in args.runs_dir:
                options.extend(('--runs-dir', str(root)))
            return main(options)
        data = (args.data_dir or native_handoff.default_data_dir()).expanduser().resolve()
        program = native_handoff.binary('auto-monitor-web')
        command = [program, '--bind', f'127.0.0.1:{args.port}', '--data-dir', str(data)]
        if os.name == 'posix':
            os.chdir(cwd)
            os.execv(program, command)
        return subprocess.run(command, cwd=cwd).returncode
    except (OSError, ValueError) as error:
        print(f'auto-monitor-console: {error}', file=sys.stderr)
        return 2
