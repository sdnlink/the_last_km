# CLI 参数参考

所有任务统一使用 protocol；必须配置独立 Reviewer。Watcher 仅校验协议、转交要求与维护检查点，Worker 执行检查，Reviewer 判断验收。

验收命令 --check 是可选输入。恢复使用原 --run-dir 和 --resume，保留需求、成果、证据及累计预算。旧启动清单仅在恢复解析时剔除已移除参数，无法重新启用旧引擎。

安装与角色配置见 [README](../README.zh-CN.md)，完整语义见 [流水线](protocol-pipeline.md)。以下参数直接由当前 CLI 生成。

## 原生任务的异常仲裁恢复

用 `auto-monitor-cli tasks list --data-dir <数据目录>` 读取原任务的 `workflow.recovery_replan_revision`。将该值和规划修正要求分别写入 JSON 的 `revision`、`request` 字段。执行以下两条命令。

```sh
auto-monitor-cli tasks replan-recovery --data-dir <数据目录> --task <任务编号> --file <请求.json>
auto-monitor-cli tasks run --data-dir <数据目录> --task <任务编号>
```

第一条命令返回 `phase: plan`、累计角色调用次数和恢复记录相对于任务运行目录的路径。第二条命令启动原任务。修正内容随当前候选和需求版本保存，并在 Reviewer 下一次需求规划调用中提供。见 [Referee 恢复路径](referee-recovery.md)。

普通任务在裁判要求重排后，若规划报告修正耗尽并保存了明确的阶段停滞，也可使用同一入口。仍须任务已停止、输入版本一致并提交当前 `revision`；恢复保留候选、已接收派单和累计预算。

已停止的 `spec_check` 若同输入版本、同候选的基线失败三次，也会提供该入口。一次恢复请求保存原提案摘要及完整失败回执，仅修改规格、验收测试或执行配置的新提案可获得一次重新检查机会；换摘要措辞不算配置变化。同候选、同输入不能再次申请这个基线恢复额度，失败记录和累计预算不清零。新功能的未改变既有需求可以用 `green_checks` 覆盖全部 `check_ids`，但要求业务内容、验收标准、检查及脚本与已有冻结版本一致；新增业务和 Bug 修复仍须红灯。修改同输入的冻结规格仍走原变更批准，不由恢复入口自动豁免。

## run

