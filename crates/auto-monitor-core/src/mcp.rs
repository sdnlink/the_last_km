//! MCP client: stdio and Streamable HTTP. No shell, Python runtime or implicit tool calls.
use crate::execution::{self, ExecutionRequest, ExecutionTimeouts, OutputEvent, OutputStream};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    path::Path,
    time::{Duration, Instant},
};
#[path = "mcp_discovery.rs"]
pub mod discovery;
#[path = "mcp_settings.rs"]
mod settings;
pub use settings::{load, settings, Server};
fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}
const VERSION: &str = "2025-11-25";
const MAX_BYTES: usize = 8 * 1024 * 1024;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub server: String,
    pub tool: String,
    #[serde(default = "default_arguments")]
    pub arguments: Value,
}
fn default_arguments() -> Value {
    json!({"prompt":"{prompt}"})
}
impl Role {
    pub fn validate(&self) -> Result<(), String> {
        if self.server.is_empty()
            || self.server.len() > 64
            || !self
                .server
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
            || self.tool.is_empty()
            || self.tool.len() > 200
            || !self.arguments.is_object()
            || self.arguments.to_string().len() > 128 * 1024
        {
            return Err("MCP 角色需要服务编号、工具名和 JSON 对象参数".into());
        }
        if !self.arguments.to_string().contains("{prompt}")
            && !self.arguments.to_string().contains("{context}")
        {
            return Err("MCP 角色参数必须包含 {prompt} 或 {context}，以传递本轮合同".into());
        }
        Ok(())
    }
    pub fn bind(
        &self,
        prompt: &str,
        context: &Value,
        cwd: &Path,
        model: &str,
        effort: &str,
        read_only: bool,
    ) -> Value {
        fn replace(v: &Value, tokens: &[(&str, Value)]) -> Value {
            match v {
                Value::String(s) => {
                    if let Some((_, v)) = tokens.iter().find(|(k, _)| s == k) {
                        return v.clone();
                    }
                    let mut text = s.clone();
                    for (k, v) in tokens {
                        text = text.replace(k, v.as_str().unwrap_or(&v.to_string()));
                    }
                    Value::String(text)
                }
                Value::Array(a) => Value::Array(a.iter().map(|v| replace(v, tokens)).collect()),
                Value::Object(o) => Value::Object(
                    o.iter()
                        .map(|(k, v)| (k.clone(), replace(v, tokens)))
                        .collect(),
                ),
                _ => v.clone(),
            }
        }
        replace(
            &self.arguments,
            &[
                ("{prompt}", json!(prompt)),
                ("{context}", context.clone()),
                ("{cwd}", json!(cwd)),
                ("{model}", json!(model)),
                ("{reasoning_effort}", json!(effort)),
                ("{read_only}", json!(read_only)),
            ],
        )
    }
}
struct Conversation {
    id: u64,
    phase: u8,
    version: String,
    tools: Vec<Value>,
    cursors: BTreeSet<String>,
    call: Option<(String, Value)>,
    require_read_only: bool,
    done: Option<Result<Value, String>>,
}
impl Conversation {
    fn new(call: Option<(String, Value)>, require_read_only: bool) -> Self {
        Self {
            id: 1,
            phase: 0,
            version: VERSION.into(),
            tools: vec![],
            cursors: BTreeSet::new(),
            call,
            require_read_only,
            done: None,
        }
    }
    fn initialize(&self) -> Value {
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":VERSION,"capabilities":{},"clientInfo":{"name":"auto-monitor","version":env!("CARGO_PKG_VERSION")}}})
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params})
    }
    fn feed(&mut self, message: Value) -> Result<Vec<Value>, String> {
        if message["jsonrpc"] != "2.0" {
            return Err("MCP 返回的消息不符合 JSON-RPC 2.0".into());
        }
        if let Some(method) = message["method"].as_str() {
            return Ok(if let Some(id) = message.get("id") {
                vec![if method == "ping" {
                    json!({"jsonrpc":"2.0","id":id,"result":{}})
                } else {
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Client capability not supported"}})
                }]
            } else {
                vec![]
            });
        }
        if message["id"] != self.id {
            return Err("MCP 回应编号与当前请求不匹配".into());
        }
        if let Some(e) = message.get("error") {
            return Err(format!("MCP 请求失败：{e}"));
        }
        let result = message.get("result").ok_or("MCP 回应缺少 result")?;
        match self.phase {
            0 => {
                let version = result["protocolVersion"]
                    .as_str()
                    .ok_or("MCP 初始化缺少协议版本")?;
                if ![VERSION, "2025-06-18", "2025-03-26", "2024-11-05"].contains(&version) {
                    return Err(format!("MCP 服务使用未支持的协议版本：{version}"));
                }
                self.version = version.into();
                if !result["capabilities"]["tools"].is_object() {
                    return Err("MCP 服务没有声明 tools 能力".into());
                }
                self.phase = 1;
                Ok(vec![
                    json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
                    self.request("tools/list", json!({})),
                ])
            }
            1 => {
                let tools = result["tools"]
                    .as_array()
                    .ok_or("MCP tools/list 未返回工具列表")?;
                for tool in tools {
                    let name = tool["name"].as_str().ok_or("MCP 工具缺少名称")?;
                    if name.is_empty()
                        || !tool["inputSchema"].is_object()
                        || self.tools.iter().any(|t| t["name"] == name)
                    {
                        return Err("MCP 工具名称重复或输入定义无效".into());
                    }
                    self.tools.push(tool.clone());
                }
                if self.tools.len() > 2000 {
                    return Err("MCP 工具列表超过 2000 项".into());
                }
                if let Some(cursor) = result["nextCursor"].as_str() {
                    if cursor.is_empty()
                        || self.cursors.len() >= 50
                        || !self.cursors.insert(cursor.into())
                    {
                        return Err("MCP 工具分页重复或超过 50 页".into());
                    }
                    return Ok(vec![self.request("tools/list", json!({"cursor":cursor}))]);
                }
                if let Some((name, args)) = self.call.clone() {
                    let tool = self
                        .tools
                        .iter()
                        .find(|t| t["name"] == name)
                        .ok_or_else(|| format!("MCP 服务未提供工具 {name}"))?;
                    if self.require_read_only && tool["annotations"]["readOnlyHint"] != true {
                        return Err("HTTP MCP 审查角色只能调用声明 readOnlyHint=true 的模型工具；服务端仍须执行只读约束".into());
                    }
                    if !args.is_object() {
                        return Err("MCP 工具参数须为 JSON 对象".into());
                    }
                    for required in tool["inputSchema"]["required"]
                        .as_array()
                        .into_iter()
                        .flatten()
                    {
                        if required.as_str().is_some_and(|key| args.get(key).is_none()) {
                            return Err(format!("MCP 工具缺少必填参数 {required}"));
                        }
                    }
                    self.phase = 2;
                    Ok(vec![self.request(
                        "tools/call",
                        json!({"name":name,"arguments":args}),
                    )])
                } else {
                    self.done = Some(Ok(
                        json!({"tools":self.tools,"protocol_version":self.version}),
                    ));
                    Ok(vec![])
                }
            }
            2 => {
                if !result["content"].is_array() && !result["structuredContent"].is_object() {
                    return Err("MCP 工具回应缺少 content 或 structuredContent".into());
                }
                self.done = Some(Ok(result.clone()));
                Ok(vec![])
            }
            _ => Err("MCP 会话状态无效".into()),
        }
    }
}
pub struct Limits<'a> {
    pub timeout: Duration,
    pub idle_timeout: Duration,
    pub output_bytes: usize,
    pub resources: crate::process_resources::ProcessLimits,
    pub stop: &'a dyn Fn() -> bool,
}
pub fn invoke(
    server: &Server,
    request: Option<&ExecutionRequest>,
    call: Option<(String, Value)>,
    read_only: bool,
    limits: Limits<'_>,
    mut emit: impl FnMut(OutputEvent),
) -> Result<Value, String> {
    server.validate()?;
    if limits.output_bytes == 0 || limits.timeout.is_zero() {
        return Err("MCP 调用必须设置时间和输出上限".into());
    }
    if server.transport == "http"
        && (limits.resources.memory_bytes > 0 || limits.resources.file_bytes > 0)
    {
        return Err(
            "HTTP MCP 服务运行在独立进程中，不能继承本机进程硬上限；请设为 0 或使用 stdio".into(),
        );
    }
    if call.as_ref().is_some_and(|(n, a)| {
        n.is_empty() || n.len() > 200 || !a.is_object() || a.to_string().len() > 2 * 1024 * 1024
    }) {
        return Err("MCP 工具名或参数无效".into());
    }
    let mut conversation = Conversation::new(call, read_only && server.transport == "http");
    let result = if server.transport == "stdio" {
        let request = request.ok_or("MCP stdio 缺少执行请求")?;
        stdio(request, &mut conversation, &limits, &mut emit)
    } else {
        http(server, &mut conversation, &limits, &mut emit)
    };
    result.map_err(|e| server.redact(&e))
}
fn line(v: &Value) -> Vec<u8> {
    let mut bytes = v.to_string().into_bytes();
    bytes.push(b'\n');
    bytes
}
fn stdio(
    request: &ExecutionRequest,
    conversation: &mut Conversation,
    limits: &Limits<'_>,
    emit: &mut dyn FnMut(OutputEvent),
) -> Result<Value, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    sender
        .send(line(&conversation.initialize()))
        .map_err(error)?;
    let state = RefCell::new(conversation);
    let buffer = RefCell::new(Vec::new());
    let stop = || (limits.stop)() || state.borrow().done.is_some();
    let result = execution::run_with_limits(
        request,
        ExecutionTimeouts {
            turn_timeout: limits.timeout,
            idle_timeout: limits.idle_timeout,
        }
        .with_stop_request(&stop)
        .with_input_stream(receiver)
        .with_output_limit(limits.output_bytes)
        .with_process_limits(limits.resources)
        .without_capture(),
        |event| {
            if event.stream == OutputStream::Stdout && state.borrow().done.is_none() {
                let mut pending = buffer.borrow_mut();
                pending.extend_from_slice(&event.bytes);
                while let Some(end) = pending.iter().position(|b| *b == b'\n') {
                    let bytes = pending.drain(..=end).collect::<Vec<_>>();
                    let parsed = serde_json::from_slice::<Value>(&bytes)
                        .map_err(|_| {
                            "MCP stdio 输出了非 JSON 消息；诊断内容应写入 stderr".to_owned()
                        })
                        .and_then(|v| state.borrow_mut().feed(v));
                    match parsed {
                        Ok(messages) => {
                            for message in messages {
                                let _ = sender.send(line(&message));
                            }
                        }
                        Err(e) => {
                            state.borrow_mut().done = Some(Err(e));
                            break;
                        }
                    }
                    if state.borrow().done.is_some() {
                        break;
                    }
                }
            }
            emit(event);
        },
    )
    .map_err(error)?;
    drop(sender);
    if (limits.stop)() {
        return Err("MCP 调用已停止，当前候选保留".into());
    }
    if result.interruption.is_some_and(|r| r != "stop requested") {
        return Err(format!("MCP 调用中断：{}", result.interruption.unwrap()));
    }
    let completed = state.borrow_mut().done.take();
    completed.unwrap_or_else(|| Err(format!("MCP 服务在回应完成前退出：{}", result.status)))
}
fn http(
    server: &Server,
    conversation: &mut Conversation,
    limits: &Limits<'_>,
    emit: &mut dyn FnMut(OutputEvent),
) -> Result<Value, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(error)?
        .block_on(async {
            let client = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(error)?;
            let deadline = Instant::now() + limits.timeout;
            let mut session: Option<String> = None;
            let mut in_flight: Option<(Value, String)> = None;
            let mut outbound = std::collections::VecDeque::from([conversation.initialize()]);
            let mut total = 0usize;
            let result = {
            let operation = async {
                while let Some(message) = outbound.pop_front() {
                    if let (Some(id), Some(method)) = (message.get("id"), message["method"].as_str()) {
                        in_flight = Some((id.clone(), method.into()));
                    }
                    let mut post = client
                        .post(&server.endpoint).headers(server.header_map()?)
                        .header("Accept", "application/json, text/event-stream")
                        .json(&message);
                    if let Some(token) = &server.token {
                        post = post.bearer_auth(token);
                    }
                    if let Some(id) = &session {
                        post = post.header("MCP-Session-Id", id);
                    }
                    if conversation.phase > 0 {
                        post = post.header("MCP-Protocol-Version", &conversation.version);
                    }
                    let response = if limits.idle_timeout.is_zero() {
                        post.send().await
                    } else {
                        tokio::time::timeout(limits.idle_timeout, post.send())
                            .await.map_err(|_| "MCP HTTP 等待回应头超时")?
                    };
                    let mut response = response.map_err(|e| format!("MCP HTTP 连接失败：{}", e.without_url()))?;
                    if !response.status().is_success() {
                        return Err(format!(
                            "MCP HTTP 返回 {}，请核对服务地址与认证",
                            response.status()
                        ));
                    }
                    if session.is_none() {
                        session = response
                            .headers()
                            .get("mcp-session-id")
                            .map(|v| v.to_str().map(str::to_owned))
                            .transpose()
                            .map_err(error)?;
                    }
                    if message.get("id").is_none() || message.get("method").is_none() {
                        continue;
                    }
                    let sse = response
                        .headers()
                        .get("content-type")
                        .and_then(|v| v.to_str().ok())
                        .is_some_and(|s| s.starts_with("text/event-stream"));
                    let mut pending = Vec::new();
                    let mut data = String::new();
                    let waiting = conversation.id;
                    let mut last_output = Instant::now();
                    loop {
                        let chunk = if limits.idle_timeout.is_zero() {
                            response.chunk().await
                        } else {
                            tokio::time::timeout(
                                limits.idle_timeout.saturating_sub(last_output.elapsed()),
                                response.chunk(),
                            )
                            .await
                            .map_err(|_| "MCP HTTP 等待输出超时")?
                        }
                        .map_err(|e| format!("MCP HTTP 读取失败：{}", e.without_url()))?;
                        let Some(chunk) = chunk else { break };
                        last_output = Instant::now();
                        total = total.saturating_add(chunk.len());
                        if total > limits.output_bytes {
                            return Err("MCP 回应超过输出上限".into());
                        }
                        pending.extend_from_slice(&chunk);
                        if sse {
                            while let Some(end) = pending.iter().position(|b| *b == b'\n') {
                                let bytes = pending.drain(..=end).collect::<Vec<_>>();
                                let text = std::str::from_utf8(&bytes)
                                    .map_err(|_| "MCP SSE 不是 UTF-8")?
                                    .trim_end_matches(['\r', '\n']);
                                if text.is_empty() {
                                    if !data.is_empty() {
                                        let value = serde_json::from_str::<Value>(data.trim_end())
                                            .map_err(|_| "MCP SSE 消息不是 JSON")?;
                                        if value.get("id") == in_flight.as_ref().map(|(id, _)| id) {
                                            in_flight = None;
                                        }
                                        data.clear();
                                        emit(OutputEvent {
                                            stream: OutputStream::Stdout,
                                            bytes: line(&value),
                                        });
                                        for next in conversation.feed(value)? {
                                            if next.get("method").is_none() {
                                                let mut reply=client.post(&server.endpoint).headers(server.header_map()?).header("Accept","application/json, text/event-stream").header("MCP-Protocol-Version",&conversation.version).json(&next);
                                                if let Some(id)=&session {reply=reply.header("MCP-Session-Id",id);}
                                                if let Some(token)=&server.token {reply=reply.bearer_auth(token);}
                                                let response=reply.send().await.map_err(|e|format!("MCP 服务请求回应失败：{}",e.without_url()))?;
                                                if !response.status().is_success(){return Err(format!("MCP 服务请求回应失败：{}",response.status()));}
                                            } else {outbound.push_back(next);}
                                        }
                                    }
                                } else if let Some(value) = text.strip_prefix("data:") {
                                    data.push_str(value.strip_prefix(' ').unwrap_or(value));
                                    data.push('\n');
                                }
                            }
                            if conversation.done.is_some() || conversation.id != waiting {
                                break;
                            }
                        }
                    }
                    if !sse {
                        let value: Value = serde_json::from_slice(&pending)
                            .map_err(|_| "MCP HTTP 回应不是 JSON")?;
                        if value.get("id") == in_flight.as_ref().map(|(id, _)| id) {
                            in_flight = None;
                        }
                        emit(OutputEvent {
                            stream: OutputStream::Stdout,
                            bytes: line(&value),
                        });
                        outbound.extend(conversation.feed(value)?);
                    }
                    if conversation.done.is_some() {
                        break;
                    }
                }
                conversation
                    .done
                    .take()
                    .unwrap_or_else(|| Err("MCP HTTP 在请求完成前关闭".into()))
            };
            tokio::pin!(operation);
            loop {
                tokio::select! {
                    result=&mut operation=>break result,
                    _=tokio::time::sleep(Duration::from_millis(25))=>{
                        if (limits.stop)() {break Err("MCP 本地等待已停止，当前候选保留；远端停止状态请核对清理回执".into());}
                        if Instant::now()>=deadline {break Err("MCP 调用超过本轮时间上限".into());}
                    }
                }
            }
            };
            // Dropping an HTTP stream is not an MCP cancellation. Never cancel
            // initialize, never resend tools/call, and release sessions even
            // when the stop flag remains set. Cleanup has its own short bound.
            let mut cleanup = json!({"type":"mcp_cleanup","transport":"http",
                "cancel":{"attempted":false},"session_delete":{"attempted":false},
                "remote_stop_confirmed":false});
            let headers = server.header_map()?;
            let prepare = |builder: reqwest::RequestBuilder| {
                let mut builder=builder.headers(headers.clone()).header("MCP-Protocol-Version", &conversation.version);
                if let Some(id)=&session {builder=builder.header("MCP-Session-Id",id);}
                if let Some(token)=&server.token {builder=builder.bearer_auth(token);}
                builder
            };
            if result.is_err() {
                if let Some((id, method))=in_flight.filter(|(_, method)| method!="initialize") {
                    let request=prepare(client.post(&server.endpoint))
                        .header("Accept","application/json, text/event-stream")
                        .json(&json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id,"reason":"Auto Monitor stopped waiting for this request"}}));
                    let status=cleanup_request(request).await;
                    cleanup["cancel"]=json!({"attempted":true,"request_id":id,"method":method,"result":status});
                }
            }
            if session.is_some() {
                let status=cleanup_request(prepare(client.delete(&server.endpoint))).await;
                cleanup["session_delete"]=json!({"attempted":true,"result":status});
            }
            emit(OutputEvent {stream:OutputStream::Stderr,bytes:line(&cleanup)});
            result
        })
}

