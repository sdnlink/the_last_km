# 角色职责流水线

## 原生阶段配置与恢复

模型执行器在错误事件中返回 `daily usage limit exceeded`、`insufficient_quota`、`exceeded your current quota` 或 `credit balance is too low` 且执行失败时，原生执行回执记录 `configuration_error=provider_quota`。候选未被只读角色修改且执行未被人工中断时，任务保留原阶段，等待执行配置变化或显式恢复。服务额度恢复或更新已授权的模型配置后，继续同一候选的原角色。原始失败日志和累计调用用量继续保留，服务额度故障不触发业务裁决。角色正常消息中引用这些错误文字不触发该规则。

2026-12-21 独立临时项目回归先复现额度故障累计触发 18 次调用，修复后第 4 次审核调用等待，更新模型配置后第 7 次调用完成，实施交付仅一次。4 项执行策略单元测试、网络恢复和鉴权失败回归及 Core 全测试目标 Clippy 通过。LLVM 实测本次增改生产代码映射的 13 条可执行行全部命中，原始日志及范围记录在 `/tmp/am-provider-quota-coverage.bMR3Vk/`。

同日重新运行上述 7 项检查及 Clippy 通过，`tools/build-desktop-portable.sh` 成功生成新版原生单文件程序。SHA-256 为 `c58cd6085ef34d145a9a52c60e40145c27f5cebcb60b34351afba9f325e25e50`，入口最高要求 glibc 2.28。`tools/verify-desktop-native.sh` 使用该单文件在独立任务目录打开真实窗口，创建任务、执行命令和保存 stdout 均通过，任务状态为 `Succeeded`，执行一次。构建日志在 `/tmp/am-quota-desktop-build.log`，窗口与持久化证据在 `/tmp/am-quota-native-window/`。原有桌面会话切换新版及已进入裁决上限的历史任务恢复仍待验证。

Rust 派单可声明 `integration_check_ids`（`check_ids` 的非空子集，包含发布检查）和 `after_accept: "coverage"`。模块准备只运行适用门；已接收派单保留当时登记的检查归属，最终 `requirement` 交付仍执行完整冻结验收，不能用选择器省略未来业务义务。接收与发布成功后，控制器同次保存 accepted、剩余计划提案和 coverage 路由；配置调整或 Referee 报告本身不等于接收。

规划的 `dispatch` 可提出执行配置，独立 coverage 的 `accept` 可批准提案配置或提供修订配置：

```json
{"execution_configuration":{"version":1,"checks":{"business-tests":"实际检查命令"},"coverage_collectors":{"business-tests":{"profdata":"/绝对路径/llvm-profdata","cov":"/绝对路径/llvm-cov","binaries":["执行目录内的测试二进制"]}}}}
```

原生执行配置还支持 `change_size: {max_files: 60, max_lines: 12000, reason: "完整框架的规模和适用依据"}`。上限须为正整数，理由非空；由 Reviewer 在规划冻结或独立 coverage 接收时批准，按输入版本冻结并保留历史。同输入不能替换已冻结数值上限；后续报告可补充理由说明，但不覆盖原批准理由，新输入须重新审核。未配置时继续采用既有 Bugfix 12 文件/400 行、Refactor 24 文件/800 行默认值。不能以 Worker 报告、改候选或改 Git 基线调整上限。

准备阶段的 `git-diff-check` 和 `change-size` 使用首次 Worker 前保存的开发基线树，返工、重开和候选变化不会重采；缺失可信树的旧任务保留候选并要求恢复重规划。控制器同时保存与来源分支共同祖先至候选的 `cumulative_checks`，Reviewer 和后续 Worker 可见真实遗留问题。实施与验证阶段继续对累计差异强制执行这两项门禁；准备接收产生的本地提交不会隐藏未合入源码。项目范围、冻结检查和受保护文件检查不因阶段缩小。遗留源码格式问题必须交有对应文件范围的源码派单修复，设计和伪代码派单只修改自己的产物。 旧开发基线缺少输入树时，仅从控制器保存的首次同输入、同派单、同冻结版本 execute 上下文恢复，并记录来源摘要；缺少历史证据不从当前源码重采。旧版仅因累计空白或规模门禁失败的准备候选，沿既有迁移入口归档失败后复验同一候选一次；新版检查失败不会再次迁移，也不重新调用 Worker 或清零预算。

Referee 的 `escalate` 沿正式路由进入人工等待，不依赖 `managed_plan`。控制器保存原报告与绑定，并提供 `recovery_replan_revision`；普通继续、配置变化和旧恢复探针不能解除人工升级。人通过 `replan-recovery` 提交具体条件后仍须经过规划和独立审核，次数、已接收项、原失败与总预算不重置。

