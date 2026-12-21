# AI 自动化开发流水线实现指南

本指南适用于参与项目开发的编码 Agent，也适用于使用 Auto Monitor 执行的代码任务。先读 [项目宪法](constitution.md)，所有改动都须遵循 [流水线硬约束](../auto_monitor/engineering_standards.md#流水线硬约束)。本指南与其他阶段说明冲突时，以硬约束为准。

## 阶段与职责

| 阶段 | 执行与退出条件 |
| --- | --- |
| S0 初始化 | 人提交 `docs/raw/REQ-xxx.md`，登记原文和附件引用。 |
| S1 需求评审 | Reviewer 逐条拆成 `T-数字`，明确标题、描述、验收标准、`depends_on` 和需求边界。Tool 落盘 `docs/requirements/T-数字.md`。可验证的需求自动交详设，缺少必要输入时保留受阻原因。 |
| S2 详设 | Worker 逐 T 设计，引用对应需求、公共约定和总体架构，列出 `files_touched`。Reviewer 核对是否越界、覆盖验收、遗漏和冲突。通过后 Tool 按 T 追加 `docs/design/design.md`，退回时附问题并记录轮次。 |
| S3 全局一致性评审 | Reviewer 检查接口、数据结构、命名、模块边界、重复设计和需求覆盖。拒绝时按 T 重开受影响详设，通过时 Tool 冻结详设、记录 Git tag 并自动进入开发。 |
| S4 开发 | 依赖完成后逐 T 推进 4.1 Reviewer 独立设计并交付测试，4.2 Worker 编码，4.3 Tool 构建、lint、静态与范围检查，4.4 Tool 执行测试，4.5 Reviewer 审查，4.6 Tool 核对 DoD 后提交 Git。检查、测试或代码评审退回时交当前 T Worker，计入 T 的总轮次。 |
| S5 集成回归 | 全部 T 完成后，Tool 在主干执行完整构建、全量测试及回归。失败回执包含真实日志和通过追溯矩阵定位的 T 编号，交该 T 的编码阶段。 |
| S6 最终验收 | Reviewer 对原始需求逐 T 列出验收标准、测试结果和 commit。通过后控制器保存交付清单并结束任务。有异议按需求变更流程处理。 |

Reviewer 负责需求、评审、测试设计和最终验收，测试设计时看不到 Worker 的实现。Worker 负责详设与编码，只修改已经批准的文件。Worker 对测试有异议时填写 `test_objections`，需要新增依赖时发 `NEED_INFO`。Referee 依据原始需求、验收标准、项目宪法和工具证据裁决。裁决不得扩大范围。Tool 报告事实，截断展示时保留日志尾部和完整日志路径。Watchdog 独立运行，只告警与强制挂起。

## 原生任务的冻结记录

Reviewer 在 `spec` 中声明整批业务范围、逐条验收和依赖。每条需求的 `Rn` 对应 `T-n`。存在前置需求时，Reviewer 在 `depends_on` 写入前置 T 编号。代码任务创建或收到新版本需求时，Reviewer 同时返回 `shared_interfaces`，每项含唯一 `id`、接口约定 `contract` 和至少两个相关的 `requirements`（T 编号），没有共享接口时填空数组。接口约定随规格一起冻结。控制器核对编号和循环，并要求下游派单直接或间接等待前置需求的全部业务派单。旧版代码任务收到新版本需求后启用逐条详设审核，原检查点、已接收派单和累计预算可继续追溯。

第 2 版项目策略要求新冻结的 Worker 详设使用 `files_touched` 按仓库登记实施范围。控制器在逐条送审前校验清单，并在总体送审前核对实施派单的路径范围。实施候选继续按已审派单复核实际改动。已有冻结沿原合同恢复。

控制器在调用 Worker 前把逐条需求写入原生运行目录的 `planning/requirements/<规格版本>/docs/requirements/T-数字.md`，详设回执提供路径和摘要。Reviewer 完成总审后，控制器在 `planning/<审核版本>/` 保存 `freeze.json`、`docs/raw/REQ-1.md`、逐条需求与 `docs/design/design.md`。需求文件和详设章节沿用 Reviewer 的 T 编号，准备和验证派单保留全部关联编号。

新代码任务每次在 `plan_assignments` 交一个前置已通过的 T 给只读 Worker。`submit_detail` 须返回 `input`、`expected_output`、`solution`、`verification` 和 `conclusion`。控制器校验格式与版本后立即交 Reviewer 在 `coverage` 审核该条。Reviewer 返回该条原摘要、`verdict` 和证据。`accept_detail` 入已审核队列，`revise` 只退回指定条目，保留原始证据和累计预算。全部通过后汇总派单，Reviewer 总审通过才冻结开发。实施派单用 `requirement_number` 绑定一个 T，并保留其对应验收编号。准备和只读验证派单可覆盖多条。既有任务沿原检查点的协议继续。

逐条详设的必填字段须为非空字符串。角色报告提交和修正共用协议校验，详设正文按原文保存。

新功能和重构的汇总报告在 `design` 说明模块、接口、数据流与兼容性，最多 32,768 个 UTF-8 字节。逐条实现和验证细节填写在对应的详设与派单字段。报告提交与修正使用相同的长度校验。

逐条详设的退回次数按 T 编号保存。达到裁决条件时，Referee 收到该条的原始退回记录和冻结规格，其他条目的已通过回执继续有效。准备派单以 `after_accept=coverage` 交接时，Reviewer 沿用原总体设计和逐条回执，可以依据已接收的环境发现登记后续检查。

重规划的 `spec` 可引用已冻结的验收脚本编号。报告省略已引用的旧脚本时，控制器从该任务的冻结记录沿用原脚本及解释器。提案校验、基线执行和新规格冻结使用同一批脚本。显式修改旧脚本仍走原有的需求变更和验收流程。

主仓的 `refs/tags/auto-monitor/design/<摘要>` 指向冻结时的任务分支基线。标签附带 `freeze.json` 摘要，文件另记录所有参与仓库基线。冻结写入完成才继续执行。冻结路径与标签列在最终交付清单的 `design_freezes`，有新提交的派单在 Git 提交说明中带对应 T 编号。

提交前复核冻结合同、派单引用的每条需求、详设文件与 Git 标签。对代码候选同时复核控制器实际检查的原报告、产物摘要、仓库、派单和规格版本。原报告或产物损坏时，保留 Reviewer 原结论并在同一候选重新运行冻结检查。复检通过后沿原结论继续；失败交现有返工流程。冻结文档或标签损坏时恢复原文件后继续。交付清单的 `traceability` 逐项列出需求标准、冻结引用、候选树、实际检查产物摘要和提交号。新冻结的 `design_freeze.requirement_numbers` 列出该派单对应的全部 Reviewer 编号。旧冻结和历史提交继续沿其原编号读取。

## 协议与路由

统一信封必填 `schema_version`、`msg_id`、`task_id`（`T-数字` 或 `REQ-编号`）、`stage`、`from`、`to`、`round`、`verdict`、`payload`、`ts`。可选 `parent_id`、`issues`、`refs`（`requirement`、`design`、`commit`）和 `meta`（`prompt_version`、`model`、`tokens_in`、`tokens_out`、`ruled`）。角色输出一个符合 Schema 的 JSON 对象。

`issues` 每项含 `id`、`severity`（`BLOCKER`、`MAJOR`、`MINOR`）、`location`、`desc`、`suggestion`、`status`（`OPEN`、`RESOLVED`）。同一个问题跨轮次沿用原 ID，关闭后须有新证据才能重开。轮次由发送方在回退时加一。`verdict` 允许 `SUBMIT`、`PASS`、`REJECT`、`NEED_INFO`、`ESCALATE`、`RULED`、`ESCALATE_HUMAN`、`RULED_BY_HUMAN`、`DONE`。

`pipeline/routing.yaml` 以 `(stage, from, verdict)` 为静态查询键，路由骨架如下。

| `stage` | `from` | `verdict` | 接收方及后继 |
| --- | --- | --- | --- |
| S1 | human | `SUBMIT` | Reviewer 评审原始需求 |
| S1 | reviewer | `PASS` | Tool 持久化需求并进入 S2 |
| S2.design | worker | `SUBMIT` | Reviewer 评审详设 |
| S2.review | reviewer | `PASS` | Tool 追加详设，准备下一 T |
| S2.review | reviewer | `REJECT` | Worker 重新详设 |
| S3 | reviewer | `PASS` | Tool 冻结设计并进入 S4.1 |
| S3 | reviewer | `REJECT` | 受影响 T 返回 S2.design |
| S4.1 | reviewer | `SUBMIT` | Worker 编码 |
| S4.2 | worker | `SUBMIT` | Tool 检查 |
| S4.3 | tool | `PASS` | Tool 测试 |
| S4.3 / S4.4 | tool | `REJECT` | Worker 修复当前 T |
| S4.4 | tool | `PASS` | Reviewer 代码评审 |
| S4.5 | reviewer | `PASS` | Tool 核对 DoD 并提交 |
| S4.5 | reviewer | `REJECT` | Worker 修复当前 T |
| S4.6 | tool | `DONE` | 下一 T 的测试设计，队列完成后进入 S5 |
| S5 | tool | `PASS` | Reviewer 最终验收 |
| S5 | tool | `REJECT` | 关联 T 返回 S4.2 |
| S6 | reviewer | `PASS` | Tool 保存最终验收和交付清单，任务完成 |
| 任意允许的阶段 | 当前发送方 | `ESCALATE` | Referee 仲裁 |
| ARBITRATION | referee | `RULED` | 裁决指定的责任角色恢复原阶段 |
| 任意允许的阶段 | 当前发送方 | `ESCALATE_HUMAN` / `NEED_INFO` | 人工队列 |
| HUMAN | human | `RULED_BY_HUMAN` | 回注被挂起的位置 |

Schema 无效的消息原样退回发送方，附校验器原始输出。有合法信封但未登记的组合须显式失败并进入人工队列，保留处理记录。前置 T 未完成或被挂起时，下游等待，无依赖 T 可以继续。裁决记录理由、责任角色、有效标准及后继操作，恢复后的阶段轮次重置并在 `meta.ruled` 中标记。人提出变更时由 Reviewer 列出新增、修订、作废及受影响 T，记录详设、测试和提交的失效范围，并按影响回到对应阶段。

## 实施与验收要求

原生派单上下文的 `workflow_contract.pipeline` 包含当前派单编号及已批准的执行配置。`approved_configuration.checks` 以检查编号映射到原始命令，只列出当前派单声明的检查、发布检查以及适用的冻结检查和预检。没有已批准配置时 `approved_configuration` 为 `null`。Worker 可用它核对和运行原命令，控制器仍独立复验并记录结果。续跑旧任务时从已保存的批准回执生成该字段，无需重新登记配置。

- `controller` 做接收、Schema 校验、查表、投递和追加落盘。`schema` 保存版本化信封和各阶段载荷。`router` 只加载数据表。`store` 从消息重建队列与状态。
- `roles` 使用独立模型会话和版本化提示，只传当前 T 所需的需求原文、验收、详设、相关代码、历史问题和宪法，外部输入放入 `<data>`。`tools` 执行确定性的检查、Git 和文档操作。`watchdog` 带外告警及挂起。`human_queue` 管理澄清、仲裁升级和回注。
- 每 T 使用独立分支或工作树，检查在固定构建环境下从干净候选开始。Worker 和 Tool 使用沙箱，默认断网，依赖走获准来源。原生桌面任务遵守仓库的本机构建和运行约束。
- Tool 核对冻结测试有无跳过、删除或弱化，验证覆盖率门，按策略复跑失败用例以区分偶发故障。S4.6 逐项核对构建、lint、范围、密钥与安全扫描、测试、覆盖率、Reviewer 通过且无未关闭 `BLOCKER` 或 `MAJOR`、文档和追溯矩阵。提交说明含 T 编号，每条 T 一个提交。
- 先实现 Schema、日志与幂等、静态路由和主循环，再实现格式容错、限次、仲裁、人工队列、沙箱和工具。先用桩角色跑通真实工具闭环，再接真实模型。随后补齐稳定 issue、收敛、测试质量、扫描与 sanitizer、全局一致性、追溯、DoD、Watchdog 和成本记录。并行合并、代码地图、黄金评测、多模型故障切换和度量看板在闭环之后实现。
- 用属性测试核对任意合法消息均按表路由，逐条测试表中的键及未登记组合。用始终拒绝的 Reviewer 验证触发上限并最终转人工。验证任意相邻消息间终止后可重启、同一日志多次回放不产生重复提交或文档追加。使用黄金样例捕获提示词及 Schema 变更造成的判定漂移，并测试外部数据中的伪指令无法改变结论。

规范路径为 `docs/constitution.md`、`docs/raw/`、`docs/requirements/`、`docs/design/`、`docs/test/`、`docs/review/`、`docs/trace/`、`docs/codemap/`、`docs/log/`，以及 `pipeline/schema/`、`pipeline/prompts/`、`pipeline/routing.yaml`、`pipeline/config.yaml`、`pipeline/golden/`。消息日志为一行一个 JSON 的追加记录，追溯矩阵关联需求验收标准、详设条目、测试和 commit。

一次只做一个获准任务，不附带重构。新增依赖先说明必要性。保留有效测试与断言，遇到测试问题按实际证据报告。提交前构建、lint、测试，提交说明对应任务，未明确的需求记录为澄清事项。
