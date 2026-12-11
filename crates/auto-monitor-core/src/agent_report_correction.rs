//! User-requested correction of a captured report, with optimistic binding and an audit record.
use super::*;
fn selected(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
) -> Result<Option<(RunPhase, Value)>, String> {
    let mut phase = state
        .pending_phase
        .or_else(|| {
            (checkpoint.phase == RunPhase::Recover && state.last_error == REPEATED_RECOVERY)
                .then_some(RunPhase::Recover)
        })
        .or(state.failed_stage)
        .unwrap_or(checkpoint.phase);
    if phase == RunPhase::Waiting {
        let wait = crate::native_wait::status(directory)?;
        if wait["binding"] == json!(state.binding) {
            phase = serde_json::from_value(wait["resume_phase"].clone())
                .map_err(|_| "等待记录缺少原报告阶段")?;
        }
    }
    Ok(state
        .pending
        .as_ref()
        .or(state.invalid_report.as_ref())
        .map(|report| (phase, report.clone())))
}
fn revision(state: &WorkflowState, phase: RunPhase, report: &Value) -> String {
    crate::execution_evidence::digest(
        json!({"binding":state.binding,"calls":state.calls,"phase":phase,"report":report})
            .to_string()
            .as_bytes(),
    )
}
pub(super) fn draft(directory: &Path, state: &WorkflowState) -> Result<Value, String> {
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    let Some((phase, report)) = selected(directory, state, &checkpoint)? else {
        return Ok(json!({"available":false,"reason":"没有待修正的角色报告"}));
    };
    Ok(
        json!({"available":true,"stage":phase,"revision":revision(state,phase,&report),"report":report,"binding":state.binding,"call":state.calls,"error":state.last_error}),
    )
}
pub(super) fn correct(
    directory: &Path,
    state: &mut WorkflowState,
    payload: &Value,
) -> Result<Value, String> {
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    let (phase, original) =
        selected(directory, state, &checkpoint)?.ok_or("没有待修正的角色报告")?;
    let current = revision(state, phase, &original);
    if payload
        .get("revision")
        .is_some_and(|v| v.as_str() != Some(current.as_str()))
    {
        return Err("报告已变化，请重新读取后再保存；当前编辑内容仍可保留".into());
    }
    let report = payload
        .get("report")
        .filter(|v| v.is_object())
        .ok_or("须提供 JSON 对象形式的角色报告")?;
    let canonical = turn::canonical_report(phase, state, &checkpoint, report);
    let raw = canonical.to_string();
    if raw.len() > 2 * 1024 * 1024 {
        return Err("修正报告超过 2 MiB".into());
    }
    let stage = match phase {
        RunPhase::Plan | RunPhase::PlanAssignments => crate::protocol::ProtocolStage::Plan,
        RunPhase::Coverage => crate::protocol::ProtocolStage::Coverage,
        RunPhase::Execute => crate::protocol::ProtocolStage::Execute,
        RunPhase::Review => crate::protocol::ProtocolStage::Review,
        RunPhase::Recover => crate::protocol::ProtocolStage::Recover,
        RunPhase::Rebuttal => crate::protocol::ProtocolStage::Rebuttal,
        RunPhase::Arbitrate => crate::protocol::ProtocolStage::Arbitrate,
        _ => return Err("当前报告阶段不能手动修正，请保留现场核对恢复阶段".into()),
    };
    let expected = turn::template(phase, state, &checkpoint);
    crate::protocol::parse_report(
        &raw,
        stage,
        crate::protocol::ExpectedBindings {
            task_id: expected["task_id"].as_str().unwrap(),
            candidate_id: expected["candidate_id"].as_str().unwrap(),
            input_revision: &state.binding.input_revision,
        },
    )
    .map_err(|e| format!("修正报告未通过结构或版本校验：{e}"))?;
    let at = now();
    let audit = json!({"at":at,"operator":"user","binding":state.binding,"call":state.calls,"stage":phase,"revision":current,"original":original,"replacement":report});
    state.pending = Some(report.clone());
    state.pending_phase = Some(phase);
    state.invalid_report = None;
    state.report_repairs = 0;
    state.last_error.clear();
    checkpoint.phase = phase;
    let name = format!("{}-{current}.json", state.calls);
    save_json(
        &directory.join("report-update.json"),
        &json!({"workflow":state,"checkpoint":checkpoint,"audit":audit,"name":name}),
    )
    .map_err(err)?;
    recover(directory)?;
    Ok(
        json!({"saved":true,"at":at,"audit":format!("report-corrections/{name}"),"calls":state.calls}),
    )
}
pub(super) fn recover(directory: &Path) -> Result<(), String> {
    let path = directory.join("report-update.json");
    if !path.exists() {
        return Ok(());
    }
    let transaction: Value = serde_json::from_slice(&fs::read(&path).map_err(err)?).map_err(err)?;
    let mut state: WorkflowState =
        serde_json::from_value(transaction["workflow"].clone()).map_err(err)?;
    let checkpoint: RunCheckpoint =
        serde_json::from_value(transaction["checkpoint"].clone()).map_err(err)?;
    if checkpoint.binding != state.binding {
        return Err("报告修正事务的版本不一致".into());
    }
    let name = transaction["name"]
        .as_str()
        .filter(|s| !s.contains(['/', '\\']) && !s.starts_with('.'))
        .ok_or("报告修正记录名称无效")?;
    let root = directory.join("report-corrections");
    fs::create_dir_all(&root).map_err(err)?;
    save_json(&root.join(name), &transaction["audit"]).map_err(err)?;
    save_run(&state.checkpoint_directory, &checkpoint).map_err(err)?;
    persist(directory, &mut state)?;
    fs::remove_file(path).map_err(err)
}