省略字段保持既有行为。未知字段、替换冻结命令/脚本、未登记的 collector 检查、未解析或不存在的工具路径均拒绝，不静默忽略。规划提案不启动后续 Worker；控制器在 Reviewer 需求冻结或 coverage 接收时保存命令、真实工具摘要及输入/冻结版本来源，并保留旧配置历史。沿用原有执行隔离、方案确认、开发阶段及最终验收门；API、设备或工程环境缺口不变成用户填写协议的任务。失败返回具体配置原因，不能假装批准。

已有文档或功能不能通过删除产物重新制造红灯。新功能规划允许仅对业务内容、验收、检查和脚本均未改变的冻结需求使用全量 `green_checks`；新增业务及 Bug 修复仍须原红灯规则。同版本冻结要求的变更仍经原批准流程。耗尽的 `spec_check` 使用[一次性恢复重规划](cli-reference.md)保存修正依据，不手工改检查点、失败回执、Git 引用或累计预算；旧角色报告跨输入版本时不能直接重放接收。

本文的 `protocol-pipeline.json` 描述对应 Python 兼容入口，已接入控制器独立命令检查。Rust 原生的冻结契约流程使用 `state.json` 与 routing journal；两套入口的需求冻结、工具及权限边界尚未完全一致。按传送带原则发现的缺口、此次加固和未完成项见[传送带强制约束审计](conveyor-enforcement-audit.md)。不能将角色提示约定视为所有后端均已实现的工具权限边界。

所有新任务及可迁移的历史审核任务统一使用 `pipeline_mode=protocol`。传送带负责协议校验、消息路由、检查点、运行控制及已批准命令的独立检查；业务实施交给 Worker，业务验收判断交给 Reviewer。

| 角色 | 工作 |
| --- | --- |
| Worker | 实现、修复、全部构建和测试、环境准备、性能采样、浏览器及其他现场取证；返回原始输出和结构化执行结果。 |
| Reviewer | 定义需求、计划和验收；独立审查代码及实际证据；接收交付或向 Worker 提出具体要求。 |
| 独立覆盖 Reviewer | 按需复核计划与用户要求的覆盖，向规划 Reviewer 返回修订意见。 |
| Watcher / 传送带 | 校验 JSON、字段、枚举、编号和版本绑定；调用角色、独立运行已批准命令、保存状态，通过检查及审核后触发机械发布。 |
| Referee | 诊断异常，决定重试 Worker、补审 Reviewer、重排计划或等待真实外部条件。 |
| Guardian | 看守进程，意外退出时按原检查点与累计重启额度恢复。 |
| 执行工具 | 浏览器、测试运行器、基准程序和数据库入口，由 Worker 使用。 |
| 控制台 | 提供任务操作、状态、角色报告、执行结果和原始产物入口。 |
| 权限机制 | 按现有授权控制操作能力，保留真实拒绝或审批服务错误。 |

```mermaid
flowchart TD
    U[用户目标与授权] --> P[Reviewer 规划]
    P --> W[Watcher 校验并转交]
    W --> E[Worker 实现、测试、环境准备和取证]
    E -->|执行结果与原始证据| W
    W --> C[传送带独立命令检查]
    C -->|通过| R[Reviewer 独立审核]
    C -->|失败| E
    R -->|revise：具体执行要求| W
    R -->|accept| A[Watcher 登记并触发本地提交]
    A --> N[下一派单、排队需求或完成]
    W -->|异常记录| F[Referee 恢复决定]
    F --> W
```

## 协议与结论

所有代码任务额外采用[强制开发阶段合同](mandatory-development-sequence.md)：`design_document → scaffold → pseudocode → function_contracts → implementation → verification`。这不是新增模型角色；每份阶段派单仍沿现有 Worker、控制器检查和独立 Reviewer 链路执行。代码计划必须包含四份准备派单，各阶段显式依赖上个准备阶段；每个实现及验证派单依赖已审核的 `function_contracts`。阶段产物摘要、函数清单及输入版本由控制器保存，不能用模型自报完成替代。

完整派单新增 `development_stage` 和 `development_artifact`。准备阶段后者是唯一的 JSON 产物相对路径，并以该路径作为 file；实施和验证填写空字符串。非代码任务可在这两个新增字段填 null，保留既有文档、设计和部署流程。准备阶段失败留在原阶段；有效报告但产物不合格时重新调用可写 Worker，连续三次仍不合格转人工，不消耗或重开报告格式修正额度。准备阶段只做当前阶段的检查和审查，不要求尚未实施的业务断言通过；最终业务验收及覆盖率门保持完整。准备成果可在任务分支留存，但骨架不提前合入原分支。

