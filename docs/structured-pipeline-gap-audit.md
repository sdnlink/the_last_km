# 角色契约、客观门、运行时与 Skill 的目标差距审计

审计日期：2026-12-10。基线提交：`11db4eb920e6151ccbe2956c7d44afd634ef987c`，同时检查当前工作区的未提交和未跟踪改动。本文是现状审计与补齐方案，不代表功能已经交付，也不修改业务代码、角色提示或技能。

当前采用 [流水线实现指南](pipeline-implementation-guide.md)，已实现的门禁及状态约束见 [结构化流水线修复记录](structured-pipeline-fixes.md)。本次历史审计之后提出的分包方案可通过 `git show d5437fd:docs/structured-pipeline-completion-plan.md` 查阅。

## 结论与证据范围

项目已经具备可运行的单任务串行闭环：结构化需求冻结、基线先红/特征化检查、Worker 实施、控制器独立复验、Reviewer 审查、问题回应、Referee 仲裁和合入回归。它已超过仅有角色提示与状态机的原型阶段。

距离目标的主要工作是补齐四条建设线：完整的角色契约；防作弊及分层门禁；支持可靠计费与并行调度的运行时；可单独评测的 Skill 与历史任务评测体系。不能把已有串行闭环等同于完整目标，也没有依据给出可靠的总体完成百分比。

以下以 Rust 原生主流程为主要依据；Python 兼容入口单独说明。源码、受控角色子进程测试、真实远端模型评测和发行程序现场验收是不同证据，本文不互相替代。

特别注意：`workflow_contract.rs`、`agent_verification.rs`、`baseline_comparison.rs`、`diff_coverage.rs` 和 `tests/structured_workflow.rs` 当前均未跟踪。相关能力在工作区可编译、部分已通过本次验证，但不能据此断言已合入、已发布或已进入用户正在运行的桌面程序。

## 一、角色契约：主循环已有，字段与判据尚未闭合

| 目标 | 当前实现及依据 | 剩余差距 |
| --- | --- | --- |
| 固定五段 prompt、不确定时退出 | 通用角色 prompt、独立仲裁 prompt、`wait` 与等待条件已存在；见 [agent_turn.rs](../crates/auto-monitor-core/src/agent_turn.rs:493) | 没有按四种阶段角色组织的五段契约模板；没有 `need_info` 输出。可以保留 `wait` 的现有能力，但需要明确与 `need_info` 的映射及区别，不能只改名字。 |
| Reviewer 生成可验证需求 | `Requirement` 关联需求编号、验收标准、检查编号、先红与基线通过项；有冻结版本与变更范围约束；见 [workflow_contract.rs](../crates/auto-monitor-core/src/workflow_contract.rs:20) | 缺少 must/should、结构化非目标、澄清问题、自检结果和“最容易绕过的方式→补充验收项”；普通任务可使用空 `check_ids`，不满足所有需求都有机器验收的目标。 |
| 先红校验 | Feature/Bugfix 要求每条需求有 red check、先通过语法/编译准备项，并匹配失败标记；Refactor 使用基线通过项；见 [agent_verification.rs](../crates/auto-monitor-core/src/agent_verification.rs:11) | 能排除基线上已通过的恒真测试，但失败标记不能单独证明“业务功能缺失”，仍需负例、错误失败原因和反作弊能力评测。并非所有任务都强制走此路径。 |
| Worker 逐项 claim 与 fix/dispute | claim 覆盖全部当前需求；回应完整性、重复回应和已经裁决事项均有检查；见 [workflow_contract.rs](../crates/auto-monitor-core/src/workflow_contract.rs:585)、[问题回应](../crates/auto-monitor-core/src/workflow_contract.rs:867) | claim 的实现位置、验证依据仍是自由文本；dispute 无三种理由枚举，未强制引用 spec 条款或结构化客观证据；依赖审批不由专门规则执行。 |
| Reviewer issue 与 verdict | issue 有编号、需求引用、严重度、证据与状态；阻止重提同编号已结案问题和部分重复问题；minor 不阻塞；见 [workflow_contract.rs](../crates/auto-monitor-core/src/workflow_contract.rs:783) | 缺少修复方向字段；因 spec 无优先级，不能执行 must→blocker、should→major 的固定映射；缺少对全部 must 的逐项 verdict。文字换写的同义旧问题也不能保证被识别。 |
| Referee 验证优先、限制输入 | 独立 prompt、裁剪争议输入、不续接结构化流程旧会话；可请求冻结检查，系统复验后返回绑定结果；见 [agent_turn.rs](../crates/auto-monitor-core/src/agent_turn.rs:750)、[workflow_contract.rs](../crates/auto-monitor-core/src/workflow_contract.rs:939) | 只能请求已有冻结检查，不能表达新的最小验证实验；没有结构化 winner、修改要求、spec 歧义澄清及回写流程；异构模型可配置但无独立性准入规则，未见专门的低温度配置。 |
| 需求变更审批 | Worker/Reviewer 可提变更，Referee 批准后重新规划冻结；限制未获批需求及共享测试被改动；见 [workflow_contract.rs](../crates/auto-monitor-core/src/workflow_contract.rs:443)、[变更入口](../crates/auto-monitor-core/src/workflow_contract.rs:731) | 裁决仅含批准与理由，没有显式列出受影响验收项和旧证据失效清单；需要补齐验收影响报告。 |
| Schema 校验失败最多修正两次，之后转人工 | JSON、绑定、阶段动作和部分嵌套结构有校验；格式修正只读且保留原始结果；见 [protocol.rs](../crates/auto-monitor-core/src/protocol.rs:170) | 两次修正后可能进入 Referee 恢复，并非统一登记系统故障转人工；不同类型结构错误还需核对是否都进入同一有限修正策略；缺少稳定的公开契约版本与统一出口说明。 |