```text
usage: auto-monitor run [-h] [-f FILE] [-C CWD] [-p PROVIDER] [--model MODEL]
                        [--mode MODE] [--paseo-backend PASEO_BACKEND]
                        [--paseo-mode PASEO_MODE] [--reviewer REVIEWER]
                        [--reviewer-model REVIEWER_MODEL]
                        [--referee | --no-referee]
                        [--referee-model REFEREE_MODEL]
                        [--reviewer-mode REVIEWER_MODE]
                        [--review-isolation {provider,strict}]
                        [--reviewer-paseo-backend REVIEWER_PASEO_BACKEND]
                        [--reviewer-paseo-mode REVIEWER_PASEO_MODE] [--resume]
                        [--git-history {auto,required,off}] [--guard]
                        [--guard-restarts GUARD_RESTARTS]
                        [--guard-delay GUARD_DELAY]
                        [--guard-stop-timeout GUARD_STOP_TIMEOUT]
                        [--worker-isolation {provider,strict}]
                        [--protect PROTECT]
                        [--assignment-workspace PREFIX=ROOT]
                        [--assignment-delivery TASK=RUN]
                        [--assignment-contracts JSON]
                        [--memory-bytes MEMORY_BYTES]
                        [--file-bytes FILE_BYTES]
                        [--max-run-bytes MAX_RUN_BYTES]
                        [--max-history-bytes MAX_HISTORY_BYTES]
                        [--max-agent-state-bytes MAX_AGENT_STATE_BYTES]
                        [--max-rounds MAX_ROUNDS]
                        [--turn-timeout TURN_TIMEOUT]
                        [--idle-timeout IDLE_TIMEOUT]
                        [--retry-delay RETRY_DELAY] [--accept ACCEPT]
                        [--check CHECK] [--check-timeout CHECK_TIMEOUT]
                        [--run-dir RUN_DIR] [--keep-rounds KEEP_ROUNDS]
                        [--modules MODULES] [--workflow {review-first}]
                        [--pipeline-mode {protocol}]
                        [--task-type {code,documentation,service,deployment,other}]
                        [--function-dispatch | --no-function-dispatch]
                        [--full-function-plan]
                        [--quality-policy QUALITY_POLICY]
                        [--check-source-alias check:N=NAME]
                        [--max-runtime MAX_RUNTIME]
                        [--max-agent-calls MAX_AGENT_CALLS]
                        [--max-output-bytes MAX_OUTPUT_BYTES] [--exec EXEC]
                        [--resume-exec RESUME_EXEC]
                        [--reviewer-exec REVIEWER_EXEC]
                        [--reviewer-resume-exec REVIEWER_RESUME_EXEC]
                        [--extra-arg EXTRA_ARG]
                        [--reviewer-extra-arg REVIEWER_EXTRA_ARG]
                        [requirement]

positional arguments:
  requirement           Requirement text. Read from stdin when omitted.

options:
  -h, --help            show this help message and exit
  -f FILE, --file FILE  Read the requirement from a file
  -C CWD, --cwd CWD     Project directory the agent edits
  -p PROVIDER, --provider PROVIDER
                        Worker provider: codex, claude, grok, antigravity,
                        gemini, copilot, hermes, kimi, codebuddy, glm,
                        deepseek, cursor, paseo, command
  --model MODEL         Worker model id
  --mode MODE           Worker mode; translated for the selected provider
                        (e.g. bypass, full-access, plan)
  --paseo-backend PASEO_BACKEND
                        Provider id used when --provider paseo (default:
                        paseo)
  --paseo-mode PASEO_MODE
                        Paseo worker mode; compatible aliases are translated
                        per backend. May also use --mode
  --reviewer REVIEWER   Reviewer provider. Required. Use a different provider
                        from the worker when you can.
  --reviewer-model REVIEWER_MODEL
                        Reviewer model id
  --referee, --no-referee
                        Invoke an optional read-only Referee for interrupted
                        or stalled work (default: disabled; inherited on
                        resume)
  --referee-model REFEREE_MODEL
                        Referee model id (default: reviewer model; inherited
                        on resume)
  --reviewer-mode REVIEWER_MODE
                        Reviewer mode: read-only (Codex) or plan; writable
                        modes are rejected
  --review-isolation {provider,strict}
                        strict verifies and enforces read-only filesystem
                        mounts with bwrap (native reviewers only)
  --reviewer-paseo-backend REVIEWER_PASEO_BACKEND
                        Paseo backend for the reviewer
  --reviewer-paseo-mode REVIEWER_PASEO_MODE
                        Paseo reviewer mode: Claude plan only. May also use
                        --reviewer-mode
  --resume              Continue an existing --run-dir instead of starting
                        over
  --git-history {auto,required,off}
                        Track audit history; review-first publishes approved
                        code to the business branch (default: auto)
  --guard               Run a parent guardian that resumes the monitor after
                        an unexpected exit
  --guard-restarts GUARD_RESTARTS
                        Maximum automatic monitor restarts, cumulative on
                        resume (default: 3)
  --guard-delay GUARD_DELAY
                        Initial guardian restart delay; backs off to 60s
                        (default: 5s)
  --guard-stop-timeout GUARD_STOP_TIMEOUT
                        Graceful monitor shutdown deadline, then SIGKILL
                        (default 30s)
  --worker-isolation {provider,strict}
                        strict protects external monitor state using bwrap;
                        native workers only
  --protect PROTECT     Project validation file/directory mounted read-only
                        for strict worker; repeatable
  --assignment-workspace PREFIX=ROOT
                        Bind a project-relative assignment path prefix to its
                        absolute Git workspace; repeatable
  --assignment-delivery TASK=RUN
                        Link an assignment to a Watcher run in its target
                        repository; repeatable
  --assignment-contracts JSON
                        Preserve approved assignments supplied by the sending
                        repository
  --memory-bytes MEMORY_BYTES
                        Per-process virtual memory limit, inherited by native
                        worker/check children
  --file-bytes FILE_BYTES
                        Per-file write size limit for native subprocesses
  --max-run-bytes MAX_RUN_BYTES
                        Monitor run directory storage budget, checked
                        periodically
  --max-history-bytes MAX_HISTORY_BYTES
                        Shared Git object store plus task history budget;
                        sampled every 10s; 0 disables
  --max-agent-state-bytes MAX_AGENT_STATE_BYTES
                        Shared native provider session store budget; sampled
                        every 10s; 0 disables
  --max-rounds MAX_ROUNDS
                        Stop after N worker rounds. 0 means until accepted.
  --turn-timeout TURN_TIMEOUT
                        Per-turn limit, for example 30m, 2h (default: 0;
                        inherited on resume).
  --idle-timeout IDLE_TIMEOUT
                        Restart a turn with no CLI output for this long
                        (default: 15m; inherited on resume). 0 disables.
  --retry-delay RETRY_DELAY
                        Initial retry delay (default: 5s; inherited on
                        resume); backs off to at most 60s.
  --accept ACCEPT       Extra acceptance checks the reviewer must verify
  --check CHECK         Acceptance command assigned to Worker; repeat for
                        multiple checks
  --check-timeout CHECK_TIMEOUT
                        Timeout for each acceptance command (default: 10m;
                        inherited on resume)
  --run-dir RUN_DIR     Directory for prompts, logs, and the report
  --keep-rounds KEEP_ROUNDS
                        Retain artifacts and detailed records for the latest N
                        rounds; 0 retains all (default: 100; inherited on
                        resume)
  --modules MODULES     Optional JSON array of module definitions: id, title,
                        acceptance
  --workflow {review-first}
                        Reviewer plans first and approves local publication
  --pipeline-mode {protocol}
                        protocol: Worker executes and Reviewer decides;
                        Watcher validates messages and routes stages.
                        Historical reviewed checkpoints migrate on resume.
  --task-type {code,documentation,service,deployment,other}
                        Task category; documentation and deployment do not use
                        function dispatch (inherited on resume)
  --function-dispatch, --no-function-dispatch
                        Reviewer dispatches one verifiable function at a time
                        (default for new review-first tasks; inherited on
                        resume)
  --full-function-plan  Require a complete reviewer function plan before
                        dispatch; inherited on resume
  --quality-policy QUALITY_POLICY
                        Immutable JSON requirements, baseline protection and
                        verified-progress policy
  --check-source-alias check:N=NAME
                        Set FRONTEND_ROOT to an alias of the current workspace
                        for one fixed check
  --max-runtime MAX_RUNTIME
                        Total active monitor runtime budget, including resumed
                        runs; 0 disables
  --max-agent-calls MAX_AGENT_CALLS
                        Total worker/reviewer turns across resumed runs; 0
                        disables
  --max-output-bytes MAX_OUTPUT_BYTES
                        Combined output limit per subprocess (default: 8 MiB;
                        inherited on resume)
  --exec EXEC           Shell template for --provider command. Placeholders:
                        {prompt_file} {prompt} {cwd} {schema} {session_id}
                        {model}
  --resume-exec RESUME_EXEC
                        Resume shell template. Same placeholders as --exec.
  --reviewer-exec REVIEWER_EXEC
                        Reserved; custom command reviewers are no longer
                        supported
  --reviewer-resume-exec REVIEWER_RESUME_EXEC
                        Reserved; custom command reviewers are no longer
                        supported
  --extra-arg EXTRA_ARG
                        Extra argument passed to the worker CLI
  --reviewer-extra-arg REVIEWER_EXTRA_ARG
                        Extra argument passed to the reviewer CLI
```

