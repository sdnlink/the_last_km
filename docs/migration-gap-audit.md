# 原生迁移核对

原生 CLI、HTTP 和 Tauri 现在共用实际运行的角色流水线，不再只执行普通命令。Python 入口继续保留；没有把历史接收记录改写为原生验收。以下按用户行为核对，不按文件数量计算完成率。

## 已接通的业务

| 原缺口 | 当前入口和行为 | 实现及验证边界 |
| --- | --- | --- |
| G01 角色循环 | 创建 AI 任务 → 规划 → 独立覆盖审核 → Worker → Reviewer → 返修或接收 → Git 交付 → 最终验证 | `agent_workflow.rs`；实际角色子进程、独立只读审查和 Git 回归 |
| G02 模型执行 | 原生 CLI 适配器、角色独立模型和推理强度、Worker 会话续接、原始输出提取 | `agent_turn.rs`；已接入 Paseo agent 启动、状态轮询、报告读取、停止与归档；受控 Paseo CLI 已验证归档失败后保留报告、清理及续接不重复规划；真实临时 daemon 连接和 provider 查询通过，真实模型角色会话仍待验收 |
| G03 执行器管理 | 设置页面保存路径、模型、地址与凭据，版本检测和已登记安装入口 | `providers.rs`、`settings-ui.js`；角色配置可从本机缓存、Claude 设置及 Paseo/Grok/Cursor 本机 CLI 目录提示模型 ID，同时保留自定义输入；目录命令有时间与输出上限，失败时保留缓存结果；模型目录不代表账户鉴权或实际调用。凭据不返回页面；安装需要用户主动操作。Paseo 支持后端、模型和 `--thinking`；真实 Chrome 验证选择、保存及重开，默认后端重置与目录同名后端查询问题已修复 |
| G04 需求和附件 | 创建、追加、调整、后续队列及排序；图片、文本、PDF、Office；代码、文档、服务、部署等类型 | `attachments.rs`、`agent_management.rs`；Office 原生解析；PDF 需要本机 `pdftotext`；远程部署只按具体需求授权 |
| G05 检查和证据 | 可选验收命令、运行中检查调整、允许文件与保护范围、候选与环境指纹、产物哈希和有效证据复用 | `execution_evidence.rs`；检查由 Worker 执行、Reviewer 判断，Watcher 不冒充验收 |
| G06 工作副本 | 主仓库和附加仓库分别使用独立 Git worktree/分支，按 Reviewer 的 repository 和依赖派单，预算与进度统一保存 | 两仓库 main/master 交付、只读隔离、预算续接、初始化失败回收、追加需求重建、跨仓测试归属和完整版本清单均有回归；按逐项合并策略提交，不宣称不同 Git 仓库的引用瞬时原子更新 |
| G07 发布合并 | 每项接收后真实中文提交、合回原分支；原分支推进后补验；冲突交规划和可写 Worker | `agent_delivery.rs`；合并补验、真实冲突回归；干净合并和冲突交接均有预写事务恢复，不覆盖用户脏工作区 |
| G08 异常恢复 | 沿候选恢复、优先接收已捕获报告、有限格式修复、Referee 调用、重复恢复路径阻断、具体等待条件 | `recovery.rs`、`review_guard.rs` 已进入实际循环；预算追加不会重做已捕获 Worker |
| G09 预算 | 默认 10 小时/1000 次，调用前累计扣减、重启不清零、页面和 CLI 调整上限 | 暂停/预算恢复/历史用量继承回归 |
| G10 进程 | 单轮与空闲超时、输出上限、Unix 进程组终止、大输入同时排空输出、统一关停 | `execution.rs`；命令任务、角色子进程和关停回归；不是跨平台内存沙箱 |
| G11 隔离和日志 | Linux Bubblewrap 限制源码与 Git 写入；只读取证仍可写执行目录/缓存；角色凭据环境与页面输出脱敏 | Linux 直接角色进程实测 Reviewer 写源码失败；Paseo daemon 在 CLI 进程之外执行，其权限依赖后端模式，等效 OS 隔离仍需补齐；macOS 已接入 Seatbelt 文件边界并通过交叉编译，真实 macOS 执行待验证。Windows 的等效 OS 隔离仍待实现和实测 |
| G12 历史迁移 | 只读导入旧检查点、需求、日志和被引用的内部证据，记录哈希/缺失；显式新建原生续接任务继承累计用量 | `legacy_import.rs`、`legacy_requirements.rs`；关联跨仓回执，继承历史追加要求、当前队列要求及未完成队列，保留周期和时间；附件迁入任务目录，校验摘要；角色读取 /legacy/evidence 与 /legacy/requirements；旧验收保持历史属性 |
| G13 业务追溯 | 当前角色/派单、调用和时间、接受时间、检查、提交与合并状态、派单/审查原报告、资源观测 | 共享任务页面和概览；Linux RSS、系统内存与数据量来自真实系统；其他平台缺少的指标返回 null |
| G14 历史日志 | 尝试列表、分页读取、完整下载、桌面导出到指定文件、角色原始日志 | HTTP 流式下载，预览有界；历史文件不因刷新丢失 |
| G15 存储清理 | 项目共享工具链缓存、MB 上限、轮后临时目录清理、完成后先封存已声明交付产物，再清理已合并工作副本、归档保留证据 | `native_cache.rs`；预览/活动租约/未知目录保护回归；活动缓存增长不承诺硬磁盘限额 |
| G16 守护 | native `guard`、累计重启次数、退避、停止文件、正常退出不盲目重启、沿检查点恢复 | 真实进程异常退出回归；提供用户级 systemd 模板，未自动安装/启动；原生 watch/status 提供任务筛选、Paseo 会话、最近状态观察及预算，目录写锁占用期间仍可只读巡检 |
| G17 管理 | 暂停、继续、停止、追加需求、检查/角色/预算调整、队列管理、归档、跨进程控制 | HTTP/IPC/CLI 共用 Session；运行中修改需先到暂停边界；外部继续请求由已有入口接收，无入口时 CLI 实际续跑，恢复请求按一次性日志消费 |
| G18 页面 | 共用创建/详情、附件、概览、资源、执行器设置、历史导入、日志历史和交付记录 | 真实 Chrome 宽屏/窄屏验收；独立来源的本地静态预览、中英文切换及语言持久化已接通；动态计数、阶段、耗时和交付状态已接通；原始报告、日志与用户输入保持原文 |
| G19 演进 | `evolve --cycles` 对明确授权的项目多周期选题、独立审查、合并与断点续接，跨周期共享累计预算；修复经验持久化；原生程序显式激活/回滚 | 预算中断后续接、跨周期计量、无新源码变化停止、激活/幂等/变更保护/回滚均有实际回归；激活仍须显式操作 |
| G20 桌面发行 | Linux 原生 Tauri、私有 GTK/WebKit、glibc 基线校验、可移动 ELF 单文件与本地安装脚本 | 宿主机原生构建及真实窗口验收，无 Docker；Windows/macOS 签名发行、升级和现场验收仍需补齐 |

