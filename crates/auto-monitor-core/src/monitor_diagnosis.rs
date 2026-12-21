// AM-CONTRACT CHAT_READ: CHAT1 CHAT2 CHAT3 CHAT4 读取静止工作流故障并绑定当前版本；chat允许主动中断；读取失败返回错误，不修改原工作流。
// AM-CONTRACT CHAT_HISTORY: CHAT1 CHAT2 CHAT3 CHAT4 只读当前故障的持久化对话；按序号返回消息和日志；缺失状态标记中断，损坏记录明确报错。
// AM-CONTRACT CHAT_PREPARE: CHAT1 CHAT2 CHAT3 CHAT4 在会话锁下校验版本、id和文本并幂等保存脱敏请求；重复异文拒绝；写入中断保留请求供历史读取。
// AM-CONTRACT CHAT_READ_LEGACY: CHAT1 CHAT2 CHAT3 CHAT4 单次诊断委托非chat读取，保留主动停止过滤与旧返回约定。
//! Read-only Reviewer advice bound to an individual workflow failure.
use super::*;
use std::io::{Read, Seek, SeekFrom};

pub(crate) struct Failure {
    id: String,
    directory: PathBuf,
    evidence: Value,
}

fn log_tail(path: &Path) -> Option<String> {
    const TAIL_BYTES: u64 = 4096;
    let mut file = fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    file.seek(SeekFrom::Start(metadata.len().saturating_sub(TAIL_BYTES)))
        .ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    (!bytes.is_empty())
        .then(|| crate::diagnostic_redaction::redact(&String::from_utf8_lossy(&bytes)))
}

fn redact_evidence(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                if [
                    "api_key",
                    "apikey",
                    "password",
                    "secret",
                    "token",
                    "access_token",
                    "authorization",
                ]
                .contains(&key.to_ascii_lowercase().replace('-', "_").as_str())
                {
                    *value = json!("[REDACTED]");
                } else {
                    redact_evidence(value);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact_evidence),
        Value::String(text) => *text = crate::diagnostic_redaction::redact(text),
        _ => {}
    }
}

impl Failure {
    // AM-CONTRACT MON1: Identify a saved failure by its candidate, turn and report revision.
    pub(crate) fn read(run: &Path, fallback: &str) -> Result<Option<Self>, String> {
        Self::read_mode(run, fallback, false)
    }

    pub(crate) fn read_mode(run: &Path, fallback: &str, chat: bool) -> Result<Option<Self>, String> {
        let state = super::read(run)?;
        if state.active_since.is_some() {
            return Ok(None);
        }
        let error = if state.last_error.is_empty() {
            fallback
        } else {
            &state.last_error
        };
        if error.trim().is_empty() {
            return Ok(None);
        }
        let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
        let log_dir = run.join("turns").join(format!("{:06}", state.calls));
        let execution = fs::read(log_dir.join("execution.json"))
            .ok()
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
            .unwrap_or_default();
        if !chat && execution["interruption"] == "stop requested" {
            return Ok(None);
        }
        let draft = report_correction::draft(run, &state)?;
        let id = crate::execution_evidence::digest(
            json!([
                state.binding,
                state.calls,
                checkpoint.phase,
                error,
                draft["revision"]
            ])
            .to_string()
            .as_bytes(),
        );
        let assignment = checkpoint.next_pending().map(|task| task.id.as_str());
        let mut evidence = json!({"stage":checkpoint.phase,"failed_stage":state.failed_stage,"assignment":assignment,
            "call":state.calls,"binding":state.binding,"error":error,"report_draft":draft,
            "execution":{"interruption":execution["interruption"],"exit_code":execution["exit_code"],
                "configuration_error":execution["configuration_error"],"resource_error":execution["resource_error"],
                "resource_limit":execution["resource_limit"],"network_retry_exhausted":execution["network_retry_exhausted"]},
            "logs":log_dir,"stderr_tail":log_tail(&log_dir.join("stderr.log")),
            "stdout_tail":log_tail(&log_dir.join("stdout.log")),
            "report_available":draft["available"] == true});
        if chat {
            redact_evidence(&mut evidence);
        }
        let directory = run.join("monitor-diagnoses").join(&id);
        Ok(Some(Self {
            id,
            directory,
            evidence,
        }))
    }