协议定义在 `auto_monitor/pipeline_protocol.py`。角色返回 `version`、`action`、`task_id`、`candidate_id`、`input_revision`、`summary`、`requests`、`evidence`、`blockers`、`plan`、`retired_task_ids`、`modules`、`module_ids`、`execution_results`、`issue_resolutions` 和 `wait_condition`。没有内容的字段填空字符串或空数组。已有 v1 报告省略 `retired_task_ids` 时按空数组处理，已捕获结果仍可续接。

| 阶段 | 动作 |
| --- | --- |
| 规划 | `dispatch`、`wait` |
| Worker 执行 | `submit`、`wait` |
| Reviewer 审核 | `accept`、`revise`、`dispatch`、`wait` |
| 独立覆盖复核 | `accept`、`revise` |
| Referee 恢复 | `retry_worker`、`retry_reviewer`、`replan`、`wait` |

格式错误返回原角色，明确具体字段和正确填法；原候选、已完成操作和证据保留，不因此重启另一个 Worker。Reviewer 返回 `revise` 后，`requests` 直接进入下一轮 Worker。取证、缺依赖或临时目录准备不再要求人工先登记执行器。

Python 兼容入口首次报告后最多允许两次格式修正。第三份报告仍不合法时保存 `phase=wait`、`failed_stage`、`format_attempts` 和原始错误，返回 `action_required`；不转 Referee，重新启动不清零次数、不调用模型。人工核对后可沿既有已捕获结果恢复入口提供原阶段、原轮次的 `captured_turn`，继续执行协议、候选及输入版本校验；非法或过期结果不能重新获得模型调用机会。当前没有新增页面报告编辑入口。业务审查触发的强制自动仲裁仍按既有配置沿用 Reviewer 后端，不受普通可选 Referee 开关影响。

Worker 的 `replan` 只声明当前派单受阻并提供具体请求，不能直接启动规划。Rust 原生和 Python 兼容入口均先交 Referee，裁决为 `replan` 后才交 Reviewer；缺少 Referee 时保存等待状态，重新启动也不能直接回到 Worker。已保存且绑定有效的 Referee 结果仍可直接消费，不重复模型调用。Rust 另外限制各阶段可携带的非空输出字段：实施不能携带新派单、审核关闭或裁决内容，验收不能携带实施 claims，仲裁不能自行提交业务实现。中性空字段保留历史模板兼容。

Python 的实际接收器与生成 Schema 共用角色字段权限：`plan`、`modules`、`retired_task_ids` 仅用于规划或审核 Reviewer 的 `dispatch`；`execution_results` 仅由 Worker 和审核 Reviewer 提供；`issue_resolutions` 仅由审核 Reviewer 提供；Worker 与 Referee 不能填写非空 `module_ids`。所有必填字段及协议 v1 版本保留，历史模板的空数组继续兼容。非空越权字段按格式错误拒收，不推进派单、验收或合并。

`pipeline_protocol.schema(..., issue_ids=None)` 新增可选审计编号绑定：传入当前编号集合生成 enum，空集合禁止关闭问题。`pipeline_protocol.parse(..., module_ids=None, issue_ids=None)` 可校验当前模块与审计台账；`None` 表示该调用方没有提供编号集合，角色权限和重复模块检查仍执行。生产主流程传入审计台账，模块在规划生效后按原入口核对；合并的新报告和已保存验收报告均传入模块与审计台账。未知编号、重复模块和旧报告中的非法编号不能通过恢复绕过校验。

普通实施 Worker 的 `wait` 同样不能进入验收：已配置 Referee 时先交裁决，否则保存等待及 `resume_phase=execute`，实际恢复继续实施。共用验收入口在发布或登记之前要求当前 Worker 报告为 `submit`；历史 `wait`、`replan` 或未提交报告不能被 Reviewer 的 `accept` 补成有效提交。Referee 的实际调用次数和时间预算仍累计保留。

规划校验分别指出重复编号、已验收编号、未知引用及依赖顺序错误，并标出具体数组位置。原生角色 Schema 的简写引用只列出当前待办；新增派单使用完整字段。跨仓工作区、关联运行目录和发出方合同原样提供给角色核对，不再使用旧 Watcher 检查门禁。新协议已验收记录在控制台显示 Reviewer 接收信息，与历史回执分别展示。

插入修复或调整计划时，`plan` 省略的原有待办保留在后面，防止一项局部修复覆盖整份剩余计划。确需撤销或替换未接收派单时，由 Reviewer 在 `retired_task_ids` 明确列出编号，并在 `summary` 说明原因；不能撤销已接收成果，也不能留下指向已撤销编号的依赖。

