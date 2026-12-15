//! Explicit, bounded Codex account operations. Login codes stay in memory only.
use crate::{
    execution::{self, ExecutionRequest, ExecutionTimeouts},
    providers::{self, DiscoveryOptions, ProviderAvailability},
};
use serde_json::{json, Value};
use std::{
    fs::File,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

#[derive(Default)]
pub struct Manager {
    job: Mutex<Option<Value>>,
    cancel: AtomicBool,
    stopping: AtomicBool,
}
impl Manager {
    pub fn active(&self) -> bool {
        self.job
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|j| j["status"] == "running")
    }
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        self.cancel.store(true, Ordering::Release);
    }
    pub fn operate(
        self: &Arc<Self>,
        directory: &Path,
        action: &str,
        payload: &Value,
        lock: Option<Arc<File>>,
    ) -> Result<Value, String> {
        if payload["provider"].as_str() != Some("codex") {
            return Err("此授权操作仅支持 codex".into());
        }
        if action == "agents-auth-job" {
            return Ok(json!({"job":self.job.lock().unwrap().clone()}));
        }
        if action == "agents-auth-cancel" {
            self.cancel.store(true, Ordering::Release);
            return Ok(json!({"cancel_requested":true}));
        }
        let mut job = self.job.lock().map_err(|_| "Codex 授权状态锁不可用")?;
        if job.as_ref().is_some_and(|j| j["status"] == "running") {
            return Err("Codex 授权或连接操作正在进行，请等待或取消后重试".into());
        }
        if self.stopping.load(Ordering::Acquire) {
            return Err("程序正在退出，请重新打开后操作".into());
        }
        let settings_path = directory.join("agent-settings.json");
        let (profile, revision) = providers::profile_snapshot(&settings_path, "codex")
            .map_err(|_| "无法读取 Codex 配置")?;
        if payload["revision"].as_str() != Some(&revision) {
            return Err("Codex 配置已变化，请重新读取后操作".into());
        }
        let mut options = DiscoveryOptions::from_environment();
        options.settings_path = Some(settings_path);
        let available =
            providers::discover_providers(&options).map_err(|_| "无法识别 Codex CLI")?;
        let Some(ProviderAvailability::Available(program)) = available.get("codex") else {
            return Err("未找到 Codex CLI，请先安装或设置可执行文件路径".into());
        };
        let testing = action == "agents-test";
        let mut args: Vec<String> = match action {
            "agents-auth-status" => vec!["login".into(), "status".into()],
            "agents-login" => vec!["login".into(), "--device-auth".into()],
            "agents-logout" => vec!["logout".into()],
            "agents-test" => vec![
                "exec".into(),
                "--json".into(),
                "--ephemeral".into(),
                "--ignore-user-config".into(),
                "--skip-git-repo-check".into(),
                "--sandbox".into(),
                "read-only".into(),
                "-c".into(),
                "approval_policy=\"never\"".into(),
                "-c".into(),
                "features.shell_tool=false".into(),
                "-c".into(),
                "web_search=\"disabled\"".into(),
            ],
            _ => return Err("未知 Codex 授权操作".into()),
        };
        if matches!(action, "agents-login" | "agents-logout")
            && profile.auth_mode.as_deref() == Some("api_key")
        {
            return Err("请先保存为使用已有登录；API Key 请通过清除已保存密钥移除".into());
        }
        if testing
            && providers::custom_codex_gateway(&profile)
            && profile.model.as_deref().is_none_or(|m| m.is_empty())
        {
            return Err("请先从网关模型列表选择模型并保存，再测试连接".into());
        }
        if testing {
            args.extend(
                crate::codex_configuration::arguments(&profile)
                    .map_err(|_| "Codex 接口配置无效，请检查密钥和服务地址")?,
            );
            if let Some(model) = profile.model.as_deref().filter(|s| !s.is_empty()) {
                args.extend(["-m".into(), model.into()]);
            }
            args.push("-".into());
        }
        // Auth commands inspect/manage Codex's existing login, never the saved API key.
        let scope = if testing {
            providers::role_environment("codex", &profile, None)
                .map_err(|_| "Codex 接口配置无效")?
        } else {
            execution::ScopedEnvironment::default()
        };
        let mut environment = vec![("NO_COLOR".into(), "1".into())];
        if let Some(path) = providers::runtime_path(program) {
            environment.push(("PATH".into(), path));
        }
        // Use a non-project directory; the test also ignores user config so global MCP tools cannot run.
        let scratch = directory.join("codex-diagnostics");
        std::fs::create_dir_all(&scratch).map_err(|_| "无法创建 Codex 诊断目录")?;
        let request = ExecutionRequest {
            program: providers::role_program("codex", program)?,
            args: args.into_iter().map(Into::into).collect(),
            cwd: scratch,
            environment,
        };
        if action == "agents-auth-status" {
            let result = execution::run_with_limits(
                &request,
                ExecutionTimeouts {
                    turn_timeout: Duration::from_secs(8),
                    idle_timeout: Duration::ZERO,
                }
                .with_stop_request(&|| self.stopping.load(Ordering::Acquire))
                .with_environment(&scope)
                .with_output_limit(64 * 1024),
                |_| {},
            )
            .map_err(|_| "无法启动 Codex 授权检查")?;
            if result.interruption.is_some() {
                return Err("Codex 授权检查超时或输出超过限制".into());
            }
            // CLI status may include account details or a partial key. Return only presence.
            return Ok(
                json!({"credentials_present":result.status.success(),"mode":profile.auth_mode.as_deref().unwrap_or("existing"),"api_key_set":profile.api_key().is_some_and(|k| !k.is_empty()),"message":if result.status.success(){"Codex CLI 已有登录凭据；尚未验证模型连接"}else{"Codex CLI 未确认登录凭据；可发起登录或配置 API Key"}}),
            );
        }
        self.cancel.store(false, Ordering::Release);
        *job = Some(
            json!({"operation":action,"revision":revision,"status":"running","output":"","message":"正在执行 Codex 操作"}),
        );
        let manager = self.clone();
        let operation = action.to_owned();
        let worker = move || {
            let _lock = lock;
            let stop = || manager.cancel.load(Ordering::Acquire);
            let mut raw = Vec::new();
            let mut model_output = Vec::new();
            let mut diagnostics = Vec::new();
            let result = execution::run_with_limits(
                &request,
                ExecutionTimeouts {
                    turn_timeout: Duration::from_secs(if testing { 60 } else { 600 }),
                    idle_timeout: Duration::ZERO,
                }
                .with_stop_request(&stop)
                .with_environment(&scope)
                .with_input(testing.then_some(
                    b"Reply with exactly OK. Do not use tools or read files.".as_slice(),
                ))
                .with_output_limit(64 * 1024)
                .without_capture(),
                |event| {
                    raw.extend_from_slice(&event.bytes);
                    if event.stream == execution::OutputStream::Stdout {
                        model_output.extend_from_slice(&event.bytes);
                    } else {
                        diagnostics.extend_from_slice(&event.bytes);
                    }
                    if operation == "agents-login" {
                        let output = device_instructions(&raw);
                        if let Some(job) = manager.job.lock().unwrap().as_mut() {
                            job["output"] = json!(output);
                        }
                    }
                },
            );
            let (status, mut message) = match result {
                Ok(r) if r.interruption.is_some() => (
                    "interrupted",
                    "Codex 操作已取消、超时或输出超过限制，可重试",
                ),
                Ok(r) if r.status.success() && (!testing || completed_response(&model_output)) => (
                    "succeeded",
                    if testing {
                        "Codex 模型连接测试成功"
                    } else if operation == "agents-logout" {
                        "Codex 已退出登录；已保存的 API Key 保持不变"
                    } else {
                        "Codex 登录完成，可刷新授权状态"
                    },
                ),
                Ok(_) => (
                    "failed",
                    "Codex 操作失败，请检查登录、服务地址、模型和网络后重试",
                ),
                Err(_) => ("failed", "无法启动 Codex 操作，请检查执行器路径和运行环境"),
            };
            let output = if testing && status == "failed" {
                failure_detail(&model_output, &diagnostics, &scope)
            } else {
                String::new()
            };
            if testing && status == "failed" && output.starts_with("网关暂时不可用") {
                message = "网关暂时不可用（HTTP 503），请稍后重试";
            }
            // Never retain device codes or successful model output after completion.
            *manager.job.lock().unwrap() = Some(
                json!({"operation":operation,"revision":revision,"status":status,"output":output,"message":message}),
            );
        };
        let handle = std::thread::Builder::new()
            .name("codex-auth".into())
            .spawn(worker);
        if handle.is_err() {
            *job = None;
            return Err("无法启动 Codex 后台操作，请重试".into());
        }
        Ok(job.clone().unwrap())
    }
}