    pub(crate) fn chat_history(&self) -> Result<Value, String> {
        let root = self.directory.join("chat");
        let mut messages = Vec::new();
        if root.exists() {
            for entry in fs::read_dir(root).map_err(err)? {
                let directory = entry.map_err(err)?.path();
                if !directory.is_dir() {
                    continue;
                }
                let bytes = match fs::read(directory.join("request.json")) {
                    Ok(bytes) => bytes,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(err(error)),
                };
                let request: Value = serde_json::from_slice(&bytes).map_err(err)?;
                let status = match fs::read(directory.join("status.json")) {
                    Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(err)?,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound =>
                        json!({"status":"failed","error":"对话保存后中断，请重新发送。"}),
                    Err(error) => return Err(err(error)),
                };
                messages.push(json!({"id":request["id"],"sequence":request["sequence"],
                    "text":request["text"],"status":status["status"],"summary":status["summary"],
                    "steps":status["requirements"],"error":status["error"],"logs":directory}));
            }
        }
        messages.sort_by_key(|row| row["sequence"].as_u64().unwrap_or(0));
        Ok(json!({"revision":self.id,"messages":messages,
            "reason":self.evidence["error"],"report_available":self.evidence["report_available"]}))
    }

    pub(crate) fn chat_prepare(&self, payload: &Value) -> Result<Option<Self>, String> {
        if payload["revision"] != self.id {
            return Err("任务故障版本已变化，请刷新对话后重新发送。".into());
        }
        let id = payload["id"].as_str().filter(|id| !id.is_empty() && id.len() <= 80
            && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
            .ok_or("消息编号须为 1–80 位字母、数字或连字符")?;
        let text = payload["text"].as_str().filter(|text| !text.trim().is_empty())
            .ok_or("请输入要询问的问题")?;
        let text_digest = crate::execution_evidence::digest(text.as_bytes());
        let text = crate::diagnostic_redaction::redact(text);
        let history = self.chat_history()?;
        let messages = history["messages"].as_array().ok_or("对话记录无效")?;
        if let Some(previous) = messages.iter().find(|row| row["id"] == id) {
            let request: Value = serde_json::from_slice(&fs::read(self.directory.join("chat")
                .join(id).join("request.json")).map_err(err)?).map_err(err)?;
            if previous["text"] != text || request.get("text_digest").is_some_and(|saved| saved != &json!(text_digest)) {
                return Err("此消息编号已用于其他内容，请使用新的消息编号。".into());
            }
            return Ok(None);
        }
        for row in messages.iter().filter(|row| row["status"] == "analyzing") {
            let old_id = row["id"].as_str().ok_or("历史消息编号无效")?;
            save_json(&self.directory.join("chat").join(old_id).join("status.json"),
                &json!({"status":"failed","error":"上次对话已中断，原始请求及日志已保留。"})).map_err(err)?;
        }
        let directory = self.directory.join("chat").join(id);
        let mut evidence = self.evidence.clone();
        evidence["conversation"] = json!({"messages":messages.iter()
            .filter(|row| row["status"] == "ready")
            .map(|row| json!({"text":row["text"],"summary":row["summary"],"steps":row["steps"]}))
            .collect::<Vec<_>>(),"question":text});
        redact_evidence(&mut evidence);
        fs::create_dir_all(&directory).map_err(err)?;
        save_json(&directory.join("request.json"), &json!({"id":id,"text":text,"text_digest":text_digest,
            "sequence":messages.len()+1,"attachment_paths":[],"created_at":now(),"diagnosis":evidence}))
            .map_err(err)?;
        save_json(&directory.join("status.json"), &json!({"status":"analyzing"})).map_err(err)?;
        Ok(Some(Self { id: id.into(), directory, evidence }))
    }

    pub(crate) fn view(&self) -> Result<Value, String> {
        let saved = match fs::read(self.directory.join("status.json")) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(err)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({"status":"idle"}),
            Err(error) => return Err(err(error)),
        };
        Ok(
            json!({"id":self.id,"status":saved["status"],"summary":saved["summary"],"steps":saved["requirements"],
            "evidence":saved["evidence"],"error":saved["error"],"call":self.evidence["call"],
            "stage":self.evidence["stage"],"assignment":self.evidence["assignment"],
            "reason":self.evidence["error"],"logs":self.evidence["logs"],
            "report_available":self.evidence["report_available"]}),
        )
    }

