# CLI 参数参考

所有任务统一使用 protocol；必须配置独立 Reviewer。Watcher 仅校验协议、转交要求与维护检查点，Worker 执行检查，Reviewer 判断验收。

验收命令 --check 是可选输入。恢复使用原 --run-dir 和 --resume，保留需求、成果、证据及累计预算。旧启动清单仅在恢复解析时剔除已移除参数，无法重新启用旧引擎。

安装与角色配置见 [README](../README.zh-CN.md)，完整语义见 [流水线](protocol-pipeline.md)。以下参数直接由当前 CLI 生成。

## 流水线入口与历史日志

使用 `auto-monitor-cli tasks`、Web 或桌面创建和继续原生任务。普通 Python `run` 参数也创建同一原生任务。已有 Python 检查点可读取和显式迁移。[角色和人工交接](role-handoff.md)说明各角色权限及恢复方式。

既有 S1–S6 消息日志可只读查询。

```sh
auto-monitor-cli conveyor status --state-dir /path/to/historical/log
```

结果含 `historical: true`、`read_only: true` 和重放出的原状态。`ready` 仅表示历史上停留的交接位置。原有编号日志和 JSON Lines 继续支持。原 `submit`、`tool-check` 和 `watchdog` 命令已退出活动入口。继续对应需求时，经正常任务入口登记需求、证据和实际候选，历史状态不能用作新任务审批或提交的证明。

## 从 Python 入口启动或迁移原生任务

`--native-task` 接收与 `auto-monitor-cli tasks create --file` 相同的 JSON。设置 `--native-data-dir` 时，CLI、Web 和桌面使用该目录查看任务。省略时使用系统原生任务数据目录。需要指定二进制时，可设置 `AUTO_MONITOR_NATIVE_CLI`。

```sh
auto-monitor run --native-task task.json --native-data-dir /path/to/native --run-dir /path/to/run
auto-monitor status /path/to/run
auto-monitor run --resume --run-dir /path/to/run
```

迁移停止的旧 Python 运行时，在第一次调用同时传入 `--resume --run-dir /path/to/run --native-task task.json`。原生导入保留历史检查点、已有日志、附件、待办、累计用量、已配置检查和正数预算上限。旧工作区须与续接配置对应。历史通过记录由 Reviewer 按当前候选重新核对。映射文件为 `native-task.json`。原生任务已创建但映射写入中断时，使用相同配置重试仍返回同一个任务。

已映射目录可使用 `pause`、`stop`、`continue`、`status` 和 `watch --once`。审批、修正、预算及候选管理走原生任务命令。

`auto-monitor run`、`auto-moniter run` 和 `python -m auto_monitor run` 都将常用任务参数转成原生配置。零值预算使用原生默认值 10 小时、1,000 次角色调用。自定义 `--provider command` 和 `--guard` 继续使用 Python 兼容执行器并打印提示。跨仓任务、检查超时和其他无法等价转换的旧参数会报出具体选项。原生支持的多仓配置使用 JSON，旧跨仓派单协议可用 `--legacy` 沿原记录处理。原生绑定的目录拒绝旧执行器操作。

`auto-monitor-console`、`auto-moniter-console`、`python -m console` 和 `./start.sh` 默认启动原生 Web。设置 `--data-dir` 可选择与原生 CLI 或桌面相同的任务目录。源码安装可先执行 `cargo build -p auto-monitor-cli -p auto-monitor-web`。安装包会从 `PATH` 查找原生程序，也可通过 `AUTO_MONITOR_NATIVE_CLI` 和 `AUTO_MONITOR_NATIVE_WEB` 指定可执行文件。显式选择已有 Python 控制台目录、使用 `--legacy` 或传入旧 `--runs-dir` 时启动兼容控制台。原生控制台可逐项导入旧任务。