async fn cleanup_request(request: reqwest::RequestBuilder) -> Value {
    match tokio::time::timeout(Duration::from_millis(250), request.send()).await {
        Ok(Ok(response)) => {
            json!({"http_status":response.status().as_u16(),"accepted":response.status().is_success()})
        }
        Ok(Err(_)) => json!({"error":"transport_error","accepted":false}),
        Err(_) => json!({"error":"timeout","accepted":false}),
    }
}
pub fn report(result: &Value) -> Result<Value, String> {
    if result["isError"] == true {
        return Err(format!("MCP 模型工具执行失败：{result}"));
    }
    if let Some(value) = result.get("structuredContent") {
        return Ok(value.clone());
    }
    let text = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["type"] == "text")
        .filter_map(|v| v["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let extracted = crate::protocol::extract_native_output(&text);
    serde_json::from_str(&extracted).map_err(|_| "MCP 模型工具未返回角色 JSON 报告".into())
}
pub fn service(directory: &Path, action: &str, payload: &Value) -> Result<Value, String> {
    match action {
        "mcp-discover" | "mcp-import" => discovery::operate(directory, action, payload),
        "mcp-settings" => settings(directory, None, false),
        "mcp-save" => settings(directory, Some(payload), false),
        "mcp-delete" => settings(directory, Some(payload), true),
        "mcp-tools" | "mcp-call" => {
            let server = load(
                directory,
                payload["server"].as_str().ok_or("缺少 MCP 服务编号")?,
            )?;
            let call = if action == "mcp-call" {
                Some((
                    payload["tool"].as_str().ok_or("缺少 MCP 工具名称")?.into(),
                    payload["arguments"].clone(),
                ))
            } else {
                None
            };
            let request = ExecutionRequest {
                program: server.program.clone(),
                args: server.args.iter().map(Into::into).collect(),
                cwd: server.cwd.clone(),
                environment: server
                    .environment
                    .iter()
                    .map(|(k, v)| (k.into(), v.into()))
                    .collect(),
            };
            let result = invoke(
                &server,
                Some(&request),
                call,
                false,
                Limits {
                    timeout: Duration::from_secs(server.timeout_seconds),
                    idle_timeout: Duration::from_secs(60),
                    output_bytes: MAX_BYTES,
                    resources: Default::default(),
                    stop: &|| false,
                },
                |_| {},
            )?;
            // Manual responses may contain service diagnostics; never echo configured credentials.
            let mut result = result;
            server.redact_value(&mut result);
            Ok(result)
        }
        _ => Err("未知 MCP 操作".into()),
    }
}