    // AM-CONTRACT MON2: Persist the failure before an independent Reviewer call, then record advice.
    pub(crate) fn start(&self) -> Result<(), String> {
        fs::create_dir_all(&self.directory).map_err(err)?;
        let mut evidence = self.evidence.clone();
        redact_evidence(&mut evidence);
        save_json(&self.directory.join("request.json"), &json!({"id":self.id,"text":"","attachment_paths":[],"created_at":now(),"diagnosis":evidence})).map_err(err)?;
        save_json(
            &self.directory.join("status.json"),
            &json!({"status":"analyzing"}),
        )
        .map_err(err)
    }

    pub(crate) fn execute(self, run: &Path, control: &AtomicU8) {
        let result = input_review::execute_diagnosis(run, self.directory.clone(), control)
            .and_then(input_review::Outcome::publish);
        if let Err(error) = result {
            let _ = save_json(
                &self.directory.join("status.json"),
                &json!({"status":"failed","error":error}),
            );
        }
    }
}

#[cfg(test)]
mod chat_tests {
    use super::*;
    #[test]
    fn chat_requests_are_durable_versioned_and_idempotent() {
        let root = std::env::temp_dir().join(format!("task-chat-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let failure = Failure { id: "revision".into(), directory: root.clone(), evidence: json!({"error":"original"}) };
        assert_eq!(failure.chat_history().unwrap()["messages"], json!([]));
        fs::create_dir_all(root.join("chat/orphan")).unwrap();
        assert_eq!(failure.chat_history().unwrap()["messages"], json!([]));
        for payload in [json!({}), json!({"revision":"revision","id":"../x","text":"hi"}),
            json!({"revision":"revision","id":"x","text":" "})] {
            assert!(failure.chat_prepare(&payload).is_err());
        }
        let request = json!({"revision":"revision","id":"first","text":"如何修正？"});
        assert!(failure.chat_prepare(&request).unwrap().is_some());
        assert!(failure.chat_prepare(&request).unwrap().is_none());
        let mut different = request.clone(); different["text"] = json!("其他问题");
        assert!(failure.chat_prepare(&different).is_err());
        let child = root.join("chat/first");
        save_json(&child.join("status.json"), &json!({"status":"ready","summary":"结论","requirements":["修正字段"]})).unwrap();
        failure.chat_prepare(&json!({"revision":"revision","id":"second","text":"追问"})).unwrap();
        let next: Value = serde_json::from_slice(&fs::read(root.join("chat/second/request.json")).unwrap()).unwrap();
        assert_eq!(next["diagnosis"]["conversation"]["messages"][0]["summary"], "结论");
        fs::remove_file(root.join("chat/second/status.json")).unwrap();
        assert_eq!(failure.chat_history().unwrap()["messages"][1]["status"], "failed");
        fs::write(root.join("chat/ignored-file"), "ignored").unwrap();
        fs::write(child.join("status.json"), "invalid").unwrap();
        assert!(failure.chat_history().is_err());
        fs::remove_file(child.join("status.json")).unwrap();
        fs::create_dir(child.join("status.json")).unwrap();
        assert!(failure.chat_history().is_err());
        fs::remove_dir(child.join("status.json")).unwrap();
        fs::remove_file(child.join("request.json")).unwrap();
        fs::create_dir(child.join("request.json")).unwrap();
        assert!(failure.chat_history().is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
