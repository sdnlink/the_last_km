use auto_monitor_core::{console_session::Session, execution::ExecutionRequest, mcp};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::Command,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "mcp-client-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        Self(root.canonicalize().unwrap())
    }
    fn server(&self, mode: &str) -> mcp::Server {
        let program = self
            .0
            .join(format!("model-server{}", std::env::consts::EXE_SUFFIX));
        let result = Command::new(std::env::var_os("RUSTC").unwrap_or("rustc".into()))
            .args([
                "--edition=2021",
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/mcp_server.rs"),
                "-o",
            ])
            .arg(&program)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_value(json!({"transport":"stdio","program":program,"args":[mode],"cwd":self.0,"environment":{"MCP_TRACE":self.0.join("called.json")},"timeout_seconds":2})).unwrap()
    }
}
fn limits(stop: &dyn Fn() -> bool) -> mcp::Limits<'_> {
    mcp::Limits {
        timeout: Duration::from_secs(3),
        idle_timeout: Duration::from_secs(2),
        output_bytes: 1024 * 1024,
        resources: Default::default(),
        stop,
    }
}
fn request(s: &mcp::Server) -> ExecutionRequest {
    ExecutionRequest {
        program: s.program.clone(),
        args: s.args.iter().map(Into::into).collect(),
        cwd: s.cwd.clone(),
        environment: s
            .environment
            .iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect(),
    }
}
#[test]
fn stdio_discovers_paginated_tools_without_calling_then_invokes_the_selected_model() {
    let f = Fixture::new();
    let server = f.server("normal");
    let req = request(&server);
    let result = mcp::invoke(&server, Some(&req), None, false, limits(&|| false), |_| {}).unwrap();
    assert_eq!(result["tools"][0]["name"], "model");
    assert!(!f.0.join("called.json").exists());
    let result = mcp::invoke(
        &server,
        Some(&req),
        Some((
            "model".into(),
            json!({"prompt":"识别需求","model":"chosen"}),
        )),
        false,
        limits(&|| false),
        |_| {},
    )
    .unwrap();
    assert_eq!(mcp::report(&result).unwrap()["answer"], "模型已调用");
    let input: Value = serde_json::from_slice(&fs::read(f.0.join("called.json")).unwrap()).unwrap();
    assert_eq!(input["params"]["arguments"]["prompt"], "识别需求");
    let error = mcp::invoke(
        &server,
        Some(&req),
        Some(("missing".into(), json!({}))),
        false,
        limits(&|| false),
        |_| {},
    )
    .unwrap_err();
    assert!(error.contains("未提供工具"));
    let error = mcp::invoke(
        &server,
        Some(&req),
        Some(("model".into(), json!({}))),
        false,
        limits(&|| false),
        |_| {},
    )
    .unwrap_err();
    assert!(error.contains("必填参数"));
}
#[test]
fn stdio_protocol_failure_stop_timeout_and_tool_failure_preserve_actual_outcomes() {
    let f = Fixture::new();
    let mut server = f.server("invalid");
    let error = mcp::invoke(
        &server,
        Some(&request(&server)),
        None,
        false,
        limits(&|| false),
        |_| {},
    )
    .unwrap_err();
    assert!(error.contains("非 JSON"));
    server.args = vec!["badid".into()];
    assert!(mcp::invoke(
        &server,
        Some(&request(&server)),
        None,
        false,
        limits(&|| false),
        |_| {}
    )
    .unwrap_err()
    .contains("编号"));
    server.args = vec!["stall".into()];
    let start = Instant::now();
    let stop = || start.elapsed() > Duration::from_millis(100);
    assert!(mcp::invoke(
        &server,
        Some(&request(&server)),
        None,
        false,
        limits(&stop),
        |_| {}
    )
    .unwrap_err()
    .contains("已停止"));
    assert!(start.elapsed() < Duration::from_secs(2));
    let mut short = limits(&|| false);
    short.timeout = Duration::from_millis(100);
    assert!(
        mcp::invoke(&server, Some(&request(&server)), None, false, short, |_| {})
            .unwrap_err()
            .contains("中断")
    );
    server.args = vec!["tool-error".into()];
    let result = mcp::invoke(
        &server,
        Some(&request(&server)),
        Some(("model".into(), json!({"prompt":"test"}))),
        false,
        limits(&|| false),
        |_| {},
    )
    .unwrap();
    assert_eq!(result["isError"], true);
    assert!(mcp::report(&result)
        .unwrap_err()
        .contains("model unavailable"));
}
#[test]
fn private_settings_roundtrip_conflict_and_removal_use_the_shared_service() {
    let f = Fixture::new();
    let server = f.server("normal");
    let session = Session::open(&f.0.join("data"), &[], vec![]).unwrap();
    let blank = session
        .service_operation("mcp-settings", json!({}))
        .unwrap();
    let mut profile = serde_json::to_value(server).unwrap();
    profile["token"] = json!("synthetic-private-token");
    profile["environment"] = json!({"PRIVATE_MODEL_KEY":"synthetic-private-env"});
    let saved = session
        .service_operation(
            "mcp-save",
            json!({"id":"models","revision":blank["new_revision"],"profile":profile}),
        )
        .unwrap();
    let public = saved.to_string();
    assert!(!public.contains("synthetic-private"));
    assert_eq!(saved["servers"][0]["token_set"], true);
    let mut public_profile = saved["servers"][0]["profile"].clone();
    public_profile["timeout_seconds"] = json!(7);
    session.service_operation("mcp-save",json!({"id":"models","revision":saved["servers"][0]["revision"],"profile":public_profile})).unwrap();
    assert!(session
        .service_operation(
            "mcp-delete",
            json!({"id":"models","revision":saved["servers"][0]["revision"]})
        )
        .unwrap_err()
        .contains("已变化"));
    let loaded = mcp::load(&f.0.join("data"), "models").unwrap();
    assert_eq!(loaded.token.as_deref(), Some("synthetic-private-token"));
    assert_eq!(
        loaded.environment["PRIVATE_MODEL_KEY"],
        "synthetic-private-env"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(f.0.join("data/mcp-settings.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    let latest = session
        .service_operation("mcp-settings", json!({}))
        .unwrap();
    session
        .service_operation(
            "mcp-delete",
            json!({"id":"models","revision":latest["servers"][0]["revision"]}),
        )
        .unwrap();
    assert!(mcp::load(&f.0.join("data"), "models").is_err());
}
fn read_request(stream: &mut std::net::TcpStream) -> (String, Value) {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut bytes = vec![];
    loop {
        let mut b = [0];
        stream.read_exact(&mut b).unwrap();
        bytes.push(b[0]);
        if bytes.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let headers = String::from_utf8(bytes).unwrap();
    let length = headers
        .lines()
        .find_map(|line| {
            line.to_lowercase()
                .strip_prefix("content-length:")
                .and_then(|v| v.trim().parse::<usize>().ok())
        })
        .unwrap_or(0);
    let mut body = vec![0; length];
    stream.read_exact(&mut body).unwrap();
    (
        headers,
        if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        },
    )
}
#[test]
fn streamable_http_auth_session_sse_and_read_only_contract_reach_the_real_peer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/mcp", listener.local_addr().unwrap());
    let observed = Arc::new(Mutex::new(vec![]));
    let trace = observed.clone();
    let peer = std::thread::spawn(move || {
        for connection in listener.incoming() {
            let mut stream = connection.unwrap();
            let (headers, input) = read_request(&mut stream);
            trace.lock().unwrap().push(input.clone());
            assert!(headers
                .to_ascii_lowercase()
                .contains("authorization: bearer synthetic-http-token"));
            assert!(headers
                .to_ascii_lowercase()
                .contains("x-model-key: synthetic-custom-header"));
            if headers.starts_with("DELETE ") {
                let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                break;
            }
            let method = input["method"].as_str().unwrap();
            if method != "initialize" {
                assert!(headers
                    .to_ascii_lowercase()
                    .contains("mcp-session-id: test-session"));
                assert!(headers.contains("2025-11-25"));
            }
            if method == "notifications/initialized" {
                stream
                    .write_all(
                        b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .unwrap();
                continue;
            }
            let result = match method {
                "initialize" => json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}}}),
                "tools/list" => {
                    json!({"tools":[{"name":"model","inputSchema":{"type":"object","required":["prompt"]},"annotations":{"readOnlyHint":true}}]})
                }
                "tools/call" => {
                    assert_eq!(input["params"]["arguments"]["prompt"], "真实 HTTP 调用");
                    json!({"content":[],"structuredContent":{"answer":"真实模型工具回执"}})
                }
                _ => panic!("unexpected method"),
            };
            let response = json!({"jsonrpc":"2.0","id":input["id"],"result":result});
            let body = if method == "tools/call" {
                format!("event: message\r\ndata: {response}\r\n\r\n")
            } else {
                response.to_string()
            };
            let kind = if method == "tools/call" {
                "text/event-stream"
            } else {
                "application/json"
            };
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nMCP-Session-Id: test-session\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        }
    });
    let server: mcp::Server = serde_json::from_value(
        json!({"transport":"http","endpoint":endpoint,"token":"synthetic-http-token","headers":{"X-Model-Key":"synthetic-custom-header"}}),
    )
    .unwrap();
    let result = mcp::invoke(
        &server,
        None,
        Some(("model".into(), json!({"prompt":"真实 HTTP 调用"}))),
        true,
        limits(&|| false),
        |_| {},
    )
    .unwrap();
    assert_eq!(mcp::report(&result).unwrap()["answer"], "真实模型工具回执");
    peer.join().unwrap();
    assert_eq!(observed.lock().unwrap().len(), 5);
}
#[test]
fn model_role_templates_preserve_json_types_and_do_not_require_local_cli() {
    let role:mcp::Role=serde_json::from_value(json!({"server":"models","tool":"model","arguments":{"prompt":"{prompt}","context":"{context}","model":"{model}","read_only":"{read_only}","cwd":"{cwd}"}})).unwrap();
    role.validate().unwrap();
    let context = json!({"stage":"review","requirements":["测试"]});
    let result = role.bind(
        "prompt contract",
        &context,
        std::path::Path::new("/candidate"),
        "chosen-model",
        "high",
        true,
    );
    assert_eq!(result["context"], context);
    assert_eq!(result["read_only"], true);
    assert_eq!(result["model"], "chosen-model");
    assert_eq!(result["prompt"], "prompt contract");
    let f = Fixture::new();
    fs::create_dir(f.0.join(".git")).unwrap();
    let config = json!({"requirement":"MCP 开发","cwd":f.0,"worker":{"provider":"mcp","mcp":role},"reviewer":{"provider":"mcp","mcp":role}});
    let task: auto_monitor_core::agent_workflow::AgentTask =
        serde_json::from_value(config).unwrap();
    task.validate().unwrap();
}

