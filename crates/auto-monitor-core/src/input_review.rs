//! Independent, read-only Reviewer intake. Never writes the active workflow journal.
use super::*;
use std::fs::{File, OpenOptions};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Ledger {
    pub calls: u64,
    pub seconds: f64,
    pub usage: crate::provider_usage::UsageMeter,
}
pub(super) fn ledger(path: Option<&Path>) -> Result<Ledger, String> {
    match path.filter(|p| p.exists()) {
        Some(path) => serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err),
        None => Ok(Ledger::default()),
    }
}
pub(super) fn budget_lock(run: &Path) -> Result<File, String> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(run.join("input-review-budget.lock"))
        .map_err(err)?;
    file.lock().map_err(err)?;
    Ok(file)
}
fn key(value: &Value) -> Result<&str, String> {
    value["id"]
        .as_str()
        .filter(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("需求分析编号无效".into())
}
fn root(run: &Path, id: &str) -> PathBuf {
    run.join("input-reviews").join(id)
}
pub(crate) fn status(run: &Path) -> Result<Value, String> {
    let parent = run.join("input-reviews");
    if !parent.exists() {
        return Ok(json!([]));
    }
    let mut rows = Vec::new();
    for entry in fs::read_dir(parent).map_err(err)?.take(201) {
        let path = entry.map_err(err)?.path().join("status.json");
        if !path.is_file() {
            continue;
        }
        let mut row: Value = serde_json::from_slice(&fs::read(&path).map_err(err)?).map_err(err)?;
        if row["status"] == "analyzing" {
            let file = OpenOptions::new()
                .write(true)
                .open(path.parent().unwrap().join("request.lock"))
                .map_err(err)?;
            if file.try_lock().is_ok() {
                row["status"] = json!("failed");
                row["error"] = json!("需求分析已中断，原文和回执已保留，请重试分析。");
            }
        }
        rows.push(row);
    }
    rows.sort_by_key(|r| r["created_at"].as_u64().unwrap_or(0));
    Ok(json!(rows))
}
pub(crate) fn prepare(run: &Path, payload: &Value) -> Result<(String, File), String> {
    let id = key(payload)?.to_owned();
    let parent = run.join("input-reviews");
    fs::create_dir_all(&parent).map_err(err)?;
    let folder = root(run, &id);
    if !folder.exists() && fs::read_dir(&parent).map_err(err)?.count() >= 200 {
        return Err("需求分析记录已达 200 项上限".into());
    }
    fs::create_dir_all(&folder).map_err(err)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join("request.lock"))
        .map_err(err)?;
    lock.try_lock()
        .map_err(|_| "Reviewer 正在分析这条需求，请等待结果")?;
    if folder.join("request.json").exists() && payload.get("text").is_some() {
        let saved: Value =
            serde_json::from_slice(&fs::read(folder.join("request.json")).map_err(err)?)
                .map_err(err)?;
        if saved["text"] != payload["text"] {
            return Err("需求内容已变化，请使用新的提交编号".into());
        }
    }
    if !folder.join("request.json").exists() {
        let text = payload["text"].as_str().unwrap_or("");
        let files = payload["attachment_paths"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if text.len() > 128 * 1024
            || (text.trim().is_empty() && files.is_empty())
            || files.len() > 20
        {
            return Err("请填写需求或添加附件，文字不能超过 128 KiB，附件最多 20 个".into());
        }
        let mut saved = Vec::new();
        for (index, path) in files.iter().enumerate() {
            let path = Path::new(path.as_str().ok_or("附件路径无效")?);
            let meta = fs::symlink_metadata(path).map_err(err)?;
            if !meta.is_file() || meta.len() > 10 * 1024 * 1024 {
                return Err("需求附件须为不超过 10 MiB 的普通文件".into());
            }
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .ok_or("附件扩展名无效")?;
            let target = folder.join(format!("attachment-{index}.{ext}"));
            fs::copy(path, &target).map_err(err)?;
            saved.push(target);
        }
        save_json(
            &folder.join("request.json"),
            &json!({"id":id,"text":text,"attachment_paths":saved,"created_at":now()}),
        )
        .map_err(err)?;
    }
    Ok((id, lock))
}
fn save_status(
    folder: &Path,
    request: &Value,
    state: &str,
    error: &str,
    report: Option<&Value>,
) -> Result<(), String> {
    save_json(&folder.join("status.json"),&json!({"id":request["id"],"original_text":request["text"],"created_at":request["created_at"],"updated_at":now(),"status":state,"error":error,"summary":report.and_then(|r|r["summary"].as_str()),"requirements":report.and_then(|r|r["requests"].as_array()).map(|rows|rows.iter().filter(|row|row.is_string()).collect::<Vec<_>>())})).map_err(err)
}
pub(crate) fn mark_analyzing(run: &Path, id: &str) -> Result<(), String> {
    let folder = root(run, id);
    let request: Value =
        serde_json::from_slice(&fs::read(folder.join("request.json")).map_err(err)?)
            .map_err(err)?;
    save_status(&folder, &request, "analyzing", "", None)
}
fn enqueue(run: &Path, folder: &Path, request: &Value, report: &Value) -> Result<(), String> {
    let original = request["text"].as_str().unwrap_or("");
    let requests = report["requests"]
        .as_array()
        .ok_or("Reviewer 未返回可执行需求")?;
    if report["action"] != "dispatch"
        || requests.is_empty()
        || requests.len() > 200
        || requests.iter().any(|r| {
            r.as_str()
                .is_none_or(|s| s.trim().is_empty() || s.len() > 16000)
        })
    {
        return Err(report["wait_condition"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("Reviewer 分析未形成可执行需求，请核对结论后重试")
            .into());
    }
    let mut text = format!(
        "{}\n\n需求与验收要点：\n",
        report["summary"].as_str().ok_or("Reviewer 缺少结论")?
    );
    for (i, row) in requests.iter().enumerate() {
        text.push_str(&format!("{}. {}\n", i + 1, row.as_str().unwrap()));
    }
    // Preserve the complete user request as source, independent of model wording.
    text.push_str(&format!("\n用户原始需求：\n{original}"));
    inputs::submit_input(
        run,
        "queue",
        &json!({"text":text,"attachment_paths":request["attachment_paths"],"review_key":request["id"],"review":{"original_text":original,"summary":report["summary"],"requirements":requests,"analyzed_at":now(),"report":folder.join("accepted-report.json")}}),
    )?;
    save_status(folder, request, "queued", "", Some(report))
}
/// The caller holds request.lock and owns cancellation for this analysis only.
pub(crate) fn execute(run: &Path, id: &str, control: &AtomicU8) -> Result<(), String> {
    let folder = root(run, id);
    let request: Value =
        serde_json::from_slice(&fs::read(folder.join("request.json")).map_err(err)?)
            .map_err(err)?;
    let mut failure_report = None;
    let result = (|| {
        if folder.join("accepted-report.json").exists() {
            let report: Value = serde_json::from_slice(
                &fs::read(folder.join("accepted-report.json")).map_err(err)?,
            )
            .map_err(err)?;
            return enqueue(run, &folder, &request, &report);
        }
        let mut state;
        {
            let _budget = budget_lock(run)?;
            state = read(run)?;
            if let Some(error) = state.budget_block_reason() {
                return Err(error);
            }
            let mut used = ledger(Some(&run.join("input-review-ledger.json")))?;
            used.calls += 1;
            save_json(&run.join("input-review-ledger.json"), &used).map_err(err)?;
        }
        let source = state.repository("main")?;
        let commit = git(&source.source_root, &["rev-parse", &source.task_branch])?;
        let snapshot = folder.join("checkout");
        if snapshot.exists() {
            git(
                &source.source_root,
                &[
                    "worktree",
                    "remove",
                    "--force",
                    snapshot.to_str().ok_or("快照路径无效")?,
                ],
            )?;
        }
        git(
            &source.source_root,
            &[
                "worktree",
                "add",
                "--detach",
                snapshot.to_str().ok_or("快照路径无效")?,
                &commit,
            ],
        )?;
        let attempt = ledger(Some(&run.join("input-review-ledger.json")))?.calls;
        let execution = folder.join(format!("attempt-{attempt}"));
        fs::create_dir_all(&execution).map_err(err)?;
        let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
        let analysis = json!({"original_text":request["text"],"current_requirements":state.config.requirement,"queued_requirements":state.requirement_queue,"accepted_deliveries":state.deliveries,"settings_path":run.parent().and_then(Path::parent).ok_or("任务设置目录无效")?.join("agent-settings.json")});
        checkpoint.phase = RunPhase::Plan;
        checkpoint
            .receipts
            .insert("/input/queue-analysis".into(), analysis);
        checkpoint.tasks.clear();
        let totals = state.used_budget();
        state.config.max_runtime_seconds = state
            .config
            .max_runtime_seconds
            .saturating_sub(totals["seconds"].as_f64().unwrap_or(0.0).ceil() as u64)
            .max(1);
        state.workspace = snapshot.clone();
        state.config.cwd = source.source_root.clone();
        state.active_repository = "main".into();
        state.repository_workspaces = BTreeMap::from([(
            "main".into(),
            repositories::RepositoryWorkspace {
                workspace: snapshot.clone(),
                ..source.clone()
            },
        )]);
        state.config.attachments =
            serde_json::from_value(request["attachment_paths"].clone()).map_err(err)?;
        state.config.repositories.clear();
        state.calls = 1;
        state.elapsed_seconds = 0.0;
        state.provider_usage = Default::default();
        state.input_review_ledger = None;
        state.sessions.clear();
        state.paseo_programs.clear();
        state.report_repairs = 0;
        state.merge_verification = None;
        let started = Instant::now();
        let response = invoke(&execution, &mut state, &checkpoint, control, &mut |_, _| {});
        let seconds = started.elapsed().as_secs_f64();
        let usage = state.provider_usage.reconcile(&execution, 1);
        {
            let _budget = budget_lock(run)?;
            let mut used = ledger(Some(&run.join("input-review-ledger.json")))?;
            used.seconds += seconds;
            if usage.is_ok() {
                merge_usage(&mut used.usage, &state.provider_usage);
            } else {
                used.usage.unknown_token_turns += 1;
                used.usage.unknown_cost_turns += 1;
            }
            save_json(&run.join("input-review-ledger.json"), &used).map_err(err)?;
        }
        let cleanup = turn::quiesce_paseo_sessions(&execution, &mut state, control);
        let _ = git(
            &source.source_root,
            &[
                "worktree",
                "remove",
                "--force",
                snapshot.to_str().ok_or("快照路径无效")?,
            ],
        );
        cleanup?;
        let report = response?;
        failure_report = Some(report.clone());
        let report = turn::canonical_report(RunPhase::Plan, &state, &checkpoint, &report);
        crate::protocol::parse_report(
            &report.to_string(),
            crate::protocol::ProtocolStage::Plan,
            crate::protocol::ExpectedBindings {
                task_id: "",
                candidate_id: "",
                input_revision: &state.binding.input_revision,
            },
        )
        .map_err(err)?;
        if control.load(Ordering::Acquire) != 0 {
            return Err("需求分析已取消，原文已保留".into());
        }
        // Validate before caching: a malformed report must be re-analysed, not replayed.
        if report["action"] != "dispatch" || report["requests"].as_array().is_none_or(Vec::is_empty)
        {
            save_status(
                &folder,
                &request,
                "failed",
                report["wait_condition"]
                    .as_str()
                    .unwrap_or("分析未形成可执行需求"),
                Some(&report),
            )?;
            return Err(report["wait_condition"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("Reviewer 尚未形成可执行需求，请查看分析结论")
                .into());
        }
        save_json(&folder.join("accepted-report.json"), &report).map_err(err)?;
        enqueue(run, &folder, &request, &report)
    })();
    if let Err(error) = &result {
        let _ = save_status(&folder, &request, "failed", error, failure_report.as_ref());
    }
    result
}
pub(super) fn merge_usage(
    left: &mut crate::provider_usage::UsageMeter,
    right: &crate::provider_usage::UsageMeter,
) {
    left.tokens = left.tokens.saturating_add(right.tokens);
    left.cost_usd += right.cost_usd;
    left.reported_turns += right.reported_turns;
    left.unreported_turns += right.unreported_turns;
    left.unknown_token_turns += right.unknown_token_turns;
    left.unknown_cost_turns += right.unknown_cost_turns;
    left.accounted_calls += right.accounted_calls;
}