Worker 的每项执行结果包含检查编号、实际命令、状态、退出码、stdout/stderr 路径及产物列表。程序不把执行失败改写为通过，也不根据测试断言代替 Reviewer 作出业务结论。Reviewer 必须核对原始证据后独立判断。

## 执行与隔离

验证任务的源码保持只读，Worker 在本轮 `worker-execution/<轮次>` 目录写脚本、构建产物、临时数据库及日志。原生 Worker 使用 Bubblewrap 将源码只读挂载并将该目录单独挂为可写；daemon Worker 使用独立源码副本，实际文件访问范围由 daemon 后端权限控制，副本不等同于操作系统强制隔离。既有凭据和外部操作仍受实际执行后端的权限约束。

`approved_check_commands` 同时供 Worker 准备执行证据和传送带独立运行。动态性能基准和浏览器验证仍由 Worker 使用现有工具执行；未登记为命令的观察由 Reviewer 核对原始证据，不会被描述成控制器已经执行。

## 控制器独立检查

普通 `submit` 进入 `checking`，通过才进入 `review`；合并验证的 `submit` 进入 `merge_checking`，通过才进入 `merge_review`。这两个阶段由确定性代码执行，不调用模型。真实命令失败或源码被检查修改时返回原实施阶段；同一候选、检查命令和检查类型连续失败两次先交 Referee，缺少 Referee 时保留等待。每个派单的独立检查累计失败三次保存 `controller_human` 并返回 `action_required`，重启不能增加角色调用；需求修订、换候选和合并检查不清零总数。

角色调用前先探测 Bubblewrap 是否能启动、scratch 是否可写、源码与协调器目录是否只读。同一进程只缓存成功且 Bubblewrap 文件身份未变的探测；缓存目录类型继续核对。工具缺失、沙箱无法启动和检查准备故障保存 `controller_environment` 及原阶段，不调用 Worker 返工、不扣检查失败额度。修复环境后使用原运行目录和 `--resume` 继续；环境仍异常时重启不会消耗角色调用。停止或预算中断同样不计业务检查失败。

检查范围由已批准派单明确选择：普通函数派单运行已登记的 `check_ids` 和本派单本地测试；模块派单另含该模块及依赖模块的检查。动态观察编号保留给角色核对，不会因为一个动态编号没有 shell 命令而丢弃其他已登记检查，或扩大为整套全局检查。最终验收和合并候选运行完整全局检查、相关模块和已接收本地测试。命令按登记顺序去重，保留先构建再测试的顺序。这是显式派单选择，不是自动推断任意代码的影响范围。

协调器在启动命令前落盘检查阶段，将当前源码复制到私有 `scratch/source` 并核对内容、权限和符号链接；源码原件、Git 元数据、检查日志及协调器状态只读。命令只可写本次 scratch 和运行目录的 `controller-cache` 编译缓存。Bubblewrap 不可用时保存失败，不降级为未隔离执行。沿用 `check_timeout_s`、输出、内存、文件及总运行预算，超时、输出截断和存活后台进程均不能通过。原有文件被命令修改或删除也不能通过；正常生成的新构建文件留在 scratch。

命令工作目录为私有源码副本。环境中的 `AUTO_MONITOR_EXECUTION_ROOT`、`TMPDIR` 指向 scratch，`CARGO_TARGET_DIR` 指向控制器专用缓存，`AUTO_MONITOR_SOURCE_ROOT` 指向只读原候选。自动生成的本地测试命令以结构化参数重绑 `--project`；固定检查的 `--check-source-alias` 继续设置指向副本的 `FRONTEND_ROOT`。以 `git` 开头的直接命令绑定原候选及其只读 Git 元数据；Git 环境变量只作用于该次 Git 调用，不传给整个测试进程。复合脚本需要 Git 时显式使用 `git -C "$AUTO_MONITOR_SOURCE_ROOT" ...`。未提供依赖目录或 Git 元数据的副本不保证支持原项目所有任意构建脚本，真实失败须先补齐环境或调整受控命令。

`controller_checks.implementation` 和 `controller_checks.merge` 保存真实退出码、状态、日志哈希与回执摘要。每条命令结束即保存日志、源码完整性及当前进度，原始文件位于 `controller-checks/<轮次及唯一编号>/`，旧尝试不覆盖。绑定包含任务合同、轮次、输入版本、候选、源码指纹、命令、超时及别名配置。同轮中断恢复时只复用完整绑定一致、源码未变、日志哈希核验通过的单项成功记录；日志复制到新尝试并保存 `reused_from`，继续尚未通过的检查。记录缺失、被篡改或绑定变化时重新执行；准备故障可能意味着环境已变，因此修复后重新执行整份检查清单。命令执行后、进度落盘前的进程崩溃仍可能重跑该命令，检查须可重入。已停在审核或发布的历史检查点缺少控制器回执时同样补跑，不能仅凭旧的 Reviewer accept 发布。共用验收入口及 Git 发布边界再次要求当前通过回执。