#[test]
fn http_authentication_failure_and_cancellation_do_not_retry_a_model_request() {
    for denied in [true, false] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/mcp", listener.local_addr().unwrap());
        let peer = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (_, request) = read_request(&mut stream);
            assert_eq!(request["method"], "initialize");
            if denied {
                stream.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            } else {
                std::thread::sleep(Duration::from_millis(400));
            }
        });
        let server: mcp::Server =
            serde_json::from_value(json!({"transport":"http","endpoint":endpoint})).unwrap();
        let start = Instant::now();
        let stop = || !denied && start.elapsed() > Duration::from_millis(100);
        let error = mcp::invoke(&server, None, None, false, limits(&stop), |_| {}).unwrap_err();
        if denied {
            assert!(error.contains("401"));
        } else {
            assert!(error.contains("已停止"));
            assert!(start.elapsed() < Duration::from_millis(350));
        }
        peer.join().unwrap();
    }
}

#[test]
fn remote_http_requires_tls_and_never_accepts_credentials_in_the_url() {
    for endpoint in [
        "http://model.example/mcp",
        "https://user:pass@model.example/mcp",
        "https://model.example/mcp?token=secret",
    ] {
        let server: mcp::Server =
            serde_json::from_value(json!({"transport":"http","endpoint":endpoint})).unwrap();
        assert!(server.validate().is_err());
    }
}