阻断完整契约落地的首要问题是 spec 没有优先级：它同时影响 issue 严重度、Reviewer 是否可以接收和最终交付说明，不能只在提示里补一句。

## 二、客观门：已独立执行，但防作弊与分层能力不完整

目前的独立门禁不是只相信 Worker 自报结果。控制器捕获准确候选树，在独立 worktree 复验；结果绑定任务、输入版本、spec 及候选；检查后核对源码树；未通过不进入 Reviewer。见 [agent_verification.rs](../crates/auto-monitor-core/src/agent_verification.rs:359)、[流程入口](../crates/auto-monitor-core/src/agent_workflow.rs:1052)。

| 目标 | 当前实现 | 剩余差距 |
| --- | --- | --- |
| 独立工作区与原生隔离 | 任务 worktree；检查 worktree；Linux Bubblewrap、macOS Seatbelt；独立检查默认禁网；冻结生成脚本挂为只读。 | 原方案的 Docker 与项目桌面迁移约束冲突，应改用原生隔离。Windows 没有等价完整写入边界；远端 MCP、Paseo daemon 也不能按直接子进程隔离计算。见 [native_isolation.rs](../crates/auto-monitor-core/src/native_isolation.rs:32)、[后端回执](../crates/auto-monitor-core/src/agent_turn.rs:1189)。 |
| CPU、内存、磁盘、时间限制 | 有时间、输出、进程内存、单文件及共享存储限制。 | 未形成 CPU 配额、进程树总内存、任务总磁盘的统一硬限额；部分默认值为 0。共享存储观察和单文件限制不等于任务磁盘硬隔离。见 [process_resources.rs](../crates/auto-monitor-core/src/process_resources.rs:7)。 |
| 分层执行及失败短路 | 范围与受保护路径校验；`git diff --check`；Bugfix/Refactor 改动体量检查；配置命令执行。 | 检查集合按编号排序执行，没有约束→静态→构建→单元→验收→回归→安全的统一阶段语义；部分检查失败后仍继续执行后续命令。 |
| 冻结验收、阻止改测试 | 生成验收脚本来自保存的 spec，每次重建；已有验收文件进入保护范围；特定开发类型自动保护基线测试路径；提交时再次拒绝触碰保护路径。 | 没有对任意仓库验收目录统一做冻结版本还原及摘要核对；路径识别属于启发式，也未建立允许合理扩充测试、禁止弱化测试的细粒度流程。见 [保护路径](../crates/auto-monitor-core/src/agent_verification.rs:150)、[提交校验](../crates/auto-monitor-core/src/agent_workflow.rs:1663)。 |
| 测试数量与 skip 比对 | 未找到主流程的收集、比较与阻断实现。 | 需统一测试发现结果、排除项、skip/xfail 及 runner 配置的比较规则，防止测试未执行却退出成功。 |
| 硬编码与变异检验 | 有先红校验、基线行为快照/指标对比及可选 LCOV 增量覆盖率。 | 这些都不能替代变异检验；未找到注入错误、验证拦截、恢复候选和向 Reviewer 反馈的主流程。不能宣称任意硬编码 patch 已能被拦下。 |
| Flaky 识别 | Bugfix 可配置基线重复次数、最低复现次数；修复后要求全部重复通过。 | 不等价于失败自动重跑一次、结果不一致单独标 flaky；目前重复检查失败仍影响门禁并可能退回 Worker。 |
| 依赖与安全 | 可配置检查命令，运行输出有通用诊断脱敏。 | 未见原生门禁内置依赖变更审批、二进制规则、密钥扫描、漏洞扫描和危险调用扫描；即使项目自己配置了扫描命令，也不等于平台统一提供。 |
| 面向 LLM 的失败摘要 | 日志独立保存、输出上限、部分短文本错误和路径引用；通用诊断脱敏见 [diagnostic_redaction.rs](../crates/auto-monitor-core/src/diagnostic_redaction.rs:1)。 | 未见门禁统一抽取“失败用例名、断言、尾部日志”再脱敏的标准报告链路；诊断显示的脱敏不能证明角色读取全部原始日志时也经过脱敏。 |