没有配置命令时，回执明确记录零条命令。这保留既有动态观察任务的兼容性，不能视为全部验收已被程序验证。回执校验依赖协调器状态的写权限隔离；它不是在任意角色仍可改写整个运行目录时的防伪签名。各后端完整工具白名单、统一 `submit_result` 和封闭状态表仍见审计未完成项。

控制台将结果标为“Worker 报告通过/失败/受阻”，与 Reviewer 的接收结论分别展示。stdout/stderr 和产物只能通过已记录的 Worker 执行目录读取；接口不接受任意本机路径或符号链接逃逸。

### Python 兼容入口的证据复用

`execution_results` 的 `fingerprints` 提供 `source`、`configuration`、`toolchain`、`environment`、`dependencies` 五类指纹。接收时保存候选、轮次和可读原始产物的哈希。缺少指纹的回执仍可作为原候选的历史记录。跨候选复用须核对来源、产物完整性和当前输入；失败、损坏或超过七天的结果不能复用。

程序另行核对当前源码、配置、工具链和环境。默认将全部源码纳入校验。可在 `quality_policy.execution_inputs` 按检查编号指定明确的文件或目录，缺少该检查的配置时使用 `quality_policy.assignment_inputs` 对应派单编号的输入范围。路径不使用通配符。Reviewer 仍须核对外部服务、数据库或远端环境相关证据。

## 检查点、发布与恢复

`protocol-pipeline.json` 保存阶段、角色输入版本、执行要求、捕获的完整角色结果和当前候选。模型调用沿用原任务的时间、调用和存储预算。已捕获结果在恢复时继续接收，不因预算或进程中断重复真实执行。

接收后先保存发布阶段，再使用原有 Git 原子发布事务。保留用户无关暂存内容、原分支和已发布提交，不推送远程。当前需求最终验收后才领取队首需求；等待项不会提前发送给当前 Worker。

暂停、停止、工作区锁、预算和输入版本检查仍属于运行控制。用户在审核期间追加要求时，旧审核不会直接发布；新输入转交 Reviewer 合并。

编译缓存默认保存在任务项目目录的 `.auto-monitor/worker-cache`；原生 Worker 的 `CARGO_TARGET_DIR` 和只读验证的可写挂载均指向此处。运行目录保存检查点、角色日志及证据索引。历史运行恢复时，在旧角色停止后迁移原缓存，保留旧路径的兼容链接和已有编译产物；已有项目缓存不会被覆盖。

Worker 执行产物另存于任务项目的 `.worker-execution/<运行编号>/<轮次>`，包括源码副本、临时数据库及原始证据。控制台运行目录只保存报告索引和角色日志，历史执行目录会在停止使用后迁移；兼容链接保留原报告绝对路径。控制台只提供报告声明过的产物读取，不允许任意文件或符号链接逃逸。执行产物不计入业务源码快照或提交。

业务发布使用派单首次执行前的 Git 树作为基线。返工、补验、暂停恢复和临时插入其他修复派单均保留该基线，最终接收时发布整份派单的累计修改；每轮源码快照只用于该轮边界核对。派单接收后移除对应基线，验证派单不发布源码。发布事件同时记录是否新建提交及实际文件列表，无代码变化时不代表产生了新业务提交。

启用 `auto_merge_main` 后，每项任务分支提交经过 `merge_execute`（Worker 检查隔离合并候选）、`merge_review`（Reviewer 判断验证）和 `merge_publish`（机械更新本地原分支）。配置字段及 CLI 参数保留原名。并行任务的目标取自 `project-workspace.json` 的 `source_ref`，从 master 创建的任务合回 master，从 main 创建的任务合回 main；没有并行任务清单的独立 CLI 运行沿用 main。Worker 的非空执行结果须全部报告通过，Reviewer 接收后才更新目标分支。源提交、目标 ref 和原版本、合并候选及证据绑定在 `main_merge`。可快进时直接使用源提交；有分叉时准备合并提交。验收登记和后续派单在合并完成后推进。原分支工作区的未提交修改及合并冲突会保留，角色处理具体缺项后续接。

