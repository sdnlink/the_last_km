# AM-CONTRACT ENTRY-07: 明确选择发布入口的原生控制器。 验收 ENTRY1。
# AM-CONTRACT ENTRY-08: 公开 CLI 默认选择原生任务执行。 验收 ENTRY1。
# AM-CONTRACT COMP-10: 原生映射后的控制操作沿兼容命令委托。 验收 COMPAT2。
"""Command line for the unattended agent supervisor."""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
import time
import uuid
from pathlib import Path

from auto_monitor import __version__
from auto_monitor.providers import DEFAULT_PASEO_BACKEND, ProviderError, discover_providers, resolve_provider
from auto_monitor.supervisor import RunConfig, Supervisor
from auto_monitor.modules import definitions
from auto_monitor.health import run_health, read_run_snapshot
from auto_monitor.guardian import Guardian
from auto_monitor.storage import write_json
from auto_monitor.preflight import doctor
from auto_monitor.redaction import safe, redact
from auto_monitor.retention import run_storage
from auto_monitor.git_history import GitHistoryError
from auto_monitor.workspace import LockError
from auto_monitor import native_handoff
from auto_monitor.recovery_wait import CONTROLLER_ENV


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="auto-monitor",
        description=(
            "Supervise a coding agent until an independent review accepts the work. "
            "After every conclusion, the loop looks for missing requirements and sends the agent back to work."
        ),
    )
    parser.add_argument("--version", action="version", version=f"auto-monitor {__version__}")
    sub = parser.add_subparsers(dest="command", required=True)

    run = sub.add_parser("run", help="Start or continue an unattended implementation loop")
    run.add_argument("requirement", nargs="?", help="Requirement text. Read from stdin when omitted.")
    run.add_argument("-f", "--file", type=Path, help="Read the requirement from a file")
    run.add_argument("-C", "--cwd", type=Path, default=Path.cwd(), help="Project directory the agent edits")
    run.add_argument(
        "-p",
        "--provider",
        default="paseo",
        help="Worker provider: codex, claude, grok, antigravity, gemini, copilot, hermes, kimi, codebuddy, glm, deepseek, cursor, paseo, command",
    )
    run.add_argument("--model", default="", help="Worker model id")
    from auto_monitor.reasoning import FIELDS, LEVELS
    for field in FIELDS:
        run.add_argument('--' + field.replace('_', '-'), choices=LEVELS, default=None,
                         help='Codex reasoning effort; empty uses CLI config, omitted inherits checkpoint on resume')
    run.add_argument("--mode", default="", help="Worker mode; translated for the selected provider (e.g. bypass, full-access, plan)")
    run.add_argument("--paseo-backend", default=DEFAULT_PASEO_BACKEND, help="Provider id used when --provider paseo (default: paseo)")
    run.add_argument("--paseo-mode", default="", help="Paseo worker mode; compatible aliases are translated per backend. May also use --mode")
    run.add_argument(
        "--reviewer",
        default="",
        help="Reviewer provider. Required. Use a different provider from the worker when you can.",
    )
    run.add_argument("--reviewer-model", default="", help="Reviewer model id")
    run.add_argument('--referee', action=argparse.BooleanOptionalAction, default=None,
                     help='Invoke an optional read-only Referee for interrupted or stalled work (default: disabled; inherited on resume)')
    run.add_argument('--referee-model', default='', help='Referee model id (default: reviewer model; inherited on resume)')
    run.add_argument("--reviewer-mode", default="", help="Reviewer mode: read-only (Codex) or plan; writable modes are rejected")
    run.add_argument("--review-isolation", choices=("provider", "strict"), default="provider", help="strict verifies and enforces read-only filesystem mounts with bwrap (native reviewers only)")
    run.add_argument("--reviewer-paseo-backend", default="", help="Paseo backend for the reviewer")
    run.add_argument("--reviewer-paseo-mode", default="", help="Paseo reviewer mode: Claude plan only. May also use --reviewer-mode")
    run.add_argument("--resume", action="store_true", help="Continue an existing --run-dir instead of starting over")
    run.add_argument('--git-history', choices=('auto', 'required', 'off'), default='auto',
                     help='Track audit history; review-first publishes approved code to the business branch (default: auto)')
    run.add_argument("--guard", action="store_true", help="Run the Python compatibility guardian after an unexpected monitor exit")
    run.add_argument("--guard-restarts", type=_nonnegative_int, default=3, help="Maximum automatic monitor restarts, cumulative on resume (default: 3)")
    run.add_argument("--guard-delay", default="5s", help="Initial guardian restart delay; backs off to 60s (default: 5s)")
    run.add_argument("--guard-stop-timeout", default="30s", help="Graceful monitor shutdown deadline, then SIGKILL (default 30s)")
    run.add_argument("--worker-isolation", choices=("provider", "strict"), default="provider", help="strict protects external monitor state using bwrap; native workers only")
    run.add_argument("--protect", action="append", default=[], help="Project validation file/directory mounted read-only for strict worker; repeatable")
    run.add_argument("--assignment-workspace", action="append", metavar="PREFIX=ROOT",
                     help="Bind a project-relative assignment path prefix to its absolute Git workspace; repeatable")
    run.add_argument("--assignment-delivery", action="append", metavar="TASK=RUN",
                     help="Link an assignment to a Watcher run in its target repository; repeatable")
    run.add_argument('--assignment-contracts', type=Path, metavar='JSON',
                     help='Preserve approved assignments supplied by the sending repository')
    run.add_argument("--memory-bytes", type=_nonnegative_int, default=0, help="Per-process virtual memory limit, inherited by native worker/check children")
    run.add_argument("--file-bytes", type=_nonnegative_int, default=0, help="Per-file write size limit for native subprocesses")
    run.add_argument("--max-run-bytes", type=_nonnegative_int, default=0, help="Monitor run directory storage budget, checked periodically")
    run.add_argument('--max-history-bytes', type=_nonnegative_int, default=0, help='Shared Git object store plus task history budget; sampled every 10s; 0 disables')
    run.add_argument('--max-agent-state-bytes', type=_nonnegative_int, default=0, help='Shared native provider session store budget; sampled every 10s; 0 disables')
    run.add_argument("--max-rounds", type=_nonnegative_int, default=0, help="Stop after N worker rounds. 0 means until accepted.")
    run.add_argument("--turn-timeout", default=None, help="Per-turn limit, for example 30m, 2h (default: 0; inherited on resume).")
    run.add_argument("--idle-timeout", default=None, help="Restart a turn with no CLI output for this long (default: 15m; inherited on resume). 0 disables.")
    run.add_argument("--retry-delay", default=None, help="Initial retry delay (default: 5s; inherited on resume); backs off to at most 60s.")
    run.add_argument("--accept", default="", help="Extra acceptance checks the reviewer must verify")
    run.add_argument("--check", action="append", default=[], help="Acceptance command assigned to Worker; repeat for multiple checks")
    run.add_argument("--check-timeout", default=None, help="Timeout for each acceptance command (default: 10m; inherited on resume)")
    run.add_argument("--run-dir", type=Path, help="Directory for prompts, logs, and the report")
    run.add_argument("--native-task", type=Path, help="Create or migrate with a native tasks create JSON configuration")
    run.add_argument("--native-data-dir", type=Path, help="Native task data directory shared with Web, desktop and CLI")
    run.add_argument("--legacy", action="store_true", help="Use the Python compatibility executor for an unmigrated run")
    run.add_argument("--keep-rounds", type=_nonnegative_int, default=None, help="Retain artifacts and detailed records for the latest N rounds; 0 retains all (default: 100; inherited on resume)")
    run.add_argument("--modules", type=Path, help="Optional JSON array of module definitions: id, title, acceptance")
    run.add_argument('--workflow', choices=['review-first'], help='Reviewer plans first and approves local publication')
    run.add_argument('--pipeline-mode', choices=['protocol'],
                     help='protocol: Worker executes and Reviewer decides; Watcher validates messages and routes stages. Historical reviewed checkpoints migrate on resume.')
    from auto_monitor.task_types import TASK_TYPES
    run.add_argument('--task-type', choices=TASK_TYPES, help='Task category; documentation and deployment do not use function dispatch (inherited on resume)')
    run.add_argument('--function-dispatch', action=argparse.BooleanOptionalAction, default=None,
                     help='Reviewer dispatches one verifiable function at a time (default for new review-first tasks; inherited on resume)')
    run.add_argument('--full-function-plan', action='store_true',
                     help='Require a complete reviewer function plan before dispatch; inherited on resume')
    run.add_argument('--quality-policy', type=Path, help='Immutable JSON requirements, baseline protection and verified-progress policy')
    run.add_argument('--check-source-alias', action='append', metavar='check:N=NAME',
                     help='Set FRONTEND_ROOT to an alias of the current workspace for one fixed check')
    run.add_argument("--max-runtime", default="0", help="Total runtime budget including resumed runs; native default 10h, Python compatibility 0 disables")
    run.add_argument('--auto-merge-main', action=argparse.BooleanOptionalAction, default=None,
                     help='Verify each accepted commit and merge into the recorded source branch (main for standalone runs)')
    run.add_argument("--max-agent-calls", type=_nonnegative_int, default=0, help="Total role turns across resumed runs; native default 1000, Python compatibility 0 disables")
    run.add_argument("--max-output-bytes", type=_positive_int, default=None, help="Combined output limit per subprocess (default: 8 MiB; inherited on resume)")
    run.add_argument(
        "--exec",
        default="",
        help="Shell template for --provider command. Placeholders: {prompt_file} {prompt} {cwd} {schema} {session_id} {model}",
    )
    run.add_argument("--resume-exec", default="", help="Resume shell template. Same placeholders as --exec.")
    run.add_argument("--reviewer-exec", default="", help="Reserved; custom command reviewers are no longer supported")
    run.add_argument("--reviewer-resume-exec", default="", help="Reserved; custom command reviewers are no longer supported")
    run.add_argument("--extra-arg", action="append", default=[], help="Extra argument passed to the worker CLI")
    run.add_argument("--reviewer-extra-arg", action="append", default=[], help="Extra argument passed to the reviewer CLI")

    watch = sub.add_parser("watch", help="Follow a run or inspect the local console task list")
    watch.add_argument("run_dir", type=Path, nargs="?")
    watch.add_argument("--console-port", type=_positive_int, help="Take a read-only snapshot of tasks on this local console port")
    watch.add_argument("--task-id", help="Limit a console snapshot to this task")
    watch.add_argument("--interval", default="2s", help="Poll interval")
    watch.add_argument("--once", action="store_true", help="Print the current state and exit")
    status = sub.add_parser("status", help="Diagnose run health, pending modules, and resource usage")
    status.add_argument("run_dir", type=Path)
    status.add_argument("--stale-after", default="60s", help="Heartbeat age threshold (default: 60s)")
    for action in ("runs", "cleanup"):
        storage = sub.add_parser(action, help="List project run storage" if action == "runs" else "Preview removal of old finished runs; use --apply to delete")
        storage.add_argument("-C", "--cwd", type=Path, default=Path.cwd(), help="Project whose runs to inspect")
        storage.add_argument("--runs-dir", type=Path, help="Explicit parent of legacy/custom run directories")
        if action == "cleanup":
            storage.add_argument("--older-than", default="7d", help="Minimum time since report was written (default: 7d)")
            storage.add_argument("--keep-runs", type=_nonnegative_int, default=5, help="Always retain newest N finished runs (default: 5)")
            storage.add_argument("--include-failed", action="store_true", help="Also allow removal of failed/stalled/max_rounds results; resumable runs are always kept")
            storage.add_argument("--apply", action="store_true", help="Delete selected directories; default only previews")
    for action in ("pause", "stop", "continue"):
        control = sub.add_parser(action, help=f"Request {action} for an existing monitor (pause takes effect at turn boundaries)")
        control.add_argument("run_dir", type=Path)

    history = sub.add_parser('history', help='Inspect, migrate or archive task Git audit refs; preview by default')
    history.add_argument('operation', choices=('list', 'migrate', 'cleanup', 'restore'), nargs='?', default='list')
    history.add_argument('run_dir', type=Path, nargs='?', help='Task directory for restore')
    history.add_argument('-C', '--cwd', type=Path, default=Path.cwd())
    history.add_argument('--runs-dir', type=Path, action='append', dest='runs_dirs')
    history.add_argument('--older-than', default='7d')
    history.add_argument('--keep-runs', type=_nonnegative_int, default=5)
    history.add_argument('--include-failed', action='store_true')
    history.add_argument('--keep-archives', type=_nonnegative_int, default=10)
    history.add_argument('--archive-older-than', default='90d')
    history.add_argument('--apply', action='store_true')

    sub.add_parser("providers", help="Show which agent CLIs are on PATH")
    diagnostic = sub.add_parser("doctor", help="Offline platform and executable checks; does not call models")
    diagnostic.add_argument("-C", "--cwd", type=Path, default=Path.cwd())
    experience = sub.add_parser('experience', help='Inspect project repair learning; read-only, no model calls')
    experience.add_argument('-C','--cwd',type=Path,default=Path.cwd())
    evolve=sub.add_parser('evolve',help='Improve Auto Monitor source using isolated implementation, review and full regression')
    evolve.add_argument('-C','--cwd',type=Path,default=Path.cwd())
    evolve.add_argument('--provider',default='codex')
    evolve.add_argument('--reviewer',default='claude')
    evolve.add_argument('--model',default='')
    evolve.add_argument('--reviewer-model',default='')
    evolve.add_argument('--pipeline-mode',choices=['protocol'],
                        help='Role protocol pipeline for evolution children')
    evolve.add_argument('--evidence-root',type=Path,action='append',default=[])
    evolve.add_argument('--cycles',type=_positive_int,default=3,help='Maximum evolution cycles sharing the same budget (default 3)')
    evolve.add_argument('--max-runtime',help='Shared runtime budget (default 1h)')
    evolve.add_argument('--max-agent-calls',type=_positive_int,help='Shared model call budget (default 20)')
    evolve.add_argument('--native-task',type=Path,help='Native evolution task and verification JSON')
    evolve.add_argument('--native-data-dir',type=Path,help='Native evolution and task data directory')
    evolve.add_argument('--legacy',action='store_true',help='Use Python evolution for an unmigrated project')
    evolve.add_argument('--new-session',action='store_true',
                        help='Start a separately authorized evolution session after verifying prior history')
    evolution_mode=evolve.add_mutually_exclusive_group()
    evolution_mode.add_argument('--plan-only',action='store_true')
    evolution_mode.add_argument('--recover',type=Path,help='Reconcile an interrupted promotion without calling models')
    sub.add_parser("selftest", help="Exercise the installed monitor end to end using a local fixture, without models")
    return parser


