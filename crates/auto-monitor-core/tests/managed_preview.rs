use auto_monitor_core::{
    console_session::Session,
    managed_preview::{backend_url, ManagedPreview, Preferences},
};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "native-managed-preview-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn wait(server: &ManagedPreview) -> Value {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        let value = server.status();
        if value["status"] != "starting" {
            return value;
        }
        assert!(Instant::now() < until, "{value}");
        std::thread::sleep(Duration::from_millis(30));
    }
}
fn get(url: &str, path: &str) -> String {
    let address = url.trim_start_matches("http://").trim_end_matches('/');
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}
#[test]
fn backend_validation_rejects_credentials_queries_controls_and_non_http_addresses() {
    for bad in [
        "file:///tmp/a",
        "http://u:p@localhost",
        "http://@localhost",
        "http://localhost/?token=secret",
        "http://localhost/#a",
        "http://localhost:0",
        "http://localhost:99999",
        "http://localhost\\path",
        "http://local host/",
        "\u{1}http://localhost",
    ] {
        assert!(backend_url(bad).is_err(), "{bad}");
    }
    assert!(backend_url("https://example.test/api").is_ok());
    assert!(backend_url("http://[::1]:8080/").is_ok());
}
#[test]
fn static_preferences_survive_reload_and_vite_dependency_failure_does_not_claim_readiness() {
    let fixture = Fixture::new();
    let project = fixture.0.join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("index.html"), "<h1>static</h1>").unwrap();
    let state = fixture.0.join("state");
    let session = Session::open(&state, &[], vec![]).unwrap();
    let input = json!({"name":"预览","modules":[{"name":"命令","program":std::env::current_exe().unwrap(),"cwd":project,"args":[]}]});
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let first = session
        .task_operation(
            id,
            "preview-start",
            json!({"directory":".","mode":"static"}),
        )
        .unwrap();
    assert_eq!(first["status"], "ready");
    let url = first["url"].as_str().unwrap();
    assert!(get(url, "/").contains("static"));
    let again = session
        .task_operation(id, "preview-start", json!({}))
        .unwrap();
    assert_eq!(again["url"], first["url"]);
    assert!(session
        .task_operation(id, "preview-start", json!({"directory":"../"}))
        .is_err());
    assert_eq!(
        session
            .task_operation(id, "preview-status", json!({}))
            .unwrap()["url"],
        first["url"]
    );
    session
        .task_operation(id, "preview-stop", json!({}))
        .unwrap();
    assert!(TcpStream::connect(url.trim_start_matches("http://").trim_end_matches('/')).is_err());
    fs::write(
        project.join("package.json"),
        "{\"devDependencies\":{\"vite\":\"*\"}}",
    )
    .unwrap();
    let failed = session
        .task_operation(id, "preview-start", json!({"mode":"auto"}))
        .unwrap();
    assert_eq!(failed["status"], "failed");
    assert!(failed["message"]
        .as_str()
        .unwrap()
        .contains("已安装的 Vite"));
    assert!(failed["url"].is_null());
    drop(session);
    let reopened = Session::open(&state, &[], vec![]).unwrap();
    let saved = reopened
        .task_operation(id, "preview-status", json!({}))
        .unwrap();
    assert_eq!(saved["preferences"]["mode"], "auto");
    assert_eq!(saved["preferences"]["directory"], ".");
    assert_eq!(saved["status"], "failed");
    reopened
        .task_operation(id, "preview-stop", json!({}))
        .unwrap();
    drop(reopened);
    let stopped = Session::open(&state, &[], vec![]).unwrap();
    assert_eq!(
        stopped
            .task_operation(id, "preview-status", json!({}))
            .unwrap()["status"],
        "idle"
    );
}
#[test]
#[ignore = "requires AUTO_MONITOR_REAL_VITE_ROOT with installed Vite and Node.js"]
fn real_vite_snapshot_backend_retry_transform_and_cleanup() {
    let fixture = Fixture::new();
    let project = fixture.0.join("project");
    fs::create_dir(&project).unwrap();
    let directory = fixture.0.join("preview-state");
    let deps = PathBuf::from(
        std::env::var_os("AUTO_MONITOR_REAL_VITE_ROOT").expect("Vite tools directory"),
    );
    fs::write(
        project.join("package.json"),
        "{\"type\":\"module\",\"devDependencies\":{\"vite\":\"6\"}}",
    )
    .unwrap();
    fs::write(
        project.join("index.html"),
        "<h1>Vite preview</h1><script type=\"module\" src=\"/main.ts\"></script>",
    )
    .unwrap();
    fs::write(
        project.join("main.ts"),
        "const value: string = import.meta.env.VITE_BASEURL; document.title=value;",
    )
    .unwrap();
    fs::write(project.join(".env.development"), "VITE_APP_BASE_API=/api\n").unwrap();
    fs::write(project.join("vite.config.mjs"),"import {writeFileSync} from 'node:fs';writeFileSync('generated-in-preview.txt','snapshot only');export default {server:{proxy:{'/api':{target:'http://127.0.0.1:1',rewrite:path=>path.replace(/^\\/api/,'')}}}};").unwrap();
    let prefs = Preferences::default();
    fs::create_dir(&directory).unwrap();
    let first =
        ManagedPreview::start(&directory, &project, &project, &deps, prefs.clone()).unwrap();
    assert_eq!(wait(&first)["status"], "needs_input");
    drop(first);
    assert!(!project.join("generated-in-preview.txt").exists());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let backend = format!("http://{}/", listener.local_addr().unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let handle = std::thread::spawn(move || {
        while !stopped.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                    let mut input = [0u8; 4096];
                    let count = stream.read(&mut input).unwrap_or(0);
                    let text = String::from_utf8_lossy(&input[..count]);
                    let body = if text.starts_with("HEAD ") {
                        ""
                    } else {
                        "backend reached"
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    });
    let prefs = Preferences {
        backend: backend.clone(),
        ..prefs
    };
    let second =
        ManagedPreview::start(&directory, &project, &project, &deps, prefs.clone()).unwrap();
    let ready = wait(&second);
    assert_eq!(ready["status"], "ready", "{ready}");
    let url = ready["url"].as_str().unwrap().to_owned();
    assert!(get(&url, "/").contains("Vite preview"));
    let module = get(&url, "/main.ts");
    assert!(module.contains(&backend), "{module}");
    assert!(!module.contains("value: string"));
    assert!(get(&url, "/api/result").contains("backend reached"));
    assert!(!project.join("generated-in-preview.txt").exists());
    assert!(!get(&url, "/.env.development").starts_with("HTTP/1.1 200"));
    let shared = project.join("target/auto-monitor-shared");
    let cache = fs::read_dir(&shared)
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| entry.file_type().unwrap().is_dir())
        .unwrap()
        .path();
    assert!(cache.join("source/generated-in-preview.txt").exists());
    let parallel_directory = fixture.0.join("parallel-preview");
    let parallel = ManagedPreview::start(
        &parallel_directory,
        &project,
        &project,
        &deps,
        prefs.clone(),
    )
    .unwrap();
    let parallel_ready = wait(&parallel);
    assert_eq!(parallel_ready["status"], "ready", "{parallel_ready}");
    assert_ne!(parallel_ready["url"], ready["url"]);
    assert!(get(parallel_ready["url"].as_str().unwrap(), "/api/result").contains("backend reached"));
    drop(parallel);
    assert!(get(&url, "/main.ts").contains(&backend));
    drop(second);
    assert!(!cache.join("source").exists());
    assert!(cache.join("vite-cache").exists());
    assert!(TcpStream::connect(url.trim_start_matches("http://").trim_end_matches('/')).is_err());
    let third = ManagedPreview::start(&directory, &project, &project, &deps, prefs).unwrap();
    assert_eq!(wait(&third)["status"], "ready");
    drop(third);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}