合入回归已经接入：发布前验证合并候选，检查报告及产物摘要，回执缺失或改动会复验；失败不更新原分支。见 [合入检查](../crates/auto-monitor-core/src/agent_verification.rs:565)、[发布约束](../crates/auto-monitor-core/src/agent_delivery.rs:273)。但未形成多任务共同消费的持久化串行合入队列及候选级人工批准点。

## 三、运行时：恢复基础较好，调度与额度体系差距较大

| 目标 | 当前实现及依据 | 剩余差距 |
| --- | --- | --- |
| 状态、台账、预算入库，产物外置 | `workflow.json`、候选检查点、`routing.json`、文件日志及证据索引。 | 核心任务状态不是 SQLite/Postgres；仓库已有 `rusqlite` 用于读取 MCP 配置，不能算任务状态落库。需要明确存储事务、事件编号、迁移与并发写入策略。 |
| 先写事件再更新状态 | 路由记录带 generation，先保存 routing 再刷新 state；恢复选择已提交路由；见 [run_checkpoint.rs](../crates/auto-monitor-core/src/run_checkpoint.rs:223)。合并、输入更新和报告修正也有恢复事务。 | 已有可靠的局部日志式恢复，但不是完整追加事件账本；路由记录是覆盖保存，无法直接支持全事件审计及多消费者调度。数据库不是首要缺口，事务语义和恢复覆盖率才是。 |
| 阶段幂等、不重复 issue/提交 | 保存待接收报告，先核对已推进阶段；发布检查已有 accepted 记录；用候选和证据指纹约束复用。 | 关键路径已有实现与测试，尚无所有阶段、所有外部副作用的统一操作编号与强杀故障注入矩阵。 |
| LLM 调用缓存、重启不重复花钱 | 能恢复已落盘的 `execution.json`、`report.json` 和 pending 报告；用量按调用编号避免重复入账；见 [agent_workflow.rs](../crates/auto-monitor-core/src/agent_workflow.rs:900)。 | 没有通用“角色+规范化输入哈希+模型/prompt/skill 版本”的调用结果缓存；远端已完成但本地未落盘时仍有不确定窗口。实现绝对不重复计费需后端支持请求幂等或结果查询，单靠本地缓存不能保证。 |
| 任务级并行及工作队列 | Session 可为不同任务启动线程，各自有 worktree，并保留运行状态；见 [console_session.rs](../crates/auto-monitor-core/src/console_session.rs:1788)。 | 不等于有持久化工作队列、租约、抢占和重入保护的调度器；未见统一按沙箱资源与模型速率控制任务准入。 |
| 任务内 DAG 并行 | 有依赖验证，按依赖选择下一项；跨仓库也可保留依赖。 | `next_pending()` 只取一个可执行派单，当前单任务串行；没有每个 DAG 节点独立 Worker/worktree、节点状态与依赖完成事件。见 [run_checkpoint.rs](../crates/auto-monitor-core/src/run_checkpoint.rs:72)。 |
| 串行合入、冲突 Worker、合后回归 | 有合并候选、冲突事务、回规划及可写 Worker、独立复验和合入回归。 | 尚无完整的跨任务合入排队、目标分支租约及统一重排策略；现有配置开启自动合入不等于每个实际候选均经过人工确认。 |
| 调用/任务/全局日预算、调用前预留 | 任务累计调用、时间、Token、费用和空间预算；输入分析与主任务有预算锁；实际用量可恢复，未知用量不冒充零。 | 无完整单次 token/费用硬额度、全局日预算、原子额度预留/结算及接近上限禁止派生任务；一次调用可能超出剩余额度。见 [native-metering.md](native-metering.md)。 |
| 人工交接与四种操作 | 已有等待原因、原始报告、变更需求、报告修正、补充输入、停止与恢复；人工报告修正有审计。 | 不存在统一交接包及“直接裁决 issue”的专门结构化入口；报告编辑不能等同人工裁决。需要把改 spec、裁决、补上下文和终止四种操作写入同一台账并校验受影响证据。 |

