use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

use serde_json::{json, Value};

const BIN: &str = env!("CARGO_BIN_EXE_auto-monitor-web");

struct Server {
    child: Child,
    authority: String,
}

impl Server {
    fn start(files: &[&Path]) -> Self {
        let mut command = Command::new(BIN);
        command
            .args(["--bind", "127.0.0.1:0"])
            .stdout(Stdio::piped());
        for path in files {
            command.arg("--task-file").arg(path);
        }
        let mut server = Self {
            child: command.spawn().unwrap(),
            authority: String::new(),
        };
        let mut line = String::new();
        let stdout = server.child.stdout.take().unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = BufReader::new(stdout).read_line(&mut line);
            let _ = send.send(result.map(|_| line));
        });
        let ready = receive
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        server.authority = ready
            .trim()
            .strip_prefix("Listening on http://")
            .unwrap()
            .into();
        server
    }

    fn get(&self, path: &str) -> (String, String) {
        let mut stream = TcpStream::connect(&self.authority).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            self.authority
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        (headers.into(), body.into())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn serves_ordered_shared_task_views_and_the_page() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.json");
    let b = dir.path().join("b.json");
    fs::write(&a, r#"{"id":"a","name":"甲","status":"Running","modules":[{"id":"build","name":"构建","status":"Succeeded"}]}"#).unwrap();
    fs::write(&b, r#"{"id":"b","name":"乙","status":"Failed","modules":[{"id":"review","name":"审查","status":"Pending"}]}"#).unwrap();
    let server = Server::start(&[&a, &b]);
    let (headers, body) = server.get("/api/tasks");
    assert!(headers.starts_with("HTTP/1.1 200 "));
    assert!(headers.contains("content-type: application/json"));
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!([
            {"id":"a","name":"甲","status":"Running","modules":[{"id":"build","name":"构建","status":"Succeeded","runnable":false}]},
            {"id":"b","name":"乙","status":"Failed","modules":[{"id":"review","name":"审查","status":"Pending","runnable":false}]}
        ])
    );
    let (headers, page) = server.get("/");
    assert!(headers.starts_with("HTTP/1.1 200 "));
    assert_eq!(page, include_str!("../../../web/index.html"));
    let (headers, script) = server.get("/layout.js");
    assert!(headers.starts_with("HTTP/1.1 200 "));
    assert!(headers.contains("content-type: text/javascript"));
    assert_eq!(script, include_str!("../../../web/layout.js"));
}

#[test]
fn serves_empty_list_and_reports_unknown_routes() {
    let server = Server::start(&[]);
    let (headers, body) = server.get("/api/tasks");
    assert!(headers.starts_with("HTTP/1.1 200 "));
    assert_eq!(body, "[]");
    assert!(server.get("/unknown").0.starts_with("HTTP/1.1 404 "));
}

#[test]
fn rejects_invalid_snapshots_before_listening_and_refuses_nonloopback() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("broken.json");
    fs::write(&bad, b"{").unwrap();
    let output = Command::new(BIN)
        .args(["--bind", "127.0.0.1:0", "--task-file"])
        .arg(&bad)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("broken.json") && error.contains("EOF"),
        "{error}"
    );

    let output = Command::new(BIN)
        .args(["--bind", "0.0.0.0:0"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("loopback"));
}
