"""Validate and normalize a saved CLI launch before resuming an imported run."""

from __future__ import annotations

import argparse
import os
import subprocess
from pathlib import Path
from types import SimpleNamespace

from auto_monitor.cli import build_parser
from auto_monitor.providers import resolve_provider
from auto_monitor.supervisor import RunConfig, Supervisor


def resume_arguments(manifest: dict, run: Path, state: dict, *, settings_path: Path | None = None) -> list[str]:
    """Replay only the monitor CLI, checking its workspace and provider identity."""
    argv = manifest.get('argv')
    if not isinstance(argv, list) or not argv or len(argv) > 1000 or any(
            not isinstance(value, str) or '\x00' in value or len(value) > 128 * 1024 for value in argv):
        raise ValueError('原始启动参数格式不正确')
    if len(argv) >= 4 and argv[1] == '-m' and argv[2] in {'auto_monitor', 'auto_moniter'} and argv[3] == 'run':
        argv = argv[3:]
    if argv[0] != 'run' or any(value in {'--help', '-h', '--version'} for value in argv):
        raise ValueError('原始启动配置必须是 auto_monitor run 参数')
    parser = build_parser()

    def invalid(message):
        raise ValueError('原始启动参数无效：' + message)

    parser.error = invalid
    # Subparsers handle their own validation errors; keep those inside the API too.
    for action in parser._actions:
        if isinstance(action, argparse._SubParsersAction):
            for child in action.choices.values():
                child.error = invalid
    # Only decode retired launch options; they never enable the removed engine.
    retired_values = {'--stall-limit', '--failure-limit', '--restart-after-stall',
                      '--review-every', '--review-saved-round'}
    normalized = []
    tokens = iter(argv)
    for token in tokens:
        flag, equal, value = token.partition('=')
        if flag in retired_values:
            if not equal:
                next(tokens, None)
            continue
        if flag in {'--pipeline-mode', '--workflow'}:
            if not equal:
                next(tokens, None)
            continue
        if flag in {'--fresh-review', '--no-fresh-review'}:
            continue
        if flag == '--no-review':
            raise ValueError('旧任务没有独立 Reviewer，请配置 Reviewer 后再迁移恢复。')
        normalized.append(token)
    args = parser.parse_args(normalized)
    if args.task_type and args.task_type != state.get('task_type', 'code'):
        raise ValueError('原始任务类型与检查点不一致')
    if args.run_dir is None or not args.run_dir.is_absolute() or args.run_dir.resolve() != run.resolve():
        raise ValueError('原始启动配置与任务运行目录不一致')
    if not args.cwd.is_absolute() or args.cwd.resolve() != Path(state.get('cwd', '')).resolve():
        raise ValueError('原始启动配置与任务项目目录不一致')
    history = state.get('git_history') or {}
    if history.get('approval_only') and history.get('business_head'):
        def git_value(*options):
            env = {**os.environ, 'GIT_OPTIONAL_LOCKS': '0', 'GIT_TERMINAL_PROMPT': '0', 'GIT_PAGER': 'cat'}
            try:
                result = subprocess.run(['git', '-C', str(args.cwd), *options], capture_output=True,
                                        encoding='utf-8', errors='replace', env=env, timeout=5, check=False)
            except (OSError, subprocess.SubprocessError) as exc:
                raise ValueError('无法核对原任务业务 HEAD，请检查 Git 环境') from exc
            if result.returncode not in (0, 1, 128):
                raise ValueError('无法核对原任务业务 HEAD，请检查 Git 环境')
            return result.stdout.strip() if result.returncode == 0 else ''
        actual = {'ref': git_value('symbolic-ref', '-q', 'HEAD'),
                  'commit': git_value('rev-parse', '--verify', 'HEAD')}
        if actual != history['business_head']:
            from auto_monitor.business_recovery import validate_change
            from auto_monitor.git_history import GitHistoryError
            def inspect(*options, **_kwargs):
                return git_value(*options).encode()
            try:
                validate_change(inspect, history['business_head'], actual)
            except GitHistoryError as exc:
                raise ValueError('业务版本暂不能自动同步：'+str(exc)) from exc
    if args.provider == 'command' or args.reviewer == 'command':
        raise ValueError('自定义命令任务请使用原 CLI 配置恢复')
    worker = resolve_provider(args.provider, paseo_backend=args.paseo_backend,
                              paseo_mode=args.paseo_mode, mode=args.mode,settings_path=settings_path)
    if not args.reviewer:
        raise ValueError('原始启动配置缺少独立审查器')
    reviewer = resolve_provider(args.reviewer, paseo_backend=args.reviewer_paseo_backend or args.paseo_backend,
                                paseo_mode=args.reviewer_paseo_mode, mode=args.reviewer_mode, role='reviewer',settings_path=settings_path)
    reviewer.validate_review(args.reviewer_extra_arg)
    config = RunConfig('', args.cwd.resolve(), worker, reviewer=reviewer,
                       extra_args=args.extra_arg,
                       reviewer_extra_args=args.reviewer_extra_arg,
                       review_isolation=args.review_isolation, worker_isolation=args.worker_isolation,
                       protect_paths=args.protect)
    expected = state.get('provider_config')
    if not isinstance(expected, dict):
        raise ValueError('检查点缺少原始执行器配置')
    from auto_monitor.role_changes import authorized_change, normalize_provider_config
    expected = normalize_provider_config(expected)
    actual = Supervisor._provider_config(SimpleNamespace(config=config))
    if actual != expected and not authorized_change(run, expected, actual):
        raise ValueError('原始启动配置与检查点的执行器、审核或隔离设置不一致')
    if args.check and args.check != state.get('checks', []):
        raise ValueError('原始验收命令与检查点不一致')
    if args.accept and args.accept != state.get('acceptance', ''):
        raise ValueError('原始验收标准与检查点不一致')
    # Use checkpoint requirement/modules/checks, so source input files need not still exist.
    result = ['run', '--resume', '--cwd', str(args.cwd.resolve()), '--run-dir', str(run.resolve()),
              '--provider', args.provider, '--worker-isolation', args.worker_isolation,
              '--review-isolation', args.review_isolation, '--git-history', args.git_history]
    result.append('--workflow=review-first')
    result.append('--pipeline-mode=protocol')
    result.append('--task-type='+state.get('task_type','code'))
    if state.get('function_dispatch'):
        result.append('--function-dispatch')
    if state.get('full_function_plan'):
        result.append('--full-function-plan')
    saved_referee = state.get('referee') or {}
    if not isinstance(saved_referee, dict):
        saved_referee = {}
    enabled_referee = args.referee if args.referee is not None else saved_referee.get('enabled', False)
    merge_main = args.auto_merge_main if args.auto_merge_main is not None else state.get('auto_merge_main', False)
    result.append('--auto-merge-main' if merge_main else '--no-auto-merge-main')
    result.append('--referee' if enabled_referee else '--no-referee')
    referee_model = args.referee_model or saved_referee.get('model', '')
    if referee_model:
        result.append('--referee-model=' + referee_model)
    from auto_monitor.reasoning import FIELDS
    for key in FIELDS:
        effort = getattr(args, key)
        if effort is None:
            effort = state.get('reasoning_efforts', {}).get(key)
        if effort is not None:
            result.append('--' + key.replace('_', '-') + '=' + effort)
    strings = {'model': '--model', 'mode': '--mode', 'paseo_backend': '--paseo-backend',
               'paseo_mode': '--paseo-mode', 'reviewer': '--reviewer', 'reviewer_model': '--reviewer-model',
               'reviewer_mode': '--reviewer-mode', 'reviewer_paseo_backend': '--reviewer-paseo-backend',
               'reviewer_paseo_mode': '--reviewer-paseo-mode'}
    settings = ('max_rounds', 'max_runtime', 'max_agent_calls', 'turn_timeout', 'idle_timeout', 'retry_delay', 'check_timeout',
                'keep_rounds', 'max_output_bytes', 'memory_bytes', 'file_bytes', 'max_run_bytes',
                'max_history_bytes', 'max_agent_state_bytes')
    for key, flag in strings.items():
        if getattr(args, key):
            result.append(flag + '=' + getattr(args, key))
    for key in settings:
        value = getattr(args, key)
        if value is not None:
            result.append('--' + key.replace('_', '-') + '=' + str(value))
    for key, flag in [('protect', '--protect'), ('extra_arg', '--extra-arg'), ('reviewer_extra_arg', '--reviewer-extra-arg'),
                      ('assignment_workspace', '--assignment-workspace'), ('assignment_delivery', '--assignment-delivery'),
                      ('check_source_alias', '--check-source-alias')]:
        result.extend(flag + '=' + value for value in (getattr(args, key) or []))
    if args.guard:
        result.extend(['--guard', '--guard-restarts=' + str(args.guard_restarts),
                       '--guard-delay=' + args.guard_delay, '--guard-stop-timeout=' + args.guard_stop_timeout])
    return result
