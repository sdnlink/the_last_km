# 角色职责流水线

本文的 Worker 执行检查及 `protocol-pipeline.json` 描述对应 Python 兼容入口。Rust 原生的冻结契约流程由控制器独立执行客观检查，使用 `state.json` 与 routing journal；两套入口的强制能力尚未完全一致。按传送带原则发现的缺口、此次加固和未完成项见[传送带强制约束审计](conveyor-enforcement-audit.md)。不能将本文的角色提示约定视为所有后端均已实现的工具权限边界。

所有新任务及可迁移的历史审核任务统一使用 `pipeline_mode=protocol`。Watcher 仅做格式化协议校验、消息路由、检查点与运行控制；具体执行交给 Worker，验收判断交给 Reviewer。

| 角色 | 工作 |
| --- | --- |
| Worker | 实现、修复、全部构建和测试、环境准备、性能采样、浏览器及其他现场取证；返回原始输出和结构化执行结果。 |
| Reviewer | 定义需求、计划和验收；独立审查代码及实际证据；接收交付或向 Worker 提出具体要求。 |
| 独立覆盖 Reviewer | 按需复核计划与用户要求的覆盖，向规划 Reviewer 返回修订意见。 |
| Watcher | 校验 JSON、字段、枚举、编号和版本绑定；调用角色、转交结论、保存状态，按接收结论触发机械发布。 |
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
    W --> R[Reviewer 独立审核]
    R -->|revise：具体执行要求| W
    R -->|accept| A[Watcher 登记并触发本地提交]
    A --> N[下一派单、排队需求或完成]
    W -->|异常记录| F[Referee 恢复决定]
    F --> W