合并审核发生在 ref 更新之前。首次创建目标分支时，`merge_operation=create_branch`、`target_before` 为空、合并候选等于源提交均属正常状态；Reviewer 根据指定候选及真实检查结果接收，随后程序创建分支并记录结果。补证 `revise` 留在 `merge_execute`，保留同一候选、执行目录和双方报告，复用已有检查。需要源码修复时通过 `dispatch` 交规划 Reviewer，保存修复提案。`pending_publication` 向角色提供已通过源码审核、已提交但尚待合并的派单，最终验收仍在合并完成后登记。旧运行中尚未发布的 main 合并候选恢复时，重新绑定记录的原分支；候选 commit/tree 相同的检查通过 `previous_verification` 提供给 Worker 核对复用。规划和覆盖报告错误的恢复统一通过 `replan` 返回规划 Reviewer。

合并验证 Worker 只有 `submit` 才进入 `merge_checking`，控制器检查通过才进入 `merge_review`；`wait` 保存等待及 `resume_phase=merge_execute`，`replan` 先进入 Referee。即使调用期间收到用户补充，也先裁决受阻请求；旧成果合并后，新增输入仍须单独规划和验收。Referee 的 `retry_worker`、`retry_reviewer` 回到原合并候选；当前合并 Worker 尚未 `submit` 时，不得用旧实施报告满足 `retry_reviewer`。Referee 返回 `wait` 后，恢复仍从 `recover` 继续。

合并报告与主流程都限制为首次调用后最多两次格式修正；耗尽后保持人工处理，重启不增加调用。合并重试记录的 `main_merge.format_stage` 指明原角色阶段，旧检查点可从 `resume_phase` 或当前合并阶段恢复。无法确定原阶段时保持停止，不接受 Referee 报告替代格式修正。合法的同阶段、同轮次 `captured_turn` 仍可按原协议续办；格式错误不触发业务仲裁来增加机会。

Worker 报告同时包含失败尝试和成功重试时，Reviewer 判断失败是否解决，并在 `execution_results` 中引用最终采用的通过记录。程序核对检查编号、命令、退出状态和产物引用与 Worker 报告一致，并将对应的 Worker 原记录保存为 `accepted_execution_results`；审核摘要可以另行表述，原失败及原始日志保留。没有独立产物引用的记录同时核对 stdout/stderr。缺少实际通过记录、引用不匹配或空选择均要求修正报告。恢复时，候选和输入版本仍匹配的已保存接收结论直接完成引用校验和发布。

运行目录仍超限时登记 `run_storage` 等待条件，控制台检测空间恢复后沿检查点继续。模型连接失败在原角色有限重试，超出本轮重试额度后登记自动恢复，继续原审核或规划阶段，复用已完成的 Worker 结果；服务连接失败不会额外派发 Referee。最终交付后的会话清理失败仅重试清理，恢复完成后仍显示 Reviewer 的原交付摘要。

原始日志支持带阶段和调用编号的新文件名。按轮次保存的 `*-worker-execution.json` 索引独立保留，使旧轮次从状态列表裁剪后，已声明的产物仍可核对和读取；裁剪计数随路由检查点一起保存。

### 通用交付事务约束

每轮角色空闲时自动回收旧执行目录中的 Cargo 构建缓存、Python 缓存及其他已登记临时目录。项目共享 `execution_cache` 跨轮次复用，默认在最近 24 小时使用且总量不超过 8 GiB 时保留；超出容量时优先保留最近使用的构建目录，任务完成时回收。Worker 实际调用记录 `.last-used`，状态查询不刷新缓存期限。避免每次补验都删除依赖、重新冷编译，也避免为每轮复制完整缓存。

角色输入的 `build_cache.native_target` 和 `build_cache.container_target` 提供固定 Cargo 缓存位置，源码实现、定向补验和合并验证均使用相同映射。默认分别为项目 `.auto-monitor/worker-cache/target` 与 `container-target`，宿主和容器分开。容器挂载该目录并设置 `CARGO_TARGET_DIR`；不得将轮次、候选号或临时合并目录名加入缓存路径。已有暖缓存可通过运行目录的 `build-cache-layout.json` 指定 `{"version":1,"container_target":"项目共享缓存内的绝对路径"}`，保留原目录直接复用，不复制或搬动已有产物。配置禁止外部目录、符号链接及宿主/容器缓存重叠。

Python 兼容入口的容器构建环境可将实际镜像摘要记录为 `AUTO_MONITOR_BUILD_IMAGE`。程序将该值纳入容器构建指纹，避免仅凭相同镜像标签复用先前的构建证据。

只将映射中的两个固定目录作为暖缓存保留。共享缓存下未登记的轮次目录仍按临时构建清理，明确引用的证据文件除外，避免临时目录不断累积。

