//! Task-owned static and Vite sessions, with persisted preferences and bounded source snapshots.
use crate::{
    execution::{
        restore_desktop_environment, run_with_limits, ExecutionOptions, ExecutionRequest,
        ExecutionTimeouts,
    },
    native_preview,
    storage::save_json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, VecDeque},
    fs,
    io::Read,
    net::TcpStream,
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
static NEXT: AtomicU64 = AtomicU64::new(0);
const CONFIGS: [&str; 6] = [
    "vite.config.ts",
    "vite.config.js",
    "vite.config.mts",
    "vite.config.mjs",
    "vite.config.cts",
    "vite.config.cjs",
];
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub mode: String,
    pub directory: String,
    pub repository: String,
    pub backend: String,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            mode: "auto".into(),
            directory: ".".into(),
            repository: "main".into(),
            backend: String::new(),
        }
    }
}
impl Preferences {
    pub fn merge(directory: &Path, payload: &Value) -> Result<Self, String> {
        let mut prefs = load(directory)?;
        for key in ["mode", "directory", "repository", "backend"] {
            if let Some(value) = payload.get(key) {
                let value = value.as_str().ok_or("预览配置须为文本")?.to_owned();
                match key {
                    "mode" => prefs.mode = value,
                    "directory" => prefs.directory = value,
                    "repository" => prefs.repository = value,
                    _ => prefs.backend = value,
                }
            }
        }
        prefs.validate()?;
        Ok(prefs)
    }
    pub fn validate(&self) -> Result<(), String> {
        if !["auto", "static", "vite"].contains(&self.mode.as_str()) {
            return Err("预览类型无效".into());
        }
        if self.directory.len() > 4096
            || self.directory.contains(['\0', '\\'])
            || Path::new(&self.directory).is_absolute()
            || Path::new(&self.directory)
                .components()
                .any(|p| !matches!(p, Component::Normal(_) | Component::CurDir))
        {
            return Err("预览目录须为项目内相对路径".into());
        }
        if self.repository.is_empty()
            || self.repository.len() > 64
            || !self
                .repository
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err("预览仓库编号无效".into());
        }
        if !self.backend.is_empty() {
            backend_url(&self.backend)?;
        }
        Ok(())
    }
}
pub fn backend_url(value: &str) -> Result<String, String> {
    if value.len() > 500
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
        || value.contains('\\')
    {
        return Err("请输入有效的后端地址".into());
    }
    let url = url::Url::parse(value).map_err(|_| "请输入有效的后端地址")?;
    if !["http", "https"].contains(&url.scheme())
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
        || value
            .split("://")
            .nth(1)
            .and_then(|s| s.split('/').next())
            .is_some_and(|s| s.contains('@'))
    {
        return Err("请输入不含账号、密码或查询参数的 HTTP 或 HTTPS 后端地址".into());
    }
    Ok(url.to_string())
}
pub fn load(directory: &Path) -> Result<Preferences, String> {
    let path = directory.join("preferences.json");
    if !path.is_file() {
        return Ok(Preferences::default());
    }
    if fs::metadata(&path).map_err(err)?.len() > 16384 {
        return Err("预览配置记录超过上限".into());
    }
    let prefs: Preferences =
        serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(|_| "预览配置记录无效")?;
    prefs.validate()?;
    Ok(prefs)
}
pub fn idle(directory: &Path) -> Result<Value, String> {
    let prefs = load(directory)?;
    let old = fs::read(directory.join("state.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    if let Some(mut value) = old
        .clone()
        .filter(|v| v["status"] == "failed" || v["status"] == "needs_input")
    {
        value["running"] = json!(false);
        value["url"] = Value::Null;
        value["preferences"] = json!(prefs);
        if let Ok(bytes) = fs::read(directory.join("preview.log")) {
            value["log_tail"] = json!(String::from_utf8_lossy(
                &bytes[bytes.len().saturating_sub(16384)..]
            ));
        }
        return Ok(value);
    }
    let interrupted = old
        .as_ref()
        .is_some_and(|v| v["status"] == "starting" || v["status"] == "ready");
    Ok(
        json!({"running":false,"status":if interrupted{"interrupted"}else{"idle"},"preferences":prefs,"url":null,"message":if interrupted{"控制台已重启，请重新启动预览"}else{""},"observed_at":now()}),
    )
}
struct Runtime {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    state: Arc<Mutex<Value>>,
    log: Arc<Mutex<VecDeque<u8>>>,
    truncated: Arc<AtomicBool>,
}
impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
enum Server {
    Static(native_preview::Preview),
    Vite(Runtime),
    Failed,
}
pub struct ManagedPreview {
    prefs: Preferences,
    mode: String,
    directory: PathBuf,
    server: Server,
    state: Value,
}
impl ManagedPreview {
    pub fn same(&self, prefs: &Preferences) -> bool {
        &self.prefs == prefs
    }
    pub fn status(&self) -> Value {
        let mut value = match &self.server {
            Server::Static(server) => {
                json!({"status":"ready","running":true,"url":server.url,"observed_at":now()})
            }
            Server::Vite(server) => {
                let mut value = server.state.lock().unwrap().clone();
                let log = server.log.lock().unwrap();
                let bytes: Vec<u8> = log
                    .range(log.len().saturating_sub(16384)..)
                    .copied()
                    .collect();
                value["log_tail"] = json!(String::from_utf8_lossy(&bytes));
                value["log_truncated"] = json!(server.truncated.load(Ordering::Relaxed));
                value
            }
            Server::Failed => self.state.clone(),
        };
        value["preferences"] = json!(self.prefs);
        value["mode"] = json!(self.mode);
        value
    }
    pub fn start(
        directory: &Path,
        base: &Path,
        root: &Path,
        dependency_fallback: &Path,
        prefs: Preferences,
    ) -> Result<Self, String> {
        prefs.validate()?;
        fs::create_dir_all(directory).map_err(err)?;
        let vite = CONFIGS.iter().any(|name| root.join(name).is_file())
            || fs::read(root.join("package.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .is_some_and(|p| {
                    p["devDependencies"].get("vite").is_some()
                        || p["dependencies"].get("vite").is_some()
                });
        let mode = if prefs.mode == "auto" {
            if vite {
                "vite"
            } else {
                "static"
            }
        } else {
            prefs.mode.as_str()
        }
        .to_owned();
        save_json(&directory.join("preferences.json"), &prefs).map_err(err)?;
        let server = if mode == "static" {
            native_preview::start(root).map(Server::Static)
        } else {
            launch(directory, base, root, dependency_fallback).map(Server::Vite)
        };
        let (server, state) = match server {
            Ok(server) => (server, json!({})),
            Err(message) => (
                Server::Failed,
                json!({"status":"failed","running":false,"message":message,"observed_at":now(),"url":null}),
            ),
        };
        let result = Self {
            prefs,
            mode,
            directory: directory.into(),
            server,
            state,
        };
        save_json(&directory.join("state.json"), &result.status()).map_err(err)?;
        Ok(result)
    }
}
impl Drop for ManagedPreview {
    fn drop(&mut self) {
        let mut value = self.status();
        if let Server::Vite(server) = &mut self.server {
            server.stop.store(true, Ordering::Release);
            if let Some(thread) = server.thread.take() {
                let _ = thread.join();
            }
        }
        if value["status"] != "failed" && value["status"] != "needs_input" {
            value = json!({"status":"idle","running":false,"url":null,"observed_at":now(),"preferences":self.prefs});
        }
        value["running"] = json!(false);
        value["url"] = Value::Null;
        let _ = save_json(&self.directory.join("state.json"), &value);
    }
}
fn dependencies(root: &Path, fallback: &Path, base: &Path) -> Result<PathBuf, String> {
    for origin in [root, fallback] {
        for parent in origin.ancestors() {
            let candidate = parent.join("node_modules");
            if candidate.join("vite/package.json").is_file() {
                return candidate.canonicalize().map_err(err);
            }
            if parent == base || parent.join(".git").exists() {
                break;
            }
        }
    }
    Err("Vite 预览需要项目已安装的 Vite 依赖，请准备依赖后重试".into())
}
fn ignored(relative: &Path) -> bool {
    relative.components().any(|part|matches!(part,Component::Normal(p) if [".git","node_modules",".auto-monitor",".auto-moniter",".worker-execution","target"].iter().any(|n|p==*n)))
}
fn copy_source(root: &Path, destination: &Path) -> Result<(), String> {
    let started = Instant::now();
    let mut paths = BTreeSet::new();
    let output = run_with_limits(
        &ExecutionRequest {
            program: "git".into(),
            args: vec![
                "-C".into(),
                root.as_os_str().into(),
                "ls-files".into(),
                "--cached".into(),
                "--others".into(),
                "--exclude-standard".into(),
                "-z".into(),
            ],
            cwd: root.into(),
            environment: vec![
                ("GIT_OPTIONAL_LOCKS".into(), "0".into()),
                ("GIT_TERMINAL_PROMPT".into(), "0".into()),
            ],
        },
        ExecutionOptions::from(ExecutionTimeouts {
            turn_timeout: Duration::from_secs(5),
            idle_timeout: Duration::from_secs(5),
        })
        .with_output_limit(8 * 1024 * 1024),
        |_| {},
    )
    .ok();
    if let Some(output) = output.filter(|o| o.status.success() && o.interruption.is_none()) {
        for bytes in output.stdout.split(|b| *b == 0).filter(|b| !b.is_empty()) {
            paths.insert(PathBuf::from(
                std::str::from_utf8(bytes).map_err(|_| "预览文件名不是 UTF-8")?,
            ));
        }
    } else {
        let mut pending = vec![root.to_path_buf()];
        while let Some(directory) = pending.pop() {
            if paths.len() > 50000 || started.elapsed() > Duration::from_secs(5) {
                return Err("预览源码快照超过时间或文件数量上限".into());
            }
            for entry in fs::read_dir(directory).map_err(err)? {
                let entry = entry.map_err(err)?;
                let path = entry.path();
                let relative = path.strip_prefix(root).map_err(err)?;
                if ignored(relative) || entry.file_type().map_err(err)?.is_symlink() {
                    continue;
                }
                if entry.file_type().map_err(err)?.is_dir() {
                    pending.push(path);
                } else {
                    paths.insert(relative.into());
                }
            }
        }
    }
    if paths.len() > 50000 {
        return Err("预览源码超过五万个文件，请缩小预览目录".into());
    }
    paths.extend(
        [
            ".env",
            ".env.local",
            ".env.development",
            ".env.development.local",
            "package.json",
        ]
        .into_iter()
        .map(PathBuf::from),
    );
    fs::create_dir_all(destination).map_err(err)?;
    let mut bytes = 0u64;
    for relative in paths {
        if ignored(&relative)
            || relative.is_absolute()
            || relative
                .components()
                .any(|p| matches!(p, Component::ParentDir))
        {
            continue;
        }
        let source = root.join(&relative);
        if source
            .ancestors()
            .take_while(|p| *p != root)
            .any(Path::is_symlink)
        {
            continue;
        }
        let meta = match fs::metadata(&source) {
            Ok(m) if m.is_file() => m,
            _ => continue,
        };
        bytes = bytes.saturating_add(meta.len());
        if bytes > 128 * 1024 * 1024 || started.elapsed() > Duration::from_secs(10) {
            return Err("预览源码快照超过 128 MiB 或时间上限，请缩小预览目录".into());
        }
        let target = destination.join(relative);
        fs::create_dir_all(target.parent().unwrap()).map_err(err)?;
        fs::copy(source, target).map_err(err)?;
    }
    Ok(())
}
fn launch(directory: &Path, base: &Path, root: &Path, fallback: &Path) -> Result<Runtime, String> {
    if !root.join("package.json").is_file() {
        return Err("Vite 预览目录缺少 package.json".into());
    }
    let preferences = load(directory)?;
    let dependencies = dependencies(fallback, root, base)?;
    let key = crate::execution_evidence::digest(directory.to_string_lossy().as_bytes());
    let cache = crate::native_cache::directory(base, &key[..24])?;
    let lease = crate::native_cache::exclusive_lease(&cache)?;
    let runtime = cache.join(format!(
        "preview-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&runtime).map_err(err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).map_err(err)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&cache, fs::Permissions::from_mode(0o700)).map_err(err)?;
    }
    let source = cache.join("source");
    if source.exists() {
        fs::remove_dir_all(&source).map_err(err)?;
    }
    let source_cleanup = source.clone();
    let prepared = (|| -> Result<_, String> {
        copy_source(root, &source)?;
        let runner = source.join(".auto-monitor-preview-runner.mjs");
        fs::write(&runner, include_str!("vite_preview.mjs")).map_err(err)?;
        let input = runtime.join("input.json");
        let result = runtime.join("result.json");
        save_json(&input,&json!({"dependencies":dependencies,"backend":preferences.backend,"cache":cache.join("vite-cache"),"result":result})).map_err(err)?;
        let mut command = crate::execution::background_command("node");
        restore_desktop_environment(&mut command);
        command
            .arg(runner)
            .arg(input)
            .current_dir(&source)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        crate::process_resources::prepare(&mut command, Default::default()).map_err(err)?;
        let mut child = command
            .spawn()
            .map_err(|e| format!("无法启动 Node.js，请准备运行环境后重试：{e}"))?;
        let guard = match crate::process_resources::ProcessGuard::attach(&child, Default::default())
        {
            Ok(g) => g,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        };
        Ok((child, guard, result))
    })();
    let (mut child, guard, result) = match prepared {
        Ok(result) => result,
        Err(e) => {
            let _ = fs::remove_dir_all(&runtime);
            let _ = fs::remove_dir_all(&source);
            return Err(e);
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let state = Arc::new(Mutex::new(
        json!({"status":"starting","running":true,"url":null,"observed_at":now()}),
    ));
    let observed = state.clone();
    let record = directory.join("state.json");
    let log = Arc::new(Mutex::new(VecDeque::<u8>::new()));
    let truncated = Arc::new(AtomicBool::new(false));
    let streams: Vec<Box<dyn Read + Send>> = vec![
        Box::new(child.stdout.take().unwrap()),
        Box::new(child.stderr.take().unwrap()),
    ];
    let mut readers = Vec::new();
    for mut stream in streams {
        let log = log.clone();
        let clipped = truncated.clone();
        readers.push(thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(count) = stream.read(&mut bytes) {
                if count == 0 {
                    break;
                }
                let mut log = log.lock().unwrap();
                log.extend(&bytes[..count]);
                let excess = log.len().saturating_sub(1024 * 1024);
                if excess > 0 {
                    log.drain(..excess);
                    clipped.store(true, Ordering::Relaxed);
                }
            }
        }));
    }
    let log_path = directory.join("preview.log");
    let retained_log = log.clone();
    let task = thread::spawn(move || {
        let _lease = lease;
        let mut stdin = child.stdin.take();
        let started = Instant::now();
        let mut last_probe = Instant::now() - Duration::from_secs(2);
        loop {
            let exited = child.try_wait().ok().flatten();
            let report = fs::read(&result)
                .ok()
                .filter(|b| b.len() <= 65536)
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
            let mut current = observed.lock().unwrap().clone();
            if let Some(report) = report {
                if ["ready", "needs_input", "failed"]
                    .contains(&report["status"].as_str().unwrap_or(""))
                {
                    current = report;
                    current["running"] = json!(exited.is_none() && current["status"] == "ready");
                    if current["status"] == "ready" {
                        let address = current["url"]
                            .as_str()
                            .and_then(|s| s.strip_prefix("http://127.0.0.1:"))
                            .and_then(|s| s.strip_suffix('/'))
                            .and_then(|s| s.parse::<u16>().ok())
                            .filter(|n| *n > 0);
                        if exited.is_some()
                            || address.is_none()
                            || (last_probe.elapsed() > Duration::from_secs(2) && {
                                last_probe = Instant::now();
                                address.is_none_or(|port| {
                                    TcpStream::connect_timeout(
                                        &([127, 0, 0, 1], port).into(),
                                        Duration::from_millis(100),
                                    )
                                    .is_err()
                                })
                            })
                        {
                            current = json!({"status":"failed","running":false,"url":null,"message":"Vite 服务已退出，请查看预览日志后重试","observed_at":now()});
                        }
                    } else {
                        current["url"] = Value::Null;
                    }
                }
            } else if exited.is_some() {
                current = json!({"status":"failed","running":false,"url":null,"message":"Vite 未返回启动结果，请查看预览日志","observed_at":now()});
            }
            if started.elapsed() > Duration::from_secs(90) && current["status"] == "starting" {
                current = json!({"status":"failed","running":false,"url":null,"message":"Vite 启动超过 90 秒，请查看预览日志后重试","observed_at":now()});
            }
            current["preferences"] = json!(preferences);
            current["mode"] = json!("vite");
            if *observed.lock().unwrap() != current {
                *observed.lock().unwrap() = current.clone();
                let _ = save_json(&record, &current);
            }
            if stopping.load(Ordering::Acquire)
                || exited.is_some()
                || current["status"] == "failed"
                || current["status"] == "needs_input"
            {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        stdin.take();
        #[cfg(unix)]
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = guard.terminate(&child);
        let _ = child.kill();
        let _ = child.wait();
        let drain = Instant::now();
        while readers.iter().any(|r| !r.is_finished())
            && drain.elapsed() < Duration::from_millis(250)
        {
            thread::sleep(Duration::from_millis(5));
        }
        for reader in readers {
            if reader.is_finished() {
                let _ = reader.join();
            }
        }
        let retained: Vec<u8> = log.lock().unwrap().iter().copied().collect();
        let _ = fs::write(log_path, retained);
        let _ = fs::remove_dir_all(runtime);
        let _ = fs::remove_dir_all(source_cleanup);
    });
    Ok(Runtime {
        stop,
        thread: Some(task),
        state,
        log: retained_log,
        truncated,
    })
}
