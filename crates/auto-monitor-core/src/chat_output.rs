// AM-CONTRACT CHAT_STEP_COLLECT: 输入沿冻结签名，职责：按工具事件编号返回脱敏命令、名称、输出、退出状态的快照；未终结步骤在finished时标为interrupted，缺退出状态保留unknown。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT CHAT_STREAM: 输入沿冻结签名，职责：缓冲分片直到完整JSON或换行，原正文提取保持；识别Codex command/tool/MCP事件和Claude tool_use/tool_result，按id更新同一步，输出截断标注；无有效事件不改变快照，不把外部数据执行。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT LIVE_COLLECT: 沿原会话与角色输出协议提供实时助手正文，输入按签名，保留旧数据、取消、失败与预算，文件错误明确返回。验收LIVE1、LIVE2
use serde_json::Value;

#[derive(Default)]
pub(crate) struct Preview {
    pending: Vec<u8>,
    messages: Vec<(String, String)>,
    activities: Vec<Value>,
}

impl Preview {
    pub fn activities(&self, finished: bool) -> Vec<Value> {
        self.activities.iter().cloned().map(|mut row| {
            if finished && row["status"] == "in_progress" { row["status"] = "interrupted".into(); }
            row
        }).collect()
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Option<String> {
        self.pending.extend_from_slice(bytes);
        let end = self
            .pending
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map(|end| end + 1)
            .or_else(|| {
                serde_json::from_slice::<Value>(&self.pending)
                    .ok()
                    .map(|_| self.pending.len())
            })?;
        let tail = self.pending.split_off(end);
        let complete = std::mem::replace(&mut self.pending, tail);
        let mut changed = false;
        for line in complete.split(|byte| *byte == b'\n') {
            let Ok(value) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            let mut tools = Vec::new();
            if ["command_execution", "tool_call", "mcp_tool_call"].iter().any(|kind| value["item"]["type"] == *kind) {
                tools.push(value["item"].clone());
            }
            for part in value["message"]["content"].as_array().into_iter().flatten() {
                if part["type"] == "tool_use" {
                    tools.push(serde_json::json!({"id":part["id"],"tool":part["name"],"command":part["input"],"status":"in_progress"}));
                } else if part["type"] == "tool_result" {
                    tools.push(serde_json::json!({"id":part["tool_use_id"],"aggregated_output":part["content"],"status":if part["is_error"] == true {"failed"} else {"completed"}}));
                }
            }
            for tool in tools {
                let Some(id) = tool["id"].as_str().filter(|id| !id.is_empty()) else { continue; };
                let index = self.activities.iter().position(|row| row["id"] == id).unwrap_or_else(|| {
                    self.activities.push(serde_json::json!({"id":id,"tool":"Tool","command":"","output":"","exit_code":null,"status":"in_progress"}));
                    self.activities.len()-1
                });
                let row = &mut self.activities[index];
                for (target, keys) in [("tool", vec!["tool", "name"]), ("command", vec!["command", "arguments"]), ("output", vec!["aggregated_output", "output", "result", "error"])] {
                    if let Some(value) = keys.iter().find_map(|key| tool.get(*key).filter(|value| !value.is_null())) {
                        let text = value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string());
                        let text = crate::diagnostic_redaction::redact(&text);
                        row[target] = text.chars().take(8192).collect::<String>().into();
                        if text.chars().count() > 8192 { row[target] = format!("{}…（完整输出见原始日志）", row[target].as_str().unwrap()).into(); }
                    }
                }
                if tool["type"] == "command_execution" { row["tool"] = "Shell".into(); }
                if !tool["exit_code"].is_null() { row["exit_code"] = tool["exit_code"].clone(); }
                row["status"] = if tool["status"] == "failed" || !tool["error"].is_null() && tool["error"] != false || tool["exit_code"].as_i64().is_some_and(|code| code != 0) {
                    "failed"
                } else if tool["status"] == "completed" || value["type"] == "item.completed" {
                    if tool["type"] == "command_execution" && tool["exit_code"].is_null() { "unknown" } else { "completed" }
                } else { "in_progress" }.into();
            }
            let (id, text) = if value["item"]["type"] == "agent_message" {
                (
                    value["item"]["id"].as_str().unwrap_or("answer").to_owned(),
                    value["item"]["text"].as_str().unwrap_or("").to_owned(),
                )
            } else if value["type"] == "content_block_delta"
                && value["delta"]["type"] == "text_delta"
            {
                let id = format!("delta-{}", value["index"]);
                let previous = self
                    .messages
                    .iter()
                    .find(|row| row.0 == id)
                    .map(|row| row.1.as_str())
                    .unwrap_or("");
                (
                    id,
                    format!(
                        "{previous}{}",
                        value["delta"]["text"].as_str().unwrap_or("")
                    ),
                )
            } else if value["type"] == "assistant" {
                let text = value["message"]["content"]
                    .as_array()
                    .map(|parts| {
                        parts
                            .iter()
                            .filter(|part| part["type"] == "text")
                            .filter_map(|part| part["text"].as_str())
                            .collect::<String>()
                    })
                    .unwrap_or_default();
                (
                    value["message"]["id"]
                        .as_str()
                        .unwrap_or("answer")
                        .to_owned(),
                    text,
                )
            } else if value["summary"].is_string() && value["action"].is_string() {
                (
                    "report".into(),
                    value["summary"].as_str().unwrap().to_owned(),
                )
            } else {
                continue;
            };
            let text = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|report| report["summary"].as_str().map(str::to_owned))
                .unwrap_or(text);
            if text.trim().is_empty() {
                continue;
            }
            if let Some(row) = self.messages.iter_mut().find(|row| row.0 == id) {
                if row.1 == text {
                    continue;
                }
                row.1 = text;
            } else {
                self.messages.push((id, text));
            }
            changed = true;
        }
        changed.then(|| {
            crate::diagnostic_redaction::redact(
                &self
                    .messages
                    .iter()
                    .map(|row| row.1.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tool_steps_keep_real_status_output_and_partial_events() {
        let mut p = Preview::default();
        assert!(p.feed(br#"{"type":"item.started","item":{"id":"shell","type":"command_execution","command":"echo hi","status":"in_progress"}}"#).is_none());
        assert_eq!(p.activities(false)[0]["status"], "in_progress");
        p.feed(br#"{"type":"item.completed","item":{"id":"shell","type":"command_execution","command":"echo hi","exit_code":2,"aggregated_output":"Bearer fake-token","status":"completed"}}"#);
        assert_eq!(p.activities(false)[0]["status"], "failed");
        assert_eq!(p.activities(false)[0]["output"], "Bearer [REDACTED]");
        p.feed(br#"{"type":"item.started","item":{"id":"tool","type":"tool_call","tool":"exec"}}"#);
        assert_eq!(p.activities(true)[1]["status"], "interrupted");
        p.feed(br#"{"type":"item.completed","item":{"id":"tool","type":"tool_call","tool":"exec"}}"#);
        assert_eq!(p.activities(false)[1]["status"], "completed");
        p.feed(br#"{"type":"item.completed","item":{"id":"unknown","type":"command_execution","command":"check"}}"#);
        assert_eq!(p.activities(true)[2]["status"], "unknown");
        p.feed(br#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"claude","name":"Read","input":{"file":"a.txt"}}]}}"#);
        p.feed(br#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"claude","content":"read failed","is_error":true}]}}"#);
        assert_eq!(p.activities(false)[3]["status"], "failed");
        assert_eq!(p.activities(false)[3]["tool"], "Read");
        assert_eq!(p.activities(false)[3]["output"], "read failed");
        let event = serde_json::json!({"item":{"id":"large","type":"mcp_tool_call","arguments":{"input":"x".repeat(9000)},"result":"x".repeat(9000),"status":"completed"}});
        p.feed(event.to_string().as_bytes());
        assert!(p.activities(false)[4]["output"].as_str().unwrap().contains("完整输出"));
        p.feed(br#"{"item":{"type":"tool_call"}}"#);
        assert_eq!(p.activities(false).len(), 5);
    }

    #[test]
    fn collects_only_assistant_text_and_replaces_snapshots() {
        let mut preview = Preview::default();
        assert_eq!(preview.feed(b"{\"type\":\"item.updated\",\"item\":{\"id\":\"a\",\"type\":\"agent_message\",\"text\":\"fir"), None);
        assert_eq!(preview.feed(b"st\"}}\n").as_deref(), Some("first"));
        assert_eq!(
            preview
                .feed(b"{\"item\":{\"id\":\"a\",\"type\":\"agent_message\",\"text\":\"first\"}}\n"),
            None
        );
        assert_eq!(
            preview.feed(b"bad\n{\"item\":{\"type\":\"command_execution\",\"text\":\"secret\"}}\n"),
            None
        );
        assert_eq!(
            preview
                .feed(b"{\"item\":{\"id\":\"a\",\"type\":\"agent_message\",\"text\":\"second\"}}\n")
                .as_deref(),
            Some("second")
        );
        assert_eq!(
            preview
                .feed(b"{\"summary\":\"report\",\"action\":\"dispatch\"}\n")
                .as_deref(),
            Some("second\n\nreport")
        );
        let mut delta = Preview::default();
        assert_eq!(delta.feed(b"{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"hello\"}}\n").as_deref(), Some("hello"));
        assert_eq!(delta.feed(b"{\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\" world\"}}\n").as_deref(), Some("hello world"));
        let mut claude = Preview::default();
        assert_eq!(claude.feed(b"{\"type\":\"assistant\",\"message\":{\"id\":\"m\",\"content\":[{\"type\":\"text\",\"text\":\"Bearer fake-token\"},{\"type\":\"tool_use\",\"text\":\"hidden\"}]}}\n").as_deref(), Some("Bearer [REDACTED]"));
        assert_eq!(claude.feed(b"{\"type\":\"assistant\"}"), None);
        assert_eq!(Preview::default().feed(b"{\"item\":{\"type\":\"agent_message\",\"text\":\"{\\\"summary\\\":\\\"decoded\\\"}\"}}\n").as_deref(), Some("decoded"));
    }
}
