// AM-CONTRACT CHAT_SAVE_STREAM: 输入沿冻结签名，职责：stdout调用Preview并将正文及activities原子保存到live-output.json；调用结束持久化终结快照；保存失败明确返回，保留原日志与预算。保留原始日志、候选与累计预算；只发布实际事件或执行结果，失败明确返回，不绕过正式校验。
// AM-CONTRACT FULL_RUN: 输入沿现有签名和任务版本，输出保留完整正文、原错误及会话状态；发送即时反馈、按id增量更新，轮询串行且随隐藏停止；失败保留草稿和幂等id，绑定错误明确指引且不放行。验收SMOOTH1、SMOOTH2、FULL1
// AM-CONTRACT LIVE_RUN: 沿原会话与角色输出协议提供实时助手正文，输入按签名，保留旧数据、取消、失败与预算，文件错误明确返回。验收LIVE1、LIVE2
// AM-CONTRACT AI_CHAT_RUN: AI_CHAT_RUN 输入沿现有签名，统一AI输入并保存本轮模型和推理配置，需求与管理经原入口处理，失败保留草稿、证据和累计预算，运行期保持单写入者。验收AIINPUT1、AIINPUT2、AIINPUT3
// AM-CONTRACT CHAT_RUN 输入沿原函数签名，用户execute对话可执行，自动诊断与压缩保持原权限，输出和失败沿原回执保存，不自动接收或发布。验收CHATEXEC1、CHATEXEC2、CHATEXEC3
// AM-CONTRACT ER6: 输入沿既有任务和候选绑定，只对单次诊断使用controller activity，chat有conversation沿Reviewer；校验diagnosis.recovery_options版本和动作，合法才存建议，不改变业务checkpoint。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE、ENVCHOICE、ENVRESUME、ENVAUDIT
//! Reviewer intake and user-authorized chat execution with persistent results.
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

fn attachment_ids(paths: &Value) -> Result<Vec<String>, String> {
    paths
        .as_array()
        .ok_or("附件路径须为数组")?
        .iter()
        .map(|value| {
            let path = Path::new(value.as_str().ok_or("附件路径无效")?);
            let metadata = fs::symlink_metadata(path).map_err(err)?;
            if !metadata.is_file() || metadata.len() > 10 * 1024 * 1024 {
                return Err("需求附件须为不超过 10 MiB 的普通文件".into());
            }
            let extension = path
                .extension()
                .and_then(|part| part.to_str())
                .ok_or("附件扩展名无效")?
                .to_ascii_lowercase();
            Ok(format!(
                "{}.{}",
                crate::execution_evidence::file_hash(path)?,
                extension
            ))
        })
        .collect()
}