## 原生接口

- `POST /api/tasks` 创建命令或 AI 任务；`POST /api/tasks/:id/:action` 执行任务操作。
- `POST /api/service/:action` 管理执行器、上传附件、读取概览/资源、导入历史和经验。
- `GET /api/events` 订阅执行事件；日志接口保留历史尝试与完整流式下载。
- Tauri `create_task/list_tasks/task_action/task_operation/service_operation/module_logs/start_module` 使用相同 Session。
- CLI `tasks` 管理同一数据目录；`status/runs/watch/pause/stop/continue/history/cleanup/doctor/experience/evolve/selftest/guard` 提供原生入口。参数以原生帮助为准，不宣称 Python 的所有旧参数和返回字段兼容。

## 验证与剩余范围

已运行原生 Rust 回归、Clippy、真实 Chrome 的 AI 交付与命令生命周期、Linux 便携程序的真实窗口操作。角色测试使用实际执行的受控程序，执行源码修改、内容断言、只读边界和 Git 发布；没有调用收费远端模型。

尚不能标为“全部迁移完成”：除平台隔离、真实模型与发行验收外，本次旧版入口复核还发现 R04–R15 所列的验收配置和操作入口差距；R01–R03 已补齐，详见下节。多仓库交付使用统一版本清单作为整体交付依据，每个仓库仍按逐项验收策略提交和合并。Python 兼容入口必须继续保留。具体产物和命令见 [迁移运行说明](multi-platform-migration.md)。