## 四、Skill：有可靠装载基础，尚未成为独立治理模块

Rust 当前编译内嵌五份技能：`task-decomposition`、`review-evidence`、`task-recovery`、`interface-clarity`、`browser-acceptance`。按阶段和当前任务选择，记录来源、SHA-256 与正文，不依赖安装机上的 Python 或源码技能目录；格式修正轮不新增业务技能。见 [agent_skills.rs](../crates/auto-monitor-core/src/agent_skills.rs:25)。

这一基础已经覆盖按需装载和可追溯性。剩余工作包括：

- **MVP 技能内容不齐**：五份现有技能不能对应目标的十个 MVP 模块。代码里有结构校验、沙箱和先红工具，不等于已有相应 skill 的输入、输出与失败出口契约。
- **任务类型装载不齐**：Feature/Bugfix/Refactor 的专项指导主要拼接在 `agent_turn.rs`，尚未形成可版本化、单独评测的模块。新阶段 `plan_assignments` 已加载拆解技能，`rebuttal`、`arbitrate` 没有对应的专门技能集。
- **版本锁定不完整**：调用记录保存摘要，便于追溯；但任务没有强制的 skill manifest 锁定，重启并升级发行程序后，新调用可能取得新版内嵌正文，不能保证整任务一直使用同一套技能。
- **工具与治理缺口**：没有统一的工具型 skill 注册、schema、执行权限、来源评审记录和升级评测门；没有每个 skill 的效果指标、回放结果与发布决策。
- **冲突与数量控制缺口**：现有五个常量天然数量有限，但没有项目层→任务类型→角色→通用的显式优先级、冲突记录及加载数上限策略。
- **领域资产缺口**：仓库规范和构建说明散见 AGENTS.md、文档及提示，尚未建立架构地图、领域知识、历史决策和评审红线的统一可加载资产。

