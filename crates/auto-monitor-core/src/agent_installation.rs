//! Bounded, explicit background installations shared by HTTP, IPC and CLI.
use crate::{
    execution::{run_with_limits, ExecutionRequest, ExecutionTimeouts, ScopedEnvironment},
    providers::{discover_providers, DiscoveryOptions, ProviderAvailability},
    storage::save_json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const OUTPUT_LIMIT: usize = 16 * 1024;
const FILE: &str = "agent-installations.json";

#[derive(Clone, Serialize, Deserialize)]
struct Job {
    id: String,
    provider: String,
    status: String,
    message: String,
    output: String,
    started_at: u64,
    finished_at: Option<u64>,
    executable: Option<PathBuf>,
}
impl Job {
    fn active(&self) -> bool {
        matches!(self.status.as_str(), "queued" | "running")
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Store {
    next_id: u64,
    jobs: Vec<Job>,
}

#[derive(Default)]
pub struct Manager {
    state: Mutex<Option<Store>>,
    stopping: AtomicBool,
    active: AtomicUsize,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

enum Method {
    Npm(&'static str),
    Script(&'static str),
}
fn method(provider: &str) -> Result<Method, String> {
    Ok(match provider {
        "codex" => Method::Npm("@openai/codex"),
        "claude" | "glm" | "deepseek" => Method::Npm("@anthropic-ai/claude-code"),
        "gemini" => Method::Npm("@google/gemini-cli"),
        "copilot" => Method::Npm("@github/copilot"),
        "kimi" => Method::Npm("@moonshot-ai/kimi-code"),
        "codebuddy" => Method::Npm("@tencent-ai/codebuddy-code"),
        "grok" => Method::Script("https://x.ai/cli/install.sh"),
        "hermes" => Method::Script(if cfg!(windows) {
            "https://hermes-agent.nousresearch.com/install.ps1"
        } else {
            "https://hermes-agent.nousresearch.com/install.sh"
        }),
        "antigravity" => Method::Script(if cfg!(windows) {
            "https://antigravity.google/cli/install.ps1"
        } else {
            "https://antigravity.google/cli/install.sh"
        }),
        _ => return Err("此执行器需从官方页面安装，再填写可执行文件路径并检测".into()),
    })
}
pub(crate) fn supported(provider: &str) -> bool {
    method(provider).is_ok()
}
fn same_installation(left: &str, right: &str) -> bool {
    left == right
        || matches!((method(left), method(right)), (Ok(Method::Npm(a)), Ok(Method::Npm(b))) if a == b)
}
fn load(directory: &Path) -> Result<Store, String> {
    let path = directory.join(FILE);
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Store::default()),
        Err(e) => return Err(format!("无法读取安装记录：{e}")),
    };
    let mut bytes = Vec::new();
    file.take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 1024 * 1024 {
        return Err("安装记录超过大小上限".into());
    }
    let store: Store = serde_json::from_slice(&bytes).map_err(|_| "安装记录格式不正确")?;
    if store.jobs.len() > 30 {
        return Err("安装记录数量超过上限".into());
    }
    let mut ids = HashSet::new();
    for job in &store.jobs {
        let number = job
            .id
            .strip_prefix("install-")
            .and_then(|id| id.parse::<u64>().ok())
            .filter(|id| *id > 0 && *id <= store.next_id);
        if number.is_none_or(|id| job.id != format!("install-{id}") || !ids.insert(id)) {
            return Err("安装记录编号重复或计数不一致；已保留原文件，请修复安装记录后重试".into());
        }
        if !matches!(
            job.status.as_str(),
            "queued" | "running" | "succeeded" | "failed" | "interrupted"
        ) {
            return Err("安装记录状态不正确，已保留原文件".into());
        }
    }
    Ok(store)
}
fn view(store: &Store, payload: &Value) -> Value {
    json!({"jobs":store.jobs.iter().filter(|job| payload["provider"].as_str().is_none_or(|p|same_installation(p,&job.provider))).collect::<Vec<_>>()})
}
/// Read-only inspection also works while a GUI owns the data-directory lock.
pub fn inspect(directory: &Path, payload: &Value) -> Result<Value, String> {
    let mut store = load(directory)?;
    scrub(&mut store, directory);
    Ok(view(&store, payload))
}

fn scrub(store: &mut Store, directory: &Path) -> bool {
    if store.jobs.is_empty() {
        return false;
    }
    let secrets = redactors(directory);
    let mut changed = false;
    for job in &mut store.jobs {
        let output = redact_tail(job.output.as_bytes(), &secrets);
        let message = redact_text(&job.message, &secrets);
        changed |= output != job.output || message != job.message;
        job.output = output;
        job.message = message;
    }
    changed
}

impl Manager {
    fn with_store<T>(
        &self,
        directory: &Path,
        operation: impl FnOnce(&mut Store) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut state = self.state.lock().map_err(|_| "安装记录锁不可用")?;
        if state.is_none() {
            let mut store = load(directory)?;
            let mut changed = scrub(&mut store, directory);
            for job in &mut store.jobs {
                if job.active() {
                    job.status = "interrupted".into();
                    job.message = "安装进程已中断，请检测现有安装后重试".into();
                    job.finished_at = Some(now());
                    changed = true;
                }
            }
            if changed {
                save_json(&directory.join(FILE), &store).map_err(|e| e.to_string())?;
            }
            *state = Some(store);
        }
        operation(state.as_mut().unwrap())
    }
    pub fn list(&self, directory: &Path, payload: &Value) -> Result<Value, String> {
        self.with_store(directory, |store| Ok(view(store, payload)))
    }
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
    }
    pub fn active(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }

    pub fn start(
        self: &Arc<Self>,
        directory: &Path,
        provider: &str,
        workspace_lock: Option<Arc<File>>,
    ) -> Result<Value, String> {
        method(provider)?;
        let lock = workspace_lock;
        self.with_store(directory, |store| {
            if self.stopping.load(Ordering::Acquire) {
                return Err("程序正在退出，请重新打开后安装".into());
            }
            if let Some(job) = store
                .jobs
                .iter()
                .find(|job| job.active() && same_installation(provider, &job.provider))
            {
                return Ok(json!(job));
            }
            if store.jobs.iter().filter(|job| job.active()).count() >= 2 {
                return Err("已有两个安装任务，请等待完成后重试".into());
            }
            let next_id = store.next_id.checked_add(1).ok_or("安装编号已耗尽")?;
            let previous = store.clone();
            if store.jobs.len() >= 30 {
                let index = store
                    .jobs
                    .iter()
                    .position(|j| !j.active())
                    .ok_or("安装记录已满")?;
                store.jobs.remove(index);
            }
            store.next_id = next_id;
            let job = Job {
                id: format!("install-{}", store.next_id),
                provider: provider.into(),
                status: "queued".into(),
                message: "等待安装".into(),
                output: String::new(),
                started_at: now(),
                finished_at: None,
                executable: None,
            };
            store.jobs.push(job.clone());
            if let Err(e) = save_json(&directory.join(FILE), &store) {
                *store = previous;
                return Err(e.to_string());
            }
            let manager = self.clone();
            let worker_directory = directory.to_path_buf();
            let id = job.id.clone();
            let provider = provider.to_owned();
            self.active.fetch_add(1, Ordering::AcqRel);
            let spawned = std::thread::Builder::new()
                .name("agent-installation".into())
                .spawn(move || {
                    let directory = worker_directory;
                    let _lock = lock;
                    struct Active(Arc<Manager>);
                    impl Drop for Active {
                        fn drop(&mut self) {
                            self.0.active.fetch_sub(1, Ordering::AcqRel);
                        }
                    }
                    let _active = Active(manager.clone());
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        manager.run(&directory, &id, &provider)
                    }))
                    .unwrap_or_else(|_| Err("安装线程意外退出，请检测现有安装后重试".into()));
                    let saved = manager.update(&directory, &id, |job| {
                        job.finished_at = Some(now());
                        match result {
                            Ok(path) => {
                                job.status = "succeeded".into();
                                job.message = "安装已就绪".into();
                                job.executable = Some(path);
                            }
                            Err(error) => {
                                job.status = if manager.stopping.load(Ordering::Acquire) {
                                    "interrupted"
                                } else {
                                    "failed"
                                }
                                .into();
                                job.message = error;
                            }
                        }
                    });
                    if let Err(error) = saved {
                        eprintln!("保存安装结果失败：{error}");
                    }
                });
            if let Err(error) = spawned {
                self.active.fetch_sub(1, Ordering::AcqRel);
                let job = store.jobs.last_mut().unwrap();
                job.status = "failed".into();
                job.message = format!("无法启动安装线程：{error}");
                job.finished_at = Some(now());
                save_json(&directory.join(FILE), &store).map_err(|e| e.to_string())?;
            }
            Ok(json!(store.jobs.last().unwrap()))
        })
    }
    fn update(
        &self,
        directory: &Path,
        id: &str,
        update: impl FnOnce(&mut Job),
    ) -> Result<(), String> {
        self.with_store(directory, |store| {
            let job = store
                .jobs
                .iter_mut()
                .find(|job| job.id == id)
                .ok_or("安装记录不存在")?;
            update(job);
            save_json(&directory.join(FILE), store).map_err(|e| e.to_string())
        })
    }
    fn run(&self, directory: &Path, id: &str, provider: &str) -> Result<PathBuf, String> {
        self.update(directory, id, |job| {
            job.status = "running".into();
            job.message = "正在准备安装".into();
        })?;
        let options = discovery(directory);
        if let Some(path) = detected(&options, provider)? {
            return Ok(path);
        }
        let folder = directory.join("agent-tools").join(id);
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let result = (|| {
            let request = prepare(directory, &folder, provider, &self.stopping)?;
            self.execute(directory, id, &request)?;
            detected(&options, provider)?
                .ok_or_else(|| "安装程序已结束，但未发现 CLI；请填写可执行文件路径并检测".into())
        })();
        let _ = fs::remove_dir_all(&folder);
        result
    }
    fn execute(
        &self,
        directory: &Path,
        id: &str,
        request: &ExecutionRequest,
    ) -> Result<(), String> {
        self.update(directory, id, |job| job.message = "正在安装".into())?;
        let redactors = redactors(directory);
        let raw = std::cell::RefCell::new(Vec::new());
        let save_error = std::cell::RefCell::new(None);
        let flushed_bytes = std::cell::Cell::new(0);
        let flushed_at = std::cell::Cell::new(std::time::Instant::now());
        let stop = || {
            if self.stopping.load(Ordering::Acquire) {
                return true;
            }
            // Keep the output callback free of disk I/O and redaction work:
            // the executor bounds pipe draining after observing process exit.
            let bytes = raw.borrow();
            if bytes.len() != flushed_bytes.get()
                && flushed_at.get().elapsed() >= Duration::from_millis(250)
            {
                let text = redact_tail(&bytes, &redactors);
                if let Err(error) = self.update(directory, id, |job| job.output = text) {
                    *save_error.borrow_mut() = Some(error);
                    return true;
                }
                flushed_bytes.set(bytes.len());
                flushed_at.set(std::time::Instant::now());
            }
            false
        };
        let result = run_with_limits(
            request,
            ExecutionTimeouts {
                turn_timeout: Duration::from_secs(600),
                idle_timeout: Duration::from_secs(90),
            }
            .with_stop_request(&stop)
            .with_output_limit(2 * 1024 * 1024),
            |event| {
                raw.borrow_mut().extend_from_slice(&event.bytes);
            },
        )
        .map_err(|_| "无法启动安装程序，请检查 npm、Bash 或 PowerShell 是否可用".to_owned());
        let text = redact_tail(&raw.into_inner(), &redactors);
        self.update(directory, id, |job| job.output = text)?;
        if let Some(error) = save_error.into_inner() {
            return Err(format!("保存安装进度失败：{error}"));
        }
        let result = result?;
        if !result.status.success() || result.interruption.is_some() {
            return Err(format!(
                "安装未完成，请查看输出后重试（退出状态：{}；中断：{:?}）",
                result.status, result.interruption
            ));
        }
        Ok(())
    }
}
fn discovery(directory: &Path) -> DiscoveryOptions {
    let mut options = DiscoveryOptions::from_environment();
    options.settings_path = Some(directory.join("agent-settings.json"));
    options
}
fn detected(options: &DiscoveryOptions, provider: &str) -> Result<Option<PathBuf>, String> {
    Ok(
        match discover_providers(options)
            .map_err(|_| "无法读取执行器设置")?
            .get(provider)
        {
            Some(ProviderAvailability::Available(path)) => Some(path.clone()),
            _ => None,
        },
    )
}
fn prepare(
    directory: &Path,
    folder: &Path,
    provider: &str,
    stopping: &AtomicBool,
) -> Result<ExecutionRequest, String> {
    let (program, args) = match method(provider)? {
        Method::Npm(package) => {
            let prefix = directory.join("agent-tools/npm");
            fs::create_dir_all(&prefix).map_err(|e| e.to_string())?;
            (
                PathBuf::from(if cfg!(windows) { "npm.cmd" } else { "npm" }),
                vec![
                    "install".into(),
                    "--global".into(),
                    "--engine-strict".into(),
                    "--prefix".into(),
                    prefix.into_os_string(),
                    package.into(),
                ],
            )
        }
        Method::Script(url) => {
            let powershell = url.ends_with(".ps1");
            let script = folder.join(if powershell {
                "install.ps1"
            } else {
                "install.sh"
            });
            let bytes = download(url, stopping)?;
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options
                .open(&script)
                .and_then(|mut file| file.write_all(&bytes))
                .map_err(|e| e.to_string())?;
            script_command(provider, script, powershell)
        }
    };
    let mut environment = vec![("CI".into(), "1".into()), ("NO_COLOR".into(), "1".into())];
    if let Some(path) = crate::providers::runtime_path(&program) {
        environment.push(("PATH".into(), path));
    }
    Ok(ExecutionRequest {
        program,
        args,
        cwd: directory.to_path_buf(),
        environment,
    })
}
fn script_command(
    provider: &str,
    script: PathBuf,
    powershell: bool,
) -> (PathBuf, Vec<std::ffi::OsString>) {
    let mut args = if powershell {
        vec![
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-ExecutionPolicy".into(),
            "Bypass".into(),
            "-File".into(),
            script.into_os_string(),
        ]
    } else {
        vec![script.into_os_string()]
    };
    if provider == "hermes" {
        args.push(
            if powershell {
                "-NonInteractive"
            } else {
                "--non-interactive"
            }
            .into(),
        );
    }
    (
        PathBuf::from(if powershell { "powershell.exe" } else { "bash" }),
        args,
    )
}
fn download(url: &str, stopping: &AtomicBool) -> Result<Vec<u8>, String> {
    tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e|e.to_string())?.block_on(async {
        tokio::select! {
            result=async {
                let client=reqwest::Client::builder().https_only(true).timeout(Duration::from_secs(30)).redirect(reqwest::redirect::Policy::limited(3)).build().map_err(|_|"无法准备安装脚本下载")?;
                let mut response=client.get(url).send().await.map_err(|_|"下载安装脚本失败，请检查网络后重试")?.error_for_status().map_err(|_|"官方安装脚本请求失败，请检查网络后重试")?;
                let mut bytes=Vec::new();
                while let Some(chunk)=response.chunk().await.map_err(|_|"读取安装脚本失败")? { if bytes.len()+chunk.len()>2*1024*1024 { return Err("官方安装脚本超过 2 MiB".to_owned()); } bytes.extend_from_slice(&chunk); }
                if bytes.is_empty() { return Err("官方安装脚本为空".into()); } Ok(bytes)
            }=>result,
            _=async { loop { if stopping.load(Ordering::Acquire){break;} tokio::time::sleep(Duration::from_millis(50)).await; } }=>Err("安装已停止，保留现有安装，请检测后重试".into()),
        }
    })
}
fn redactors(directory: &Path) -> Vec<ScopedEnvironment> {
    let mut values: Vec<String> = std::env::vars()
        .filter(|(key, _)| {
            let key = key.to_ascii_uppercase();
            ["KEY", "TOKEN", "PASSWORD", "SECRET"]
                .iter()
                .any(|part| key.contains(part))
        })
        .map(|(_, v)| v)
        .filter(|v| !v.is_empty())
        .collect();
    if let Ok(settings) = crate::providers::load_settings(directory.join("agent-settings.json")) {
        values.extend(
            settings
                .agents
                .values()
                .filter_map(|profile| profile.api_key().map(str::to_owned)),
        );
    }
    values.sort_by_key(|value| std::cmp::Reverse(value.len()));
    values.dedup();
    values
        .into_iter()
        .map(|value| ScopedEnvironment::new(vec![], Some(("INSTALL_SECRET", value))))
        .collect()
}
fn redact_tail(raw: &[u8], redactors: &[ScopedEnvironment]) -> String {
    let text = redact_text(&String::from_utf8_lossy(raw), redactors);
    let mut start = text.len().saturating_sub(OUTPUT_LIMIT);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].into()
}
fn redact_text(text: &str, redactors: &[ScopedEnvironment]) -> String {
    let mut text = text.to_owned();
    for redactor in redactors {
        text = redactor.redact(&text);
    }
    crate::diagnostic_redaction::redact(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "native-install-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn job(number: u64, provider: &str, status: &str) -> Job {
        Job {
            id: format!("install-{number}"),
            provider: provider.into(),
            status: status.into(),
            message: String::new(),
            output: String::new(),
            started_at: now(),
            finished_at: None,
            executable: None,
        }
    }
    fn manager(jobs: Vec<Job>) -> Arc<Manager> {
        Arc::new(Manager {
            state: Mutex::new(Some(Store { next_id: 30, jobs })),
            ..Default::default()
        })
    }
    fn request(root: &Path, mode: &str) -> ExecutionRequest {
        ExecutionRequest {
            program: std::env::current_exe().unwrap(),
            args: [
                "--ignored",
                "--exact",
                "agent_installation::tests::installer_child",
                "--nocapture",
            ]
            .iter()
            .map(Into::into)
            .collect(),
            cwd: root.into(),
            environment: vec![("INSTALL_CHILD_ACTION".into(), mode.into())],
        }
    }
    #[test]
    #[ignore = "由父测试派生真实安装子进程"]
    fn installer_child() {
        let mode = std::env::var("INSTALL_CHILD_ACTION").unwrap();
        if mode == "wait" {
            println!("child ready");
            std::io::stdout().flush().unwrap();
            std::thread::sleep(Duration::from_secs(30));
            return;
        }
        print!("synthetic-install-");
        std::io::stdout().flush().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        println!("secret");
        println!("{}", "中文".repeat(8000));
        println!("synthetic-install-secret");
        println!("Authorization: Bearer synthetic-child-token");
        println!("https://synthetic-user:synthetic-child-proxy@proxy.example/path");
        println!("password=synthetic-child-password");
        println!("installation-terminal-marker");
        if mode == "fail" {
            std::process::exit(7);
        }
    }
    #[test]
    fn repeated_targets_share_jobs_and_global_concurrency_is_bounded() {
        let root = Fixture::new();
        let manager = manager(vec![job(1, "claude", "running"), job(2, "codex", "queued")]);
        assert_eq!(
            manager.start(&root.0, "glm", None).unwrap()["id"],
            "install-1"
        );
        assert_eq!(
            manager.start(&root.0, "deepseek", None).unwrap()["id"],
            "install-1"
        );
        assert!(manager
            .start(&root.0, "copilot", None)
            .unwrap_err()
            .contains("两个安装任务"));
        assert!(manager.start(&root.0, "cursor", None).is_err());
        assert!(!root.0.join(FILE).exists());
        assert_eq!(
            manager.list(&root.0, &json!({"provider":"glm"})).unwrap()["jobs"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
    #[test]
    fn existing_installation_is_preserved_and_finished_history_is_bounded() {
        let root = Fixture::new();
        let settings = json!({"version":1,"agents":{"codex":{"executable":std::env::current_exe().unwrap(),"api_key":"synthetic-do-not-change"}}});
        fs::write(root.0.join("agent-settings.json"), settings.to_string()).unwrap();
        let original = fs::read(root.0.join("agent-settings.json")).unwrap();
        let manager = manager((1..=30).map(|n| job(n, "codex", "succeeded")).collect());
        let started = manager.start(&root.0, "codex", None).unwrap();
        assert_eq!(started["id"], "install-31");
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while manager.active() > 0 {
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(Duration::from_millis(10));
        }
        let result = manager.list(&root.0, &json!({})).unwrap();
        let jobs = result["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 30);
        assert_eq!(jobs.last().unwrap()["status"], "succeeded");
        assert_eq!(
            fs::read(root.0.join("agent-settings.json")).unwrap(),
            original
        );
        assert!(!root.0.join("agent-tools").exists());
        assert_eq!(inspect(&root.0, &json!({})).unwrap(), result);
    }
    #[test]
    fn restart_marks_abandoned_installations_without_replaying_them() {
        let root = Fixture::new();
        save_json(
            &root.0.join(FILE),
            &Store {
                next_id: 2,
                jobs: vec![job(1, "hermes", "running"), job(2, "grok", "succeeded")],
            },
        )
        .unwrap();
        let manager = Manager::default();
        let result = manager.list(&root.0, &json!({})).unwrap();
        assert_eq!(result["jobs"][0]["status"], "interrupted");
        assert!(result["jobs"][0]["finished_at"].is_number());
        assert_eq!(result["jobs"][1]["status"], "succeeded");
        assert_eq!(manager.active(), 0);
        assert!(!root.0.join("agent-tools").exists());
    }
    #[test]
    fn damaged_installation_ids_are_rejected_without_overwriting_receipts_or_starting_work() {
        let root = Fixture::new();
        for store in [
            Store {
                next_id: 0,
                jobs: vec![job(1, "codex", "succeeded")],
            },
            Store {
                next_id: 1,
                jobs: vec![job(1, "codex", "failed"), job(1, "codex", "succeeded")],
            },
            Store {
                next_id: 1,
                jobs: vec![Job {
                    id: "../unexpected".into(),
                    ..job(1, "codex", "failed")
                }],
            },
        ] {
            save_json(&root.0.join(FILE), &store).unwrap();
            let before = fs::read(root.0.join(FILE)).unwrap();
            assert!(load(&root.0).is_err());
            let manager = Arc::new(Manager::default());
            assert!(manager.start(&root.0, "codex", None).is_err());
            assert_eq!(manager.active(), 0);
            assert_eq!(fs::read(root.0.join(FILE)).unwrap(), before);
            assert!(!root.0.join("agent-tools").exists());
        }
    }
    #[test]
    fn unregistered_diagnostic_credentials_are_masked_before_display_and_storage() {
        let text="Authorization: Bearer synthetic-unknown-bearer\npassword=synthetic-unknown-password\nhttps://synthetic-user:synthetic-proxy-password@proxy.example:8443/path\n";
        let result = redact_tail(text.as_bytes(), &[]);
        for secret in [
            "synthetic-unknown-bearer",
            "synthetic-unknown-password",
            "synthetic-user",
            "synthetic-proxy-password",
        ] {
            assert!(!result.contains(secret), "诊断输出必须遮蔽未登记的凭据");
        }
        assert!(result.contains("proxy.example:8443/path"));
        assert!(result.contains("[REDACTED]"));
        let json=redact_tail(br#"{"password":"synthetic-json-password","url":"socks5://synthetic-user:synthetic-proxy-password@proxy.example:1080","ok":true}"#,&[]);
        let json: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(json["password"], "[REDACTED]");
        assert_eq!(json["ok"], true);
        assert_eq!(json["url"], "socks5://[REDACTED]@proxy.example:1080");
        let public = "https://mirror.example/public@path ordinary diagnostic";
        assert_eq!(redact_tail(public.as_bytes(), &[]), public);
    }
    #[test]
    fn old_receipts_are_scrubbed_on_read_and_owner_updates_without_replaying_installations() {
        let root = Fixture::new();
        let mut record = job(1, "grok", "succeeded");
        record.output = "https://user:synthetic-old-proxy@proxy.example/path".into();
        record.message = "Bearer synthetic-old-bearer".into();
        save_json(
            &root.0.join(FILE),
            &Store {
                next_id: 1,
                jobs: vec![record],
            },
        )
        .unwrap();
        let before = fs::read(root.0.join(FILE)).unwrap();
        let inspected = inspect(&root.0, &json!({})).unwrap();
        assert!(!inspected.to_string().contains("synthetic-old"));
        assert_eq!(fs::read(root.0.join(FILE)).unwrap(), before);
        let manager = Manager::default();
        let managed = manager.list(&root.0, &json!({})).unwrap();
        assert_eq!(managed, inspected);
        assert!(!fs::read_to_string(root.0.join(FILE))
            .unwrap()
            .contains("synthetic-old"));
        assert_eq!(load(&root.0).unwrap().next_id, 1);
        assert_eq!(manager.active(), 0);
        assert!(!root.0.join("agent-tools").exists());
    }
    #[test]
    fn actual_output_is_redacted_bounded_and_failures_are_not_success() {
        let root = Fixture::new();
        fs::write(
            root.0.join("agent-settings.json"),
            json!({"agents":{"codex":{"api_key":"synthetic-install-secret"}}}).to_string(),
        )
        .unwrap();
        let manager = manager(vec![job(1, "codex", "running")]);
        manager
            .execute(&root.0, "install-1", &request(&root.0, "success"))
            .unwrap();
        let result = manager.list(&root.0, &json!({})).unwrap();
        let output = result["jobs"][0]["output"].as_str().unwrap();
        assert!(output.len() <= OUTPUT_LIMIT);
        assert!(
            output.contains("installation-terminal-marker"),
            "安装进程的最后一行输出必须完整保留"
        );
        assert!(output.contains("[REDACTED]"));
        assert!(output.contains("中文"));
        assert!(!fs::read_to_string(root.0.join(FILE))
            .unwrap()
            .contains("synthetic-install-secret"));
        for secret in [
            "synthetic-child-token",
            "synthetic-child-proxy",
            "synthetic-child-password",
        ] {
            assert!(!output.contains(secret));
            assert!(!fs::read_to_string(root.0.join(FILE))
                .unwrap()
                .contains(secret));
        }
        assert!(manager
            .execute(&root.0, "install-1", &request(&root.0, "fail"))
            .unwrap_err()
            .contains("安装未完成"));
    }
    #[test]
    fn shutdown_stops_actual_child_and_keeps_partial_output() {
        let root = Fixture::new();
        let manager = manager(vec![job(1, "codex", "running")]);
        let worker = manager.clone();
        let directory = root.0.clone();
        let thread = std::thread::spawn(move || {
            worker.execute(&directory, "install-1", &request(&directory, "wait"))
        });
        let end = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if manager.list(&root.0, &json!({})).unwrap()["jobs"][0]["output"]
                .as_str()
                .unwrap()
                .contains("child ready")
            {
                break;
            }
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(Duration::from_millis(20));
        }
        manager.stop();
        assert!(thread.join().unwrap().is_err());
        assert!(std::time::Instant::now() < end);
    }
    #[test]
    fn official_script_arguments_run_locally_without_interactive_input() {
        let root = Fixture::new();
        let folder = root.0.join("中文 install & script");
        fs::create_dir(&folder).unwrap();
        let powershell = cfg!(windows);
        let script = folder.join(if powershell {
            "install.ps1"
        } else {
            "install.sh"
        });
        let text = if powershell {
            "param([switch]$NonInteractive)\nif (!$NonInteractive) {exit 8}\nSet-Content -Path marker -Value complete\nWrite-Output 'local script completed'\n"
        } else {
            "test \"$1\" = --non-interactive || exit 8\nprintf complete > marker\nprintf 'local script completed\\n'\n"
        };
        fs::write(&script, text).unwrap();
        let (program, args) = script_command("hermes", script, powershell);
        let manager = manager(vec![job(1, "hermes", "running")]);
        manager
            .execute(
                &root.0,
                "install-1",
                &ExecutionRequest {
                    program,
                    args,
                    cwd: folder.clone(),
                    environment: vec![],
                },
            )
            .unwrap();
        assert!(fs::read_to_string(folder.join("marker"))
            .unwrap()
            .starts_with("complete"));
    }
    #[test]
    fn known_install_methods_do_not_accept_arbitrary_urls_or_commands() {
        for provider in ["grok", "hermes", "antigravity"] {
            assert!(
                matches!(method(provider),Ok(Method::Script(url)) if url.starts_with("https://"))
            );
        }
        assert!(!supported("https://untrusted.invalid/install"));
        let root = Fixture::new();
        let request = prepare(&root.0, &root.0, "glm", &AtomicBool::new(false)).unwrap();
        assert_eq!(request.args.last().unwrap(), "@anthropic-ai/claude-code");
        assert!(request.args.iter().any(|arg| arg == "--engine-strict"));
    }
}
