//! A bounded inventory: no source worktrees, unknown files, or sole evidence bundles are selected.
use super::*;
use std::collections::BTreeSet;
const STANDARD: &[&str] = &[
    "stdout.log",
    "stderr.log",
    "prompt.md",
    "context.json",
    "report.json",
    "execution.json",
    "filesystem.json",
    "paseo-transcript.log",
    "paseo-inspect.json",
];
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Candidate {
    pub relative: PathBuf,
    pub task_id: String,
    pub bytes: u64,
    pub modified_nanos: String,
    pub action: String,
    pub keep_bytes: u64,
    pub selected: bool,
    pub reason: String,
}
fn modified(info: &fs::Metadata) -> String {
    info.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|v| v.as_nanos().to_string())
        .unwrap_or_default()
}
fn age(info: &fs::Metadata) -> u64 {
    info.modified()
        .ok()
        .and_then(|t| t.elapsed().ok())
        .unwrap_or_default()
        .as_secs()
}
fn strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(s) => {
            if s.contains("turns")
                || s.contains("native-logs")
                || s.contains("git-audit-archives")
                || s.contains("audit-")
            {
                out.push(s.clone());
            }
        }
        Value::Object(o) => {
            for value in o.values() {
                strings(value, out);
            }
        }
        Value::Array(v) => {
            for value in v {
                strings(value, out);
            }
        }
        _ => {}
    }
}
pub(super) fn protected(
    directory: &Path,
    record: &Record,
    state: Option<&crate::agent_workflow::WorkflowState>,
) -> Result<Vec<String>, String> {
    let mut protected = Vec::new();
    let id = &record.task.id;
    let run = directory.join("native-runs").join(id);
    if record.agent.is_some() {
        let state = match state {
            Some(s) => s.clone(),
            None => crate::agent_workflow::read(&run)?,
        };
        let checkpoint =
            crate::run_checkpoint::open_run(&state.checkpoint_directory, &state.binding)
                .map_err(message)?;
        for value in [
            serde_json::to_value(&checkpoint.receipts).map_err(message)?,
            json!(state.deliveries),
            json!(state.pending),
            json!(state.invalid_report),
            json!(state.merge_verification),
            json!(state.requirement_queue),
            crate::agent_workflow::pending_inputs(&run)?,
        ] {
            strings(&value, &mut protected);
        }
        for name in [
            "artifact-archive.json",
            "delivery-manifest.json",
            "input-update.json",
            "report-update.json",
            "merge-transaction.json",
            "source-publication.json",
            "conflict-transaction.json",
            "git-audit-transaction.json",
        ] {
            let path = run.join(name);
            if path.exists() {
                let v: Value = read_json(&path)?;
                strings(&v, &mut protected);
            }
        }
        let corrections = run.join("report-corrections");
        safe(&corrections)?;
        if corrections.is_dir() {
            for entry in fs::read_dir(corrections).map_err(message)?.take(10001) {
                let path = entry.map_err(message)?.path();
                if path.extension().is_some_and(|x| x == "json") {
                    let v: Value = read_json(&path)?;
                    strings(&v, &mut protected);
                }
            }
        }
        protected.push(
            run.join("turns")
                .join(format!("{:06}", state.calls))
                .to_string_lossy()
                .into_owned(),
        );
    }
    Ok(protected)
}
pub(super) fn pinned(path: &Path, references: &[String]) -> bool {
    let text = path.to_string_lossy();
    references.iter().any(|r| {
        r.contains(text.as_ref())
            || path
                .components()
                .position(|c| c.as_os_str() == "turns")
                .is_some_and(|index| {
                    let suffix: PathBuf = path.components().skip(index).collect();
                    r.contains(suffix.to_string_lossy().as_ref())
                })
            || Path::new(r).is_absolute() && path.starts_with(r)
    })
}
fn add(
    directory: &Path,
    record: &Record,
    path: PathBuf,
    selection: (&str, u64, bool, &str),
    refs: &[String],
    rows: &mut Vec<Candidate>,
) -> Result<(), String> {
    let (action, keep, eligible, reason) = selection;
    safe(&path)?;
    let info = fs::symlink_metadata(&path).map_err(message)?;
    if !info.is_file() {
        return Ok(());
    }
    let protected = pinned(&path, refs);
    rows.push(Candidate {
        relative: path.strip_prefix(directory).map_err(message)?.into(),
        task_id: record.task.id.clone(),
        bytes: info.len(),
        modified_nanos: modified(&info),
        action: action.into(),
        keep_bytes: keep,
        selected: eligible && !protected,
        reason: if protected {
            "交付证据或恢复所需文件"
        } else {
            reason
        }
        .into(),
    });
    Ok(())
}
fn tasks(directory: &Path, request: &Value) -> Result<Vec<(Record, PathBuf, bool)>, String> {
    if let Some(id) = request["task_id"].as_str() {
        return Ok(vec![record(directory, id)?]);
    }
    let scope = request["scope"].as_str().unwrap_or("archives");
    if !["archives", "all"].contains(&scope) {
        return Err("清理范围须为 archives 或 all".into());
    }
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    for (name, archived) in [("native-archive", true), ("native-tasks", false)] {
        if !archived && scope == "archives" {
            continue;
        }
        let root = directory.join(name);
        safe(&root)?;
        if !root.exists() {
            continue;
        }
        for entry in fs::read_dir(root).map_err(message)? {
            if result.len() >= 10000 {
                return Err("任务超过清理扫描上限，请指定单个任务".into());
            }
            let path = entry.map_err(message)?.path();
            if path.extension().is_none_or(|s| s != "json") {
                continue;
            }
            let value: Record = read_json(&path)?;
            validate_id(&value.task.id)?;
            if value.version != 1
                || path.file_stem().and_then(|s| s.to_str()) != Some(&value.task.id)
                || !seen.insert(value.task.id.clone())
            {
                return Err("任务清理记录版本、编号或归档状态不一致".into());
            }
            result.push((value, path, archived));
        }
    }
    Ok(result)
}
fn task_rows(
    directory: &Path,
    record: &Record,
    is_archive: bool,
    archive_eligible: bool,
    state: Option<&crate::agent_workflow::WorkflowState>,
    rows: &mut Vec<Candidate>,
) -> Result<(), String> {
    if record.legacy {
        return Ok(());
    }
    let policy = effective(directory, record)?;
    let references = protected(directory, record, state)?;
    let active = matches!(
        record.task.status,
        RunStatus::Running | RunStatus::Pausing | RunStatus::Stopping
    ) && state.is_none();
    let enabled = !active && (!is_archive || archive_eligible);
    let run = directory.join("native-runs").join(&record.task.id);
    if record.agent.is_some() {
        let value = match state {
            Some(s) => s.clone(),
            None => crate::agent_workflow::read(&run)?,
        };
        let root = run.join("turns");
        safe(&root)?;
        let mut turns = Vec::new();
        if root.is_dir() {
            for entry in fs::read_dir(&root).map_err(message)?.take(20001) {
                let path = entry.map_err(message)?.path();
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if name.len() == 6 && name.bytes().all(|b| b.is_ascii_digit()) {
                    safe(&path)?;
                    if path.is_dir() {
                        turns.push(path);
                    }
                }
            }
        }
        turns.sort();
        turns.reverse();
        if turns.len() > 20000 {
            return Err("角色轮次超过扫描上限，保留现场".into());
        }
        for (rank, turn) in turns.iter().enumerate() {
            let current =
                turn.file_name().and_then(|s| s.to_str()) == Some(&format!("{:06}", value.calls));
            let has_evidence = references
                .iter()
                .any(|r| r.contains(turn.to_string_lossy().as_ref()));
            for name in STANDARD {
                let path = turn.join(name);
                if !path.exists() && !path.is_symlink() {
                    continue;
                }
                let info = fs::symlink_metadata(&path).map_err(message)?;
                let preserved = current
                    || (has_evidence
                        && [
                            "context.json",
                            "report.json",
                            "execution.json",
                            "filesystem.json",
                        ]
                        .contains(name));
                let eligible = enabled
                    && !preserved
                    && policy.keep_turns > 0
                    && rank >= policy.keep_turns as usize
                    && age(&info) >= policy.min_age_days * 86400;
                let reason = if active {
                    "任务运行中，请先暂停"
                } else if !enabled {
                    "归档任务仍在保留范围"
                } else if preserved {
                    "当前轮次或证据版本绑定"
                } else if policy.keep_turns == 0 || rank < policy.keep_turns as usize {
                    "最近轮次保留"
                } else if age(&info) < policy.min_age_days * 86400 {
                    "尚未达到清理天数"
                } else {
                    "旧轮次日志"
                };
                add(
                    directory,
                    record,
                    path,
                    ("remove", 0, eligible, reason),
                    &references,
                    rows,
                )?;
            }
        }
        bundle_rows(directory, record, &run, &policy, enabled, &references, rows)?;
    }
    let logs = directory.join("native-logs").join(&record.task.id);
    safe(&logs)?;
    for module in &record.task.modules {
        let folder = logs.join(&module.id);
        safe(&folder)?;
        if !folder.is_dir() {
            continue;
        }
        let latest = record.attempts.get(&module.id).copied().unwrap_or(0);
        let mut files = Vec::new();
        for entry in fs::read_dir(&folder).map_err(message)?.take(20001) {
            let path = entry.map_err(message)?.path();
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let Some((n, stream)) = name.split_once('.') else {
                continue;
            };
            if !["stdout", "stderr"].contains(&stream) {
                continue;
            }
            let Ok(attempt) = n.parse::<u64>() else {
                continue;
            };
            if n != attempt.to_string() || attempt == 0 || attempt > latest {
                continue;
            }
            files.push((attempt, path));
        }
        files.sort_by_key(|r| std::cmp::Reverse(r.0));
        for (attempt, path) in files {
            let info = fs::symlink_metadata(&path).map_err(message)?;
            let old = policy.keep_turns > 0
                && latest.saturating_sub(attempt) >= policy.keep_turns
                && age(&info) >= policy.min_age_days * 86400;
            let cap = policy.max_aggregate_log_mb * 1024 * 1024;
            let trim = cap > 0 && info.len() > cap;
            let eligible = enabled && (old || trim) && !(state.is_some() && attempt == latest);
            let reason = if active {
                "任务运行中，请先暂停"
            } else if !enabled {
                "归档任务仍在保留范围"
            } else if old {
                "旧执行尝试日志"
            } else if trim {
                "聚合日志仅保留尾部"
            } else {
                "最近执行尝试保留"
            };
            add(
                directory,
                record,
                path,
                (
                    if old { "remove" } else { "trim_aggregate" },
                    cap,
                    eligible,
                    reason,
                ),
                &references,
                rows,
            )?;
        }
    }
    Ok(())
}
fn bundle_rows(
    directory: &Path,
    record: &Record,
    run: &Path,
    policy: &Policy,
    enabled: bool,
    refs: &[String],
    rows: &mut Vec<Candidate>,
) -> Result<(), String> {
    let path = run.join("git-audit.json");
    if !path.exists() {
        return Ok(());
    }
    let index: Value = read_json(&path)?;
    let state = crate::agent_workflow::read(run)?;
    for (name, repo) in index["repositories"].as_object().into_iter().flatten() {
        let folder = run.join("git-audit-archives").join(name);
        safe(&folder)?;
        if !folder.is_dir() {
            continue;
        }
        let reference = repo["reference"].as_str().ok_or("审计索引缺少引用")?;
        let expected = repo["head"].as_str().ok_or("审计索引缺少提交")?;
        let root = state.repository(name)?.source_root;
        if !reference.starts_with("refs/auto-monitor-audit/")
            || !crate::agent_workflow::history::hex(expected)
        {
            return Err("审计保留索引无效".into());
        }
        let live = crate::agent_workflow::history::ref_head(&root, reference)?.as_deref()
            == Some(expected);
        let mut bundles = Vec::new();
        for entry in fs::read_dir(&folder).map_err(message)?.take(10001) {
            let path = entry.map_err(message)?.path();
            if path.extension().is_some_and(|s| s == "bundle")
                && path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(crate::agent_workflow::history::hex)
            {
                safe(&path)?;
                let info = fs::metadata(&path).map_err(message)?;
                bundles.push((info.modified().ok(), path));
            }
        }
        bundles.sort_by_key(|b| std::cmp::Reverse(b.0));
        for (rank, (_, path)) in bundles.into_iter().enumerate() {
            let head = path.file_stem().and_then(|s| s.to_str()).unwrap();
            let known = repo["records"]
                .as_array()
                .is_some_and(|records| records.iter().any(|r| r["commit"] == head));
            let protected_archive = repo["archive"]["head"] == head;
            let intact = if live && known {
                crate::agent_workflow::history::output(
                    &root,
                    &["merge-base", "--is-ancestor", head, reference],
                    None,
                )
                .is_ok()
            } else {
                false
            };
            let info = fs::metadata(&path).map_err(message)?;
            let eligible = enabled
                && !protected_archive
                && intact
                && rank >= policy.keep_archive_bundles as usize
                && age(&info) >= policy.bundle_min_age_days * 86400;
            let reason = if protected_archive || !intact {
                "审计结论的必要归档副本"
            } else if rank < policy.keep_archive_bundles as usize {
                "最近审计归档保留"
            } else if age(&info) < policy.bundle_min_age_days * 86400 {
                "尚未达到归档清理天数"
            } else {
                "已恢复引用的冗余审计归档"
            };
            add(
                directory,
                record,
                path,
                ("remove_bundle", 0, eligible, reason),
                refs,
                rows,
            )?;
        }
    }
    Ok(())
}
pub(super) fn candidates(
    directory: &Path,
    request: &Value,
    active: Option<&crate::agent_workflow::WorkflowState>,
) -> Result<(Vec<Candidate>, Value), String> {
    safe(directory)?;
    let records = tasks(directory, request)?;
    let archive_records = tasks(directory, &json!({"scope":"archives"}))?;
    let mut recent: Vec<_> = archive_records
        .iter()
        .filter(|(r, _, a)| *a && r.task.status == RunStatus::Succeeded)
        .map(|(r, _, _)| {
            (
                r.archive.as_ref().map(|a| a.at).unwrap_or(0),
                r.task.id.clone(),
            )
        })
        .collect();
    recent.sort_by(|a, b| b.cmp(a));
    let mut rows = Vec::new();
    let mut bindings = Vec::new();
    let started = Instant::now();
    for (record, path, archived) in records {
        if started.elapsed() > Duration::from_secs(10) || rows.len() > 10000 {
            return Err("清理扫描达到上限，请指定单个任务".into());
        }
        let policy = effective(directory, &record)?;
        if request["automatic"] == true && !policy.auto_prune {
            continue;
        }
        let rank = recent
            .iter()
            .position(|(_, id)| *id == record.task.id)
            .unwrap_or(0);
        let eligible = record.task.status == RunStatus::Succeeded
            && rank >= policy.keep_archived_tasks as usize
            && record
                .archive
                .as_ref()
                .is_some_and(|a| now().saturating_sub(a.at) >= policy.archive_min_age_days * 86400);
        let state = active.filter(|s| s.binding.run_id == record.task.id);
        task_rows(directory, &record, archived, eligible, state, &mut rows)?;
        let run = directory.join("native-runs").join(&record.task.id);
        let workflow = if run.join("workflow.json").exists() {
            Some(file_hash(&run.join("workflow.json"))?)
        } else {
            None
        };
        let checkpoint = if let Some(s) = state {
            json!([s.binding, s.calls])
        } else if let Ok(s) = crate::agent_workflow::read(&run) {
            json!([s.binding, s.calls])
        } else {
            Value::Null
        };
        bindings.push(json!({"task_id":record.task.id,"record":file_hash(&path)?,"workflow":workflow,"checkpoint":checkpoint,"policy":policy}));
    }
    if rows.len() > 10000 {
        return Err("清理候选超过 10000 个，请按任务分别预览".into());
    }
    rows.sort_by(|a, b| a.relative.cmp(&b.relative));
    Ok((rows, json!(bindings)))
}
pub(super) fn preview(
    directory: &Path,
    request: &Value,
    active: Option<&crate::agent_workflow::WorkflowState>,
) -> Result<Value, String> {
    let (rows, bindings) = candidates(directory, request, active)?;
    let revision = digest(
        json!([request.get("task_id"), request.get("scope"), bindings, rows])
            .to_string()
            .as_bytes(),
    );
    let selected = rows.iter().filter(|r| r.selected);
    let bytes: u64 = selected
        .clone()
        .map(|r| {
            if r.action == "trim_aggregate" {
                r.bytes.saturating_sub(r.keep_bytes)
            } else {
                r.bytes
            }
        })
        .sum();
    let count = selected.count();
    Ok(
        json!({"at":now(),"revision":revision,"files":rows,"selected_files":count,"candidate_bytes":bytes,"evidence_retained":true,"checkpoints_retained":true,"unknown_files_retained":true}),
    )
}
pub(super) fn unchanged(path: &Path, row: &Candidate) -> Result<bool, String> {
    safe(path)?;
    let info = fs::symlink_metadata(path).map_err(message)?;
    Ok(info.is_file() && info.len() == row.bytes && modified(&info) == row.modified_nanos)
}

pub(super) fn recognized(row: &Candidate) -> bool {
    let Some(parts) = row
        .relative
        .iter()
        .map(|v| v.to_str())
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    match parts.as_slice() {
        ["native-logs", id, module, file] => {
            *id == row.task_id
                && validate_id(id).is_ok()
                && validate_id(module).is_ok()
                && ["remove", "trim_aggregate"].contains(&row.action.as_str())
                && file.split_once('.').is_some_and(|(n, stream)| {
                    n.parse::<u64>().is_ok_and(|n| n > 0) && ["stdout", "stderr"].contains(&stream)
                })
        }
        ["native-runs", id, "turns", turn, file] => {
            *id == row.task_id
                && validate_id(id).is_ok()
                && turn.len() == 6
                && turn.bytes().all(|b| b.is_ascii_digit())
                && STANDARD.contains(file)
                && row.action == "remove"
        }
        ["native-runs", id, "git-audit-archives", repo, file] => {
            *id == row.task_id
                && validate_id(id).is_ok()
                && validate_id(repo).is_ok()
                && row.action == "remove_bundle"
                && file
                    .strip_suffix(".bundle")
                    .is_some_and(crate::agent_workflow::history::hex)
        }
        _ => false,
    }
}
