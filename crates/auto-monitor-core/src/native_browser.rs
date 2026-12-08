//! Task-owned headless Chrome view. Only the task's registered loopback preview can be opened.
use crate::execution::background_command;
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 800;
pub struct Browser {
    child: Child,
    guard: crate::process_resources::ProcessGuard,
    socket: Option<WebSocket<TcpStream>>,
    profile: PathBuf,
    log: Arc<Mutex<String>>,
    sequence: u64,
    url: String,
    runtime: Value,
}
impl Drop for Browser {
    fn drop(&mut self) {
        self.socket.take();
        let _ = self.guard.terminate(&self.child);
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        for _ in 0..10 {
            if fs::remove_dir_all(&self.profile).is_ok() || !self.profile.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}
fn bundle_directories(executable: &Path) -> Vec<PathBuf> {
    let Some(parent) = executable.parent() else {
        return vec![];
    };
    vec![
        parent.join("browser"),
        parent.join("../Resources/browser"),
        parent.join("../browser"),
    ]
}
fn bundled_program(root: &Path) -> Option<(PathBuf, String)> {
    let file = root.join(if cfg!(windows) {
        "chrome-headless-shell.exe"
    } else {
        "chrome-headless-shell"
    });
    if !file.is_file() {
        return None;
    }
    let manifest = fs::read(root.join("manifest.json"))
        .ok()
        .filter(|bytes| bytes.len() < 16384)
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let version = manifest
        .as_ref()
        .and_then(|value| value["version"].as_str())
        .unwrap_or("")
        .to_owned();
    Some((file, version))
}
fn program() -> Option<(PathBuf, &'static str, String)> {
    if let Some(path) = std::env::var_os("AUTO_MONITOR_BROWSER").map(PathBuf::from) {
        return path
            .is_absolute()
            .then_some(path)
            .filter(|p| p.is_file())
            .map(|p| (p, "configured", String::new()));
    }
    let mut bundles = std::env::current_exe()
        .ok()
        .map(|exe| bundle_directories(&exe))
        .unwrap_or_default();
    // The portable Linux entry runs the GUI through its private ELF loader.
    // argv[0..4] includes the real core path; use its neighboring resource tree.
    if cfg!(target_os = "linux") {
        for argument in std::env::args_os().take(4) {
            let executable = PathBuf::from(argument);
            if executable.is_absolute()
                && executable
                    .file_name()
                    .is_some_and(|s| s == "auto-monitor-desktop-core")
            {
                bundles.extend(bundle_directories(&executable));
            }
        }
    }
    for root in bundles {
        if let Some((file, version)) = bundled_program(&root) {
            return Some((file, "bundled", version));
        }
        if root.join("manifest.json").is_file() {
            return None;
        }
    }
    let mut candidates = vec![];
    if let Some(path) = std::env::var_os("PATH") {
        for folder in std::env::split_paths(&path) {
            for name in if cfg!(windows) {
                vec!["chrome.exe", "msedge.exe"]
            } else {
                vec![
                    "google-chrome",
                    "chromium",
                    "chromium-browser",
                    "microsoft-edge",
                ]
            } {
                candidates.push(folder.join(name));
            }
        }
    }
    if cfg!(target_os = "linux") {
        candidates.extend(
            [
                "/usr/bin/google-chrome",
                "/usr/bin/chromium",
                "/usr/bin/chromium-browser",
            ]
            .map(PathBuf::from),
        );
    }
    if cfg!(target_os = "macos") {
        candidates.extend(
            [
                "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
                "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            ]
            .map(PathBuf::from),
        );
    }
    if cfg!(windows) {
        for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(root) = std::env::var_os(key) {
                let root = PathBuf::from(root);
                for relative in [
                    "Google/Chrome/Application/chrome.exe",
                    "Microsoft/Edge/Application/msedge.exe",
                ] {
                    candidates.push(root.join(relative));
                }
            }
        }
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .map(|p| (p, "system", String::new()))
}
pub fn runtime_info() -> Value {
    match program() {
        Some((_, source, version)) => {
            json!({"available":true,"source":source,"version":version,"headless":true,"bundled":source=="bundled"})
        }
        None => json!({"available":false,"source":"missing","headless":true,"bundled":false}),
    }
}
pub fn idle() -> Value {
    let mut value = runtime_info();
    value["status"] = json!("idle");
    value
}
fn preview_url(url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(url).map_err(|_| "项目预览地址无效")?;
    if parsed.scheme() != "http"
        || parsed.host_str() != Some("127.0.0.1")
        || parsed.port().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("浏览器只打开当前任务登记的项目预览".into());
    }
    Ok(())
}
impl Browser {
    pub fn start(profile: &Path, url: &str) -> Result<Self, String> {
        preview_url(url)?;
        let (program,source,version) = program().ok_or(
            "安装包中的浏览器不可用，请重新安装包含浏览器的 Auto Monitor；源码运行可指定 AUTO_MONITOR_BROWSER",
        )?;
        fs::create_dir_all(profile.parent().ok_or("浏览器临时目录无效")?)
            .map_err(|e| e.to_string())?;
        fs::create_dir(profile).map_err(|_| "浏览器临时目录已存在，请停止原会话后重试")?;
        let mut command = background_command(&program);
        crate::execution::restore_desktop_environment(&mut command);
        command.args([
            "--headless=new",
            "--remote-debugging-port=0",
            "--remote-debugging-address=127.0.0.1",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-sync",
            "--disable-extensions",
            "--disable-dev-shm-usage",
            "--password-store=basic",
            "--use-mock-keychain",
            "--window-size=1280,800",
        ]);
        // Normal user launches retain the browser sandbox. Root-only development/CI needs this.
        #[cfg(target_os = "linux")]
        if unsafe { libc::geteuid() } == 0 {
            command.arg("--no-sandbox");
        }
        command
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        crate::process_resources::prepare(&mut command, Default::default())
            .map_err(|e| e.to_string())?;
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                let _ = fs::remove_dir_all(profile);
                return Err(format!("无法启动无头浏览器：{error}"));
            }
        };
        let guard = match crate::process_resources::ProcessGuard::attach(&child, Default::default())
        {
            Ok(guard) => guard,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = fs::remove_dir_all(profile);
                return Err(error.to_string());
            }
        };
        let mut browser = Self {
            child,
            guard,
            socket: None,
            profile: profile.into(),
            log: Arc::new(Mutex::new(String::new())),
            sequence: 0,
            url: url.into(),
            runtime: json!({"source":source,"version":version,"bundled":source=="bundled"}),
        };
        let stderr = browser.child.stderr.take().unwrap();
        let log = browser.log.clone();
        thread::Builder::new()
            .name("browser-output".into())
            .spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut bytes = Vec::new();
                loop {
                    bytes.clear();
                    match reader.by_ref().take(8192).read_until(b'\n', &mut bytes) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let text = crate::diagnostic_redaction::redact(
                                &String::from_utf8_lossy(&bytes),
                            );
                            let mut log = log.lock().unwrap();
                            log.push_str(&text);
                            if log.len() > 16384 {
                                let mut start = log.len() - 16384;
                                while !log.is_char_boundary(start) {
                                    start += 1;
                                }
                                log.drain(..start);
                            }
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let until = Instant::now() + Duration::from_secs(10);
        let port = loop {
            if let Ok(text) = fs::read_to_string(profile.join("DevToolsActivePort")) {
                if let Some(port) = text
                    .lines()
                    .next()
                    .and_then(|value| value.parse::<u16>().ok())
                {
                    break port;
                }
            }
            if browser
                .child
                .try_wait()
                .map_err(|e| e.to_string())?
                .is_some()
            {
                return Err(format!(
                    "无头浏览器启动失败：{}",
                    browser.log.lock().unwrap()
                ));
            }
            if Instant::now() >= until {
                return Err(format!(
                    "等待无头浏览器超时：{}",
                    browser.log.lock().unwrap()
                ));
            }
            thread::sleep(Duration::from_millis(30));
        };
        let ws = targets(port)?;
        let parsed = url::Url::parse(&ws).map_err(|_| "浏览器调试地址无效")?;
        if parsed.scheme() != "ws"
            || parsed.host_str() != Some("127.0.0.1")
            || parsed.port() != Some(port)
        {
            return Err("浏览器调试地址不是本机会话".into());
        }
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        let stream = TcpStream::connect_timeout(&address, Duration::from_secs(3))
            .map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        let config = tungstenite::protocol::WebSocketConfig {
            max_message_size: Some(12 * 1024 * 1024),
            max_frame_size: Some(12 * 1024 * 1024),
            ..Default::default()
        };
        let (socket, _) =
            tungstenite::client::client_with_config(ws.as_str(), stream, Some(config))
                .map_err(|_| "无法连接本机浏览器会话")?;
        browser.socket = Some(socket);
        browser.call("Page.enable", json!({}))?;
        browser.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width":WIDTH,"height":HEIGHT,"deviceScaleFactor":1,"mobile":false}),
        )?;
        browser.call("Browser.setDownloadBehavior", json!({"behavior":"deny"}))?;
        browser.call("Page.navigate", json!({"url":url}))?;
        Ok(browser)
    }
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.sequence += 1;
        let id = self.sequence;
        let socket = self.socket.as_mut().ok_or("浏览器会话未连接")?;
        socket
            .send(Message::Text(
                json!({"id":id,"method":method,"params":params}).to_string(),
            ))
            .map_err(|_| format!("无法发送浏览器操作 {method}，请重启会话"))?;
        let until = Instant::now() + Duration::from_secs(6);
        while Instant::now() < until {
            match socket
                .read()
                .map_err(|_| format!("浏览器操作 {method} 失败或超时，请刷新或重启会话"))?
            {
                Message::Text(text) => {
                    let value: Value =
                        serde_json::from_str(&text).map_err(|_| "浏览器回应格式不正确")?;
                    if value["id"] == id {
                        if value.get("error").is_some() {
                            return Err(format!(
                                "浏览器未完成 {method}：{}",
                                crate::diagnostic_redaction::redact(&value["error"].to_string())
                            ));
                        }
                        return Ok(value["result"].clone());
                    }
                    if value["method"] == "Page.javascriptDialogOpening" {
                        socket.send(Message::Text(json!({"id":id+1_000_000,"method":"Page.handleJavaScriptDialog","params":{"accept":false}}).to_string())).map_err(|_|"无法关闭浏览器弹窗")?;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        Err("浏览器操作未返回结果".into())
    }
    pub fn snapshot(&mut self) -> Result<Value, String> {
        if self.child.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Err(format!("浏览器已退出：{}", self.log.lock().unwrap()));
        }
        self.call("Page.bringToFront", json!({}))?;
        let until = Instant::now() + Duration::from_secs(3);
        let data = loop {
            match self.call(
                "Page.captureScreenshot",
                json!({"format":"jpeg","quality":75,"captureBeyondViewport":false}),
            ) {
                Ok(data) => break data,
                Err(error)
                    if error.contains("Not attached to an active page")
                        && Instant::now() < until =>
                {
                    thread::sleep(Duration::from_millis(80))
                }
                Err(error) => return Err(error),
            }
        };
        let history = self.call("Page.getNavigationHistory", json!({}))?;
        let index = history["currentIndex"].as_u64().unwrap_or(0) as usize;
        let entry = history["entries"]
            .get(index)
            .cloned()
            .unwrap_or(Value::Null);
        let accessibility = self.call("Accessibility.getFullAXTree", json!({}))?;
        let text: Vec<_> = accessibility["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|node| node["ignored"] != true && node["role"]["value"] == "StaticText")
            .filter_map(|node| node["name"]["value"].as_str())
            .take(200)
            .map(|text| text.chars().take(500).collect::<String>())
            .collect();
        Ok(
            json!({"status":"ready","url":entry["url"].as_str().unwrap_or(&self.url),"title":entry["title"],"width":WIDTH,"height":HEIGHT,"image":data["data"],"text":text,"headless":true,"available":true,"source":self.runtime["source"],"version":self.runtime["version"],"bundled":self.runtime["bundled"]}),
        )
    }
    pub fn action(&mut self, payload: &Value) -> Result<Value, String> {
        match payload["kind"].as_str().ok_or("缺少浏览器操作")? {
            "click" | "scroll" => {
                let x = coordinate(payload, "x", WIDTH)?;
                let y = coordinate(payload, "y", HEIGHT)?;
                if payload["kind"] == "scroll" {
                    let delta = payload["delta_y"]
                        .as_f64()
                        .filter(|v| v.is_finite() && v.abs() <= 2000.)
                        .ok_or("滚动距离无效")?;
                    self.call(
                        "Input.dispatchMouseEvent",
                        json!({"type":"mouseWheel","x":x,"y":y,"deltaX":0,"deltaY":delta}),
                    )?;
                } else {
                    for event in ["mousePressed", "mouseReleased"] {
                        self.call(
                            "Input.dispatchMouseEvent",
                            json!({"type":event,"x":x,"y":y,"button":"left","clickCount":1}),
                        )?;
                    }
                }
            }
            "text" => {
                let text = payload["text"]
                    .as_str()
                    .filter(|s| s.len() <= 8192 && !s.contains('\0'))
                    .ok_or("浏览器输入最多 8192 字节")?;
                self.call("Input.insertText", json!({"text":text}))?;
            }
            "key" => {
                let key = payload["key"].as_str().ok_or("缺少按键")?;
                let code = match key {
                    "Enter" => 13,
                    "Tab" => 9,
                    "Backspace" => 8,
                    "Escape" => 27,
                    "ArrowUp" => 38,
                    "ArrowDown" => 40,
                    "ArrowLeft" => 37,
                    "ArrowRight" => 39,
                    _ => return Err("此浏览器按键不支持".into()),
                };
                for kind in ["keyDown", "keyUp"] {
                    self.call("Input.dispatchKeyEvent",json!({"type":kind,"key":key,"windowsVirtualKeyCode":code,"nativeVirtualKeyCode":code}))?;
                }
            }
            "reload" => {
                self.call("Page.reload", json!({"ignoreCache":false}))?;
            }
            "home" => {
                let url = self.url.clone();
                self.call("Page.navigate", json!({"url":url}))?;
            }
            _ => return Err("未知浏览器操作".into()),
        }
        self.snapshot()
    }
}
fn coordinate(payload: &Value, name: &str, max: u32) -> Result<f64, String> {
    payload[name]
        .as_f64()
        .filter(|v| v.is_finite() && *v >= 0. && *v < f64::from(max))
        .ok_or_else(|| format!("浏览器坐标 {name} 无效"))
}
fn targets(port: u16) -> Result<String, String> {
    let mut stream = TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_secs(3),
    )
    .map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;
    use std::io::Write;
    write!(
        stream,
        "GET /json/list HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let count = stream
            .read(&mut buffer)
            .map_err(|e| format!("读取浏览器页面列表失败：{e}"))?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..count]);
        if bytes.len() > 1024 * 1024 {
            return Err("浏览器页面列表超过上限".into());
        }
        if let Some(end) = bytes.windows(4).position(|value| value == b"\r\n\r\n") {
            let header = String::from_utf8_lossy(&bytes[..end]);
            let length = header.lines().find_map(|line| {
                line.split_once(':')
                    .filter(|(key, _)| key.eq_ignore_ascii_case("Content-Length"))
                    .and_then(|(_, value)| value.trim().parse::<usize>().ok())
            });
            if length.is_some_and(|length| bytes.len() >= end + 4 + length) {
                break;
            }
        }
    }
    let text = String::from_utf8(bytes).map_err(|_| "浏览器调试回应无效")?;
    let (_, body) = text.split_once("\r\n\r\n").ok_or("浏览器调试回应为空")?;
    let list: Vec<Value> = serde_json::from_str(body).map_err(|_| "浏览器页面列表无效")?;
    list.iter()
        .find(|row| row["type"] == "page")
        .and_then(|row| row["webSocketDebuggerUrl"].as_str())
        .map(str::to_owned)
        .ok_or("浏览器没有可操作页面".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_browser_rejects_unregistered_origins_and_invalid_input_coordinates() {
        for value in [
            "file:///etc/passwd",
            "http://localhost:8080/",
            "http://user:pass@127.0.0.1:8080/",
            "https://example.com/",
            "http://127.0.0.1/",
        ] {
            assert!(preview_url(value).is_err());
        }
        assert!(preview_url("http://127.0.0.1:12345/").is_ok());
        assert_eq!(coordinate(&json!({"x":12.5}), "x", 1280).unwrap(), 12.5);
        for value in [json!(-1), json!(1280), json!("12")] {
            assert!(coordinate(&json!({"x":value}), "x", 1280).is_err());
        }
    }
}