原生任务目录只能由一个入口持有写会话。Web 或桌面打开时，可在当前窗口新建任务，也可从 CLI 只读查询或向已登记任务发送暂停、停止和继续。通过 CLI 新建任务前先退出持有写会话的入口。[原生数据目录](multi-platform-migration.md#已接通的命令任务行为)

## 原生任务的异常仲裁恢复

代码任务由 Reviewer 冻结验收要求、Worker 详设与拆解、Reviewer 审核派单。审核通过后自动派发，全部验收和 Git 交付完成后自动结束。未单独配置 Referee 的新代码任务使用 Reviewer 的执行器开启独立裁决轮次。更换 Reviewer 时，继承模式下的 Referee 同步更换。显式配置的 Referee 保留自己的执行器。代码任务可在 `roles` 中传入 `"referee": null` 切回继承模式。旧任务沿用已保存的角色配置，待确认任务可沿原任务继续，沿用已审核方案、候选和预算。

用 `auto-monitor-cli tasks list --data-dir <数据目录>` 读取原任务的 `workflow.recovery_replan_revision`。将该值和规划修正要求分别写入 JSON 的 `revision`、`request` 字段。执行以下两条命令。

```sh
auto-monitor-cli tasks replan-recovery --data-dir <数据目录> --task <任务编号> --file <请求.json>
auto-monitor-cli tasks run --data-dir <数据目录> --task <任务编号>
```

第一条命令返回 `phase: plan`、累计角色调用次数和恢复记录相对于任务运行目录的路径。第二条命令启动原任务。修正内容随当前候选和需求版本保存，并在 Reviewer 下一次需求规划调用中提供。见 [Referee 恢复路径](referee-recovery.md)。

未启用方案管理的任务也支持 Referee 人工升级。升级等待通过上述带 revision 的入口处理，普通继续不会重试角色；配置变化也不构成裁决授权。原始升级报告保存在 `/recovery/human-source`。

普通任务在裁判要求重排后，若规划报告修正耗尽并保存了明确的阶段停滞，也可使用同一入口。仍须任务已停止、输入版本一致并提交当前 `revision`；恢复保留候选、已接收派单和累计预算。

已停止的 `spec_check` 若同输入版本、同候选的基线失败三次，也会提供该入口。一次恢复请求保存原提案摘要及完整失败回执，仅修改规格、验收测试或执行配置的新提案可获得一次重新检查机会；换摘要措辞不算配置变化。同候选、同输入不能再次申请这个基线恢复额度，失败记录和累计预算不清零。新功能的未改变既有需求可以用 `green_checks` 覆盖全部 `check_ids`，但要求业务内容、验收标准、检查及脚本与已有冻结版本一致；新增业务和 Bug 修复仍须红灯。修改同输入的冻结规格仍走原变更批准，不由恢复入口自动豁免。

## run

```text
usage: auto-monitor run [-h] [-f FILE] [-C CWD] [-p PROVIDER] [--model MODEL]
                        [--reasoning-effort {,low,medium,high,xhigh}]
                        [--reviewer-reasoning-effort {,low,medium,high,xhigh}]
                        [--referee-reasoning-effort {,low,medium,high,xhigh}]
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
                        [--run-dir RUN_DIR] [--native-task NATIVE_TASK]
                        [--native-data-dir NATIVE_DATA_DIR] [--legacy]
                        [--keep-rounds KEEP_ROUNDS] [--modules MODULES]
                        [--workflow {review-first}]
                        [--pipeline-mode {protocol}]
                        [--task-type {code,documentation,service,deployment,other}]
                        [--function-dispatch | --no-function-dispatch]
                        [--full-function-plan]
                        [--quality-policy QUALITY_POLICY]
                        [--check-source-alias check:N=NAME]
                        [--max-runtime MAX_RUNTIME]
                        [--auto-merge-main | --no-auto-merge-main]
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
  --reasoning-effort {,low,medium,high,xhigh}
                        Codex reasoning effort; empty uses CLI config, omitted
                        inherits checkpoint on resume
  --reviewer-reasoning-effort {,low,medium,high,xhigh}
                        Codex reasoning effort; empty uses CLI config, omitted
                        inherits checkpoint on resume
  --referee-reasoning-effort {,low,medium,high,xhigh}
                        Codex reasoning effort; empty uses CLI config, omitted
                        inherits checkpoint on resume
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
  --guard               Run the Python compatibility guardian after an
                        unexpected monitor exit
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
  --native-task NATIVE_TASK
                        Create or migrate with a native tasks create JSON
                        configuration
  --native-data-dir NATIVE_DATA_DIR
                        Native task data directory shared with Web, desktop
                        and CLI
  --legacy              Use the Python compatibility executor for an
                        unmigrated run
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
                        Total runtime budget including resumed runs; native
                        default 10h, Python compatibility 0 disables
  --auto-merge-main, --no-auto-merge-main
                        Verify each accepted commit and merge into the
                        recorded source branch (main for standalone runs)
  --max-agent-calls MAX_AGENT_CALLS
                        Total role turns across resumed runs; native default
                        1000, Python compatibility 0 disables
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

`--console-port` 可读取本机原生 Web 和 Python 兼容控制台的任务列表。指定 `--task-id` 时，原生任务编号形如 `task-1`，旧任务沿用原编号。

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

普通预览使用 `auto-monitor evolve --plan-only`。执行时传入 `--native-task evolution.json`，中断后用原配置和数据目录续接。旧 `--recover` 保留 Python 历史发布恢复。如果仍需运行旧项目的 Python 演进，使用 `--legacy`。原生新任务按 [原生演进](native-evolution.md) 登记。

```text
usage: auto-monitor evolve [-h] [-C CWD] [--provider PROVIDER]
                           [--reviewer REVIEWER] [--model MODEL]
                           [--reviewer-model REVIEWER_MODEL]
                           [--pipeline-mode {protocol}]
                           [--evidence-root EVIDENCE_ROOT] [--cycles CYCLES]
                           [--max-runtime MAX_RUNTIME]
                           [--max-agent-calls MAX_AGENT_CALLS]
                           [--native-task NATIVE_TASK]
                           [--native-data-dir NATIVE_DATA_DIR] [--legacy]
                           [--new-session] [--plan-only | --recover RECOVER]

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
  --native-task NATIVE_TASK
                        Native evolution task and verification JSON
  --native-data-dir NATIVE_DATA_DIR
                        Native evolution and task data directory
  --legacy              Use Python evolution for an unmigrated project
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