## 按旧版实际入口补充核对

2026-12-05，对照旧版 CLI 参数、HTTP 路由、控制台操作和原生调用链进行源码核对。此前“剩余范围”主要列出隔离和发行，遗漏了以下功能差距。本节最初为静态核对；随后已实现并实测 R01–R03，其余项仍保留为迁移缺口。优先级按需求丢失、恢复中断和日常操作影响排列。

| 编号 | 优先级 | 尚未迁入或未完整接通的行为 | 旧版来源与原生核对依据 |
| --- | --- | --- | --- |
| R01 | 已补齐 | 旧任务追加需求、后续队列、需求周期及附件的原生续接 | 读取 directions、requirement-queue、requirement-attachments 及协议周期；按原始需求、历史追加、当前队列、本次指令的顺序继承，排除已完成项；保留待办顺序、编号及时间；校验附件与提取文件、图片摘要并复制到新任务 inputs。旧目录及上传缓存删除后仍可连续交付；缺失、损坏或累计超限在创建 worktree 前报错。Rust 子进程/Git 队列闭环及真实 Chrome 1100px、390px 操作通过；历史验收不自动变为原生接收 |
| R02 | 已补齐 | 等待条件变化后的定时探测与自动恢复 | `native_wait.rs` 持久化绑定、等待前角色、探测、退避、累计恢复次数和启动意图；Web/Tauri 常驻调度器观察文件出现、数字 IP 的 TCP 连接、定时重试及配置变化，并处理预算、存储及 Paseo 清理等待。条件满足只续跑原角色，保留 Worker 候选、已有回执与累计预算，不替代业务检查。Referee 服务故障有限只读重试；角色等待最多自动恢复三次。暂停/停止、版本绑定、并发输入变化和重启恢复均有回归；旧文本等待默认仅观察配置及已保存报告的修改 |
| R03 | 已补齐 | 内置 skill 按角色和派单自动装入模型提示 | `agent_skills.rs` 在编译时内嵌五份既有 SKILL.md，规划/覆盖、审查、仲裁/返工/只读取证按职责选用；界面和浏览器技能按当前任务及反馈选择。正文、来源及源文件 SHA-256 进入实际 context.json 和 prompt.md，所有原生执行器共用；格式修正轮不新增技能指令。实际角色子进程与原生 CLI 提示回归，验证发行程序无需 Python 或技能源码目录；历史已捕获报告沿原流程接收 |
| R04 | 高 | 多模块及逐条需求验收配置 | 旧 `--modules`、`modules.py` 与 quality.requirements 可定义模块、验收项和对应证据。原生 AgentTask 未提供这些配置，规划提示与路由固定使用 main、main:1、req:1:1。`module_ledger.rs` 和 coverage 规则已有可复用实现，产品 AI 任务入口尚未接通用户自定义模块和逐条要求。普通命令任务的多个模块不等同于 AI 需求模块 |
| R05 | 中 | 项目已有检查扫描、建议选择与依赖预检 | 旧 `/api/acceptance/scan`、`/api/acceptance/preflight` 由 `console/acceptance.py` 分析 Python、Node、Cargo、Go、Swift 和 CI。原生服务动作和新建页面只有手填 checks，未提供对应扫描/预检入口。最初“扫描项目已有检查”的操作尚未迁入原生页面 |
| R06 | 中 | Paseo 定时巡检日程的创建、更新、暂停与恢复 | 旧 `console/supervision.py` 和 `/api/supervision` 管理全局及单任务 Cron、时区、执行器和模型。原生 watch/status 能只读观察任务，尚无相应的 schedule 服务动作与页面。会话观察和定时日程管理是两个独立操作 |
| R07 | 中 | Token 与费用累计、上限和未报告用量处理 | 旧 `metering.py`、`quality.py` 有明确 usage 解析、max_tokens、max_cost_usd 及未知用量计数。原生保存 usage_reports 原始记录，但 AgentTask 与 budget 操作只有调用次数、时间和存储上限，未接通 Token/费用累计和预算耗尽控制 |
| R08 | 中 | 进程资源限额与共享存储分类预算 | 旧 `limits.py`、`quota.py` 提供 memory_bytes、file_bytes、Git 历史和 Agent 会话库用量及上限。原生有任务目录 MB 限额和共享编译缓存清理，尚无这些独立资源预算字段及执行器限制；Windows 的 stop_child 仍仅终止直接 child，进程树结束路径待补齐 |
| R09 | 中 | Vite 开发预览和后端地址交互 | 旧 `console/debug_preview.py` 在隔离副本启动 Vite，维护后端地址、启动阶段和停止状态。原生 `native_preview.rs` 只服务静态文件，能预览 HTML/构建结果，尚无 Vite 进程、开发模块转换及后端地址流程 |
| R10 | 中 | 运行中保存追加需求及下一轮生效 | 旧 `TaskStore.add_direction` 先持久化补充要求，运行时可下一轮发送或请求暂停。原生 `Session.task_operation` 在任务运行期间拒绝配置变更，页面禁用对应按钮；新需求、附件和队列能力已有，但运行中提交入口尚未保留 |
| R11 | 中 | 归档、删除及报告修正的图形入口 | 等待任务已接通自动探测、暂停/停止自动恢复及显式恢复到原角色；原生后端/CLI 的 archive、delete、retry-report 仍缺少对应共享页面入口，归档列表及恢复入口也未接通。待处理报告修正仍需 CLI/API |
| R12 | 中 | 执行器设置回填与类型配置 | 原生 `settings-ui.js` 选中执行器时只回填 provider 和 executable，未回填 model、endpoint、auth_mode；再次保存会发送表单当前值，存在覆盖配置的风险。后端支持 Kimi provider_type 等配置，页面缺少该字段；设置下拉也未列出已发现的 Paseo。此项属于迁入后尚未补齐的编辑闭环 |
| R13 | 中 | 离线环境诊断和角色超时/重试参数 | 旧 `preflight.doctor`、CLI 的 idle-timeout、retry-delay、max-output-bytes、network_retry_s 提供诊断与配置。原生 doctor 与 config/agents 共用返回值，主要提供发现、设置和模型目录；角色空闲超时固定 900 秒、输出固定 8 MiB，缺少这些可配置参数及同等环境诊断 |
| R14 | 中 | 结构化业务进度、Git 记录详情和历史审计管理 | 旧 `business_progress.py`、`conclusions.py`、`git_records.py`、`history` 提供业务覆盖、提交内结论与引用校验，以及审计引用迁移/清理/恢复。原生已有提交摘要、交付清单、原始 JSON 和日志，尚无同等 Git 详情及审计引用管理操作；任务详情 history 返回的工作流数据也不包含该套行为 |
| R15 | 中 | 日志保留策略、归档数据清理与运行资源展示 | 旧 `keep-rounds`、`retention.py` 与 `history` 有按轮次/时间保留及保护被引用证据的清理策略；原生只清理指定临时子目录、空闲缓存和已完成工作副本，归档保留证据，缺少按轮/时间清理旧报告与日志的产品入口。旧 `console/metrics.py` 有 CPU、磁盘和子进程树资源统计，原生 Linux 主要展示当前服务 RSS、系统内存与任务数据量，其他系统指标仍多为 null |

### 平台与验收缺口

以下事项继续保留在 G02、G10、G11 和 G20 中。

- Windows 文件隔离尚无执行实现，`native_isolation.rs` 在该平台当前返回成功而不施加文件边界。
- macOS Seatbelt 代码及 ARM64 交叉编译完成，实际沙箱文件操作和真实桌面业务仍需 macOS 现场结果。
- Paseo daemon 执行进程位于 CLI 隔离边界之外，实际模型角色会话及等效 OS 隔离仍待补齐。
- Windows/macOS 的签名、安装升级与真实桌面验收尚未交付。Tauri 配置 bundle.active=false，现有 CI 主要构建并上传可执行文件；Linux 本地安装脚本不能代替其他系统的安装发行。

建议下一轮优先完成 R04，再沿“新建任务扫描检查 → 运行中追加 → 等待自动恢复 → 页面接收与归档”的完整操作链补齐其余入口。已完成的多仓交付、证据封存和 Linux 桌面闭环继续复用现有实现与回执。
