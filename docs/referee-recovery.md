# Referee 恢复路径

Referee 是可选的只读异常诊断角色。当前协议只接受 retry_worker、retry_reviewer、replan 和 wait。输入包含原始需求、当前派单、候选版本、失败阶段、原始错误及已保存报告。

retry_reviewer 需要同一派单和轮次的 Worker 报告；没有当前派单或规划失败时使用 replan。实现、环境准备、测试及补证要求通过 requests 转给 Worker。wait 必须说明可检测的外部条件。

Watcher 只校验格式与版本并转交结论。同一恢复上下文受有限重试及累计预算约束，历史报告不会授予新权限，也不会将未执行的检查写成通过。完整字段见 [协议](protocol-pipeline.md)。
