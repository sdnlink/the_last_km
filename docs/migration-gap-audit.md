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
| G12 历史迁移 | 只读导入旧检查点、需求、日志和被引用的内部证据，记录哈希/缺失；显式新建原生续接任务继承累计用量 | `legacy_import.rs`；自动导入 assignment_deliveries 和 external_delivery.run_dir，按 assignment_workspaces 映射原生仓库；保留独立协议日志、候选和证据哈希，续接角色读取 /legacy/evidence；缺失或未映射关联显式保留，旧验收保持历史属性 |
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

尚不能标为“全部迁移完成”：Paseo 真实模型角色会话验收与 daemon OS 隔离、Windows 的 OS 隔离、macOS 隔离实测以及 Windows/macOS 的签名和升级发行还存在差距。多仓库交付使用统一版本清单作为整体交付依据，每个仓库仍按逐项验收策略提交和合并。Python 兼容入口必须继续保留。具体产物和命令见 [迁移运行说明](multi-platform-migration.md)。
