use auto_monitor_core::{console_session::Session, execution::ExecutionRequest, mcp};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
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
    // Accepted sockets can inherit nonblocking listener mode on Windows/macOS.
    stream.set_nonblocking(false).unwrap();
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

#[test]
fn http_interrupted_tools_cancel_the_exact_request_and_release_the_session_without_replay() {
    for case in [
        "stop",
        "deadline",
        "idle",
        "idle-headers",
        "stateless",
        "cleanup-denied",
        "cleanup-hangs",
        "success",
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let endpoint = format!("http://{}/mcp", listener.local_addr().unwrap());
        let ready = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let trace = Arc::new(Mutex::new(Vec::new()));
        let (peer_ready, peer_finished, peer_trace) =
            (ready.clone(), finished.clone(), trace.clone());
        let peer = std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(8);
            let mut held = Vec::new();
            while !peer_finished.load(Ordering::SeqCst) && Instant::now() < until {
                let (mut stream, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    Err(error) => panic!("{error}"),
                };
                let (headers, message) = read_request(&mut stream);
                assert!(headers
                    .to_ascii_lowercase()
                    .contains("authorization: bearer synthetic-cancel-secret"));
                assert!(headers
                    .to_ascii_lowercase()
                    .contains("x-private-key: synthetic-cancel-header"));
                let deleting = headers.starts_with("DELETE ");
                let method = if deleting {
                    "DELETE"
                } else {
                    message["method"].as_str().unwrap()
                };
                if method != "initialize" {
                    assert!(headers.contains("2025-11-25"));
                    assert_eq!(
                        headers
                            .to_ascii_lowercase()
                            .contains("mcp-session-id: cancel-session"),
                        case != "stateless"
                    );
                }
                peer_trace
                    .lock()
                    .unwrap()
                    .push(json!({"method":method,"message":message}));
                if matches!(method, "notifications/cancelled" | "DELETE") {
                    if case == "cleanup-hangs" {
                        held.push(stream);
                        continue;
                    }
                    let status = if case == "cleanup-denied" {
                        "405 Method Not Allowed"
                    } else if deleting {
                        "204 No Content"
                    } else {
                        "202 Accepted"
                    };
                    write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                    continue;
                }
                if method == "notifications/initialized" {
                    stream.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    continue;
                }
                let result = match method {
                    "initialize" => {
                        json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}}})
                    }
                    "tools/list" => {
                        json!({"tools":[{"name":"model","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}}]})
                    }
                    "tools/call" => {
                        peer_ready.store(true, Ordering::SeqCst);
                        if case != "success" {
                            // Keep the tool running while separate connections receive cancellation.
                            if case != "idle-headers" {
                                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 999999\r\nConnection: close\r\n\r\n").unwrap();
                            }
                            held.push(stream);
                            continue;
                        }
                        json!({"structuredContent":{"answer":"completed"},"content":[]})
                    }
                    _ => panic!("unexpected method {method}"),
                };
                let body = json!({"jsonrpc":"2.0","id":message["id"],"result":result}).to_string();
                let session = if case == "stateless" {
                    ""
                } else {
                    "MCP-Session-Id: cancel-session\r\n"
                };
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{session}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            }
        });
        let server: mcp::Server = serde_json::from_value(json!({"transport":"http","endpoint":endpoint,
            "token":"synthetic-cancel-secret","headers":{"X-Private-Key":"synthetic-cancel-header"}})).unwrap();
        let stop = || {
            !["success", "deadline", "idle", "idle-headers"].contains(&case)
                && ready.load(Ordering::SeqCst)
        };
        let mut policy = limits(&stop);
        policy.timeout = Duration::from_millis(if case == "deadline" { 1000 } else { 3000 });
        policy.idle_timeout = Duration::from_millis(if ["idle", "idle-headers"].contains(&case) {
            200
        } else {
            1500
        });
        let mut cleanup = Value::Null;
        let started = Instant::now();
        let outcome = mcp::invoke(
            &server,
            None,
            Some(("model".into(), json!({"prompt":"must execute once"}))),
            true,
            policy,
            |event| {
                if let Ok(value) = serde_json::from_slice::<Value>(&event.bytes) {
                    if value["type"] == "mcp_cleanup" {
                        cleanup = value;
                    }
                }
            },
        );
        finished.store(true, Ordering::SeqCst);
        peer.join().unwrap();
        assert!(
            ready.load(Ordering::SeqCst),
            "{case}: tools/call was never reached: {outcome:?}"
        );
        if case == "success" {
            assert!(outcome.is_ok());
        } else {
            assert!(outcome.is_err());
        }
        if case == "idle-headers" {
            assert!(outcome.as_ref().unwrap_err().contains("等待回应头超时"));
        }
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "cleanup must remain bounded: {case}"
        );
        let trace = trace.lock().unwrap();
        let calls: Vec<_> = trace
            .iter()
            .filter(|row| row["method"] == "tools/call")
            .collect();
        assert_eq!(calls.len(), 1, "no model replay: {case}");
        let cancellations: Vec<_> = trace
            .iter()
            .filter(|row| row["method"] == "notifications/cancelled")
            .collect();
        assert_eq!(
            cancellations.len(),
            usize::from(case != "success"),
            "{case}"
        );
        if let Some(cancel) = cancellations.first() {
            assert_eq!(
                cancel["message"]["params"]["requestId"],
                calls[0]["message"]["id"]
            );
            assert!(cancel["message"].get("id").is_none());
        }
        assert_eq!(
            trace.iter().filter(|row| row["method"] == "DELETE").count(),
            usize::from(case != "stateless"),
            "{case}"
        );
        assert_eq!(cleanup["remote_stop_confirmed"], false);
        assert_eq!(cleanup["cancel"]["attempted"], case != "success");
        if case == "cleanup-denied" {
            assert_eq!(cleanup["cancel"]["result"]["http_status"], 405);
            assert_eq!(cleanup["session_delete"]["result"]["accepted"], false);
        }
        if case == "cleanup-hangs" {
            assert_eq!(cleanup["cancel"]["result"]["error"], "timeout");
            assert_eq!(cleanup["session_delete"]["result"]["error"], "timeout");
        }
        assert!(!cleanup.to_string().contains("synthetic-cancel"));
    }
}

