// AM-CONTRACT LIVE_COLLECT: 沿原会话与角色输出协议提供实时助手正文，输入按签名，保留旧数据、取消、失败与预算，文件错误明确返回。验收LIVE1、LIVE2
use serde_json::Value;

#[derive(Default)]
pub(crate) struct Preview {
    pending: Vec<u8>,
    messages: Vec<(String, String)>,
}

impl Preview {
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