## watch

```text
usage: auto-monitor watch [-h] [--console-port CONSOLE_PORT]
                          [--task-id TASK_ID] [--interval INTERVAL] [--once]
                          [run_dir]

positional arguments:
  run_dir

options:
  -h, --help            show this help message and exit
  --console-port CONSOLE_PORT
                        Take a read-only snapshot of tasks on this local
                        console port
  --task-id TASK_ID     Limit a console snapshot to this task
  --interval INTERVAL   Poll interval
  --once                Print the current state and exit
```

## evolve

```text
usage: auto-monitor evolve [-h] [-C CWD] [--provider PROVIDER]
                           [--reviewer REVIEWER] [--model MODEL]
                           [--reviewer-model REVIEWER_MODEL]
                           [--pipeline-mode {protocol}]
                           [--evidence-root EVIDENCE_ROOT] [--cycles CYCLES]
                           [--max-runtime MAX_RUNTIME]
                           [--max-agent-calls MAX_AGENT_CALLS] [--new-session]
                           [--plan-only | --recover RECOVER]

options:
  -h, --help            show this help message and exit
  -C CWD, --cwd CWD
  --provider PROVIDER
  --reviewer REVIEWER
  --model MODEL
  --reviewer-model REVIEWER_MODEL
  --pipeline-mode {protocol}
                        Role protocol pipeline for evolution children
  --evidence-root EVIDENCE_ROOT
  --cycles CYCLES       Maximum evolution cycles sharing the same budget
                        (default 3)
  --max-runtime MAX_RUNTIME
                        Shared runtime budget (default 1h)
  --max-agent-calls MAX_AGENT_CALLS
                        Shared model call budget (default 20)
  --new-session         Start a separately authorized evolution session after
                        verifying prior history
  --plan-only
  --recover RECOVER     Reconcile an interrupted promotion without calling
                        models
```

