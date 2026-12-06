//! Retain recoverable state and delivery evidence; prune only recognized disposable logs.
use super::*;
use crate::execution_evidence::{digest, file_hash};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
#[path = "native_retention_apply.rs"]
mod apply;
#[path = "native_log_store.rs"]
mod log_store;
#[path = "native_retention_plan.rs"]
mod plan;
pub(crate) use log_store::LogFile;
const POLICY_FILE: &str = "native-retention.json";
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    pub auto_prune: bool,
    pub keep_turns: u64,
    pub min_age_days: u64,
    pub max_aggregate_log_mb: u64,
    pub keep_archived_tasks: u64,
    pub archive_min_age_days: u64,
    pub keep_archive_bundles: u64,
    pub bundle_min_age_days: u64,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            auto_prune: true,
            keep_turns: 100,
            min_age_days: 0,
            max_aggregate_log_mb: 16,
            keep_archived_tasks: 5,
            archive_min_age_days: 7,
            keep_archive_bundles: 10,
            bundle_min_age_days: 90,
        }
    }
}
impl Policy {
    pub fn validate(&self) -> Result<(), String> {
        if self.keep_turns > 10000
            || self.keep_archived_tasks > 10000
            || self.keep_archive_bundles > 10000
            || self.min_age_days > 36500
            || self.archive_min_age_days > 36500
            || self.bundle_min_age_days > 36500
            || self.max_aggregate_log_mb > 1024
        {
            return Err("保留数量须为 0–10000，天数为 0–36500，聚合日志上限为 0–1024 MB".into());
        }
        Ok(())
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn safe(path: &Path) -> Result<(), String> {
    for part in path.ancestors() {
        if part.is_symlink() {
            return Err(format!("清理路径包含符号链接：{}", part.display()));
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if fs::symlink_metadata(part).is_ok_and(|m| m.file_attributes() & 0x400 != 0) {
                return Err("清理路径包含重解析点".into());
            }
        }
    }
    Ok(())
}
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    safe(path)?;
    let info = fs::metadata(path).map_err(message)?;
    if !info.is_file() || info.len() > 32 * 1024 * 1024 {
        return Err(format!(
            "保留记录不是普通文件或超过 32 MiB：{}",
            path.display()
        ));
    }
    serde_json::from_slice(&fs::read(path).map_err(message)?).map_err(message)
}
fn global(directory: &Path) -> Result<Policy, String> {
    let path = directory.join(POLICY_FILE);
    safe(&path)?;
    let policy = if path.exists() {
        read_json(&path)?
    } else {
        Policy::default()
    };
    policy.validate()?;
    Ok(policy)
}
pub(super) fn effective(directory: &Path, record: &Record) -> Result<Policy, String> {
    if let Some(policy) = &record.retention {
        policy.validate()?;
        Ok(policy.clone())
    } else {
        global(directory)
    }
}
fn patch(current: &Policy, value: &Value) -> Result<Policy, String> {
    let object = value.as_object().ok_or("保留策略须为 JSON 对象")?;
    let mut next = serde_json::to_value(current).map_err(message)?;
    for (key, value) in object {
        if next.get(key).is_none() {
            return Err(format!("未知保留参数：{key}"));
        }
        next[key] = value.clone();
    }
    let next: Policy = serde_json::from_value(next)
        .map_err(|_| "保留数量、天数及 MB 上限须为非负整数，自动清理须为布尔值")?;
    next.validate()?;
    Ok(next)
}
fn policy_view(directory: &Path, record: Option<&Record>) -> Result<Value, String> {
    let shared = global(directory)?;
    let inherited = record.is_none_or(|r| r.retention.is_none());
    let policy = record
        .and_then(|r| r.retention.clone())
        .unwrap_or(shared.clone());
    let revision = digest(
        json!([
            record.map(|r| &r.task.id),
            record.and_then(|r| r.retention.as_ref()),
            shared
        ])
        .to_string()
        .as_bytes(),
    );
    Ok(json!({"policy":policy,"inherited":inherited,"revision":revision,"at":now()}))
}
pub(super) fn task_settings(
    session: &Session,
    record: &mut Record,
    payload: &Value,
) -> Result<Value, String> {
    let directory = session
        .0
        .directory
        .as_ref()
        .ok_or("保留策略需要持久化目录")?;
    let current = policy_view(directory, Some(record))?;
    if payload.get("policy").is_none() && payload.get("inherit").is_none() {
        return Ok(current);
    }
    if payload["revision"] != current["revision"] {
        return Err("保留策略已变化，请重新读取后保存".into());
    }
    let mut next = record.clone();
    next.retention = if payload["inherit"] == true {
        None
    } else {
        Some(patch(&effective(directory, record)?, &payload["policy"])?)
    };
    session.persist(&next)?;
    *record = next;
    let mut result = policy_view(directory, Some(record))?;
    result["saved"] = json!(true);
    result["aggregate_limit_applies_next_attempt"] = json!(true);
    Ok(result)
}
pub fn settings(directory: &Path, payload: &Value) -> Result<Value, String> {
    if payload.get("policy").is_none() {
        return policy_view(directory, None);
    }
    safe(directory)?;
    let lock_path = directory.join("native-retention-settings.lock");
    safe(&lock_path)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
        .map_err(message)?;
    lock.try_lock()
        .map_err(|_| "保留策略正在保存，请稍后重试")?;
    let view = policy_view(directory, None)?;
    if payload["revision"] != view["revision"] {
        return Err("保留策略已变化，请重新读取后保存".into());
    }
    let next = patch(&global(directory)?, &payload["policy"])?;
    safe(&directory.join(POLICY_FILE))?;
    save_json(&directory.join(POLICY_FILE), &next).map_err(message)?;
    let mut result = policy_view(directory, None)?;
    result["saved"] = json!(true);
    result["aggregate_limit_applies_next_attempt"] = json!(true);
    Ok(result)
}
fn record(directory: &Path, id: &str) -> Result<(Record, PathBuf, bool), String> {
    validate_id(id)?;
    let active = directory.join("native-tasks").join(format!("{id}.json"));
    let archived = directory.join("native-archive").join(format!("{id}.json"));
    let is_archive = !active.exists();
    let path = if is_archive { archived } else { active };
    let record: Record = read_json(&path)?;
    if record.version != 1 || record.task.id != id {
        return Err("保留策略对应的任务版本或编号无效".into());
    }
    if let Some(policy) = &record.retention {
        policy.validate()?;
    }
    Ok((record, path, is_archive))
}
pub fn inspect_settings(directory: &Path, id: &str) -> Result<Value, String> {
    let (record, _, _) = record(directory, id)?;
    policy_view(directory, Some(&record))
}
pub fn preview(directory: &Path, request: &Value) -> Result<Value, String> {
    plan::preview(directory, request, None)
}
pub(crate) fn execute(directory: &Path, request: &Value) -> Result<Value, String> {
    apply::execute(directory, request, None)
}
pub(crate) fn after_turn(
    run: &Path,
    state: &crate::agent_workflow::WorkflowState,
) -> Result<(), String> {
    let directory = run.parent().and_then(Path::parent).ok_or("轮次目录无效")?;
    let id = run
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or("任务编号无效")?;
    let (record, _, _) = record(directory, id)?;
    if !effective(directory, &record)?.auto_prune {
        return Ok(());
    }
    let request = json!({"task_id":id,"automatic":true});
    let preview = plan::preview(directory, &request, Some(state))?;
    if preview["selected_files"] == 0 {
        return Ok(());
    }
    let mut request = request;
    request["revision"] = preview["revision"].clone();
    match apply::execute(directory, &request, Some(state)) {
        Err(e) if e == "其他清理操作正在进行" => Ok(()),
        result => result.map(|_| ()),
    }
}
pub(crate) fn recover(directory: &Path) -> Result<(), String> {
    apply::recover(directory)
}
pub fn dropped(path: &Path) -> Result<u64, String> {
    log_store::dropped(path)
}
pub(crate) fn receipt(directory: &Path, path: &Path) -> Result<Option<Value>, String> {
    apply::receipt(directory, path)
}
pub(crate) fn read_log(path: &Path, payload: &Value) -> Result<Value, String> {
    safe(path)?;
    let mut file = File::open(path).map_err(message)?;
    let discarded = dropped(path)?;
    let total = file.metadata().map_err(message)?.len();
    let requested = payload["offset"].as_u64().unwrap_or(0);
    let reset = payload
        .get("discarded_bytes")
        .is_some_and(|v| v.as_u64() != Some(discarded));
    let offset = if reset { 0 } else { requested };
    if offset > total {
        return Err("读取位置超出日志长度，请重新读取日志".into());
    }
    file.seek(SeekFrom::Start(offset)).map_err(message)?;
    let mut bytes = Vec::new();
    (&mut file)
        .take(
            payload["limit"]
                .as_u64()
                .unwrap_or(65536)
                .clamp(1, 1024 * 1024),
        )
        .read_to_end(&mut bytes)
        .map_err(message)?;
    let next = offset + bytes.len() as u64;
    Ok(
        json!({"bytes":bytes,"offset":offset,"next_offset":next,"total_bytes":total,"eof":next>=total,"discarded_bytes":discarded,"reset_required":reset}),
    )
}

pub(crate) fn automatic(directory: &Path, scope: &Value) -> Result<(), String> {
    let mut request = scope.clone();
    request["automatic"] = json!(true);
    let preview = preview(directory, &request)?;
    if preview["selected_files"] == 0 {
        return Ok(());
    }
    request["revision"] = preview["revision"].clone();
    match execute(directory, &request) {
        Err(e) if e == "其他清理操作正在进行" => Ok(()),
        result => result.map(|_| ()),
    }
}