fn failure_detail(output: &[u8], stderr: &[u8], scope: &execution::ScopedEnvironment) -> String {
    let events: Vec<Value> = output
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect();
    // A reconnect notice describes an intermediate attempt. Prefer the final
    // failure, even when an earlier notice appeared first in the event stream.
    let reason = events
        .iter()
        .rev()
        .filter(|e| e["type"] == "turn.failed")
        .find_map(|e| e["error"]["message"].as_str())
        .or_else(|| {
            events
                .iter()
                .rev()
                .filter(|e| e["type"] == "error")
                .find_map(|e| e["message"].as_str())
        })
        .map(str::to_owned)
        .unwrap_or_else(|| String::from_utf8_lossy(stderr).into_owned());
    let reason = scope.redact(&reason);
    let reason = reason.chars().take(2000).collect::<String>();
    if reason.is_empty() {
        "CLI 未返回完整模型回复，请选择网关提供的模型后重试".into()
    } else if reason.contains("503")
        && (reason.contains("Service Unavailable")
            || reason.contains("status 503")
            || reason.contains("HTTP 503"))
    {
        format!("网关暂时不可用（HTTP 503），请稍后重试；无需重新填写地址和密钥。\n{reason}")
    } else if reason.contains("not available for this group") {
        format!("网关拒绝了当前模型，请从模型列表选择可用模型并保存后重试。\n{reason}")
    } else {
        reason
    }
}