不建议先铺几十个技能文件。先固定角色 schema 和客观门接口，再把已实际工作的确定性工具封装为少量技能，之后用失败任务验证是否有收益。

## 五、对照七阶段验收

| 阶段 | 当前判断 | 距离目标验收还缺什么 |
| --- | --- | --- |
| 1：沙箱门禁、防作弊 | 部分具备 | 增加删测试、增 skip、改 runner 配置、硬编码及新增依赖等攻击样本；目前只读保护和先红通过不能证明全部攻击已拦截。 |
| 2：角色契约、schema | 部分具备 | 补齐优先级等契约，并用真实目标模型同任务重复 20 次，分别统计首次输出与两次修正后的合格率。当前受控角色测试不能证明 ≥95%。 |
| 3：先红、spec 质量 | 主链路具备，质量门未验收 | 10 个历史任务及恒真、错误失败原因、硬编码等负例；提前给出分母和达标阈值。 |
| 4：台账、收敛 | 主链路具备，仍需完整故障场景 | 已有问题状态、同错次数、总轮数及停滞仲裁；需要新结构化主流程的死循环→保留现场→人工处理闭环。 |
| 5：Referee、变更 | 主链路具备，裁决质量未验收 | 三类争议、spec 歧义回写、受影响验收项和人工标注的 10 例争议评测；提前约定一致率。 |
| 6：持久化、恢复、并行 | 恢复基础具备；并行调度缺口明显 | 全阶段强杀矩阵、外部调用不确定窗口策略、任务状态事务、任务内并行及合入调度、统一资源和速率准入。 |
| 7：评测与看板 | 未找到目标体系 | 历史任务数据集、隔离回放、模型/prompt/skill 对比、质量/成本/收敛指标；当前运行进度页与费用显示不能代替评测看板。 |

“比例达标”“一致率达标”目前没有数值定义，需要先补为可验收指标。20 次输出格式测试、10 个历史任务和 10 个争议可用于早期准入，不能直接证明长期生产稳定性。

历史 issue 与修复提交可以降低整理成本，但不能完全免人工校验：测试可能不在同一提交，也可能只覆盖部分需求；修复实现不能泄漏给 Worker；必须固定修复前基线、可复现环境和隐藏验收，并检查标准答案自身是否可靠。

## 六、建议的补齐顺序与完成边界

| 优先级 | 建设包 | 完成边界 |
| --- | --- | --- |
| P0 | 固定新旧主流程边界并同步文档 | 明确哪些任务强制结构化流程；原生与 Python 能力分别说明；把当前未提交新模块纳入可审查交付。不能继续用旧文档的“Watcher 不执行检查”描述当前独立复验。 |
| P0 | 补齐角色契约及严格退出 | priority、非目标、need_info 映射、结构化证据、争议分类、修复要求、must verdict、spec 澄清和变更影响闭合；两次格式修正后明确进入系统故障人工入口。 |
| P0 | 建成最小可信客观门 | 原生离线隔离、冻结验收与摘要核对、测试数/skip、依赖审批、安全扫描及分层短路；攻击样本先证明缺口，再验证拦截。 |
| P1 | 先建小型评测集，验证已有闭环 | 历史任务、绕过样本、争议样本和死循环样本；记录模型、prompt、skill、仓库、工具链、种子、结果和成本。先证明质量再扩大自动化范围。 |
| P1 | 补调用恢复与人工处理事务 | 用操作编号统一副作用；补全阶段强杀测试及后端调用查询策略；落地四种人工操作与交接包；当前串行流程可先验收。 |
| P2 | 增加并行运行时 | 持久化队列、租约、任务内节点 worktree、合入队列、资源/速率准入及全局日预算；SQLite 可作为该建设包的一部分，不必先迁库再补正确性。 |
| 持续 | Skill 工具化与治理 | 优先封装现有可用工具，形成版本锁和效果评测；按真实失败补领域技能，不先完成全部清单。 |

这些是有依赖关系的建设包，不是已经获得证据的工期承诺。总体边界是：先把现有单任务串行流程做成可防绕过、可评测、可人工接续的版本，再建设任务内并行平台。

