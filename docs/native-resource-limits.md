# 原生进程与共享存储上限

AI 任务的新建页面提供「进程与共享存储上限」，任务详情的「需求与执行配置 → 更新运行上限」可调整同一组字段。单位沿用项目既有 MB 口径，1 MB = 1048576 字节。以下五项默认均为 0，表示不限制；既有项目执行数据上限仍独立生效。

| 字段 | 作用 |
| --- | --- |
| `memory_mb` | 每个直接角色及其后代进程的内存上限 |
| `file_size_mb` | 角色进程写入的单个普通文件上限 |
| `max_history_mb` | 主仓库与附加仓库的 Git 共享目录及旧历史目录总量 |
| `max_agent_state_mb` | 已列出的本机执行器会话目录总量 |
| `max_shared_cache_mb` | 各仓库 `target/auto-monitor-shared` 总量 |

每项接受 0–1048576 的整数。HTTP、Tauri 和 CLI 共用 AgentTask 校验与任务 `budget` 操作；只提交部分字段会保留其余配置。预算编辑仍保留草稿，角色或限额的变更不能替代验收通过。

```json
{
  "file_size_mb": 128,
  "max_history_mb": 2048,
  "max_agent_state_mb": 4096,
  "max_shared_cache_mb": 8192
}
```

## 进程限制

Linux 直接角色在 fork 后、exec 前通过原生系统调用设置 `RLIMIT_AS` 与 `RLIMIT_FSIZE`；macOS 仅设置 `RLIMIT_FSIZE`。这些限制取请求值和既有硬上限中的较小值，后代继承，父控制台不变。内存限制是单进程地址空间上限，不能当作整棵进程树 RSS 总量；Node、浏览器、JVM 等可能预留很大的虚拟地址空间，默认不设置该限制。单文件上限由系统拒绝后续写入，已有大文件不会被截断。父进程收集的 stdout/stderr 仍受既有输出上限管理。

Windows 受控执行先以挂起状态启动，将进程登记到带 `KILL_ON_JOB_CLOSE` 的 Job 后恢复，避免后代在登记前逃逸；停止与超时会结束整个 Job。启用内存上限时使用 Job 的单进程提交内存限制，计量口径与 POSIX 地址空间不同。Windows 暂无单文件硬上限实现，配置非零 `file_size_mb` 会明确拒绝；不会假报已生效。

Paseo 的模型角色运行在独立 daemon，不能继承 CLI 子进程的硬限制；任一角色使用 Paseo 时，非零进程内存或单文件上限会在创建或更新配置时拒绝。共享存储配额仍可使用，但只涵盖下文列出的目录。执行器启动失败、分配失败或文件写入失败保留原始结果，不用资源配置推断业务验收结论。实际生效配置进入角色上下文及执行记录，便于 Worker/Reviewer 核对。直接 `SIGXFSZ` 或 Bubblewrap 转交的 `128 + SIGXFSZ` 退出会等待配置调整，不额外调用裁判；执行器自己处理信号并返回普通错误时，继续沿既有角色失败流程处理。

HTTP MCP 角色同样不能继承本机进程硬上限。创建、预算修改和角色切换在保存前核对本地服务定义；冲突不新建任务副本、不部分保存、不连接模型。已保存服务从 stdio 改为 HTTP 后，执行前进入配置等待，调用数与候选不变；清除进程上限或恢复 stdio 服务后继续原阶段。stdio MCP 保持原生进程限制，Git 历史、会话库和共享缓存配额与此独立。

## 共享存储统计与恢复

详情中的「资源配额」可展开查看并刷新统计，时间和共享根目录可核对；手动刷新会统计三类目录，包括未启用限额的类别。自动运行仅扫描启用的类别，结果缓存十秒；直接角色执行期间约每十秒复核一次，Paseo 会话在轮询时复核。超限后保留原候选、报告与日志，不继续启动新的角色；活动调用超限时停止其执行，释放空间或调整配额后沿原阶段恢复。用户暂停、停止与累计预算仍生效。

Git 目录通过 `git rev-parse --git-common-dir` 读取，多个 worktree 共用同一目录时只计一次，并包含各项目 `.auto-monitor/history`、`.auto-moniter/history`。此数值覆盖整个 Git 共享目录，不仅是 objects，不属于单任务独占量。共享编译缓存统计根目录全部内容，包括未知子目录；既有清理功能仍只删除有登记且无活动租约的缓存，不会为了满足配额删除未知数据。

