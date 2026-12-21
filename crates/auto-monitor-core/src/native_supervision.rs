//! Native, read-only scheduled task inspection. Schedules run in the Web or desktop process.
use crate::{console_session::Session, storage::save_json};
use jiff::{tz::TimeZone, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    pub cron: String,
    pub timezone: String,
    // Kept for compatibility with previously saved task forms. Native inspection needs no AI provider.
    #[serde(default = "default_provider")]
    pub provider: String,
}
fn default_provider() -> String {
    "native".into()
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            cron: "*/15 * * * *".into(),
            timezone: "UTC".into(),
            provider: default_provider(),
        }
    }
}
impl Preferences {
    pub fn validate(&self) -> Result<(), String> {
        Schedule::parse(&self.cron)?;
        if self.timezone.len() > 80 || TimeZone::get(&self.timezone).is_err() {
            return Err("请输入有效的 IANA 时区，例如 Asia/Shanghai".into());
        }
        if self.provider.len() > 160 {
            return Err("巡检配置无效".into());
        }
        Ok(())
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    #[serde(default)]
    scopes: BTreeMap<String, Entry>,
}
#[derive(Default, Serialize, Deserialize)]
struct Entry {
    #[serde(default)]
    auto_diagnosis: bool,
    #[serde(default)]
    preferences: Preferences,
    #[serde(default)]
    last_view: Value,
    #[serde(default)]
    pending: Value,
    #[serde(default)]
    last_error: String,
    #[serde(default)]
    last_report: Value,
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
fn store_path(directory: &Path) -> PathBuf {
    directory.join("supervision.json")
}
fn load(directory: &Path) -> Result<Store, String> {
    let path = store_path(directory);
    if !path.is_file() {
        return Ok(Store::default());
    }
    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|_| "巡检配置记录损坏，已保留原文件".into())
}
fn locked<T>(directory: &Path, f: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    let directory = directory.canonicalize().map_err(|e| e.to_string())?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join("supervision.lock"))
        .map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    f(&directory)
}
fn save(directory: &Path, store: &Store) -> Result<(), String> {
    save_json(&store_path(directory), store).map_err(|e| e.to_string())
}

