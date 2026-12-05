use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use serde_json::{json, Value};

const BIN: &str = env!("CARGO_BIN_EXE_auto-monitor-web");

#[test]
#[ignore = "spawned as a bounded module process by the HTTP stream test"]
fn module_fixture() {
    let is_a = Path::new("alpha").exists();
    fs::write("started", std::process::id().to_string()).unwrap();
    let (out, err) = if is_a {
        (b"ALPHA-LIVE\n".as_slice(), b"ALPHA-ERR\n".as_slice())
    } else {
        (b"BETA-LIVE\n".as_slice(), b"BETA-ERR\n".as_slice())
    };
    std::io::stdout().write_all(out).unwrap();
    std::io::stdout().flush().unwrap();
    std::io::stderr().write_all(err).unwrap();
    std::io::stderr().flush().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(12);
    if is_a {
        while !Path::new("append").exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "append watchdog expired"
            );
            thread::sleep(Duration::from_millis(10));
        }
        std::io::stdout().write_all(b"ALPHA-APPENDED\n").unwrap();
        std::io::stdout().flush().unwrap();
        std::io::stderr()
            .write_all(b"ALPHA-ERR-APPENDED\n")
            .unwrap();
        std::io::stderr().flush().unwrap();
        fs::write("appended", b"stdout and stderr flushed").unwrap();
    }
    while !Path::new("release").exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "release watchdog expired"
        );
        thread::sleep(Duration::from_millis(10));
    }
    fs::write("finished", b"released").unwrap();
    std::process::exit(if is_a { 0 } else { 7 });
}

struct Server {
    child: Child,
    authority: String,
}

impl Server {
    fn start(tasks: &[&Path], config: &Path) -> Self {
        let mut command = Command::new(BIN);
        command
            .args(["--bind", "127.0.0.1:0", "--module-config"])
            .arg(config)
            .stdout(Stdio::piped());
        for task in tasks {
            command.arg("--task-file").arg(task);
        }
        let mut child = command.spawn().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = tx.send(result);
        });
        let ready = rx.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        let authority = ready
            .trim()
            .strip_prefix("Listening on http://")
            .unwrap()
            .to_owned();
        Self { child, authority }
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
        origin: Option<&str>,
    ) -> String {
        let mut stream = TcpStream::connect(&self.authority).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
            self.authority
        )
        .unwrap();
        if let Some(origin) = origin {
            write!(stream, "Origin: {origin}\r\n").unwrap();
        }
        if let Some(body) = body {
            write!(
                stream,
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            )
            .unwrap();
        }
        write!(stream, "\r\n").unwrap();
        if let Some(body) = body {
            stream.write_all(body.as_bytes()).unwrap();
        }
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let status = response.lines().next().unwrap_or("");
        println!(
            "http-request method={method} path={path} origin={origin:?} body={body:?} response={status:?}"
        );
        response
    }

    fn start_module(&self, task: &str, module: &str) -> String {
        self.request(
            "POST",
            "/api/modules/start",
            Some(&json!({"taskId":task,"moduleId":module}).to_string()),
            Some(&format!("http://{}", self.authority)),
        )
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Events {
    receiver: mpsc::Receiver<Value>,
}

impl Events {
    fn connect(server: &Server) -> Self {
        let mut stream = TcpStream::connect(&server.authority).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(8)))
            .unwrap();
        write!(stream, "GET /api/events HTTP/1.1\r\nHost: {}\r\nAccept: text/event-stream\r\nConnection: keep-alive\r\n\r\n", server.authority).unwrap();
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                if line == "\r\n" {
                    break;
                }
            }
            let _ = ready_tx.send(());
            let mut payload = Vec::new();
            let mut sse_text = String::new();
            loop {
                let mut size_line = String::new();
                if reader.read_line(&mut size_line).is_err() || size_line.is_empty() {
                    break;
                }
                let size = match usize::from_str_radix(
                    size_line.trim().split(';').next().unwrap_or(""),
                    16,
                ) {
                    Ok(size) if size > 0 => size,
                    _ => break,
                };
                payload.resize(size, 0);
                if reader.read_exact(&mut payload).is_err() {
                    break;
                }
                let mut ending = [0; 2];
                if reader.read_exact(&mut ending).is_err() {
                    break;
                }
                sse_text.push_str(&String::from_utf8_lossy(&payload).replace("\r\n", "\n"));
                while let Some(end) = sse_text.find("\n\n") {
                    let frame = sse_text.drain(..end + 2).collect::<String>();
                    if let Some(data) = frame.lines().find_map(|line| line.strip_prefix("data: ")) {
                        if let Ok(value) = serde_json::from_str(data) {
                            if tx.send(value).is_err() {
                                return;
                            }
                        }
                    }
                }
            }
        });
        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        Self { receiver: rx }
    }

    fn recv(&self) -> Value {
        self.receiver.recv_timeout(Duration::from_secs(8)).unwrap()
    }
}