fn completed_response(output: &[u8]) -> bool {
    let events: Vec<Value> = output
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect();
    events.iter().any(|e| e["type"] == "turn.completed")
        && events.iter().any(|e| {
            e["type"] == "item.completed"
                && e["item"]["type"] == "agent_message"
                && e["item"]["text"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty())
        })
        && !events
            .iter()
            .any(|e| e["type"] == "turn.failed" || e["type"] == "error")
}

// Show only the known device endpoint and a complete one-time code. Arbitrary
// CLI diagnostics can contain account details, keys or terminal escape codes.
fn device_instructions(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    static ANSI: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]").unwrap());
    let text = ANSI.replace_all(&text, "");
    const URL: &str = "https://auth.openai.com/codex/device";
    if !text.contains(URL) {
        return String::new();
    }
    text.split_inclusive(char::is_whitespace)
        .filter(|word| word.ends_with(char::is_whitespace))
        .map(str::trim)
        .find(|word| {
            let Some((left, right)) = word.split_once('-') else {
                return false;
            };
            (left.len() == 4 && (right.len() == 4 || right.len() == 5))
                && left
                    .bytes()
                    .chain(right.bytes())
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        })
        .map(|code| format!("打开 {URL}，输入验证码 {code}"))
        .unwrap_or_else(|| format!("打开 {URL}，等待验证码…"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_output_never_includes_arbitrary_diagnostics_or_partial_codes() {
        assert_eq!(device_instructions(b"private-token and ABCD-1234"), "");
        assert_eq!(
            device_instructions(b"https://auth.openai.com/codex/device ABCD-"),
            "打开 https://auth.openai.com/codex/device，等待验证码…"
        );
        let output = device_instructions(
            b"private-token https://auth.openai.com/codex/device \x1b[1mABCD-12345\x1b[0m\n",
        );
        assert!(output.ends_with("ABCD-12345"));
        assert!(!output.contains("private-token"));
    }
    #[test]
    fn only_a_completed_model_reply_confirms_connectivity() {
        for output in [b"".as_slice(), b"{\"type\":\"turn.completed\"}\n", b"{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\" \"}}\n{\"type\":\"turn.completed\"}"] { assert!(!completed_response(output)); }
        let good=b"{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"OK\"}}\n{\"type\":\"turn.completed\"}\n";
        assert!(completed_response(good));
        let mut failed = good.to_vec();
        failed.extend(b"{\"type\":\"error\"}\n");
        assert!(!completed_response(&failed));
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;
    #[test]
    fn failed_model_messages_explain_unavailable_models_and_redact_keys() {
        let profile: providers::ProviderProfile =
            serde_json::from_value(json!({"auth_mode":"api_key","api_key":"synthetic-key"}))
                .unwrap();
        let scope = providers::role_environment("codex", &profile, None).unwrap();
        let output=b"{\"type\":\"turn.failed\",\"error\":{\"message\":\"Model gpt-default is not available for this group synthetic-key\"}}\n";
        let text = failure_detail(output, b"", &scope);
        assert!(text.contains("请从模型列表选择"));
        assert!(text.contains("gpt-default"));
        assert!(!text.contains("synthetic-key"));
        assert_eq!(failure_detail(b"", b"synthetic-key", &scope), "[REDACTED]");
        assert!(failure_detail(b"", b"", &scope).contains("未返回完整模型回复"));
        let output = b"{\"type\":\"error\",\"message\":\"HTTP 401 synthetic-key\"}\n";
        assert_eq!(failure_detail(output, b"", &scope), "HTTP 401 [REDACTED]");
    }
}

#[cfg(test)]
mod transient_failure_tests {
    use super::*;
    #[test]
    fn final_error_wins_over_reconnecting_notices_and_explains_transient_gateway_status() {
        let scope = execution::ScopedEnvironment::default();
        let output=b"{\"type\":\"error\",\"message\":\"Reconnecting... 1/5 unexpected status 503 Service Unavailable\"}\n{\"type\":\"turn.failed\",\"error\":{\"message\":\"HTTP 503 Service Unavailable final attempt\"}}\n";
        let detail = failure_detail(output, b"", &scope);
        assert!(detail.contains("网关暂时不可用"));
        assert!(detail.contains("final attempt"));
        assert!(!detail.contains("Reconnecting"));
        let output=b"{\"type\":\"error\",\"message\":\"Reconnecting... first\"}\n{\"type\":\"error\",\"message\":\"HTTP 503 Service Unavailable last\"}\n";
        assert!(failure_detail(output, b"", &scope).ends_with("last"));
        for reason in ["unexpected status 503 upstream overloaded", "HTTP 503 upstream overloaded"] {
            let event=json!({"type":"turn.failed","error":{"message":reason}}).to_string();
            assert!(failure_detail(event.as_bytes(),b"",&scope).starts_with("网关暂时不可用"));
        }
        let event=json!({"type":"error","message":"unrelated item number 503"}).to_string();
        assert_eq!(failure_detail(event.as_bytes(),b"",&scope),"unrelated item number 503");
    }
}
