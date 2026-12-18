# T-3 恢复后派单拆解阻塞核对

现场：`~/.local/share/auto-monitor/native/native-runs/task-3/`，只读检查，没有再次恢复、模型调用或修改运行记录。候选、输入、源码报告及检查点摘要见 receipt.json。

## 当前状态

- 任务 Failed，控制器阶段 `plan_assignments`，89 次角色调用，最近报告为 `turns/000089/report.json`，角色为 Worker。T-1、T-2 已接收，T-3 尚未接收。
- 000086 保存的需求基线 `passed=true`，当前候选和输入绑定一致。A-10 实际退出0，stdout摘要核对一致；A-11等新增业务预期红灯不等于App验收通过。原来A-10要求重复红灯的问题已越过。
- 000087–000089 三份拆解计划均被开发阶段字段门禁拒绝，尚未交 Reviewer coverage 审核、未进入 T-3 执行。
- 没有保存新的 T-3 `after_accept=coverage`，也没有 `/contract/execution-configuration` 批准回执；报告中的提案不等于控制器配置已生效。000054、000058原报告仍保留。

## 拒收原因

`development_sequence.rs::fields` 要求准备阶段 `file==development_artifact`、产物为JSON、`delivery_scope=function`、`test_files=[]`。000089 的 T-3、T-8、T-9、T-10 均为 `delivery_scope=module`。000088 清空测试范围，000089把目录改为文件，但均未修正范围字段。

现有错误将四项约束合成一句「准备派单须使用当前 JSON 产物和 function 范围，不能修改验收测试」，没有指出任务和失效字段，角色连续修错位置。提供给角色的共享开发阶段合同也未明确准备派单必须使用 function 范围、实施和验证必须填空字符串产物。

按现有校验规则静态核对，000089还有后续必然拒收项（没有提交修正报告或模拟通过）：

- T-4、T-5、T-6、T-7 缺失 `development_artifact` 字段；门禁要求显式空字符串。
- T-5、T-7 未直接依赖 `function_contracts` 派单 T-10；仅传递依赖不满足当前门禁。

当前冻结 R11 已要求四阶段JSON准备和A-21，提案将T-3改为新增设计JSON并增加T-8–T-10；这与最初仅沿旧文档和A-10完成T-3接收的恢复目标并不相同。不能直接重放000058接收或把旧候选算作新阶段已通过。需要核对冻结需求变更确认记录和原恢复范围，再由独立Reviewer决定合法续办方案。

## 责任与等待条件

责任接收方：Auto Monitor 控制器/开发阶段协议维护方。需将字段约束准确提供给角色，给出任务编号、字段、期望值与实际值，核对已保存报告的受控修正续办路径，并使Reviewer在执行前核对本次冻结范围与T-3接收/coverage路由。不能通过放宽阶段门或自动把module改为function来冒充审核。

一次性规格重规划授权已实际使用；依据用户「仅一次改变流转依据的恢复」约束，本次保持停止，明确等待配置/协议修订。未发起第二次重规划、普通启动、review/integrate/verify重试；未改变预算、失败记录、候选或Git引用。此诊断不是接收回执，也未宣称上述维护修复已经执行。
