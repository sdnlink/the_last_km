//! Bounded, read-only fault leads for the Reviewer, never business acceptance.
use crate::{diagnostic_redaction::redact, execution_evidence::digest};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAX_FILE: u64 = 2 * 1024 * 1024;
const MAX_TOTAL: u64 = 16 * 1024 * 1024;
const FAULTS: &[&str] = &[
    "NameError:",
    "AttributeError:",
    "TypeError:",
    "ImportError:",
    "Cannot resume checkpoint",
    "Invalid function assignment",
    "Function handoff rejected:",
    "Guardian restart limit",
    "Invalid saved referee decision",
];

pub(super) fn roots(input: &mut Value) -> Result<Vec<PathBuf>, String> {
    let raw = input
        .as_object_mut()
        .ok_or("演进配置须为对象")?
        .remove("evidence_roots")
        .unwrap_or(json!([]));
    let rows = raw
        .as_array()
        .filter(|rows| rows.len() <= 16)
        .ok_or("历史故障目录须为最多 16 个绝对路径")?;
    let mut roots = BTreeSet::new();
    for row in rows {
        let path = PathBuf::from(row.as_str().ok_or("历史故障目录须为字符串")?);
        if row.as_str().unwrap().contains('\0') || !path.is_absolute() || path.is_symlink() {
            return Err("历史故障目录须为绝对路径，不能直接指向符号链接".into());
        }
        roots.insert(if path.is_dir() {
            path.canonicalize().map_err(|e| e.to_string())?
        } else {
            path
        });
    }
    Ok(roots.into_iter().collect())
}

