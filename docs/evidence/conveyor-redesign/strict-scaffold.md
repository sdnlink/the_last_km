# 严格消息链框架

| 函数 | 验收 |
| --- | --- |
| `conveyor_rules::owner(Stage) -> Option<Role>` | STRICT1 |
| `conveyor_rules::route(Stage, Role, Verdict) -> Option<Stage>` | STRICT1 |
| `conveyor_rules::schema(&Value) -> Result<(), String>` | STRICT1、STRICT3 |
| `conveyor_rules::validate(&Value, &Value, &str) -> Result<(), String>` | STRICT1 |
| `conveyor_rules::escalation(&Status, &Message) -> Option<&'static str>` | STRICT2 |

沿用 `conveyor::message`、`conveyor::ready`、`conveyor::apply` 和日志的 `append` / `replay` 入口。