fn validate_repeat(saved: &Value, payload: &Value) -> Result<(), String> {
    if payload
        .get("text")
        .is_some_and(|text| text != &saved["text"])
    {
        return Err("需求内容已变化，请使用新的提交编号".into());
    }
    // {id} is an explicit retry of the saved request. A new submission with
    // text but no files instead means its attachment list is empty.
    if payload.get("text").is_none()
        && payload.get("attachments").is_none()
        && payload.get("attachment_paths").is_none()
    {
        return Ok(());
    }
    let submitted: Vec<String> = if let Some(ids) = payload.get("attachments") {
        serde_json::from_value(ids.clone()).map_err(|_| "附件编号须为文本数组")?
    } else if let Some(paths) = payload.get("attachment_paths") {
        attachment_ids(paths)?
    } else {
        vec![]
    };
    let expected: Vec<String> = if let Some(ids) = saved.get("attachment_ids") {
        serde_json::from_value(ids.clone()).map_err(err)?
    } else {
        attachment_ids(&saved["attachment_paths"])?
    };
    if submitted != expected {
        return Err("需求附件已变化，请使用新的提交编号".into());
    }
    Ok(())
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
pub(crate) fn queued(run: &Path, payload: &Value) -> Result<Option<Value>, String> {
    let id = key(payload)?;
    let folder = root(run, id);
    let status = match fs::read(folder.join("status.json")) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(err)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(err(error)),
    };
    if status["status"] != "queued" {
        return Ok(None);
    }
    let request: Value =
        serde_json::from_slice(&fs::read(folder.join("request.json")).map_err(err)?)
            .map_err(err)?;
    validate_repeat(&request, payload)?;
    Ok(Some(json!({"saved":true,"status":"queued","id":id})))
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
    if folder.join("request.json").exists() {
        let saved: Value =
            serde_json::from_slice(&fs::read(folder.join("request.json")).map_err(err)?)
                .map_err(err)?;
        validate_repeat(&saved, payload)?;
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
        let identities = attachment_ids(&json!(saved))?;
        save_json(
            &folder.join("request.json"),
            &json!({"id":id,"text":text,"attachment_paths":saved,"attachment_ids":identities,"created_at":now()}),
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
    save_json(&folder.join("status.json"),&json!({"id":request["id"],"original_text":request["text"],"created_at":request["created_at"],"updated_at":now(),"status":state,"error":error,"summary":report.and_then(|r|r["summary"].as_str()),"requirements":report.and_then(|r|r["requests"].as_array()).map(|rows|rows.iter().filter(|row|row.is_string()).collect::<Vec<_>>()),"evidence":report.and_then(|r|r["evidence"].as_array())})).map_err(err)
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
    Ok(())
}

pub(crate) struct Outcome {
    folder: PathBuf,
    request: Value,
    report: Option<Value>,
    error: Option<String>,
}

impl Outcome {
    pub(crate) fn publish(self) -> Result<(), String> {
        let (status, error) = match self.error.as_deref() {
            Some(error) => ("failed", error),
            None if self.request.get("diagnosis").is_some() => ("ready", ""),
            None => ("queued", ""),
        };
        save_status(
            &self.folder,
            &self.request,
            status,
            error,
            self.report.as_ref(),
        )
    }
}

/// The caller holds request.lock and owns cancellation for this analysis only.
pub(crate) fn execute(run: &Path, id: &str, control: &AtomicU8) -> Result<Outcome, String> {
    let folder = root(run, id);
    execute_request(run, folder, control)
}

pub(crate) fn execute_diagnosis(run: &Path, folder: PathBuf, control: &AtomicU8) -> Result<Outcome, String> {
    execute_request(run, folder, control)
}

fn execute_request(run: &Path, folder: PathBuf, control: &AtomicU8) -> Result<Outcome, String> {
    let request: Value =
        serde_json::from_slice(&fs::read(folder.join("request.json")).map_err(err)?)
            .map_err(err)?;
    let diagnosis = request.get("diagnosis");
    let chat_execution = request["execution_mode"] == "execute"
        && diagnosis.is_some_and(|value| value["conversation"].is_object());
    let mut saved_report = None;
    let result = (|| {
        if diagnosis.is_none() && folder.join("accepted-report.json").exists() {
            let report: Value = serde_json::from_slice(
                &fs::read(folder.join("accepted-report.json")).map_err(err)?,
            )
            .map_err(err)?;
            saved_report = Some(report);
            return enqueue(run, &folder, &request, saved_report.as_ref().unwrap());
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
        if diagnosis.is_some_and(|value| value["conversation"].is_object()) {
            let options = &request["execution_options"];
            if let Some(model) = options["model"].as_str().filter(|value| !value.is_empty()) {
                state.config.reviewer.model = model.into();
            }
            if let Some(effort) = options["reasoning_effort"].as_str().filter(|value| !value.is_empty()) {
                state.config.reviewer.reasoning_effort = effort.into();
            }
        }
        let repository_id = if chat_execution { state.active_repository.clone() } else { "main".into() };
        let source = state.repository(&repository_id)?;
        let commit = git(&source.source_root, &["rev-parse", &source.task_branch])?;
        let snapshot = if chat_execution { state.workspace.clone() } else { folder.join("checkout") };
        if !chat_execution {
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
        }
        let attempt = ledger(Some(&run.join("input-review-ledger.json")))?.calls;
        let execution = folder.join(format!("attempt-{attempt}"));
        fs::create_dir_all(&execution).map_err(err)?;
        let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
        let settings_path = run.parent().and_then(Path::parent).ok_or("任务设置目录无效")?.join("agent-settings.json");
        let analysis = if let Some(failure) = diagnosis {
            json!({"diagnosis":failure,"settings_path":settings_path,"execution_mode":request["execution_mode"]})
        } else {
            json!({"original_text":request["text"],"current_requirements":state.config.requirement,"queued_requirements":state.requirement_queue,"accepted_deliveries":state.deliveries,"settings_path":settings_path})
        };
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
        state.active_repository = repository_id.clone();
        state.repository_workspaces = BTreeMap::from([(
            repository_id,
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
        if diagnosis.is_some() {
            state.invalid_report = None;
            state.invalid_report_phase = None;
            state.last_error.clear();
            checkpoint.receipts.retain(|key, _| key == "/input/queue-analysis");
        }
        let started = Instant::now();
        let mut preview = crate::chat_output::Preview::default();
        let mut preview_error = None;
        let response = invoke(&execution, &mut state, &checkpoint, control, &mut |stream, bytes| {
            if stream == "stdout" && diagnosis.is_some_and(|value| value["conversation"].is_object()) {
                let text = preview.feed(bytes);
                let mut snapshot = json!({"activities":preview.activities(false)});
                if let Some(text) = text { snapshot["text"] = json!(text); }
                let path = folder.join("live-output.json");
                if snapshot.get("text").is_none() {
                    if let Ok(bytes) = fs::read(&path) {
                        if let Ok(previous) = serde_json::from_slice::<Value>(&bytes) { snapshot["text"] = previous["text"].clone(); }
                    }
                }
                if let Err(error) = save_json(&path, &snapshot) { preview_error = Some(format!("无法保存对话实时输出：{error}")); }
            }
        });
        if diagnosis.is_some_and(|value| value["conversation"].is_object()) {
            let path = folder.join("live-output.json");
            let mut snapshot = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()).unwrap_or(json!({}));
            snapshot["activities"] = json!(preview.activities(true));
            if let Err(error) = save_json(&path, &snapshot) { preview_error = Some(format!("无法保存对话实时输出：{error}")); }
        }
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
        if !chat_execution {
            let _ = git(
                &source.source_root,
                &[
                    "worktree",
                    "remove",
                    "--force",
                    snapshot.to_str().ok_or("快照路径无效")?,
                ],
            );
        }
        cleanup?;
        if let Some(error) = preview_error { return Err(error); }
        let report = response?;
        saved_report = Some(report.clone());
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
        .map_err(|error| {
            if diagnosis.is_some_and(|value| value["conversation"].is_object()) && error == crate::protocol::ProtocolError::BindingMismatch {
                format!("对话报告绑定不匹配：task_id、candidate_id 应沿本轮 report_template 为空字符串，input_revision 应为 {}。请重试并按本轮模板修正，故障证据中的派单绑定仅供分析。原始错误：{error}", state.binding.input_revision)
            } else { err(error) }
        })?;
        if control.load(Ordering::Acquire) != 0 {
            return Err(if diagnosis.is_some() { "诊断已取消，原始记录已保留" } else { "需求分析已取消，原文已保留" }.into());
        }
        // Validate before caching: a malformed report must be re-analysed, not replayed.
        if report["action"] != "dispatch" || report["requests"].as_array().is_none_or(Vec::is_empty)
        {
            return Err(report["wait_condition"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("Reviewer 尚未形成可执行需求，请查看分析结论")
                .into());
        }
        if diagnosis.is_some() {
            let options = super::monitor_diagnosis::recovery_options(&report)?;
            if diagnosis.is_some_and(|value| value.get("conversation").is_none()) && options["options"].as_array().is_none_or(Vec::is_empty) {
                return Err("Referee 尚未提供结构化恢复选项，请重新生成建议".into());
            }
            if report["requests"].as_array().is_none_or(|rows| rows.is_empty() || rows.iter().any(|row| row.as_str().is_none_or(|text| text.trim().is_empty())))
                || [&report["plan"], &report["modules"]].iter().any(|value| value.as_array().is_some_and(|rows| !rows.is_empty()))
            {
                return Err("Reviewer 未返回有效的只读诊断和修正步骤".into());
            }
            return save_json(&folder.join("accepted-report.json"), &report).map_err(err);
        }
        save_json(&folder.join("accepted-report.json"), &report).map_err(err)?;
        enqueue(run, &folder, &request, &report)
    })();
    Ok(Outcome {
        folder,
        request,
        report: saved_report,
        error: result.err(),
    })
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