```

## 协议与结论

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

`approved_check_commands` 是交给 Worker 的检查清单，Watcher 不执行其中的 shell 命令。动态性能基准和浏览器验证也由 Worker 自己使用现有工具执行。Reviewer 只读查看这些结果，Referee 不代跑测试。

控制台将结果标为“Worker 报告通过/失败/受阻”，与 Reviewer 的接收结论分别展示。stdout/stderr 和产物只能通过已记录的 Worker 执行目录读取；接口不接受任意本机路径或符号链接逃逸。

## 检查点、发布与恢复

`protocol-pipeline.json` 保存阶段、角色输入版本、执行要求、捕获的完整角色结果和当前候选。模型调用沿用原任务的时间、调用和存储预算。已捕获结果在恢复时继续接收，不因预算或进程中断重复真实执行。

接收后先保存发布阶段，再使用原有 Git 原子发布事务。保留用户无关暂存内容、原分支和已发布提交，不推送远程。当前需求最终验收后才领取队首需求；等待项不会提前发送给当前 Worker。

暂停、停止、工作区锁、预算和输入版本检查仍属于运行控制。用户在审核期间追加要求时，旧审核不会直接发布；新输入转交 Reviewer 合并。

编译缓存默认保存在任务项目目录的 `.auto-monitor/worker-cache`；原生 Worker 的 `CARGO_TARGET_DIR` 和只读验证的可写挂载均指向此处。运行目录保存检查点、角色日志及证据索引。历史运行恢复时，在旧角色停止后迁移原缓存，保留旧路径的兼容链接和已有编译产物；已有项目缓存不会被覆盖。

Worker 执行产物另存于任务项目的 `.worker-execution/<运行编号>/<轮次>`，包括源码副本、临时数据库及原始证据。控制台运行目录只保存报告索引和角色日志，历史执行目录会在停止使用后迁移；兼容链接保留原报告绝对路径。控制台只提供报告声明过的产物读取，不允许任意文件或符号链接逃逸。执行产物不计入业务源码快照或提交。

业务发布使用派单首次执行前的 Git 树作为基线。返工、补验、暂停恢复和临时插入其他修复派单均保留该基线，最终接收时发布整份派单的累计修改；每轮源码快照只用于该轮边界核对。派单接收后移除对应基线，验证派单不发布源码。发布事件同时记录是否新建提交及实际文件列表，无代码变化时不代表产生了新业务提交。

启用 `auto_merge_main` 后，每项任务分支提交经过 `merge_execute`（Worker 检查隔离合并候选）、`merge_review`（Reviewer 判断验证）和 `merge_publish`（机械更新本地原分支）。配置字段及 CLI 参数保留原名。并行任务的目标取自 `project-workspace.json` 的 `source_ref`，从 master 创建的任务合回 master，从 main 创建的任务合回 main；没有并行任务清单的独立 CLI 运行沿用 main。Worker 的非空执行结果须全部报告通过，Reviewer 接收后才更新目标分支。源提交、目标 ref 和原版本、合并候选及证据绑定在 `main_merge`。可快进时直接使用源提交；有分叉时准备合并提交。验收登记和后续派单在合并完成后推进。原分支工作区的未提交修改及合并冲突会保留，角色处理具体缺项后续接。

合并审核发生在 ref 更新之前。首次创建目标分支时，`merge_operation=create_branch`、`target_before` 为空、合并候选等于源提交均属正常状态；Reviewer 根据指定候选及真实检查结果接收，随后程序创建分支并记录结果。补证 `revise` 留在 `merge_execute`，保留同一候选、执行目录和双方报告，复用已有检查。需要源码修复时通过 `dispatch` 交规划 Reviewer，保存修复提案。`pending_publication` 向角色提供已通过源码审核、已提交但尚待合并的派单，最终验收仍在合并完成后登记。旧运行中尚未发布的 main 合并候选恢复时，重新绑定记录的原分支；候选 commit/tree 相同的检查通过 `previous_verification` 提供给 Worker 核对复用。规划和覆盖报告错误的恢复统一通过 `replan` 返回规划 Reviewer。

合并验证 Worker 只有 `submit` 才进入 `merge_review`；`wait` 保存等待及 `resume_phase=merge_execute`，`replan` 先进入 Referee。即使调用期间收到用户补充，也先裁决受阻请求；旧成果合并后，新增输入仍须单独规划和验收。Referee 的 `retry_worker`、`retry_reviewer` 回到原合并候选；当前合并 Worker 尚未 `submit` 时，不得用旧实施报告满足 `retry_reviewer`。Referee 返回 `wait` 后，恢复仍从 `recover` 继续。

合并报告与主流程都限制为首次调用后最多两次格式修正；耗尽后保持人工处理，重启不增加调用。合并重试记录的 `main_merge.format_stage` 指明原角色阶段，旧检查点可从 `resume_phase` 或当前合并阶段恢复。无法确定原阶段时保持停止，不接受 Referee 报告替代格式修正。合法的同阶段、同轮次 `captured_turn` 仍可按原协议续办；格式错误不触发业务仲裁来增加机会。

Worker 报告同时包含失败尝试和成功重试时，Reviewer 判断失败是否解决，并在 `execution_results` 中引用最终采用的通过记录。程序核对检查编号、命令、退出状态和产物引用与 Worker 报告一致，并将对应的 Worker 原记录保存为 `accepted_execution_results`；审核摘要可以另行表述，原失败及原始日志保留。没有独立产物引用的记录同时核对 stdout/stderr。缺少实际通过记录、引用不匹配或空选择均要求修正报告。恢复时，候选和输入版本仍匹配的已保存接收结论直接完成引用校验和发布。

运行目录仍超限时登记 `run_storage` 等待条件，控制台检测空间恢复后沿检查点继续。模型连接失败在原角色有限重试，超出本轮重试额度后登记自动恢复，继续原审核或规划阶段，复用已完成的 Worker 结果；服务连接失败不会额外派发 Referee。最终交付后的会话清理失败仅重试清理，恢复完成后仍显示 Reviewer 的原交付摘要。

原始日志支持带阶段和调用编号的新文件名。按轮次保存的 `*-worker-execution.json` 索引独立保留，使旧轮次从状态列表裁剪后，已声明的产物仍可核对和读取；裁剪计数随路由检查点一起保存。

### 通用交付事务约束

每轮角色空闲时自动回收旧执行目录中的 Cargo 构建缓存、Python 缓存及其他已登记临时目录。项目共享 `execution_cache` 跨轮次复用，默认在最近 24 小时使用且总量不超过 8 GiB 时保留；超出容量时优先保留最近使用的构建目录，任务完成时回收。Worker 实际调用记录 `.last-used`，状态查询不刷新缓存期限。避免每次补验都删除依赖、重新冷编译，也避免为每轮复制完整缓存。

角色输入的 `build_cache.native_target` 和 `build_cache.container_target` 提供固定 Cargo 缓存位置，源码实现、定向补验和合并验证均使用相同映射。默认分别为项目 `.auto-monitor/worker-cache/target` 与 `container-target`，宿主和容器分开。容器挂载该目录并设置 `CARGO_TARGET_DIR`；不得将轮次、候选号或临时合并目录名加入缓存路径。已有暖缓存可通过运行目录的 `build-cache-layout.json` 指定 `{"version":1,"container_target":"项目共享缓存内的绝对路径"}`，保留原目录直接复用，不复制或搬动已有产物。配置禁止外部目录、符号链接及宿主/容器缓存重叠。

只将映射中的两个固定目录作为暖缓存保留。共享缓存下未登记的轮次目录仍按临时构建清理，明确引用的证据文件除外，避免临时目录不断累积。

交付二进制另存本轮 `execution_root` 并记录指纹，避免后续构建覆盖共享缓存文件而损坏历史证据。构建工具需要生成源码侧文件时，Worker 可在可写执行目录准备与合并树一致的隔离副本，保存绑定后执行；原合并源码和 refs 仍只读。复用已成功的构建环境，不在已知缺依赖的同一宿主环境反复执行相同失败构建。

历史回执引用整个轮次目录时，仍会深入查找可重建缓存，避免因宽泛证据引用长期保留全部编译产物；明确引用的文件、数据库证据和当前执行/审核目录继续保留。Cargo 缓存也通过 `debug/release` 下的 `deps` 与 `.fingerprint` 识别，兼容未保留 `CACHEDIR.TAG` 的历史副本。清理结果和累计释放字节记入 `runtime-cleanup.json`，角色运行期间不清理。

规划修订中的空白或局部格式报告不撤销已保存的完整草案定义；只有明确退休或计划激活才移除相应上下文。同一输入版本的覆盖提案同时提供给规划 Reviewer 与 Referee，避免角色看到不同计划而反复恢复。不同输入版本的旧草案不自动复用，未批准草案仍不授权执行。非审核角色的原生 Schema 将 `issue_resolutions` 限制为空，避免错误审计编号触发无效重试。

流水线按派单、候选和输入版本调度，不依赖项目名称、语言、框架或业务类型。源码审核接收并生成本地提交后，`pending_publication` 保存原合同、轮次、候选、源提交及 Worker/Reviewer 完整报告，直到原分支合并与验收登记完成。历史裁剪保护该轮记录；旧检查点可从原轮记录补齐事务上下文。

新增要求可以先由 Reviewer 修订后续计划，但不能把未完成交付的当前派单切换成其他源码任务，也不能隐式撤销或改写待交付合同。程序先续接原合并候选，按当前输入版本让 Worker 核对已有结果、Reviewer 独立审核，合并登记后再派发后续任务。输入更新期间返回的真实报告继续保留，不能将旧版本审核冒充新版本验收。新增要求尚未规划，或最终验收仍绑定旧输入时，交付后返回规划，不能直接结束整份任务。

合并审核明确返回源码修复 `dispatch`，或合并准备报告真实冲突时，允许 Reviewer 规划修复并交给 Worker；补证仍沿原候选继续。候选、原合同或源提交绑定不一致时保留现场，由角色处理具体差异，不替换审核结论、不直接移动目标 ref。暂停、停止、实际权限及累计预算照常生效。

## 历史数据与恢复

旧执行引擎和 `--pipeline-mode=legacy` 已删除。恢复已有审核任务时，程序沿原运行目录迁到 protocol，保留原始需求、当前派单、已接受成果、历史证据、Git 记录及累计预算。历史回执仅供 Worker 和 Reviewer 核对，不再触发旧门禁或创建补验子任务。

没有独立 Reviewer 的旧任务须先配置 Reviewer，不能沿已移除的免审核流程执行。已经完成的任务保留可读状态，不自动重新运行。旧启动清单中的周期审核、停滞计数和补审参数只在读取历史清单时剔除，不再提供运行开关。