## history

```text
usage: auto-monitor history [-h] [-C CWD] [--runs-dir RUNS_DIRS]
                            [--older-than OLDER_THAN] [--keep-runs KEEP_RUNS]
                            [--include-failed] [--keep-archives KEEP_ARCHIVES]
                            [--archive-older-than ARCHIVE_OLDER_THAN]
                            [--apply]
                            [{list,migrate,cleanup,restore}] [run_dir]

positional arguments:
  {list,migrate,cleanup,restore}
  run_dir               Task directory for restore

options:
  -h, --help            show this help message and exit
  -C CWD, --cwd CWD
  --runs-dir RUNS_DIRS
  --older-than OLDER_THAN
  --keep-runs KEEP_RUNS
  --include-failed
  --keep-archives KEEP_ARCHIVES
  --archive-older-than ARCHIVE_OLDER_THAN
  --apply
```

## cleanup

```text
usage: auto-monitor cleanup [-h] [-C CWD] [--runs-dir RUNS_DIR]
                            [--older-than OLDER_THAN] [--keep-runs KEEP_RUNS]
                            [--include-failed] [--apply]

options:
  -h, --help            show this help message and exit
  -C CWD, --cwd CWD     Project whose runs to inspect
  --runs-dir RUNS_DIR   Explicit parent of legacy/custom run directories
  --older-than OLDER_THAN
                        Minimum time since report was written (default: 7d)
  --keep-runs KEEP_RUNS
                        Always retain newest N finished runs (default: 5)
  --include-failed      Also allow removal of failed/stalled/max_rounds
                        results; resumable runs are always kept
  --apply               Delete selected directories; default only previews
```

## doctor

```text
usage: auto-monitor doctor [-h] [-C CWD]

options:
  -h, --help         show this help message and exit
  -C CWD, --cwd CWD
```
