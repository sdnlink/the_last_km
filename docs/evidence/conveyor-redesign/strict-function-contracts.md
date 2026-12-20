# 严格消息链函数契约

源码 `conveyor_rules.rs` 的紧邻文件头注释对应 `STRICT1` 至 `STRICT3`。`owner` 和 `route` 都是只读查表。`schema` 和 `validate` 不读取工作区或日志。`escalation` 由发送端适配层调用，不写检查点和候选。

提示数据边界使用原有 `prompt(context, report)` 和 `_prompt(host, state, stage)` 签名。准备阶段确定现有可信提示保持不变，外部上下文 JSON 独立落在 `<data>`。适配器需要更新其中字段时，先解码 JSON，再按相同规则重新编码。验收核对闭合标签无法出现在数据内容中，并保持原先的 JSON 语义。