会话目录包括 `CODEX_HOME/sessions`（默认 `~/.codex/sessions`）、`CLAUDE_CONFIG_DIR/projects`（默认 `~/.claude/projects`）、`~/.gemini/tmp`、`~/.grok`、`~/.cursor/chats` 和 `~/.antigravity`。只读取文件元数据，不读取会话正文，不自动清理这些共享存储；未承诺覆盖 Paseo daemon 或其他未列出的存储。

统计不跟随符号链接，不重复计算重叠根目录；已不存在的目录计为零。根目录含符号链接、读取失败、扫描超时或达到条目上限时显示「统计不完整」，启用对应配额时等待核对，不以零冒充完整用量。单类扫描最多约两秒、二十万项，Git 目录发现也有时间上限。结果是文件逻辑大小的有界观察，不是文件系统硬配额，也不是物理磁盘块用量；扫描间隔内仍可能继续增长。

`resource-usage.json` 保存统计时间、范围指纹、逻辑字节数、根目录和统计错误；`resource-usage.lock` 避免并发扫描相互覆盖。运行状态展示最近观察而不在每次页面轮询时遍历目录。任务只读操作 `resource-usage` 共用于 HTTP、Tauri、CLI；`auto-monitor-cli tasks resource-usage --data-dir /绝对路径/state --task task-1` 不争用控制台写会话，运行中也可读取；它不修改任务需求、候选或验收状态。

演进周期共用同一资源配置，调整限额仍沿原演进检查点。旧任务续接继承已保存的字节上限并转换为 MB；非整 MB 的旧限制需要在续接配置中明确选择对应的新值，避免静默放宽限制。Python 兼容入口继续保留。

本轮实测范围为 Linux 的内存申请拒绝、单文件限制及后代继承、父进程不变、停止后代、共享配额等待与续跑，以及真实 Chrome 宽窄屏配置闭环。macOS/Windows 的交叉编译与真实系统执行是不同证据；现场运行和 Windows 单文件硬上限仍保留为平台缺口。
# 平台限制补充

macOS 不支持本程序使用的进程地址空间硬上限，非零 `memory_mb` 在启动前明确拒绝；请设为 0。单文件上限仍通过 `RLIMIT_FSIZE` 执行。Linux 的地址空间上限与 Windows Job 的提交内存上限保持原有行为，不将这些上限表述为整棵进程树的内存沙箱。


## 本仓库的开发缓存

默认 dev/test profile 关闭增量会话和调试信息，保留编译后的依赖库。更改该配置后有一次必要的重新编译，后续重复构建复用新产物。`target/debug/incremental` 不再默认积累每轮快照。

项目构建、安装和桌面验收脚本通过 `python3 tools/cargo.py` 调用 Cargo；命令结束后清理旧代产物，Cargo 的 JSON stdout 不受影响。手动开发可使用 `python3 tools/cargo.py test --locked`、`check`、`build` 或 `clippy`。这是开发工具，不是发行程序的 Python 运行依赖。普通 Cargo 命令仍遵循精简 profile；要在结束后执行清理，使用上述包装入口。

`python3 tools/cargo-cache.py` 预览，追加 `--apply` 执行。清理器取得 Cargo 的 `.cargo-lock`，沿当前工作区指纹的依赖图保留可复用的库、仅检查元数据和测试/程序产物，删除过期依赖文件及对应旧指纹，移除无用增量会话。没有完整依赖依据时保留 deps；活动 Cargo、符号链接和未知文件不清理。该策略保留当前需要的依赖，不对必要产物设置会造成反复冷编译的强制体积上限。


开发工具 `python tools/cargo.py` 在构建、测试、Clippy 和运行的整个进程生命周期持有 target 目录共享租约，清理器只有取得独占租约后才删除旧代产物。该租约补充 Cargo 自带构建锁，避免测试执行期间旧二进制被另一轮清理删除；测试结束后才回收旧产物，可复用依赖继续保留。支持默认 target、显式 `--target-dir`、环境 target 和嵌套目标目录。直接调用 Cargo 的执行阶段不受此包装器租约保护，受控本机验证应使用项目入口。Windows 使用 [LockFileEx](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-lockfileex) 的共享/独占锁，Unix 使用 flock。