交付二进制另存本轮 `execution_root` 并记录指纹，避免后续构建覆盖共享缓存文件而损坏历史证据。构建工具需要生成源码侧文件时，Worker 可在可写执行目录准备与合并树一致的隔离副本，保存绑定后执行；原合并源码和 refs 仍只读。复用已成功的构建环境，不在已知缺依赖的同一宿主环境反复执行相同失败构建。

历史回执引用整个轮次目录时，仍会深入查找可重建缓存，避免因宽泛证据引用长期保留全部编译产物；明确引用的文件、数据库证据和当前执行/审核目录继续保留。Cargo 缓存也通过 `debug/release` 下的 `deps` 与 `.fingerprint` 识别，兼容未保留 `CACHEDIR.TAG` 的历史副本。清理结果和累计释放字节记入 `runtime-cleanup.json`，角色运行期间不清理。

规划修订中的空白或局部格式报告不撤销已保存的完整草案定义；只有明确退休或计划激活才移除相应上下文。同一输入版本的覆盖提案同时提供给规划 Reviewer 与 Referee，避免角色看到不同计划而反复恢复。不同输入版本的旧草案不自动复用，未批准草案仍不授权执行。非审核角色的原生 Schema 将 `issue_resolutions` 限制为空，避免错误审计编号触发无效重试。

流水线按派单、候选和输入版本调度，不依赖项目名称、语言、框架或业务类型。源码审核接收并生成本地提交后，`pending_publication` 保存原合同、轮次、候选、源提交及 Worker/Reviewer 完整报告，直到原分支合并与验收登记完成。历史裁剪保护该轮记录；旧检查点可从原轮记录补齐事务上下文。

新增要求可以先由 Reviewer 修订后续计划，但不能把未完成交付的当前派单切换成其他源码任务，也不能隐式撤销或改写待交付合同。程序先续接原合并候选，按当前输入版本让 Worker 核对已有结果、Reviewer 独立审核，合并登记后再派发后续任务。输入更新期间返回的真实报告继续保留，不能将旧版本审核冒充新版本验收。新增要求尚未规划，或最终验收仍绑定旧输入时，交付后返回规划，不能直接结束整份任务。

合并审核明确返回源码修复 `dispatch`，或合并准备报告真实冲突时，允许 Reviewer 规划修复并交给 Worker；补证仍沿原候选继续。候选、原合同或源提交绑定不一致时保留现场，由角色处理具体差异，不替换审核结论、不直接移动目标 ref。暂停、停止、实际权限及累计预算照常生效。

### Python 兼容入口的审查仲裁配置

通过任务的 `quality_policy` 或 `auto-monitor run --quality-policy` 指定阈值。默认值如下，每项接受 1–100 的整数。

```json
{
  "review_limits": {"total": 10, "same_candidate": 3, "planning": 3}
}
```

`total` 是同一派单或规划上下文自上次仲裁以来未通过次数的上限，超过才触发这一规则。`same_candidate` 是同候选连续未通过或同一问题连续无实质进展的阈值。`planning` 是规划与覆盖审查未收敛的阈值。已开始计数的上下文保存其阈值和历史，重启继续计数，格式修正另有限制。

Reviewer 在 `progress` 中用稳定的 `issue_key` 记录同一问题。`kind` 可填 `code`、`evidence` 或 `none`，前两种须在 `evidence` 中给出实际进展依据。改写反馈不会清零同一问题的无进展计数。无实质进展时，Referee 须更换恢复路径。同一合并候选仲裁重试仍失败时，须安排有权限的实现修复或给出具体等待条件。

## 历史数据与恢复

旧执行引擎和 `--pipeline-mode=legacy` 已删除。恢复已有审核任务时，程序沿原运行目录迁到 protocol，保留原始需求、当前派单、已接受成果、历史证据、Git 记录及累计预算。历史回执仅供 Worker 和 Reviewer 核对，不再触发旧门禁或创建补验子任务。

没有独立 Reviewer 的旧任务须先配置 Reviewer，不能沿已移除的免审核流程执行。已经完成的任务保留可读状态，不自动重新运行。旧启动清单中的周期审核、停滞计数和补审参数只在读取历史清单时剔除，不再提供运行开关。
## 原生派单接收后的交接

需要在当前交付后重新审查剩余计划时，派单可设置 `after_accept: "coverage"`，Reviewer 也可在 `review` 阶段的 `accept` 报告中返回该字段。报告的非空值优先于派单默认值；省略、`null`（报告中）或 `"continue"` 保持原有下一派单执行行为。最终派单没有剩余计划时使用 `continue`。