// Five-field cron with lists, ranges and steps; standard OR semantics for day-of-month and weekday.
struct Schedule {
    fields: [Vec<bool>; 5],
    any_day: bool,
    any_weekday: bool,
}
impl Schedule {
    fn parse(cron: &str) -> Result<Self, String> {
        let parts: Vec<_> = cron.split_whitespace().collect();
        if parts.len() != 5 || cron.len() > 120 {
            return Err("请输入五字段 Cron 表达式".into());
        }
        let ranges = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 7)];
        let fields: Vec<Vec<bool>> = parts
            .iter()
            .zip(ranges)
            .map(|(text, (min, max))| -> Result<Vec<bool>, String> {
                let mut selected = vec![false; max + 1];
                for part in text.split(',') {
                    let (range, step) = match part.split_once('/') {
                        Some((range, step)) => {
                            (range, step.parse::<usize>().map_err(|_| "Cron 步长无效")?)
                        }
                        None => (part, 1),
                    };
                    if step == 0 || step > max + 1 {
                        return Err("Cron 步长无效".into());
                    }
                    let (start, end) = if range == "*" || range == "?" {
                        (min, max)
                    } else if let Some((a, b)) = range.split_once('-') {
                        (
                            a.parse::<usize>().map_err(|_| "Cron 范围无效")?,
                            b.parse::<usize>().map_err(|_| "Cron 范围无效")?,
                        )
                    } else {
                        let n = range.parse::<usize>().map_err(|_| "Cron 数值无效")?;
                        (n, if part.contains('/') { max } else { n })
                    };
                    if start < min || end > max || start > end {
                        return Err("Cron 范围无效".into());
                    }
                    for n in (start..=end).step_by(step) {
                        selected[if max == 7 && n == 7 { 0 } else { n }] = true;
                    }
                }
                Ok(selected)
            })
            .collect::<Result<_, _>>()
            .map_err(|error| format!("请输入有效的五字段 Cron 表达式：{error}"))?;
        Ok(Self {
            fields: fields.try_into().unwrap(),
            any_day: matches!(parts[2], "*" | "?"),
            any_weekday: matches!(parts[4], "*" | "?"),
        })
    }
    fn matches(&self, at: Timestamp, zone: &TimeZone) -> bool {
        let date = at.to_zoned(zone.clone());
        let dom = self.fields[2][date.day() as usize];
        let weekday = self.fields[4][date.weekday().to_sunday_zero_offset() as usize];
        let day = if self.any_day || self.any_weekday {
            (self.any_day || dom) && (self.any_weekday || weekday)
        } else {
            dom || weekday
        };
        self.fields[0][date.minute() as usize]
            && self.fields[1][date.hour() as usize]
            && self.fields[3][date.month() as usize]
            && day
    }
    fn next(&self, at: Timestamp, zone: &TimeZone) -> Result<String, String> {
        let mut second = at
            .as_second()
            .div_euclid(60)
            .checked_add(1)
            .and_then(|n| n.checked_mul(60))
            .ok_or("巡检时间超出范围")?;
        // Scan up to eight years for rare valid schedules (including leap day).
        for _ in 0..(8 * 366 * 24 * 60) {
            let candidate = Timestamp::from_second(second).map_err(|e| e.to_string())?;
            if self.matches(candidate, zone) {
                return Ok(candidate.to_string());
            }
            second += 60;
        }
        Err("Cron 表达式在未来八年内没有可执行时间".into())
    }
}
fn next(preferences: &Preferences, at: Timestamp) -> Result<String, String> {
    Schedule::parse(&preferences.cron)?.next(
        at,
        &TimeZone::get(&preferences.timezone).map_err(|e| e.to_string())?,
    )
}
fn view(entry: &Entry, id: &str) -> Value {
    let active = matches!(
        entry.last_view["status"].as_str(),
        Some("active" | "paused")
    );
    json!({"id":if active { Some(id) } else { None },"status":if active { entry.last_view["status"].as_str().unwrap() } else { "unconfigured" },
        "cron":entry.preferences.cron,"timezone":entry.preferences.timezone,"provider":entry.preferences.provider,
        "next_run_at":if active { &entry.last_view["next_run_at"] } else { &Value::Null },
        "last_run_at":entry.last_view["last_run_at"],"last_report":entry.last_report,
        "error":if entry.last_error.is_empty() { None } else { Some(entry.last_error.as_str()) },"read_only_intent":true,"auto_diagnosis":entry.auto_diagnosis})
}
pub(crate) fn diagnosis_enabled(directory: &Path, task: &str) -> Result<bool, String> {
    Ok(load(directory)?.scopes.get(task).is_some_and(|entry| entry.auto_diagnosis))
}
/// Configure the built-in schedule. Reading and updating require no Paseo executable.
pub fn operate(directory: &Path, task: Option<&str>, payload: &Value) -> Result<Value, String> {
    if task.is_some_and(|id| !valid_id(id)) {
        return Err("任务编号无效".into());
    }
    let action = payload["action"].as_str().unwrap_or("get");
    if !["get", "save", "pause", "resume", "diagnosis"].contains(&action) {
        return Err("不支持此巡检日程操作".into());
    }
    let auto_diagnosis = if action == "diagnosis" {
        if task.is_none() {
            return Err("自动诊断须按任务启用".into());
        }
        Some(payload["enabled"].as_bool().ok_or("自动诊断设置须为布尔值")?)
    } else {
        None
    };
    let requested = if action == "save" {
        let mut preferences:Preferences = serde_json::from_value(json!({"cron":payload["cron"],"timezone":payload["timezone"],"provider":payload.get("provider").unwrap_or(&json!("native"))})).map_err(|_|"巡检日程配置无效")?;
        preferences.validate()?;
        preferences.cron = preferences
            .cron
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        Some(preferences)
    } else {
        None
    };
    locked(directory, |directory| {
        let mut store = load(directory)?;
        let scope = task.unwrap_or("global");
        let entry = store.scopes.entry(scope.into()).or_default();
        if let Some(enabled) = auto_diagnosis {
            entry.auto_diagnosis = enabled;
        }
        if let Some(preferences) = requested {
            entry.preferences = preferences;
        }
        let id = format!("native-{scope}");
        match action {
            "save" => {
                let future = next(&entry.preferences, Timestamp::now())?;
                let status = if entry.last_view["status"] == "paused" {
                    "paused"
                } else {
                    "active"
                };
                let last_run = entry.last_view["last_run_at"].clone();
                entry.last_view = json!({"backend":"native","status":status,"next_run_at":if status=="active" { json!(future) } else { Value::Null },"last_run_at":last_run});
                entry.last_error.clear();
            }
            "pause" | "resume" => {
                if !matches!(
                    entry.last_view["status"].as_str(),
                    Some("active" | "paused")
                ) {
                    return Err("请先创建巡检日程".into());
                }
                entry.last_view["backend"] = json!("native");
                entry.last_view["status"] = json!(if action == "pause" {
                    "paused"
                } else {
                    "active"
                });
                entry.last_view["next_run_at"] = if action == "pause" {
                    Value::Null
                } else {
                    json!(next(&entry.preferences, Timestamp::now())?)
                };
            }
            _ => {}
        }
        let result = view(entry, &id);
        save(directory, &store)?;
        Ok(result)
    })
}
/// Run every due inspection once, keeping a read-only snapshot and the next occurrence.
/// Called by the native Web and desktop control listener; no task is resumed or modified.
pub fn run_due(directory: &Path, at: Timestamp) -> Result<(), String> {
    if !store_path(directory).is_file() {
        return Ok(());
    }
    locked(directory, |directory| {
        let mut store = load(directory)?;
        let mut dirty = false;
        let mut snapshot = None;
        for (scope, entry) in &mut store.scopes {
            if entry.last_view["status"] != "active" {
                continue;
            }
            let due = entry.last_view["backend"] != "native"
                || entry.last_view["next_run_at"]
                    .as_str()
                    .and_then(|text| text.parse::<Timestamp>().ok())
                    .is_none_or(|next| next <= at);
            if !due {
                continue;
            }
            // Legacy external schedules are migrated to native execution at the next due time.
            let result = snapshot.get_or_insert_with(|| Session::inspect(directory));
            match result {
                Ok(rows) => {
                    let items = rows.as_array().ok_or("任务清单格式无效")?;
                    let selected: Vec<_> = items
                        .iter()
                        .filter(|row| scope == "global" || row["id"] == *scope)
                        .cloned()
                        .collect();
                    let previous = entry.last_report["tasks"].as_array();
                    let changes: Vec<_> = selected.iter().filter_map(|row| {
                        let prior = previous.and_then(|rows| rows.iter().find(|old| old["id"] == row["id"]));
                        if prior.is_some_and(|old| old["status"] == row["status"] && old["workflow"]["updated_at"] == row["workflow"]["updated_at"]) { return None; }
                        Some(json!({"id":row["id"],"name":row["name"],"status":row["status"],"previous_status":prior.map(|old|&old["status"])}))
                    }).collect();
                    let attention: Vec<_> = selected.iter().filter_map(|row| {
                        let reason = row["workflow"]["error"].as_str().filter(|s| !s.is_empty())
                            .or_else(|| row["workflow_error"].as_str());
                        if reason.is_none() && !matches!(row["status"].as_str(),Some("Failed"|"Interrupted"|"Stopped")) { return None; }
                        Some(json!({"id":row["id"],"name":row["name"],"status":row["status"],"reason":reason}))
                    }).collect();
                    entry.last_report = json!({"inspected_at":at.to_string(),"scope":scope,"tasks":selected,"changes":changes,"attention":attention,"task_count":items.len(),"read_only":true});
                    entry.last_error.clear();
                }
                Err(error) => entry.last_error = error.clone(),
            }
            entry.last_view["backend"] = json!("native");
            entry.last_view["last_run_at"] = json!(at.to_string());
            entry.last_view["next_run_at"] = json!(next(&entry.preferences, at)?);
            dirty = true;
        }
        if dirty {
            save(directory, &store)?;
        }
        Ok(())
    })
}
/// A one-shot read-only entry shared by installed Web and desktop executables.
pub fn watch_once(args: &[OsString]) -> Result<Value, String> {
    let mut directory = None;
    let mut task = None;
    let mut i = 0;
    while i < args.len() {
        let value = args.get(i + 1).ok_or("只读巡检参数缺少值")?;
        match args[i].to_str() {
            Some("--data-dir") if directory.is_none() => directory = Some(PathBuf::from(value)),
            Some("--task") if task.is_none() => {
                let id = value.to_str().ok_or("任务编号无效")?;
                if !valid_id(id) {
                    return Err("任务编号无效".into());
                }
                task = Some(id.to_owned());
            }
            Some("--iterations") if value == "1" => {}
            _ => return Err("只读巡检仅接受 --data-dir、--task 和 --iterations 1".into()),
        }
        i += 2;
    }
    let mut rows = Session::inspect(&directory.ok_or("请指定 --data-dir")?)?;
    if let Some(task) = task {
        rows.as_array_mut()
            .ok_or("任务清单格式无效")?
            .retain(|row| row["id"] == task);
        if rows.as_array().unwrap().is_empty() {
            return Err("任务不存在或已归档".into());
        }
    }
    Ok(rows)
}
/// Remove only the saved task schedule; preserve the global scope.
pub(crate) fn delete_task_schedule(directory: &Path, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err("任务巡检编号无效".into());
    }
    if !store_path(directory).exists() {
        return Ok(());
    }
    locked(directory, |directory| {
        let mut store = load(directory)?;
        store.scopes.remove(id);
        if store.scopes.is_empty() {
            fs::remove_file(store_path(directory)).map_err(|e| e.to_string())?;
        } else {
            save(directory, &store)?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cron_uses_local_time_and_skips_missing_dst_hour() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let cron = Schedule::parse("30 2 * * *").unwrap();
        let before: Timestamp = "2026-03-08T06:00:00Z".parse().unwrap();
        assert_eq!(cron.next(before, &zone).unwrap(), "2026-03-09T06:30:00Z");
        let weekly = Schedule::parse("0 0 * * 0,7").unwrap();
        let sunday: Timestamp = "2026-12-13T05:00:00Z".parse().unwrap();
        assert!(weekly.matches(sunday, &zone));
        let stepped = Schedule::parse("*/15 9-17 * * 1-5").unwrap();
        let friday: Timestamp = "2026-12-11T14:30:00Z".parse().unwrap();
        assert!(stepped.matches(friday, &zone));
    }
}
