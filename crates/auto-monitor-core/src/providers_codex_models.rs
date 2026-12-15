//! Read Codex's picker catalog through app-server; never create a thread or turn.
use crate::execution::{self, ExecutionRequest, ExecutionTimeouts, OutputStream};
use serde_json::{json, Value};
use std::{cell::RefCell, collections::BTreeSet, path::Path, time::Duration};

const OUTPUT_LIMIT: usize = 2 * 1024 * 1024;
const QUERY_TIMEOUT: Duration = Duration::from_secs(8);

struct Conversation {
    id: u64,
    initialized: bool,
    models: Vec<Value>,
    cursors: BTreeSet<String>,
    done: Option<Result<(), String>>,
}
fn line(message: &Value) -> Vec<u8> {
    let mut bytes = message.to_string().into_bytes();
    bytes.push(b'\n');
    bytes
}
impl Conversation {
    fn list(&mut self, cursor: Option<&str>) -> Value {
        self.id += 1;
        json!({"id":self.id,"method":"model/list","params":{
            "limit":100,"cursor":cursor,"includeHidden":false
        }})
    }
    fn feed(&mut self, message: Value) -> Result<Vec<Value>, String> {
        // Startup notifications do not complete the current request. Refuse
        // server requests rather than granting any interactive approval.
        if message.get("method").is_some() {
            return Ok(message.get("id").map_or_else(Vec::new, |id| vec![
                json!({"id":id,"error":{"code":-32601,"message":"Catalog client does not support server requests"}})
            ]));
        }
        if message["id"] != self.id {
            return Err("Codex 模型目录回应编号不匹配".into());
        }
        if message.get("error").is_some() {
            return Err("Codex 未能返回模型目录".into());
        }
        let result = message
            .get("result")
            .ok_or("Codex 模型目录回应缺少 result")?;
        if !self.initialized {
            self.initialized = true;
            return Ok(vec![json!({"method":"initialized"}), self.list(None)]);
        }
        let data = result["data"]
            .as_array()
            .ok_or("Codex 模型目录缺少 data 列表")?;
        if self.models.len() + data.len() > 5000 {
            return Err("Codex 模型目录超过 5000 项".into());
        }
        self.models.extend(data.iter().filter_map(|row| {
            if row["hidden"] == true {
                return None;
            }
            let id = row["model"].as_str().or_else(|| row["id"].as_str())?;
            if id.is_empty() || id.len() > 200 || id.chars().any(char::is_control) {
                return None;
            }
            let label = row["displayName"].as_str().unwrap_or(id);
            let mut model=json!({"id":id,"display_name":label.chars().take(200).collect::<String>()});
            model.as_object_mut().unwrap().extend(super::model_capabilities(row));Some(model)
        }));
        match result.get("nextCursor") {
            None | Some(Value::Null) => {
                self.done = Some(Ok(()));
                Ok(vec![])
            }
            Some(Value::String(cursor)) if !cursor.is_empty() && cursor.len() <= 4096 => {
                if self.cursors.len() >= 50 || !self.cursors.insert(cursor.clone()) {
                    return Err("Codex 模型目录分页重复或超过 50 页".into());
                }
                Ok(vec![self.list(Some(cursor))])
            }
            _ => Err("Codex 模型目录分页游标无效".into()),
        }
    }
}

pub(super) fn query(
    program: &Path,
    cwd: &Path,
    settings_path: Option<&Path>,
) -> Result<Vec<Value>, String> {
    let settings = settings_path
        .map(super::load_settings)
        .transpose()
        .map_err(|_| "无法读取 Codex 模型目录的执行器配置")?
        .unwrap_or_default();
    let profile = settings.agents.get("codex");
    let default_profile = super::ProviderProfile::default();
    if profile.is_some_and(super::custom_codex_gateway) {
        return super::gateway_models::query(profile.unwrap());
    }
    let scope = super::role_environment("codex", profile.unwrap_or(&default_profile), None)
        .map_err(|_| "Codex 模型目录的执行器配置无效")?;
    let mut environment = vec![("NO_COLOR".into(), "1".into())];
    if let Some(path) = super::runtime_path(program) {
        environment.push(("PATH".into(), path));
    }
    let request = ExecutionRequest {
        program: super::role_program("codex", program)?,
        args: {
            let mut args = vec!["app-server".into()];
            args.extend(
                crate::codex_configuration::arguments(profile.unwrap_or(&default_profile))
                    .map_err(|_| "Codex 模型目录的执行器配置无效")?
                    .into_iter()
                    .map(Into::into),
            );
            args
        },
        cwd: cwd.to_path_buf(),
        environment,
    };
    let (sender, receiver) = std::sync::mpsc::channel();
    sender.send(line(&json!({"id":1,"method":"initialize","params":{
        "clientInfo":{"name":"auto_monitor","title":"Auto Monitor","version":env!("CARGO_PKG_VERSION")}
    }}))).map_err(|_| "无法初始化 Codex 模型目录查询")?;
    let state = RefCell::new(Conversation {
        id: 1,
        initialized: false,
        models: vec![],
        cursors: BTreeSet::new(),
        done: None,
    });
    let stop = || state.borrow().done.is_some();
    let mut buffer = Vec::new();
    let result = execution::run_with_limits(
        &request,
        ExecutionTimeouts {
            turn_timeout: QUERY_TIMEOUT,
            idle_timeout: QUERY_TIMEOUT,
        }
        .with_stop_request(&stop)
        .with_input_stream(receiver)
        .with_environment(&scope)
        .with_output_limit(OUTPUT_LIMIT)
        .without_capture(),
        |event| {
            if event.stream != OutputStream::Stdout || state.borrow().done.is_some() {
                return;
            }
            buffer.extend_from_slice(&event.bytes);
            while let Some(end) = buffer.iter().position(|byte| *byte == b'\n') {
                let bytes = buffer.drain(..=end).collect::<Vec<_>>();
                let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
                let parsed = serde_json::from_slice(bytes)
                    .map_err(|_| "Codex 模型目录输出不是有效 JSON".to_owned())
                    .and_then(|value| state.borrow_mut().feed(value));
                match parsed {
                    Ok(messages) => {
                        for message in messages {
                            if sender.send(line(&message)).is_err() {
                                state.borrow_mut().done =
                                    Some(Err("Codex 模型目录连接已关闭".into()));
                                break;
                            }
                        }
                    }
                    Err(error) => state.borrow_mut().done = Some(Err(error)),
                }
                if state.borrow().done.is_some() {
                    break;
                }
            }
        },
    )
    .map_err(|_| "无法启动 Codex 模型目录查询")?;
    drop(sender);
    if result
        .interruption
        .is_some_and(|reason| reason != "stop requested")
    {
        return Err("Codex 模型目录查询超时或输出超过限制".into());
    }
    let state = state.into_inner();
    state.done.ok_or("Codex 在模型目录返回完整之前退出")??;
    Ok(state.models)
}