控制器在发布前校验路由，候选检查及发布成功后，在一次检查点保存中记录当前派单接收、剩余计划提案及 `coverage` 阶段。覆盖审查沿现有 Reviewer 入口继续；中断恢复不重复已接收的 Worker，也不重置预算。提案保留未接收派单的编号、依赖、冻结需求和验收脚本。覆盖审查可接收或退回剩余计划，仍受原开发阶段和验收门禁约束。

这条交接不需要额外的执行配置审批。角色上下文的 `workflow_contract.pipeline.supported_after_accept` 给出支持值，`/planning/after-accept` 保存已发生交接的绑定与原 Reviewer 报告；该回执在接收前为空属于正常状态。

同一输入版本重新拆解剩余派单时，先核对原冻结规格和验收脚本；版本一致后直接续接 `plan_assignments`，不要求已完成的候选再次触发初始红灯。首次开发、输入变化或冻结规格变化仍执行原基线流程，历史检查结果保留。


## 任务 AI 对话

执行页面同时显示执行记录、人工问题、助手正文和实际工具步骤。任务运行或已有问题分析时仍可发送；不同任务独立处理，同一任务的新消息先落盘再依次出队。同一任务的写入保持互斥，其他任务及只读菜单继续响应。任务菜单提供运行、恢复、暂停、停止及会话管理，Ctrl+Enter 使用当前任务的运行入口。

静止且版本一致时，新消息保存 execution_mode=execute，执行器可读写当前任务工作副本、运行命令和检查。任务运行中或出队前版本改变时降为只读分析。权限仍受系统账户及外部服务控制；对话修改须经过正式流水线审核才能成为已接收交付。自动诊断、历史无执行标记的消息及会话压缩保持只读。人工 JSON 报告修正表单已移除，用户通过对话说明问题，由 AI 使用正式 report-draft、retry-report 等接口处理。

HTTP 与原生 IPC 共用 task-chat 操作。读取传 action=get，返回 revision、current_revision、session、sessions、read_only、can_continue、messages、busy、reason、report_available。revision 属于所选历史会话，current_revision 属于当前工作流；can_continue=true 时可在历史会话中续问当前问题。发送传 action=send、revision=current_revision、id、text，可附 session 及 execution_options。id 为 1–80 位 ASCII 字母数字或连字符；同版本、同 ID、同文本及同模型参数幂等返回，跨版本复用或不同内容拒绝，历史消息不改写。

消息包含 id、sequence、text、status、summary、steps、error、logs、live_output 和 activities。队列状态为 queued、analyzing、ready 或 failed；工具活动保留实际工具名、命令、输出、退出码和 in_progress、completed、failed、interrupted 或 unknown 状态。页面以纯文本显示命令和输出。错误优先采用标准输出中的结构化消息，否则使用标准错误尾部；展示内容沿既有规则脱敏、限长，完整原始日志仍落盘。queue_error 表明队列读取、出队或状态保存失败，需要核对原始文件再重试。

执行对话可以在报告 diagnosis.task_operations 中提供按序执行的任务操作，每项包含 action 和 payload，目标固定为当前任务。每项操作前再次核对原候选绑定、调用次数、完整故障版本及占用状态，复用 Session 的权限与预算校验，保存实际回执并在首次失败后停止。成功后只更新本批操作的预期版本，原请求和授权绑定保留。start/resume 须在最后，重复消息不重放。操作期间继续持有同一任务的写入占用；中断后的未知结果保留 pending 记录供核对。

请求和回执保存于 monitor-diagnoses/<故障版本>/chat/<消息编号>/ 或新会话的 chat-sessions/<会话编号>/chat/<消息编号>/，沿既有输入分析账本累计预算。action=cancel 终止当前分析并取消尚未执行的排队消息，保留问题和日志。重启后排队消息由读取入口唤醒，分析中断的消息以新 ID 重试。上下文过长沿既有会话压缩处理；仍超限时可在任务菜单新建会话，原始错误、旧历史及累计预算保留。

## 次数耗尽后的规划恢复

受控任务在 execute 或 arbitrate 阶段因当前派单次数耗尽停止时，当前候选和升级记录一致才提供已有的重新规划入口。读取 progress 的 recovery_replan_revision，再向 replan-recovery 提交 revision 和具体 request。活动任务、过期输入、过期阶段、过期派单及没有明确耗尽的记录均不能使用此入口。旧版本恢复路径继续保留。

恢复事务保存原始失败和操作审计，保留候选、已接收成果、attempts、rulings 和累计预算。同一候选重复提交相同请求会被拒绝。Reviewer 继续核对执行条件与剩余计划，原耗尽派单继续受次数限制。恢复入口保存成功后，任务尚需沿现有启动或恢复操作推进。