#[test]
fn browser_http_start_streams_isolated_dual_streams_before_release() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let task_a = root.join("a.json");
    let task_b = root.join("b.json");
    let config = root.join("modules.json");
    fs::write(&task_a, r#"{"id":"a","name":"甲任务","status":"Pending","modules":[{"id":"ma","name":"甲模块","status":"Pending"}]}"#).unwrap();
    fs::write(&task_b, r#"{"id":"b","name":"乙任务","status":"Pending","modules":[{"id":"mb","name":"乙模块","status":"Pending"}]}"#).unwrap();
    let dirs = [root.join("a"), root.join("b")];
    fs::create_dir_all(&dirs[0]).unwrap();
    fs::create_dir_all(&dirs[1]).unwrap();
    fs::write(dirs[0].join("alpha"), b"fixture A").unwrap();
    let fixture = std::env::current_exe().unwrap();
    fs::write(&config, serde_json::to_vec(&json!([
        {"task_id":"a","module_id":"ma","program":fixture,"args":["--ignored","--exact","module_fixture","--quiet","--nocapture"],"cwd":dirs[0]},
        {"task_id":"b","module_id":"mb","program":fixture,"args":["--ignored","--exact","module_fixture","--quiet","--nocapture"],"cwd":dirs[1]}
    ])).unwrap()).unwrap();

    let server = Server::start(&[&task_a, &task_b], &config);
    let events = Events::connect(&server);

    let wrong_origin = server.request(
        "POST",
        "/api/modules/start",
        Some(r#"{"taskId":"a","moduleId":"ma"}"#),
        Some("http://attacker.invalid"),
    );
    assert!(wrong_origin.starts_with("HTTP/1.1 403 "), "{wrong_origin}");
    let extra_field = server.request(
        "POST",
        "/api/modules/start",
        Some(r#"{"taskId":"a","moduleId":"ma","program":"/bin/true"}"#),
        Some(&format!("http://{}", server.authority)),
    );
    assert!(extra_field.starts_with("HTTP/1.1 400 "), "{extra_field}");
    let unknown = server.start_module("not-a-task", "ma");
    assert!(unknown.starts_with("HTTP/1.1 404 "), "{unknown}");
    assert!(unknown.contains("unknown task: not-a-task"), "{unknown}");

    // Reject modules that do not belong to the selected task before spawning
    // either controlled fixture. This includes a typo and a valid module ID
    // that belongs to the other task.
    for (task, module, expected_error) in [
        ("a", "wrong-module", "unknown module: a / wrong-module"),
        ("a", "mb", "unknown module: a / mb"),
        ("a", "missing-module", "unknown module: a / missing-module"),
    ] {
        let response = server.start_module(task, module);
        assert!(response.starts_with("HTTP/1.1 404 "), "{response}");
        assert!(response.contains(expected_error), "{response}");
        assert!(
            !dirs.iter().any(|path| path.join("started").exists()),
            "rejected request started a fixture: {task} / {module}"
        );
        assert!(
            !dirs.iter().any(|path| path.join("finished").exists()),
            "rejected request produced a finished marker: {task} / {module}"
        );
    }

    for (task, module) in [("a", "ma"), ("b", "mb")] {
        let response = server.start_module(task, module);
        assert!(response.starts_with("HTTP/1.1 202 "), "{response}");
    }

    let expected = [
        (
            "a",
            "ma",
            b"ALPHA-LIVE\n".as_slice(),
            b"ALPHA-ERR\n".as_slice(),
        ),
        (
            "b",
            "mb",
            b"BETA-LIVE\n".as_slice(),
            b"BETA-ERR\n".as_slice(),
        ),
    ];
    let mut bytes = [[Vec::new(), Vec::new()], [Vec::new(), Vec::new()]];
    while !(0..2).all(|index| {
        bytes[index][0]
            .windows(expected[index].2.len())
            .any(|part| part == expected[index].2)
            && bytes[index][1]
                .windows(expected[index].3.len())
                .any(|part| part == expected[index].3)
    }) {
        let update = events.recv();
        println!("sse-event={update}");
        let index = expected
            .iter()
            .position(|entry| entry.0 == update["task_id"])
            .unwrap();
        assert_eq!(update["module_id"], expected[index].1);
        assert!(matches!(
            update["kind"].as_str(),
            Some("started" | "output")
        ));
        assert!(
            !dirs[index].join("release").exists(),
            "event arrived after release"
        );
        assert!(
            !dirs[index].join("finished").exists(),
            "fixture ended before live output assertion"
        );
        if update["kind"] == "output" {
            let stream = if update["stream"] == "stdout" { 0 } else { 1 };
            bytes[index][stream].extend(
                update["bytes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|byte| byte.as_u64().unwrap() as u8),
            );
        }
    }

    // A emits a second pair of chunks while the browser is showing B.
    fs::write(dirs[0].join("append"), b"append while A is not selected").unwrap();
    let mut appended = [Vec::new(), Vec::new()];
    while !(appended[0]
        .windows(b"ALPHA-APPENDED\n".len())
        .any(|part| part == b"ALPHA-APPENDED\n")
        && appended[1]
            .windows(b"ALPHA-ERR-APPENDED\n".len())
            .any(|part| part == b"ALPHA-ERR-APPENDED\n"))
    {
        let update = events.recv();
        println!("sse-event={update}");
        assert_eq!(update["task_id"], "a");
        assert_eq!(update["module_id"], "ma");
        assert_eq!(update["kind"], "output");
        assert!(!dirs[0].join("finished").exists());
        let stream = if update["stream"] == "stdout" { 0 } else { 1 };
        appended[stream].extend(
            update["bytes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|byte| byte.as_u64().unwrap() as u8),
        );
    }
    assert!(server.start_module("a", "ma").starts_with("HTTP/1.1 409 "));
    assert!(!dirs[0].join("finished").exists());
    for path in &dirs {
        assert!(!path.join("finished").exists());
        fs::write(
            path.join("release"),
            b"browser observed live stdout and stderr",
        )
        .unwrap();
    }
    let mut finished = [false; 2];
    while !finished.iter().all(|value| *value) {
        let update = events.recv();
        println!("sse-event={update}");
        if update["kind"] == "finished" {
            let index = expected
                .iter()
                .position(|entry| entry.0 == update["task_id"])
                .unwrap();
            assert_eq!(update["module_id"], expected[index].1);
            assert_eq!(update["success"], index == 0);
            assert!(update["detail"].as_str().unwrap().ends_with(if index == 0 {
                '0'
            } else {
                '7'
            }));
            assert_eq!(fs::read(dirs[index].join("finished")).unwrap(), b"released");
            finished[index] = true;
        }
    }
}
