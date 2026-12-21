# Referee 恢复路径

Referee 是可选的只读异常诊断角色。当前协议只接受 retry_worker、retry_reviewer、replan 和 wait。输入包含原始需求、当前派单、候选版本、失败阶段、原始错误及已保存报告。

retry_reviewer 需要同一派单和轮次的 Worker 报告；没有当前派单或规划失败时使用 replan。实现、环境准备、测试及补证要求通过 requests 转给 Worker。wait 必须说明可检测的外部条件。

Watcher 只校验格式与版本并转交结论。同一恢复上下文受有限重试及累计预算约束，历史报告不会授予新权限，也不会将未执行的检查写成通过。完整字段见 [协议](protocol-pipeline.md)。

原生任务的 Referee 可在 `workflow_contract.pipeline.approved_configuration` 读取当前派单引用的已批准原始检查。若控制器请求限次裁决，`implementation_attempt_limit` 给出已用次数及是否可通过裁决准许最后一次实施。Referee 核对前提后用 `retry_worker` 和具体指令交回 Worker，或用 `wait` 保存明确的外部等待条件。恢复已保存的等待时继续同一裁决，累计次数和原始报告保留。

## Reviewer 接收后缺少发布证据

原生流水线会保存 Reviewer 的接收报告以及 `/publication/check-gate` 门禁记录。原始日志、配置要求的证据文件或候选树绑定缺失时，Worker 获得一次只读补证机会，在原候选上重跑检查并把回执写入本轮执行目录。补证提交会沿原流程复验。证据仍不满足发布条件时，由 Referee 提出新的取证方案或等待条件。未配置 Referee 时，用户可在原任务补充具体取证要求，或配置 Referee 后恢复。

## 从异常仲裁回到需求规划

Referee 的 `replan` 必须在 `requests` 写出具体的派单变更和独立验证要求。空 `plan` 可以出现在 Referee 的路由报告中。空 `requests` 会被判为无效。切换角色配置只会使 `configuration_changed` 重新探测，并沿等待记录的原阶段续跑。

同一候选和证据下，调序、重复条目或空白变化视为同一组 `requests`。不同的具体要求可以在原恢复额度内继续规划。无效路由由原角色修正。重启时，同一份已保存报告复用其已记账的恢复额度。受控任务的新方案改变了当前派单或冻结验收版本时，方案确认后可追加一次实施尝试，累计用量继续计入原任务。

原生任务在异常仲裁或仲裁等待时，任务工具栏提供「重新规划并继续」。把异常报告中的具体要求填入该操作，例如「保留已验收模块。按只读需求范围重新安排需求整理和报告纠正，列出目标文件、允许范围与独立只读复核步骤」。Auto Monitor 保存请求、失败阶段和候选绑定，再从同一任务的 `plan` 启动 Reviewer。已保存的验收、累计用量及原始日志随任务保留。

Reviewer 在受控流水线的 `plan` 阶段提交 `spec`。冻结后由 Worker 在 `plan_assignments` 提交完整派单，再由 Reviewer 做覆盖审查。操作记录中的 `phase: plan` 表示恢复路由成功。查看新一轮 Reviewer 的实际调用、后续派单、方案确认状态和独立验收回执，确认任务推进到哪一步。

`POST /api/tasks/<任务编号>/replan-recovery` 接收 `revision` 和非空 `request`。版本取自任务列表的 `workflow.recovery_replan_revision`。该操作保存路由，桌面和 Web 随后通过恢复操作启动任务。原生 CLI 可使用 [CLI 参数参考](cli-reference.md#原生任务的异常仲裁恢复)。
