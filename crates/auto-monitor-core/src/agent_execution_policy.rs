//! Configurable role execution bounds and a bounded observer of CLI transport retries.
use super::*;
impl AgentTask {
    pub fn validate_execution_policy(&self) -> Result<(), String> {
        if self.turn_timeout_seconds > 604800
            || self.idle_timeout_seconds > 604800
            || self.network_retry_seconds > 86400
            || self.retry_delay_seconds > 60
            || !(1024..=64 * 1024 * 1024).contains(&self.max_output_bytes)
        {
            return Err("单轮和空闲时限须为 0–604800 秒，网络重试时限为 0–86400 秒，重试间隔为 0–60 秒，输出上限为 1024–67108864 字节".into());
        }
        Ok(())
    }
    pub(crate) fn execution_policy(&self) -> Value {
        json!({"turn_timeout_seconds":self.turn_timeout_seconds,"idle_timeout_seconds":self.idle_timeout_seconds,"network_retry_seconds":self.network_retry_seconds,"retry_delay_seconds":self.retry_delay_seconds,"max_output_bytes":self.max_output_bytes})
    }
    pub(crate) fn turn_seconds(&self, remaining: f64) -> f64 {
        if self.turn_timeout_seconds == 0 {
            remaining
        } else {
            remaining.min(self.turn_timeout_seconds as f64)
        }
    }
}
#[derive(Default)]
pub(super) struct RetryWatch {
    buffers: [Vec<u8>; 2],
    since: Option<Instant>,
    transient: bool,
    authentication: bool,
    pub(super) provider_quota: bool,
    pub(super) codex_readonly_startup: bool,
}
impl RetryWatch {
    pub fn feed(&mut self, stdout: bool, bytes: &[u8]) {
        let index = usize::from(!stdout);
        for byte in bytes {
            if *byte == b'\n' {
                let line = std::mem::take(&mut self.buffers[index]);
                self.line(stdout, &String::from_utf8_lossy(&line));
            } else if self.buffers[index].len() < 16384 {
                self.buffers[index].push(*byte);
            }
        }
    }
    // AM-CONTRACT CSR-01: 识别 stderr 中 Codex 本地状态初始化的只读错误。
    fn line(&mut self, stdout: bool, line: &str) {
        let lower = line.trim().to_ascii_lowercase();
        if !stdout
            && lower.starts_with("error: failed to initialize in-process app-server client:")
            && lower.contains("read-only file system")
        {
            self.codex_readonly_startup = true;
        }
        let event = serde_json::from_str::<Value>(line).ok();
        let kind = event
            .as_ref()
            .and_then(|v| v["type"].as_str())
            .unwrap_or("");
        let error = ["error", "turn.failed"].contains(&kind)
            || event.as_ref().is_some_and(|v| v["item"]["type"] == "error");
        let announced = ["reconnecting", "retrying", "retry attempt", "stream error"]
            .iter()
            .any(|prefix| lower.starts_with(prefix));
        let error_line = error || announced || lower.starts_with("error:");
        // AM-CONTRACT PQ-01: 服务端额度错误由环境恢复处理，保留原阶段与业务预算。
        if error_line
            && ["daily usage limit exceeded", "insufficient_quota", "exceeded your current quota", "credit balance is too low"]
                .iter()
                .any(|text| lower.contains(text))
        {
            self.provider_quota = true;
            self.transient = false;
            self.since = None;
            return;
        }
        if error_line
            && [
                "unauthorized",
                "forbidden",
                "invalid api key",
                "invalid_api_key",
                "authentication",
                "401",
                "403",
            ]
            .iter()
            .any(|text| lower.contains(text))
        {
            self.authentication = true;
            self.transient = false;
            self.since = None;
            return;
        }
        let retry = announced
            || error_line
                && [
                    "connection reset",
                    "connection refused",
                    "connection closed",
                    "upstream",
                    "502",
                    "503",
                    "504",
                    "429",
                    "retry",
                    "reconnecting",
                    "stream disconnected",
                    "error sending request",
                    "idle timeout waiting for sse",
                ]
                .iter()
                .any(|text| lower.contains(text));
        if retry && !self.authentication {
            self.transient = true;
            if self.since.is_none() {
                self.since = Some(Instant::now());
            }
        } else if stdout
            && !lower.is_empty()
            && !error
            && !["turn.started", "thread.started"].contains(&kind)
        {
            self.since = None;
            self.transient = false;
        }
    }
    pub fn finish(&mut self) {
        for index in 0..2 {
            let bytes = std::mem::take(&mut self.buffers[index]);
            if !bytes.is_empty() {
                self.line(index == 0, &String::from_utf8_lossy(&bytes));
            }
        }
    }
    pub fn exhausted(&self, seconds: u64) -> bool {
        seconds > 0
            && self
                .since
                .is_some_and(|started| started.elapsed() >= Duration::from_secs(seconds))
    }
    pub fn retryable(&self) -> bool {
        !self.authentication && !self.provider_quota && self.transient
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quota_errors_require_error_events_and_do_not_retry_as_network_failures() {
        for message in [
            "unexpected status 403 Forbidden: daily usage limit exceeded",
            "insufficient_quota",
            "You exceeded your current quota",
            "Your credit balance is too low",
        ] {
            let mut watch = RetryWatch::default();
            watch.feed(true, json!({"type":"item.completed","item":{"type":"agent_message","text":message}}).to_string().as_bytes());
            watch.feed(true, b"\n");
            assert!(!watch.provider_quota);
            watch.feed(true, json!({"type":"turn.failed","error":{"message":message}}).to_string().as_bytes());
            watch.finish();
            assert!(watch.provider_quota);
            watch.feed(false, b"Reconnecting: upstream 503\n");
            assert!(!watch.retryable());
        }
    }
    #[test]
    fn chunked_errors_stderr_and_start_events_do_not_hide_retry_exhaustion() {
        let mut watch = RetryWatch::default();
        watch.feed(false, b"Reconnec");
        watch.feed(false, b"ting 1/5: connection reset\n");
        assert!(watch.retryable());
        watch.since = Some(Instant::now() - Duration::from_secs(2));
        watch.feed(false, b"still waiting\n");
        watch.feed(
            true,
            b"{\"type\":\"thread.started\"}\n{\"type\":\"turn.started\"}\n",
        );
        assert!(watch.exhausted(1));
        assert!(!watch.exhausted(0));
        watch.feed(
            true,
            b"{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\"}}\n",
        );
        assert!(!watch.retryable());
        assert!(!watch.exhausted(1));
    }
    #[test]
    fn authentication_and_business_errors_are_not_transport_retries() {
        for error in [
            "Error: authentication 401",
            "Error: invalid_api_key",
            "Retrying: forbidden 403",
        ] {
            let mut watch = RetryWatch::default();
            watch.feed(false, b"Reconnecting 1/5\n");
            watch.feed(false, error.as_bytes());
            watch.finish();
            watch.feed(false, b"Retrying: upstream 503\n");
            assert!(!watch.retryable(), "{error}");
        }
        let mut watch = RetryWatch::default();
        watch.feed(
            true,
            b"{\"type\":\"turn.failed\",\"error\":{\"message\":\"assertion failed\"}}\n",
        );
        assert!(!watch.retryable());
        watch.feed(
            true,
            b"{\"type\":\"turn.failed\",\"error\":{\"message\":\"upstream 503\"}}",
        );
        watch.finish();
        assert!(watch.retryable());
    }
    #[test]
    fn bounded_lines_and_unterminated_error_preserve_transport_detection() {
        let mut watch = RetryWatch::default();
        watch.feed(false, &vec![b'x'; 1024 * 1024]);
        assert_eq!(watch.buffers[1].len(), 16384);
        watch.feed(false, b"\nError: connection refused");
        watch.finish();
        assert!(watch.retryable());
        assert!(watch.buffers.iter().all(Vec::is_empty));
    }
}
