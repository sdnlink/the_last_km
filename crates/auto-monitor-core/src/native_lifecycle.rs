//! Private Guardian handoff. No HTTP endpoint can request shutdown or execute commands.
use crate::storage::save_json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitIntent {
    Restart,
    Stop,
}
#[derive(Clone)]
pub struct Lifecycle {
    root: PathBuf,
    instance: String,
}
impl Lifecycle {
    pub fn from_environment() -> Result<Option<Self>, String> {
        let root = std::env::var_os("AUTO_MONITOR_SERVICE_CONTROL_DIR");
        let instance = std::env::var("AUTO_MONITOR_SERVICE_INSTANCE").ok();
        match (root, instance) {
            (None, _) => Ok(None),
            (Some(root), Some(instance)) => Self::new(Path::new(&root), instance).map(Some),
            _ => Err("Guardian 交接缺少进程实例标识".into()),
        }
    }
    fn new(root: &Path, instance: String) -> Result<Self, String> {
        if !root.is_absolute()
            || instance.len() != 64
            || !instance.bytes().all(|c| c.is_ascii_hexdigit())
            || root.ancestors().any(Path::is_symlink)
        {
            return Err("Guardian 交接目录或实例标识无效".into());
        }
        Ok(Self {
            root: root.into(),
            instance,
        })
    }
    pub fn register(&self, kind: &str) -> Result<(), String> {
        save_json(
            &self.root.join("child-lifecycle.json"),
            &json!({"version":1,"pid":std::process::id(),"instance":self.instance,"kind":kind}),
        )
        .map_err(|e| e.to_string())
    }
    pub fn request(&self) -> Result<Option<ExitIntent>, String> {
        let Some(value) = read_optional(&self.root.join("child-control.json"))? else {
            return Ok(None);
        };
        if value["instance"] != self.instance || value["pid"] != std::process::id() {
            return Ok(None);
        }
        serde_json::from_value(value["action"].clone())
            .map(Some)
            .map_err(|e| format!("Guardian 退出请求无效：{e}"))
    }
    pub fn acknowledge(
        &self,
        intent: ExitIntent,
        result: &Result<(), String>,
    ) -> Result<(), String> {
        save_json(&self.root.join("child-exit.json"),&json!({"version":1,"pid":std::process::id(),"instance":self.instance,"action":intent,"saved":result.is_ok(),"error":result.as_ref().err()})).map_err(|e|e.to_string())
    }
}
fn read_optional(path: &Path) -> Result<Option<Value>, String> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut bytes = vec![];
    file.take(4097)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 4096 {
        return Err("Guardian 交接记录超过 4096 字节".into());
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| e.to_string())
}
pub(crate) fn request_child(
    root: &Path,
    pid: u32,
    instance: &str,
    intent: ExitIntent,
) -> Result<bool, String> {
    let Some(value) = read_optional(&root.join("child-lifecycle.json"))? else {
        return Ok(false);
    };
    if value["version"] != 1 || value["pid"] != pid || value["instance"] != instance {
        return Ok(false);
    }
    save_json(
        &root.join("child-control.json"),
        &json!({"version":1,"pid":pid,"instance":instance,"action":intent}),
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}
pub(crate) fn saved(root: &Path, pid: u32, instance: &str, intent: ExitIntent) -> bool {
    read_optional(&root.join("child-exit.json"))
        .ok()
        .flatten()
        .is_some_and(|row| {
            row["version"] == 1
                && row["pid"] == pid
                && row["instance"] == instance
                && row["action"] == json!(intent)
                && row["saved"] == true
        })
}

/// Desktop health becomes ready only after the actual local WebView initialized and called IPC.
#[derive(Clone, Default)]
pub struct DesktopReadiness(Arc<AtomicBool>);
impl DesktopReadiness {
    pub fn set(&self, ready: bool) {
        self.0.store(ready, Ordering::Release);
    }
    pub fn ready(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    pub fn listen(
        &self,
        address: SocketAddr,
        lifecycle: &Lifecycle,
    ) -> Result<HealthServer, String> {
        if !address.ip().is_loopback() || address.port() == 0 {
            return Err("桌面健康地址须使用回环 IP 和非零端口".into());
        }
        let listener = TcpListener::bind(address).map_err(|e| format!("桌面健康监听失败：{e}"))?;
        self.listen_on(listener, lifecycle)
    }
    fn listen_on(
        &self,
        listener: TcpListener,
        lifecycle: &Lifecycle,
    ) -> Result<HealthServer, String> {
        let address = listener.local_addr().map_err(|e| e.to_string())?;

        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let ready = self.clone();
        let instance = lifecycle.instance.clone();
        let thread = thread::spawn(move || {
            while !stopping.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = health(&mut stream, address, &instance, ready.ready());
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(20))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(HealthServer {
            stop,
            thread: Some(thread),
        })
    }
}
pub struct HealthServer {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for HealthServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn health(
    stream: &mut TcpStream,
    address: SocketAddr,
    instance: &str,
    ready: bool,
) -> Result<(), String> {
    stream.set_nonblocking(false).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_millis(100)))
        .map_err(|e| e.to_string())?;
    let mut bytes = vec![];
    let started = std::time::Instant::now();
    while !bytes.ends_with(b"\r\n\r\n") && bytes.len() < 4096 {
        if started.elapsed() > Duration::from_millis(200) {
            return Err("桌面健康请求读取超时".into());
        }
        let mut byte = [0];
        stream.read_exact(&mut byte).map_err(|e| e.to_string())?;
        bytes.push(byte[0]);
    }
    let request = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
    let mut lines = request.split("\r\n");
    let route = lines.next() == Some("GET /api/health HTTP/1.1");
    let hosts = lines
        .filter_map(|line| line.split_once(':'))
        .filter(|(key, _)| key.eq_ignore_ascii_case("host"))
        .map(|(_, value)| value.trim())
        .collect::<Vec<_>>();
    let (status, body) = if !route || hosts != [address.to_string()] {
        (
            "400 Bad Request",
            json!({"error":"Invalid desktop health request"}),
        )
    } else if ready {
        (
            "200 OK",
            json!({"status":"ready","pid":std::process::id(),"instance":instance,"kind":"desktop"}),
        )
    } else {
        ("503 Service Unavailable", json!({"status":"loading"}))
    };
    let body = body.to_string();
    write!(stream,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).map_err(|e|e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn lifecycle() -> (Fixture, Lifecycle) {
        let root = std::env::temp_dir().join(format!(
            "lifecycle-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let lifecycle = Lifecycle::new(&root, "a".repeat(64)).unwrap();
        (Fixture(root), lifecycle)
    }
    #[test]
    fn handoff_rejects_an_old_process_and_requires_an_acknowledgement_for_this_action() {
        let (root, lifecycle) = lifecycle();
        lifecycle.register("desktop").unwrap();
        let pid = std::process::id();
        assert!(
            !request_child(&root.0, pid + 1, &lifecycle.instance, ExitIntent::Restart).unwrap()
        );
        assert!(!request_child(&root.0, pid, &"b".repeat(64), ExitIntent::Restart).unwrap());
        assert_eq!(lifecycle.request().unwrap(), None);
        assert!(request_child(&root.0, pid, &lifecycle.instance, ExitIntent::Restart).unwrap());
        assert_eq!(lifecycle.request().unwrap(), Some(ExitIntent::Restart));
        lifecycle
            .acknowledge(ExitIntent::Restart, &Err("保存失败".into()))
            .unwrap();
        assert!(!saved(
            &root.0,
            pid,
            &lifecycle.instance,
            ExitIntent::Restart
        ));
        lifecycle.acknowledge(ExitIntent::Restart, &Ok(())).unwrap();
        assert!(saved(
            &root.0,
            pid,
            &lifecycle.instance,
            ExitIntent::Restart
        ));
        assert!(!saved(&root.0, pid, &lifecycle.instance, ExitIntent::Stop));
    }
    fn request(address: SocketAddr, route: &str, host: &str) -> String {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write!(
            stream,
            "{route}\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        text
    }
    #[test]
    fn desktop_listening_is_not_ready_until_the_webview_reports_initialization() {
        let (_root, lifecycle) = lifecycle();
        let ready = DesktopReadiness::default();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = ready.listen_on(listener, &lifecycle).unwrap();
        assert!(
            request(address, "GET /api/health HTTP/1.1", &address.to_string())
                .starts_with("HTTP/1.1 503 ")
        );
        ready.set(true);
        let text = request(address, "GET /api/health HTTP/1.1", &address.to_string());
        assert!(text.starts_with("HTTP/1.1 200 "));
        let value: Value = serde_json::from_str(text.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(value["pid"], std::process::id());
        assert_eq!(value["instance"], lifecycle.instance);
        assert!(
            request(address, "POST /api/health HTTP/1.1", &address.to_string())
                .starts_with("HTTP/1.1 400 ")
        );
        assert!(request(address, "GET /api/health HTTP/1.1", "evil.example")
            .starts_with("HTTP/1.1 400 "));
        ready.set(false);
        assert!(
            request(address, "GET /api/health HTTP/1.1", &address.to_string())
                .starts_with("HTTP/1.1 503 ")
        );
        drop(server);
        // A concurrent subprocess may still hold the socket between fork and exec.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok() {
            assert!(std::time::Instant::now() < deadline, "监听端口仍可连接");
            thread::sleep(Duration::from_millis(10));
        }
    }
}