def entrypoint() -> int:
    return main(native=True)


def main(argv: list[str] | None = None, *, native: bool = False) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    if args.command == 'evolve' and args.new_session:
        if args.recover:
            parser.error('--new-session cannot be combined with --recover')
        if not args.plan_only and (args.max_runtime is None or args.max_agent_calls is None):
            parser.error('--new-session requires explicit --max-runtime and --max-agent-calls for execution')
    if args.command == "providers":
        found = discover_providers()
        for name, ok in found.items():
            print(f"{name}: {'available' if ok else 'missing'}")
        return 0
    try:
        run_dir = getattr(args, 'run_dir', None)
        binding = native_handoff.read_binding(run_dir) if run_dir and args.command in {
            'run', 'pause', 'stop', 'continue', 'watch', 'status',
        } else None
        if args.command in ('run', 'evolve') and args.legacy:
            if binding or args.native_task or args.native_data_dir:
                raise ValueError('--legacy 仅用于未迁移的 Python 任务，不能与原生绑定或配置一起使用')
            native = False
            print('使用兼容的 Python 控制器。', file=sys.stderr)
        if args.command == 'run' and (native or binding or args.native_task or args.native_data_dir):
            if not (binding or args.native_task):
                if not native:
                    raise ValueError('--native-data-dir requires --native-task')
                if (args.provider.strip().lower() == 'command' or args.guard
                        or os.environ.get(CONTROLLER_ENV) == 'console'):
                    if args.native_data_dir:
                        raise ValueError('--native-data-dir 只能用于原生控制器')
                    print('使用兼容的 Python 任务执行器。迁移时请使用 --native-task。', file=sys.stderr)
                    return _run(args)
                if args.resume and not args.run_dir:
                    raise ValueError('--resume requires --run-dir')
                from auto_monitor.native_entrypoints import run_options
                requirement = _load_requirement(args)
                if args.resume and args.run_dir and not requirement:
                    requirement = _saved_requirement(args.run_dir)
                return native_handoff.run(args, run_options(args, requirement))
            defaults = parser.parse_args(['run'])
            native_options = {'run_dir', 'resume', 'native_task', 'native_data_dir'}
            overrides = sorted(name.replace('_', '-') for name, value in vars(args).items()
                               if name not in native_options and value != getattr(defaults, name))
            if overrides:
                raise ValueError('原生入口使用任务 JSON 及原生配置，不能混用旧参数：' + '、'.join(overrides))
            return native_handoff.run(args)
        if binding:
            if args.command == 'watch' and (args.console_port is not None or args.task_id is not None):
                raise ValueError('已绑定的运行目录不能同时查询其他控制台或任务编号')
            return native_handoff.control(
                binding, args.command, once=getattr(args, 'once', False),
                interval=_parse_duration(args.interval) if args.command == 'watch' else None,
            )
        if args.command=='evolve':
            if args.native_task or args.native_data_dir or (native and not args.recover):
                from auto_monitor.native_entrypoints import evolve
                return evolve(args)
            if native:
                print('使用兼容的 Python 演进恢复处理历史发布事务。', file=sys.stderr)
            from auto_monitor.evolution import Evolution
            limit=_parse_duration(args.max_runtime if args.max_runtime is not None else '1h')
            call_limit=args.max_agent_calls if args.max_agent_calls is not None else 20
            if limit<=0:
                raise ValueError('Self-evolution requires a positive shared runtime budget')
            started=time.monotonic()
            used=0
            results=[]
            session_id=uuid.uuid4().hex if args.new_session and not args.plan_only else None
            for index in range(args.cycles):
                cycle_started=started if index==0 else time.monotonic()
                remaining=limit-(cycle_started-started)
                if remaining<=0 or used>=call_limit:
                    break
                config=RunConfig('',args.cwd,resolve_provider(args.provider),
                    reviewer=resolve_provider(args.reviewer,role='reviewer'),model=args.model,
                    reviewer_model=args.reviewer_model,max_runtime_s=remaining,
                    max_agent_calls=call_limit-used,pipeline_mode=args.pipeline_mode)
                engine=Evolution(config,evidence_roots=args.evidence_root,shared_budget_started=cycle_started,
                    log=lambda msg:print(msg,file=sys.stderr,flush=True))
                if args.recover:
                    result=engine.recover(args.recover)
                elif args.new_session:
                    result=engine.run(plan_only=args.plan_only,new_session=True,session_id=session_id)
                else:
                    result=engine.run(plan_only=args.plan_only)
                results.append(result)
                used+=result.get('agent_calls',0)
                if args.plan_only or args.recover or result.get('resumed') or result['phase'] in {'idle','deferred','stopped','baseline_failed','recovery_required','rolled_back','rollback_activation_failed'}:
                    break
            print(json.dumps(safe({'cycles':results,'agent_calls':used,'elapsed_s':round(time.monotonic()-started,3)}),ensure_ascii=False,indent=2))
            return 0 if results and results[-1]['phase'] in {'promoted','planned','idle','no_change'} else 1
        if args.command == 'experience':
            from auto_monitor.experience import Experience
            result=Experience(args.cwd,args.cwd).summary()
            print(json.dumps(safe(result),ensure_ascii=False,indent=2))
            return 0
        if args.command == "doctor":
            result = doctor(args.cwd)
            print(json.dumps(result, ensure_ascii=False, indent=2))
            return 0 if result["supported"] else 2
        if args.command == "selftest":
            from auto_monitor.selftest import selftest
            result = selftest()
            print(json.dumps(result, ensure_ascii=False, indent=2))
            return 0 if result["passed"] else 1
        if args.command == 'history':
            from auto_monitor.git_maintenance import maintenance, restore
            if args.operation == 'restore':
                if args.run_dir is None or not args.apply:
                    raise ValueError('history restore requires a run directory and --apply')
                result = restore(args.cwd, args.run_dir)
            else:
                result = maintenance(args.cwd, runs_dirs=args.runs_dirs, operation=args.operation,
                    apply=args.apply, older_than=_parse_duration(args.older_than), keep_runs=args.keep_runs,
                    include_failed=args.include_failed, keep_archives=args.keep_archives,
                    archive_older_than=_parse_duration(args.archive_older_than))
            print(json.dumps(safe(result), ensure_ascii=False, indent=2))
            return 1 if result.get('errors') else 0
        if args.command in {"runs", "cleanup"}:
            options = {}
            if args.command == "cleanup":
                options = {"older_than": _parse_duration(args.older_than), "keep_runs": args.keep_runs,
                           "include_failed": args.include_failed, "apply": args.apply}
            result = run_storage(args.cwd, runs_dir=args.runs_dir, **options)
            print(json.dumps(safe(result), ensure_ascii=False, indent=2))
            return 1 if result["errors"] else 0
        if args.command in {"pause", "stop", "continue"}:
            path = args.run_dir.expanduser().resolve()
            if not (path / "state.json").is_file():
                raise ValueError("No run state found")
            if args.command == "continue":
                (path / "control.json").unlink(missing_ok=True)
            else:
                write_json(path / "control.json", {"action": args.command})
            print(f"{args.command} requested for {path}")
            return 0
        if args.command == "status":
            threshold = _parse_duration(args.stale_after)
            if threshold <= 0:
                raise ValueError("stale-after must be positive")
            print(json.dumps(run_health(args.run_dir.expanduser().resolve(), threshold), ensure_ascii=False, indent=2))
            return 0
        if args.command == "watch":
            if args.console_port is not None:
                if args.run_dir is not None:
                    raise ValueError("--console-port cannot be combined with a run directory")
                from auto_monitor.console_watch import snapshot
                print(json.dumps(safe(snapshot(args.console_port, task_id=args.task_id)), ensure_ascii=False, indent=2))
                return 0
            if args.task_id is not None:
                raise ValueError("--task-id requires --console-port")
            if args.run_dir is None:
                raise ValueError("watch requires a run directory or --console-port")
            return _watch(args)
        if args.command == "run":
            return _run(args)
    except (OSError, ValueError, GitHistoryError, LockError) as exc:
        print(redact(f"auto-monitor: {exc}"), file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        return 1
    parser.error(f"unknown command {args.command}")
    return 2


def _run(args: argparse.Namespace) -> int:
    from auto_monitor import assignment_delivery
    from auto_monitor.project_workspace import assignment_workspaces
    try:
        bindings = [] if args.assignment_workspace == [''] else args.assignment_workspace
        assignment_workspaces(bindings or [])
        deliveries = [] if args.assignment_delivery == [''] else args.assignment_delivery
        assignment_delivery.links(deliveries or [])
        contracts = None
        if args.assignment_contracts:
            if not args.resume and (not args.full_function_plan or args.function_dispatch is False):
                raise ValueError('跨仓派单合同需要启用独立审核和完整派单计划。')
            with args.assignment_contracts.open('rb') as stream:
                data = stream.read(2 * 1024 * 1024 + 1)
            if len(data) > 2 * 1024 * 1024:
                raise ValueError('跨仓派单合同文件不能超过 2 MiB。')
            contracts = assignment_delivery.contracts(json.loads(data))
    except (OSError, ValueError) as exc:
        print(str(exc), file=sys.stderr)
        return 2
    requirement = _load_requirement(args)
    if not requirement.strip() and not args.resume:
        print("requirement is empty. Pass text, --file, or pipe it on stdin.", file=sys.stderr)
        return 2
    cwd = args.cwd.expanduser().resolve()
    if not cwd.is_dir():
        print(f"cwd does not exist: {cwd}", file=sys.stderr)
        return 2
    if args.resume:
        if not args.run_dir:
            print("--resume requires --run-dir", file=sys.stderr)
            return 2
        requirement = requirement or _saved_requirement(args.run_dir)
        if not requirement.strip():
            print(f"no requirement in {args.run_dir}", file=sys.stderr)
            return 2
    if not args.reviewer:
        print("pass --reviewer PROVIDER; independent review is required.", file=sys.stderr)
        return 2
    if args.reviewer and args.reviewer == args.provider and not args.reviewer_model and not args.model:
        print(
            "reviewer uses the same provider as the worker. "
            "Prefer a different provider so the review is independent.",
            file=sys.stderr,
        )
    try:
        worker = resolve_provider(
            args.provider,
            paseo_backend=args.paseo_backend,
            paseo_mode=args.paseo_mode,
            mode=args.mode,
            command=args.exec,
            resume_command=args.resume_exec,
            role="worker",
        )
        reviewer = None
        if args.reviewer:
            reviewer_exec = args.reviewer_exec
            reviewer_resume = args.reviewer_resume_exec
            if args.reviewer == "command" and not reviewer_exec:
                print("--reviewer command requires --reviewer-exec", file=sys.stderr)
                return 2
            reviewer = resolve_provider(
                args.reviewer,
                paseo_backend=args.reviewer_paseo_backend or args.paseo_backend,
                paseo_mode=args.reviewer_paseo_mode,
                mode=args.reviewer_mode,
                command=reviewer_exec,
                resume_command=reviewer_resume,
                role="reviewer",
            )
    except ProviderError as exc:
        print(str(exc), file=sys.stderr)
        return 2

    config = RunConfig(
        requirement=requirement,
        cwd=cwd,
        provider=worker,
        reviewer=reviewer,
        model=args.model,
        reviewer_model=args.reviewer_model,
        referee=args.referee,
        referee_model=args.referee_model,
        reasoning_effort=args.reasoning_effort,
        reviewer_reasoning_effort=args.reviewer_reasoning_effort,
        referee_reasoning_effort=args.referee_reasoning_effort,
        extra_args=list(args.extra_arg),
        reviewer_extra_args=list(args.reviewer_extra_arg),
        max_rounds=args.max_rounds,
        turn_timeout_s=_parse_duration(args.turn_timeout) if args.turn_timeout is not None else None,
        idle_timeout_s=_parse_duration(args.idle_timeout) if args.idle_timeout is not None else None,
        retry_delay_s=_parse_duration(args.retry_delay) if args.retry_delay is not None else None,
        acceptance=args.accept,
        run_dir=args.run_dir,
        resume=args.resume,
        checks=list(args.check),
        check_timeout_s=_parse_duration(args.check_timeout) if args.check_timeout is not None else None,
        git_history=args.git_history,
        modules=definitions(json.loads(args.modules.expanduser().read_text(encoding="utf-8"))) if args.modules else [],
        quality_policy=json.loads(args.quality_policy.expanduser().read_text(encoding="utf-8")) if args.quality_policy else {},
        workflow=args.workflow or ('auto' if args.resume else 'review-first'),
        pipeline_mode='protocol',
        task_type=args.task_type or ('auto' if args.resume else 'code'),
        full_function_plan=args.full_function_plan,
        function_dispatch=args.function_dispatch if args.function_dispatch is not None else (
            not args.resume
            and args.task_type not in ('deployment', 'documentation')),
        max_runtime_s=_parse_duration(args.max_runtime),
        auto_merge_main=args.auto_merge_main,
        max_agent_calls=args.max_agent_calls,
        max_output_bytes=args.max_output_bytes,
        review_isolation=args.review_isolation,
        keep_rounds=args.keep_rounds,
        worker_isolation=args.worker_isolation, protect_paths=args.protect,
        assignment_workspaces=bindings,
        check_source_aliases=[] if args.check_source_alias == [''] else args.check_source_alias,
        assignment_deliveries=deliveries,
        assignment_contracts=contracts,
        memory_bytes=args.memory_bytes, file_bytes=args.file_bytes, max_run_bytes=args.max_run_bytes,
        max_history_bytes=args.max_history_bytes, max_agent_state_bytes=args.max_agent_state_bytes,
    )
    report = (Guardian(config, max_restarts=args.guard_restarts, delay_s=_parse_duration(args.guard_delay), shutdown_s=_parse_duration(args.guard_stop_timeout)).run()
              if args.guard else Supervisor(config).run())
    if report.status == 'done' and config.run_dir:
        from auto_monitor.runtime_cleanup import finish_cleanup
        finish_cleanup(config.run_dir)
    print(json.dumps(safe({"status": report.status, "rounds": report.rounds, "summary": report.summary}), ensure_ascii=False, indent=2))
    if report.stop_reason == "invalid":
        return 2
    return 0 if report.status == "done" else 1


def _watch(args: argparse.Namespace) -> int:
    args.run_dir = args.run_dir.expanduser().resolve()
    seen = ""
    interval = _parse_duration(args.interval)
    if interval <= 0:
        raise ValueError("watch interval must be positive")
    while True:
        try:
            snapshot = read_run_snapshot(args.run_dir)
        except FileNotFoundError:
            if args.once:
                print(f"no state in {args.run_dir}", file=sys.stderr)
                return 1
        else:
            health = run_health(args.run_dir, snapshot=snapshot)
            view = json.loads(_progress_text(json.dumps(snapshot["state"], ensure_ascii=False)))
            view.update({key: health[key] for key in ("health", "phase", "lock_held", "guardian_lock_held", "report_warning", "delivery_confirmed")})
            rendered = json.dumps(view, ensure_ascii=False, indent=2)
            if not args.once and health["activity"] and not snapshot["finished"]:
                rendered += "\n# heartbeat " + health["activity"]
            if rendered != seen:
                print(rendered, flush=True)
                seen = rendered
            if args.once:
                return 0
            if snapshot["finished"]:
                return 0 if health["status"] == "done" else 1
            if health["lock_held"] is not True and health["guardian_lock_held"] is not True:
                return 1
        time.sleep(interval)


def _progress_text(content: str) -> str:
    """Keep watch useful even when following a legacy state with a huge baseline."""
    state = json.loads(content)
    if not isinstance(state, dict):
        raise ValueError("run state must contain an object")
    keys = ("cwd", "status", "summary", "stop_reason", "session_id", "next_round", "updated_at", "last_worker", "last_review", "last_audit", "review_schedule", "audit_issues", "modules", "usage", "stall", "recovery_note", "no_progress_turns", "recovery_count")
    view = {key: state[key] for key in keys if key in state}
    rounds = state.get("rounds", 0)
    view["rounds"] = sum(record.get("role") == "worker" for record in rounds) + (state.get("history") or {}).get("pruned_worker_rounds", 0) if isinstance(rounds, list) else rounds
    if "history" in state:
        view["history"] = state["history"]
    return json.dumps(view, ensure_ascii=False, indent=2)


def _saved_requirement(run_dir: Path) -> str:
    path = run_dir.expanduser() / "requirement.md"
    if not path.exists():
        return ""
    return path.read_text(encoding="utf-8")


def _load_requirement(args: argparse.Namespace) -> str:
    if args.file:
        return args.file.expanduser().read_text(encoding="utf-8")
    if args.requirement:
        return args.requirement
    if args.resume:
        return ""
    if not sys.stdin.isatty():
        return sys.stdin.read()
    return ""


def _parse_duration(value: str) -> float:
    text = value.strip().lower()
    if not text:
        return 0
    units = {"s": 1, "m": 60, "h": 3600, "d": 86400}
    try:
        duration = float(text[:-1]) * units[text[-1]] if text[-1] in units else float(text)
    except ValueError as exc:
        raise ValueError(f"invalid duration: {value!r}") from exc
    if not math.isfinite(duration) or duration < 0:
        raise ValueError(f"duration must be finite and nonnegative: {value!r}")
    return duration


def _positive_int(value: str) -> int:
    number = int(value)
    if number <= 0:
        raise argparse.ArgumentTypeError("must be positive")
    return number


def _nonnegative_int(value: str) -> int:
    number = int(value)
    if number < 0:
        raise argparse.ArgumentTypeError("must be nonnegative")
    return number


if __name__ == "__main__":
    raise SystemExit(entrypoint())