## 七、本次验证

本次没有调用收费远端模型、运行 Docker、启动业务任务或修改业务源码。仅检查文件并执行本机定向回归。

第一组命令：

```sh
cargo test -p auto-monitor-core --offline --test structured_workflow --test run_checkpoint --test review_guard --test retry_budget --test native_isolation --test provider_usage --test protocol_reports
```

结果：37 项通过，0 失败，3 个辅助入口默认 ignored。辅助入口由父测试显式启动，用于真实隔离角色/恢复子进程，不是因环境不足跳过验收。

其中结构化主流程 14 项通过，覆盖先红、生成验收脚本、基线特征化、增量覆盖率、争议复验、变更范围、合入回归失败及损坏回执重验；其余检查覆盖 Linux 文件保护、协议、计量、持久化路由和重试收敛。

第二组命令使用项目维护的构建入口：

```sh
python3 tools/cargo.py test -p auto-monitor-core --offline --test agent_workflow recover -- --test-threads=4
```

结果：7 项通过，0 失败，116 项按名称过滤未运行。覆盖报告修正事务恢复、规划中断后的报告与用量复用、累计预算恢复、需求分析失败恢复、合并事务恢复、传输故障不重做 Worker、重试额度跨重启保留与暂停阻断。项目包装入口同时执行其既有过期构建缓存清理。

本次合计 44 项通过、0 失败；`git diff --check` 通过。以上测试没有覆盖真实模型输出格式合格率、仲裁与人工一致率、所有阶段强杀、全部防作弊样本及 Windows/macOS 现场能力。

## 八、第二轮复核：补齐状态与信任边界

后续业务修复、兼容行为及最新验证见[审计问题修复记录](structured-pipeline-fixes.md)。本节保留发现时的代码位置与证据，原行号不随修复重新归因。

复核对象包括当前业务代码与补齐方案。下表的“已修订”只表示方案文字和验收已补充，业务代码没有修复；第一轮通过的测试不能证明这些新边界已覆盖。