#[test]
fn remote_process_limits_are_rejected_before_creation_edits_and_role_calls() {
    use auto_monitor_core::agent_workflow;
    use std::sync::atomic::AtomicU8;
    let fixture = Fixture::new();
    let project = fixture.0.join("project");
    let data = fixture.0.join("data");
    fs::create_dir(&project).unwrap();
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.name", "MCP 配置测试"],
        vec!["config", "user.email", "mcp@localhost"],
    ] {
        assert!(Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .status()
            .unwrap()
            .success());
    }
    fs::write(project.join("README.md"), "original").unwrap();
    for args in [vec!["add", "."], vec!["commit", "-m", "准备 MCP 配置测试"]] {
        assert!(Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .status()
            .unwrap()
            .success());
    }
    let session = Session::open(&data, &[], vec![]).unwrap();
    let save = |id: &str, profile: Value| {
        let settings = session
            .service_operation("mcp-settings", json!({}))
            .unwrap();
        let revision = settings["servers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .map(|row| row["revision"].clone())
            .unwrap_or(settings["new_revision"].clone());
        session
            .service_operation(
                "mcp-save",
                json!({"id":id,"revision":revision,"profile":profile}),
            )
            .unwrap();
    };
    let remote_profile = json!({"transport":"http","endpoint":"https://not-contacted.invalid/mcp"});
    save("remote", remote_profile.clone());
    save(
        "local",
        json!({"transport":"stdio","program":std::env::current_exe().unwrap(),"cwd":project}),
    );
    let local = json!({"provider":"mcp","mcp":{"server":"local","tool":"model"}});
    let remote = json!({"provider":"mcp","mcp":{"server":"remote","tool":"model"}});
    let field = if cfg!(target_os = "macos") {
        "file_size_mb"
    } else {
        "memory_mb"
    };
    let mut input = json!({"name":"配置变更不消耗模型调用","agent":{"cwd":project,"requirement":"验证 MCP 执行边界","worker":local,"reviewer":remote}});
    input["agent"][field] = json!(16);
    let error = session
        .create_task(serde_json::from_value(input.clone()).unwrap())
        .unwrap_err();
    assert!(error.contains("Reviewer 使用 HTTP MCP"), "{error}");
    assert!(!data.join("native-runs/task-1").exists());
    assert!(session.list_tasks().is_empty());
    input["agent"][field] = json!(0);
    let created = session
        .create_task(serde_json::from_value(input.clone()).unwrap())
        .unwrap();
    let id = created["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let before = fs::read(run.join("workflow.json")).unwrap();
    let error = session
        .task_operation(id, "budget", json!({(field):16}))
        .unwrap_err();
    assert!(error.contains("HTTP MCP"));
    assert_eq!(fs::read(run.join("workflow.json")).unwrap(), before);
    session
        .task_operation(id, "roles", json!({"reviewer":local}))
        .unwrap();
    let reconfigured = agent_workflow::read(&run).unwrap();
    assert_eq!(
        reconfigured.config.referee.unwrap().mcp.unwrap().server,
        "local"
    );
    // An explicit override stays independent even if it uses the old Reviewer.
    session
        .task_operation(id, "roles", json!({"referee":remote}))
        .unwrap();
    assert!(session
        .task_operation(id, "budget", json!({(field):16}))
        .unwrap_err()
        .contains("Referee 使用 HTTP MCP"));
    session
        .task_operation(id, "roles", json!({"referee":null}))
        .unwrap();
    session
        .task_operation(id, "budget", json!({(field):16}))
        .unwrap();
    let before = fs::read(run.join("workflow.json")).unwrap();
    let error = session
        .task_operation(id, "roles", json!({"reviewer":remote}))
        .unwrap_err();
    assert!(error.contains("HTTP MCP"));
    assert_eq!(fs::read(run.join("workflow.json")).unwrap(), before);
    // A saved service can change transport independently of the task settings.
    save("local", remote_profile);
    let outcome = agent_workflow::run(&run, &AtomicU8::new(0), |_, _| {}).unwrap();
    assert!(matches!(
        outcome,
        agent_workflow::WorkflowOutcome::Waiting(_)
    ));
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 0);
    assert_eq!(state.elapsed_seconds, 0.0);
    assert!(!run.join("turns").exists());
    assert!(state.last_error.contains("Worker 使用 HTTP MCP"));
    session
        .task_operation(id, "budget", json!({(field):0}))
        .unwrap();
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, 0);
    assert_eq!(
        fs::read_to_string(state.workspace.join("README.md")).unwrap(),
        "original"
    );
}