struct Scan {
    started: Instant,
    bytes: u64,
    entries: usize,
    skipped: u64,
    complete: bool,
    issues: BTreeMap<String, Value>,
}
impl Scan {
    fn available(&mut self) -> bool {
        let available = self.bytes < MAX_TOTAL
            && self.entries < 4096
            && self.started.elapsed() < Duration::from_secs(2);
        self.complete &= available;
        available
    }
    fn read(&mut self, path: &Path) -> Option<(Value, String)> {
        if !self.available() {
            return None;
        }
        let result = (|| {
            if path.ancestors().any(Path::is_symlink) {
                return None;
            }
            let metadata = fs::metadata(path).ok()?;
            if !metadata.is_file() || metadata.len() > MAX_FILE {
                return None;
            }
            let mut bytes = Vec::new();
            File::open(path)
                .ok()?
                .take(MAX_FILE + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            self.bytes += bytes.len() as u64;
            if bytes.len() as u64 > MAX_FILE || self.bytes > MAX_TOTAL {
                self.complete = false;
                return None;
            }
            let value: Value = serde_json::from_slice(&bytes).ok()?;
            value.is_object().then(|| (value, digest(&bytes)))
        })();
        if result.is_none() && (path.exists() || path.is_symlink()) {
            self.skipped += 1;
            self.complete = false;
        }
        result
    }
    fn children(&mut self, root: &Path) -> Vec<PathBuf> {
        if !self.available() || root.ancestors().any(Path::is_symlink) {
            return vec![];
        }
        let Ok(entries) = fs::read_dir(root) else {
            if root.exists() {
                self.skipped += 1;
            }
            return vec![];
        };
        let mut rows = Vec::new();
        for entry in entries {
            self.entries += 1;
            if !self.available() {
                break;
            }
            match entry {
                Ok(entry) if !entry.path().is_symlink() => rows.push(entry.path()),
                _ => self.skipped += 1,
            }
        }
        rows.sort();
        if rows.len() > 128 {
            self.complete = false;
            rows = rows.split_off(rows.len() - 128);
        }
        rows
    }
    fn add(&mut self, kind: &str, summary: &str, path: &Path, hash: &str) {
        let summary: String = redact(summary).chars().take(4000).collect();
        let id = digest(format!("{kind}\n{summary}").as_bytes());
        let issue = self
            .issues
            .entry(id.clone())
            .or_insert_with(|| json!({"id":id,"kind":kind,"summary":summary,"evidence":[]}));
        let rows = issue["evidence"].as_array_mut().unwrap();
        if rows.len() < 32
            && !rows
                .iter()
                .any(|row| row["path"] == path.to_string_lossy().as_ref())
        {
            rows.push(json!({"path":path,"sha256":hash}));
        }
    }
    fn legacy(&mut self, run: &Path) {
        let Some(_locks) = locks(run) else {
            return;
        };
        if let Some((state, hash)) = self.read(&run.join("state.json")) {
            if ["failed", "invalid", "action_required", "recovery_failed"]
                .contains(&state["status"].as_str().unwrap_or(""))
                && !budget_exhausted(&state)
            {
                if let Some(summary) = state["summary"].as_str() {
                    if let Some(kind) = FAULTS
                        .iter()
                        .find(|pattern| summary.trim_start().starts_with(**pattern))
                    {
                        self.add(kind, summary, &run.join("state.json"), &hash);
                    }
                }
            }
        }
        for path in self.children(run) {
            let Some(name) = path.file_name().and_then(|v| v.to_str()) else {
                continue;
            };
            if !name.starts_with("evolution-incident-") || !name.ends_with(".json") {
                continue;
            }
            let Some((value, hash)) = self.read(&path) else {
                continue;
            };
            if value.as_object().is_none_or(|v| v.len() != 4) {
                continue;
            }
            let (Some(kind), Some(summary), Some(incident)) = (
                value["kind"].as_str(),
                value["summary"].as_str(),
                value["incident"].as_str(),
            ) else {
                continue;
            };
            if FAULTS.contains(&kind)
                && !summary.trim().is_empty()
                && name == format!("evolution-incident-{incident}.json")
                && [
                    "state.json",
                    "report.json",
                    "resume-error.json",
                    "guardian.json",
                ]
                .contains(&value["artifact"].as_str().unwrap_or(""))
            {
                self.add(kind, summary, &path, &hash);
            }
        }
    }
    fn native(&mut self, root: &Path) {
        for path in self.children(&root.join("native-tasks")) {
            let Some((task, _)) = self.read(&path) else {
                continue;
            };
            if task["task"]["status"] != "Failed"
                || !task["archive"].is_null()
                || task["agent"].is_null()
            {
                continue;
            }
            let Some(id) = task["task"]["id"].as_str().filter(|id| {
                !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            }) else {
                continue;
            };
            if path.file_stem().and_then(|v| v.to_str()) != Some(id) {
                continue;
            }
            if !matches!(
                crate::control::read_control(
                    root.join("native-control").join(format!("{id}.json"))
                ),
                Ok(None | Some(crate::control::ControlAction::Continue))
            ) {
                continue;
            }
            let run = root.join("native-runs").join(id);
            let Some((workflow, hash)) = self.read(&run.join("workflow.json")) else {
                continue;
            };
            if !workflow["active_since"].is_null() || !workflow["pending"].is_null() {
                continue;
            }
            if [
                ("calls", "max_agent_calls"),
                ("elapsed_seconds", "max_runtime_seconds"),
            ]
            .iter()
            .any(|(used, cap)| {
                workflow["config"][*cap].as_f64().is_some_and(|cap| {
                    cap > 0.0 && workflow[*used].as_f64().is_some_and(|used| used >= cap)
                })
            }) {
                continue;
            }
            let Some((checkpoint, _)) = self.read(&run.join("state.json")) else {
                continue;
            };
            if matches!(
                checkpoint["phase"].as_str(),
                Some("done" | "paused" | "stopped")
            ) {
                continue;
            }
            if workflow["binding"] != checkpoint["binding"] || workflow["binding"]["run_id"] != id {
                continue;
            }
            let Some(summary) = workflow["last_error"].as_str() else {
                continue;
            };
            // Only known controller diagnostics, never a failed product assertion or model text.
            if [
                "不支持的角色阶段，已保留检查点",
                "无法创建候选暂存区",
                "缺少已审查候选",
                "缺少被接收派单",
                "交付检查点缺少对应的已接收派单记录",
                "任务分支在审查后发生变化",
            ]
            .iter()
            .any(|prefix| summary.starts_with(prefix))
            {
                self.add(
                    "native_checkpoint_fault",
                    summary,
                    &run.join("workflow.json"),
                    &hash,
                );
            }
        }
    }
    fn guardian(&mut self, root: &Path) {
        let Some(_locks) = locks(root) else {
            return;
        };
        if let Some((value, hash)) = self.read(&root.join("guardian.json")) {
            if value["status"] == "restart_limit" && value["child_pid"].is_null() {
                if let Some(restarts) = value["restarts"].as_u64() {
                    self.add("Guardian restart limit",&format!("Guardian restart limit: 守护进程已耗尽 {restarts} 次重启额度，请核对原始退出原因"),&root.join("guardian.json"),&hash);
                }
            }
        }
    }
}

fn locks(root: &Path) -> Option<Vec<File>> {
    let mut files = Vec::new();
    for name in ["supervisor.lock", "guardian.lock"] {
        let path = root.join(name);
        if path.ancestors().any(Path::is_symlink) {
            return None;
        }
        match File::open(path) {
            Ok(file) => {
                file.try_lock().ok()?;
                files.push(file);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    Some(files)
}
fn budget_exhausted(state: &Value) -> bool {
    [
        ("agent_calls", "max_agent_calls"),
        ("elapsed_s", "max_runtime_s"),
    ]
    .iter()
    .any(|(used, cap)| {
        state["usage"][*cap].as_f64().is_some_and(|cap| {
            cap > 0.0
                && state["usage"][*used]
                    .as_f64()
                    .is_some_and(|used| used >= cap)
        })
    })
}

pub(super) fn collect(directory: &Path, roots: &[PathBuf]) -> Value {
    let mut scan = Scan {
        started: Instant::now(),
        bytes: 0,
        entries: 0,
        skipped: 0,
        complete: true,
        issues: BTreeMap::new(),
    };
    // macOS /var and /tmp are system directory aliases. Resolve the explicitly
    // selected data directory before refusing links in individual evidence paths.
    let roots: BTreeSet<_> = std::iter::once(
        directory
            .canonicalize()
            .unwrap_or_else(|_| directory.to_owned()),
    )
    .chain(roots.iter().cloned())
    .collect();
    for root in roots {
        if !root.is_dir() {
            scan.skipped += 1;
            scan.complete = false;
            continue;
        }
        scan.native(&root);
        scan.legacy(&root);
        scan.guardian(&root);
        for run in scan.children(&root) {
            if run.is_dir()
                && !matches!(
                    run.file_name().and_then(|v| v.to_str()),
                    Some("native-runs" | "native-tasks" | "native-evolutions" | "target" | ".git")
                )
            {
                scan.legacy(&run);
                scan.guardian(&run);
            }
        }
    }
    let mut issues: Vec<_> = scan.issues.into_values().collect();
    issues.sort_by(|a, b| {
        b["evidence"]
            .as_array()
            .unwrap()
            .len()
            .cmp(&a["evidence"].as_array().unwrap().len())
            .then_with(|| a["id"].as_str().cmp(&b["id"].as_str()))
    });
    json!({"issues":issues,"complete":scan.complete,"skipped":scan.skipped,"bytes_read":scan.bytes})
}

pub(super) fn select(scan: &Value, state: &Value, heads: &Value) -> Option<Value> {
    let history = state["history"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let faults = scan["issues"].as_array().into_iter().flatten();
    for issue in faults {
        if !history
            .iter()
            .any(|row| row["selection"]["issue"]["id"] == issue["id"])
        {
            return Some(json!({"source_heads":heads,"issue":issue}));
        }
    }
    let id = digest(format!("proactive-review:{heads}").as_bytes());
    if history
        .iter()
        .any(|row| row["selection"]["issue"]["id"] == id)
    {
        return None;
    }
    Some(
        json!({"source_heads":heads,"issue":{"id":id,"kind":"proactive_review","evidence":[],
        "summary":"核对当前源码中的可复现正确性、恢复或验收缺陷；优先完整业务闭环，不发明缺陷、不削弱断言、不重复无变化的改造。没有缺陷时安排只读验证并明确报告。"}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static SEQUENCE: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "native-evolution-evidence-{}-{}",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn put(&self, relative: &str, value: Value) -> PathBuf {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
            path
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn collects_only_fault_leads_redacts_them_and_preserves_the_evidence() {
        let f = Fixture::new();
        let evidence = f.put(
            "old-a/state.json",
            json!({"status":"failed","summary":"TypeError: checkpoint password=private-value"}),
        );
        f.put(
            "old-b/state.json",
            json!({"status":"invalid","summary":"TypeError: checkpoint password=private-value"}),
        );
        f.put(
            "product/state.json",
            json!({"status":"failed","summary":"assertion failed: app.txt not found"}),
        );
        f.put(
            "active/state.json",
            json!({"status":"running","summary":"TypeError: active task"}),
        );
        f.put(
            "paused/state.json",
            json!({"status":"stopped","summary":"TypeError: user stopped"}),
        );
        f.put("budget/state.json",json!({"status":"failed","summary":"TypeError: budget","usage":{"max_agent_calls":3,"agent_calls":3}}));
        f.put(
            "guard/guardian.json",
            json!({"status":"restart_limit","child_pid":null,"restarts":5}),
        );
        let before = fs::read(&evidence).unwrap();
        let scan = collect(&f.0, &[]);
        let issues = scan["issues"].as_array().unwrap();
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0]["evidence"].as_array().unwrap().len(), 2);
        assert!(!scan.to_string().contains("private-value"));
        assert_eq!(fs::read(&evidence).unwrap(), before);
        assert_eq!(issues[0]["evidence"][0]["sha256"], digest(&before));
    }
    #[test]
    fn live_locks_bad_json_and_links_cannot_supply_a_fault_lead() {
        let f = Fixture::new();
        f.put(
            "active/state.json",
            json!({"status":"failed","summary":"TypeError: active"}),
        );
        let lock = File::create(f.0.join("active/supervisor.lock")).unwrap();
        lock.lock().unwrap();
        let bad = f.put("broken/state.json", json!({}));
        fs::write(bad, b"{broken").unwrap();
        f.put("mismatch/evolution-incident-wrong.json",json!({"kind":"TypeError:","summary":"old incident","artifact":"state.json","incident":"correct"}));
        #[cfg(unix)]
        {
            f.put(
                "linked-source.json",
                json!({"status":"failed","summary":"TypeError: linked"}),
            );
            fs::create_dir(f.0.join("linked")).unwrap();
            std::os::unix::fs::symlink(
                f.0.join("linked-source.json"),
                f.0.join("linked/state.json"),
            )
            .unwrap();
        }
        let scan = collect(&f.0, &[]);
        assert!(scan["issues"].as_array().unwrap().is_empty());
        assert_eq!(scan["complete"], false);
        // Release the logical test lock even if a parallel test has just forked a child.
        lock.unlock().unwrap();
        drop(lock);
        let scan = collect(&f.0, &[]);
        assert_eq!(scan["issues"].as_array().unwrap().len(), 1);
        assert!(
            !f.0.join("mismatch/supervisor.lock").exists(),
            "read-only scan must not create locks"
        );
    }
    #[test]
    fn imports_typed_legacy_incidents_and_native_checkpoint_faults_without_business_rejections() {
        let f = Fixture::new();
        f.put("legacy/evolution-incident-original.json",json!({"kind":"Invalid saved referee decision","summary":"invalid saved action","artifact":"state.json","incident":"original"}));
        let binding =
            json!({"run_id":"task-7","candidate_id":"candidate","input_revision":"original"});
        f.put(
            "native-tasks/task-7.json",
            json!({"task":{"id":"task-7","status":"Failed"},"agent":{}}),
        );
        f.put(
            "native-runs/task-7/state.json",
            json!({"phase":"recover","binding":binding}),
        );
        f.put("native-runs/task-7/workflow.json",json!({"binding":binding,"active_since":null,"last_error":"缺少已审查候选","pending":null}));
        f.put(
            "native-tasks/task-8.json",
            json!({"task":{"id":"task-8","status":"Running"},"agent":{}}),
        );
        f.put(
            "native-runs/task-8/workflow.json",
            json!({"binding":{"run_id":"task-8"},"last_error":"缺少已审查候选"}),
        );
        let scan = collect(&f.0, &[]);
        let rows = scan["issues"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows
            .iter()
            .any(|row| row["kind"] == "native_checkpoint_fault"));
        f.put(
            "native-runs/task-7/state.json",
            json!({"phase":"recover","binding":{"run_id":"other"}}),
        );
        assert_eq!(collect(&f.0, &[])["issues"].as_array().unwrap().len(), 1);
    }
    #[test]
    fn accepted_faults_are_not_reissued_and_proactive_review_is_bound_to_all_source_heads() {
        let scan = json!({"issues":[{"id":"fault-a","kind":"TypeError:","summary":"known fault","evidence":[]},{"id":"fault-b","kind":"Guardian restart limit","summary":"known crash","evidence":[]}]});
        let mut state = json!({"history":[]});
        let heads = json!({"main":"a","api":"b"});
        let first = select(&scan, &state, &heads).unwrap();
        assert_eq!(first["issue"]["id"], "fault-a");
        state["history"]
            .as_array_mut()
            .unwrap()
            .push(json!({"selection":first}));
        let second = select(&scan, &state, &heads).unwrap();
        assert_eq!(second["issue"]["id"], "fault-b");
        state["history"]
            .as_array_mut()
            .unwrap()
            .push(json!({"selection":second}));
        let proactive = select(&scan, &state, &heads).unwrap();
        assert_eq!(proactive["issue"]["kind"], "proactive_review");
        state["history"]
            .as_array_mut()
            .unwrap()
            .push(json!({"selection":proactive}));
        assert!(select(&scan, &state, &heads).is_none());
        assert!(select(&scan, &state, &json!({"main":"a","api":"changed"})).is_some());
    }
    #[test]
    #[cfg(unix)]
    fn system_parent_aliases_are_resolved_but_evidence_symlinks_are_rejected() {
        let f = Fixture::new();
        let real = f.0.join("real/history");
        fs::create_dir_all(&real).unwrap();
        let run = real.join("old-task");
        fs::create_dir(&run).unwrap();
        fs::write(
            run.join("state.json"),
            json!({"status":"failed","summary":"TypeError: retained checkpoint fault"}).to_string(),
        )
        .unwrap();
        let alias = f.0.join("alias");
        std::os::unix::fs::symlink(f.0.join("real"), &alias).unwrap();
        let requested = alias.join("history");
        let paths = roots(&mut json!({"evidence_roots":[requested]})).unwrap();
        assert_eq!(paths, vec![real.canonicalize().unwrap()]);
        assert_eq!(
            collect(&requested, &[])["issues"].as_array().unwrap().len(),
            1
        );
        assert!(roots(&mut json!({"evidence_roots":[alias]})).is_err());
        std::os::unix::fs::symlink(
            run.join("state.json"),
            run.join("evolution-incident-linked.json"),
        )
        .unwrap();
        assert_eq!(
            collect(&requested, &[])["issues"].as_array().unwrap().len(),
            1
        );
    }
    #[test]
    fn malformed_roots_and_oversized_files_are_bounded_without_creating_state() {
        let f = Fixture::new();
        assert!(roots(&mut json!({"evidence_roots":["relative"]})).is_err());
        assert!(roots(&mut json!({"evidence_roots":"invalid"})).is_err());
        let path = f.put("huge/state.json", json!({}));
        File::create(path).unwrap().set_len(MAX_FILE + 1).unwrap();
        let scan = collect(&f.0, &[]);
        assert!(scan["issues"].as_array().unwrap().is_empty());
        assert_eq!(scan["complete"], false);
        assert_eq!(scan["bytes_read"], 0);
        assert!(!f.0.join("native-session.lock").exists());
    }
}