| 编号/优先级 | 发现及证据 | 方案修订与实现状态 |
| --- | --- | --- |
| CHK-01 / P0 | 检查进程可写 `execution_root`，父进程随后对其中的日志路径调用普通 `fs::write`，可受预置符号链接影响；见 [写日志](../crates/auto-monitor-core/src/agent_verification.rs:1051)、[可写挂载](../crates/auto-monitor-core/src/native_isolation.rs:103)。受控文件系统最小实验确认父进程可改写可写产物目录之外的合成哨兵文件。 | 将控制器回执与检查 scratch 分离，父进程持有自建文件句柄，产物导入拒绝链接与目录替换竞态；增加 B-03。当前实现风险仍在，未完成完整流水线攻击复现。 |
| CHK-02 / P0 | `respond` 把 fix 直接记为 Fixed，Referee 要求修复也写 Fixed；后续 Reviewer 未重列 Fixed issue 即转 Resolved；见 [回应状态](../crates/auto-monitor-core/src/workflow_contract.rs:892)、[裁决状态](../crates/auto-monitor-core/src/workflow_contract.rs:1045)、[隐式关闭](../crates/auto-monitor-core/src/workflow_contract.rs:831)。单个 issue 没有独立的“真实修复已验证”关闭门。 | 区分 fix_planned、fix_submitted 和显式 resolved；只读同意修复不能冒充已经修改，未重列不等于关闭；增加 A-03。当前状态语义尚未修改。 |
| CHK-03 / P0 | issue 台账键按 input_revision/task 组织，冻结新 spec 的函数没有显式迁移 issue；接收列表按 task ID 保存。见 [台账键](../crates/auto-monitor-core/src/workflow_contract.rs:561)、[重新冻结](../crates/auto-monitor-core/src/workflow_contract.rs:389)、[接收列表](../crates/auto-monitor-core/src/run_checkpoint.rs:65)。已有变更测试覆盖授权范围，但不足以证明活跃旧问题、受影响已接收节点与下游全部得到正确处理。 | 新增 spec 变更事务：旧 issue 去向、证据与裁决失效、下游重验、保留历史提交及预算；增加 A-04。该复合场景仍待实现与故障验证，未声称已复现特定卡死。 |
| CHK-04 / P1 | 旧方案用“同一操作不重复入账”概括恢复，未区分人工重发产生的第二次真实模型消费。若旧请求迟到，按业务操作去重会漏记费用。 | 分开业务操作 ID、实际请求 ID 和结果消费事件；两次消费均结算，业务结果只采用一次；增加 E-03。这是方案缺口，不是已经复现当前后端漏计费。 |
| CHK-05 / P1 | 旧方案描述通用输入缓存，却没有规定缓存报告原绑定与新 run/node 的关系；直接复用会版本不匹配，改写绑定又会伪造新角色报告。 | 串行 MVP 仅恢复同一逻辑调用；跨调用/授权缓存默认关闭，扩展时单独定义无副作用对象和来源；增加 E-04。通用调用结果缓存仍未实现。 |
| CHK-06 / P1 | 评测表允许每样本两次格式修正，旧 D-02 却要求后端总共 20 次请求，两个口径矛盾。 | 固定 20 个初始样本，格式修正与传输重发另记；未完成项保留分母和预算原因；修订 D-02，增加 D-03。真实模型评测尚未运行。 |
| CHK-07 / P1 | 旧方案没有明确把最终目标 ref 比较与实际更新做成原子操作；数据库租约本身不能约束 Git。当前发布在读原 ref、核对回执之后执行 `merge --ff-only`；见 [发布入口](../crates/auto-monitor-core/src/agent_delivery.rs:253)、[实际合入](../crates/auto-monitor-core/src/agent_delivery.rs:312)。 | 补充受控临界区、token 校验及预期旧 ref 原子更新，资源/速率/预算须共同准入；增加 F-03。不能据此断言已有并发合入事务达标，也未复现某次用户提交丢失。 |
| CHK-08 / P1 | LCOV 检查解析检查 stdout 中的行记录，但“进程实际输出 LCOV”不能证明数据由受控插桩采集产生；见 [LCOV 读取](../crates/auto-monitor-core/src/diff_coverage.rs:110)。原方案没有充分说明采集来源和可信度边界。 | 绑定采集工具、二进制、构建参数与原始数据，把覆盖率保留为辅助指标；增加 B-04。当前解析及阈值能力保留，可信采集链尚待补齐。 |

本轮另明确：flaky 重跑须重新准备测试前提，测试未启动的环境错误不能算 flaky；最终验收不能拼接不同集成 tree 的旧通过；人工不能直接把未满足 must 标成满足。

复核后的方案共有 8 个建设包、24 项编号验收。原先的 16 项保留，新增项针对本轮发现；没有改业务源码、角色提示、技能或实际任务状态。

### 本轮最小实验与证据限制

只在自动清理的 `/tmp/auto-monitor-review-*` 目录操作合成文件，未读取凭据或修改项目数据。完整断网实验未能启动：`bwrap: loopback: Failed to create NETLINK_ROUTE socket: Operation not permitted`。随后只验证文件系统边界，保留 Bubblewrap 的只读根、可写产物目录和 PID 隔离，不加入网络命名空间，脚本不执行网络操作。

文件系统实验观察到：子进程直接写外部哨兵被拒绝；子进程在产物目录创建日志符号链接；子进程退出后，父进程的普通按路径写入修改了外部哨兵。该实验验证相同文件系统原语的风险，不等于已运行完整业务流水线，也不代表断网隔离通过。日志路径应在业务修复后补 B-03 的完整回归。

本轮没有重跑第一轮 44 项业务回归；只执行上述最小实验及文档引用、表格、依赖和验收编号检查。文件系统最小实验通过，完整断网实验受环境限制，文档修订不能记为业务问题已经解决。
