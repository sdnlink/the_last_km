//! Bounded, metadata-only observations of shared storage. This module never deletes stores.
use crate::{
    agent_workflow::WorkflowState,
    execution::{run_with_limits, ExecutionRequest, ExecutionTimeouts},
    storage::save_json,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const MIB: u64 = 1024 * 1024;
const FILE: &str = "resource-usage.json";
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Symlinks are not followed; unreadable or interrupted scans never become a false zero.
pub fn measure(roots: &[PathBuf]) -> Value {
    let started = Instant::now();
    let mut total = 0u64;
    let mut entries = 0u64;
    let mut skipped = 0u64;
    let mut errors = Vec::new();
    let mut unique = BTreeSet::new();
    for root in roots {
        if unique.iter().any(|prior: &PathBuf| root.starts_with(prior)) {
            continue;
        }
        unique.retain(|prior| !prior.starts_with(root));
        unique.insert(root.clone());
    }
    let mut pending = Vec::new();
    for root in unique {
        if root.ancestors().any(Path::is_symlink) {
            errors.push(format!("统计根目录含符号链接：{}", root.display()));
        } else {
            pending.push(root);
        }
    }
    while let Some(path) = pending.pop() {
        if entries >= 200_000 || started.elapsed() > Duration::from_secs(2) {
            errors.push("扫描达到时间或条目上限".to_owned());
            break;
        }
        entries += 1;
        let metadata = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                if errors.len() < 8 {
                    errors.push(format!("{}：{e}", path.display()));
                }
                continue;
            }
        };
        if metadata.file_type().is_symlink() {
            skipped += 1;
            continue;
        }
        if metadata.is_file() {
            total = total.saturating_add(metadata.len());
            continue;
        }
        if !metadata.is_dir() {
            continue;
        }
        match fs::read_dir(&path) {
            Ok(children) => {
                for entry in children {
                    match entry {
                        Ok(entry) => pending.push(entry.path()),
                        Err(e) => {
                            if errors.len() < 8 {
                                errors.push(e.to_string());
                            }
                        }
                    }
                    if pending.len() > 200_000 {
                        errors.push("目录条目超过扫描上限".into());
                        break;
                    }
                }
            }
            Err(e) => {
                if errors.len() < 8 {
                    errors.push(format!("{}：{e}", path.display()));
                }
            }
        }
    }
    json!({"bytes":total,"complete":errors.is_empty(),"roots":roots,"errors":errors,"skipped_symlinks":skipped,"entries":entries})
}
fn agent_roots() -> Vec<PathBuf> {
    let Some(home) = std::env::home_dir() else {
        return vec![];
    };
    vec![
        std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".codex"))
            .join("sessions"),
        std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".claude"))
            .join("projects"),
        home.join(".gemini/tmp"),
        home.join(".grok"),
        home.join(".cursor/chats"),
        home.join(".antigravity"),
    ]
}
fn roots(
    state: &WorkflowState,
    include_history: bool,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    let mut history = BTreeSet::new();
    let mut cache = BTreeSet::new();
    let discovery_started = Instant::now();
    for root in std::iter::once(&state.config.cwd).chain(state.config.repositories.values()) {
        if discovery_started.elapsed() > Duration::from_secs(4) {
            return Err("Git 共享目录发现达到时间上限，请稍后刷新".into());
        }
        cache.insert(root.join("target/auto-monitor-shared"));
        if !include_history {
            continue;
        }
        history.extend([
            root.join(".auto-monitor/history"),
            root.join(".auto-moniter/history"),
        ]);
        let result = run_with_limits(
            &ExecutionRequest {
                program: "git".into(),
                args: vec![
                    "-C".into(),
                    root.as_os_str().into(),
                    "rev-parse".into(),
                    "--git-common-dir".into(),
                ],
                cwd: root.clone(),
                environment: vec![
                    ("GIT_OPTIONAL_LOCKS".into(), "0".into()),
                    ("GIT_TERMINAL_PROMPT".into(), "0".into()),
                ],
            },
            crate::execution::ExecutionOptions::from(ExecutionTimeouts {
                turn_timeout: Duration::from_secs(3),
                idle_timeout: Duration::from_secs(3),
            })
            .with_output_limit(16384),
            |_| {},
        )
        .map_err(|e| format!("无法读取 Git 存储目录：{e}"))?;
        if !result.status.success() || result.interruption.is_some() {
            return Err("无法核对 Git 共享历史目录".into());
        }
        let path = String::from_utf8(result.stdout).map_err(|_| "Git 存储路径编码无效")?;
        let path = path.trim();
        if path.is_empty() {
            return Err("Git 存储路径为空".into());
        }
        history.insert(
            root.join(path)
                .canonicalize()
                .map_err(|e| format!("Git 存储路径不可读：{e}"))?,
        );
    }
    Ok((history.into_iter().collect(), cache.into_iter().collect()))
}
fn fingerprint(state: &WorkflowState) -> String {
    crate::execution_evidence::digest(
        json!([
            state.config.cwd,
            state.config.repositories,
            state.config.max_history_mb,
            state.config.max_agent_state_mb,
            state.config.max_shared_cache_mb,
            agent_roots()
        ])
        .to_string()
        .as_bytes(),
    )
}
pub(crate) fn enabled(state: &WorkflowState) -> bool {
    state.config.max_history_mb > 0
        || state.config.max_agent_state_mb > 0
        || state.config.max_shared_cache_mb > 0
}
pub(crate) fn saved(directory: &Path) -> Value {
    fs::read(directory.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}
pub(crate) fn observe(
    directory: &Path,
    state: &WorkflowState,
    force: bool,
) -> Result<Value, String> {
    let old = saved(directory);
    let fingerprint = fingerprint(state);
    if !force
        && old["fingerprint"] == fingerprint
        && old["observed_at"]
            .as_u64()
            .is_some_and(|at| now().saturating_sub(at) < 10)
    {
        return Ok(old);
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join("resource-usage.lock"))
        .map_err(|e| e.to_string())?;
    if lock.try_lock().is_err() {
        return if old["fingerprint"] == fingerprint {
            Ok(old)
        } else {
            Err("资源统计正在进行，请稍后刷新".into())
        };
    }
    let mut snapshot = json!({"observed_at":now(),"fingerprint":fingerprint,"scope":"shared_directories","history":null,"agent_state":null,"shared_cache":null});
    let (history, cache) = roots(state, force || state.config.max_history_mb > 0)?;
    if force || state.config.max_history_mb > 0 {
        snapshot["history"] = measure(&history);
    }
    if force || state.config.max_shared_cache_mb > 0 {
        snapshot["shared_cache"] = measure(&cache);
    }
    if force || state.config.max_agent_state_mb > 0 {
        let roots = agent_roots();
        snapshot["agent_state"] = if roots.is_empty() {
            json!({"bytes":0,"complete":false,"errors":["无法确定本机会话目录"]})
        } else {
            measure(&roots)
        };
    }
    save_json(&directory.join(FILE), &snapshot).map_err(|e| e.to_string())?;
    Ok(snapshot)
}
pub fn reason(snapshot: &Value, history: u64, agents: u64, cache: u64) -> Option<String> {
    for (key, title, limit) in [
        ("history", "Git 历史", history),
        ("agent_state", "本机会话库", agents),
        ("shared_cache", "共享编译缓存", cache),
    ] {
        if limit == 0 {
            continue;
        }
        if snapshot[key]["complete"] != true {
            return Some(format!(
                "无法完整统计{title}，暂不能核对配置的 {limit} MB 上限；请检查目录权限或调整该配额"
            ));
        }
        if snapshot[key]["bytes"]
            .as_u64()
            .is_none_or(|bytes| bytes >= limit * MIB)
        {
            return Some(format!(
                "{title}已达到 {limit} MB 上限；释放空间或调整配额后继续，原候选和证据保留"
            ));
        }
    }
    None
}
pub(crate) fn gate(
    directory: &Path,
    state: &WorkflowState,
) -> Result<(Option<String>, Value), String> {
    if !enabled(state) {
        return Ok((None, Value::Null));
    }
    let snapshot = observe(directory, state, false)?;
    let reason = reason(
        &snapshot,
        state.config.max_history_mb,
        state.config.max_agent_state_mb,
        state.config.max_shared_cache_mb,
    );
    Ok((reason, snapshot))
}

/// Read task resource observations without taking the console's single-writer lease.
pub fn task_usage(directory: &Path, task: &str) -> Result<Value, String> {
    if task.is_empty()
        || task.len() > 64
        || !task
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || b"_-".contains(&v))
    {
        return Err("任务编号无效".into());
    }
    let record: Value = serde_json::from_slice(
        &fs::read(directory.join("native-tasks").join(format!("{task}.json")))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if !record["agent"].is_object() || record["legacy"] == true {
        return Err("此任务没有原生资源配置".into());
    }
    let run = directory.join("native-runs").join(task);
    observe(&run, &crate::agent_workflow::read(&run)?, true)
}
