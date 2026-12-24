// AM-CONTRACT FLOW-14: 在当前版本和允许阶段受理人工重规划；旧代码任务声明结构化合同必需，由 Reviewer 实际规划与检查，保留原接收、候选及预算。验收 FLOW3、CI2。
// AM-CONTRACT FLOW-15: 人工格式修正只回原角色与候选。 验收 FLOW3。
// AM-CONTRACT REC1: 仅已停止且绑定当前版本、明确耗尽的spec_check提供恢复；原revision校验后保存一次性重规划授权，旧失败归档且不改passed或预算。 验收：FIX3
// AM-CONTRACT H10: 输入工作流和只读检查点，返回既有恢复入口 revision 或 None；保留当前规划及规格恢复规则；已停止 Execute/Arbitrate 仅在完整绑定一致、当前真实派单明确耗尽、升级记录输入/阶段/派单匹配且原因非空时提供重规划；不写状态，不重置次数或预算，沿原审计事务恢复规划。验收 RECOVER2
// AM-CONTRACT P3: correct在代码拆解报告落盘前校验开发阶段计划；失败不写事务或变更状态，合法修正保留绑定、阶段、失败及预算，不自动重规划或接收。验收REC1
//! User-requested correction of a captured report, with optimistic binding and an audit record.
use super::*;
pub(super) const OPERATOR_REPLAN: &str = "/recovery/operator-replan";
pub(super) const SPEC_REPLAN: &str = "/recovery/spec-replan";

// RP-CAPTURE: preserve the rejected report and its origin without changing failure history or budgets.
pub(super) fn capture_invalid(state: &mut WorkflowState, phase: RunPhase, report: Value) {
    state.invalid_report = Some(report);
    state.invalid_report_phase = Some(phase);
    state.pending = None;
    state.pending_phase = None;
}

pub(super) fn spec_fingerprint(proposal: &Value) -> String {
    let mut fields = vec![&proposal["spec"], &proposal["acceptance_tests"], &proposal["execution_configuration"]];
    if let Some(interfaces) = proposal.get("shared_interfaces") {
        fields.push(interfaces);
    }
    crate::execution_evidence::digest(json!(fields).to_string().as_bytes())
}

pub(super) fn replan_revision(state: &WorkflowState, checkpoint: &RunCheckpoint) -> Option<String> {
    let exhausted_assignment = matches!(checkpoint.phase, RunPhase::Execute | RunPhase::Arbitrate)
        && checkpoint.binding == state.binding
        && managed_limits::attempt_limit(checkpoint).is_some()
        && checkpoint.next_pending().is_some_and(|task| {
            checkpoint.receipts.get("/managed/escalated").is_some_and(|row| {
                row["input_revision"] == state.binding.input_revision
                    && row["phase"] == json!(checkpoint.phase)
                    && row["task_id"] == task.id
                    && row["reason"].as_str().is_some_and(|reason| !reason.trim().is_empty())
            })
        });
    let human_escalation = checkpoint.phase == RunPhase::Waiting
        && checkpoint.binding == state.binding
        && managed_limits::reason(checkpoint).is_some()
        && checkpoint.receipts.get("/recovery/human-source").is_some_and(|source| {
            source["binding"] == json!(state.binding) && source["report"]["action"] == "escalate"
        });
    let in_recovery = human_escalation || checkpoint.phase == RunPhase::Recover
        || checkpoint.phase == RunPhase::Waiting
            && checkpoint
                .receipts
                .get("/recovery/wait-source")
                .is_some_and(|source| {
                    source["phase"] == "recover"
                        && source["report"]["input_revision"] == state.binding.input_revision
                        && source["report"]["candidate_id"] == state.binding.candidate_id
                });
    let blocked_plan = matches!(
        checkpoint.phase,
        RunPhase::Plan | RunPhase::PlanAssignments | RunPhase::Coverage
    ) && phase_progress::awaiting_revised_plan(checkpoint)
        && (managed_limits::reason(checkpoint).is_some()
            || checkpoint.receipts.get(phase_progress::RECEIPT)
                .is_some_and(|progress| progress["blocked"].is_string()));
    let development_blocked = checkpoint.receipts.get("/development/blocked")
        .is_some_and(|row|row["binding"] == json!(state.binding));
    let blocked_spec = checkpoint.phase == RunPhase::SpecCheck
        && checkpoint.receipts.get(crate::workflow_contract::PROPOSAL).is_some_and(|proposal| proposal["spec"].is_array())
        && checkpoint.receipts.get(crate::workflow_contract::SPEC_CHECK).is_some_and(|receipt| {
            receipt["input_revision"] == state.binding.input_revision && receipt["passed"] == false
                && receipt["attempts"].as_u64().is_some_and(|attempts| attempts >= 3)
                && receipt["tree"].as_str().is_some_and(|tree| tree==state.binding.candidate_id
                    || state.binding.candidate_id==format!("{}:{tree}",state.active_repository))
        })
        && !checkpoint.receipts.get(SPEC_REPLAN).is_some_and(|receipt|receipt["binding"] == json!(state.binding));
    ((in_recovery || blocked_plan || development_blocked || blocked_spec || exhausted_assignment) && state.active_since.is_none())
        .then(|| revision(state, checkpoint.phase, &json!({"error":state.last_error,
            "baseline":checkpoint.receipts.get(crate::workflow_contract::SPEC_CHECK),
            "proposal":checkpoint.receipts.get(crate::workflow_contract::PROPOSAL)})))
}

pub(super) fn replan(
    directory: &Path,
    state: &mut WorkflowState,
    payload: &Value,
) -> Result<Value, String> {
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    let request = payload["request"]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty() && text.len() <= 16_384)
        .ok_or("请填写具体的规划修正要求，最多 16 KiB")?;
    let revision = replan_revision(state, &checkpoint).ok_or("当前任务没有可重新规划的仲裁阻塞")?;
    if payload["revision"] != revision {
        return Err("任务现场已变化，请刷新后重新核对规划修正要求".into());
    }
    if checkpoint
        .receipts
        .get(OPERATOR_REPLAN)
        .is_some_and(|previous| {
            previous["binding"] == json!(state.binding) && previous["request"] == request
        })
    {
        return Err("同一候选已尝试该规划修正要求，请补充新的可执行条件".into());
    }
    let audit = json!({
        "operator":"user","operation":"replan","binding":state.binding,"call":state.calls,
        "stage":checkpoint.phase,"failed_stage":state.failed_stage,"reason":state.last_error,
        "original":state.pending.as_ref().or(state.invalid_report.as_ref()),
        "request":request,"at":now()
    });
    if checkpoint.phase == RunPhase::SpecCheck {
        let proposal = &checkpoint.receipts[crate::workflow_contract::PROPOSAL];
        checkpoint.receipts.insert(SPEC_REPLAN.into(), json!({
            "binding":state.binding,"revision":revision,
            "original_proposal_digest":spec_fingerprint(proposal),
            "original_baseline":checkpoint.receipts.get(crate::workflow_contract::SPEC_CHECK)
        }));
    }
    checkpoint.receipts.insert(
        OPERATOR_REPLAN.into(),
        json!({
            "binding":state.binding,"request":request,"reason":state.last_error,"at":audit["at"]
        }),
    );
    checkpoint.phase = crate::workflow_routes::transition(
        checkpoint.phase, "Human", "replan-recovery", RunPhase::Plan,
    )?;
    if state.config.task_type == "code" {
        checkpoint.receipts.insert(crate::workflow_contract::REQUIRED.into(), json!(true));
    }
    checkpoint.receipts.remove("/development/blocked");
    managed_limits::clear_escalation(&mut checkpoint);
    phase_progress::begin_operator_replan(&mut checkpoint);
    state.pending = None;
    state.pending_phase = None;
    state.invalid_report = None;
    state.invalid_report_phase = None;
    state.report_repairs = 0;
    state.last_error.clear();
    let name = format!("{}-{revision}-replan.json", state.calls);
    commit(directory, state, &checkpoint, audit, &name)?;
    Ok(
        json!({"saved":true,"phase":"plan","audit":format!("report-corrections/{name}"),"calls":state.calls}),
    )
}

// RP-SELECT: bind pending/rejected reports to their own phase; legacy reports use the checkpoint, never failed_stage.
fn selected(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
) -> Result<Option<(RunPhase, Value)>, String> {
    let selected = state.pending.as_ref().map(|report| (state.pending_phase, report))
        .or_else(|| state.invalid_report.as_ref().map(|report| (state.invalid_report_phase, report)));
    let Some((origin, report)) = selected else { return Ok(None); };
    let mut phase = origin.unwrap_or(checkpoint.phase);
    if phase == RunPhase::Waiting {
        let wait = crate::native_wait::status(directory)?;
        if wait["binding"] == json!(state.binding) {
            phase = serde_json::from_value(wait["resume_phase"].clone())
                .map_err(|_| "等待记录缺少原报告阶段")?;
        } else { return Err("等待记录与报告版本不一致，无法确认原报告阶段".into()); }
    }
    Ok(Some((phase, report.clone())))
}
fn revision(state: &WorkflowState, phase: RunPhase, report: &Value) -> String {
    crate::execution_evidence::digest(
        json!({"binding":state.binding,"calls":state.calls,"phase":phase,"report":report})
            .to_string()
            .as_bytes(),
    )
}
// AM-CONTRACT UI-FIX: 读出同一检查点的原始报告和规范模板，沿原修正事务提交。
pub(super) fn draft(directory: &Path, state: &WorkflowState) -> Result<Value, String> {
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    let Some((phase, report)) = selected(directory, state, &checkpoint)? else {
        return Ok(json!({"available":false,"reason":"没有待修正的角色报告"}));
    };
    let template = turn::template(phase, state, &checkpoint);
    Ok(json!({"available":true,"stage":phase,"revision":revision(state,phase,&report),
        "report":report,"template":template,"binding":state.binding,"call":state.calls,
        "error":state.last_error}))
}
pub(super) fn correct(
    directory: &Path,
    state: &mut WorkflowState,
    payload: &Value,
) -> Result<Value, String> {
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    let (phase, original) =
        selected(directory, state, &checkpoint)?.ok_or("没有待修正的角色报告")?;
    crate::workflow_routes::transition(checkpoint.phase, "Human", "retry-report", phase)?;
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
    let stage = match phase {
        RunPhase::Plan => crate::protocol::ProtocolStage::Plan,
        RunPhase::PlanAssignments => crate::protocol::ProtocolStage::PlanAssignments,
        RunPhase::Coverage => crate::protocol::ProtocolStage::Coverage,
        RunPhase::Execute => crate::protocol::ProtocolStage::Execute,
        RunPhase::Review => crate::protocol::ProtocolStage::Review,
        RunPhase::Recover => crate::protocol::ProtocolStage::Recover,
        RunPhase::Rebuttal => crate::protocol::ProtocolStage::Rebuttal,
        RunPhase::Arbitrate => crate::protocol::ProtocolStage::Arbitrate,
        _ => return Err("当前报告阶段不能手动修正，请保留现场核对恢复阶段".into()),
    };
    let expected = turn::template(phase, state, &checkpoint);
    let parsed = crate::protocol::parse_report(
        &raw,
        stage,
        crate::protocol::ExpectedBindings {
            task_id: expected["task_id"].as_str().unwrap(),
            candidate_id: expected["candidate_id"].as_str().unwrap(),
            input_revision: &state.binding.input_revision,
        },
    )
    .map_err(|e| format!("修正报告未通过结构或版本校验：{e}"))?;
    if phase == RunPhase::PlanAssignments && canonical["action"] == "submit_detail" {
        super::worker_design::store(&mut checkpoint.clone(), &canonical)
            .map_err(|error| format!("修正报告未通过逐条详设校验：{error}"))?;
    }
    if phase == RunPhase::Coverage && super::worker_design::pending(&checkpoint).is_some() {
        super::worker_design::review(&mut checkpoint.clone(), &canonical)
            .map_err(|error| format!("修正报告未通过逐条详设审核校验：{error}"))?;
    }
    if state.config.task_type == "code" && phase == RunPhase::PlanAssignments && canonical["action"] == "dispatch" {
        // Validate the same frozen details used during routing before saving the audit.
        if state.config.development_kind != Some(DevelopmentKind::Bugfix) {
            validate_plan_design(&canonical).map_err(|error| format!("修正报告未通过总体设计校验：{error}"))?;
        }
        repositories::validate_plan(state, &canonical)?;
        super::worker_design::assemble(&checkpoint, &mut canonical.clone())
            .map_err(|error| format!("修正报告未通过冻结详设校验：{error}"))?;
        crate::development_sequence::validate_plan(&checkpoint, canonical["plan"].as_array().map(Vec::as_slice).unwrap_or(&[]))
            .map_err(|error| format!("修正报告未通过开发阶段校验：{error}"))?;
        let catalog = acceptance::catalog(&state.config);
        let modules = acceptance::module_criteria(&catalog);
        let modules: BTreeMap<_, Vec<_>> = modules.iter().map(|(id,values)| (id.as_str(),values.iter().map(String::as_str).collect())).collect();
        let accepted: BTreeMap<_, Vec<_>> = checkpoint.tasks.iter().filter(|task|checkpoint.accepted.contains(&task.id))
            .map(|task|(task.id.as_str(),task.contract.get("criterion_ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect())).collect();
        let requirements = acceptance::requirement_criteria(&catalog);
        let owners: BTreeMap<_, Vec<_>> = checkpoint.tasks.iter()
            .filter(|task| !canonical["retired_task_ids"].as_array().is_some_and(|ids| ids.iter().any(|id| id == &task.id)))
            .map(|task| (task.id.as_str(), task.contract.get("test_files").and_then(Value::as_array)
                .into_iter().flatten().filter_map(Value::as_str).collect())).collect();
        let repositories = checkpoint.tasks.iter().map(|task| (task.id.as_str(),
            task.contract.get("repository").and_then(Value::as_str).unwrap_or("main"))).collect();
        crate::planning::validate_plan_with_repository_test_ownership(&parsed, &crate::planning::PlanContext {
            accepted: &accepted.iter().map(|(&id,values)|(id,values.as_slice())).collect(),
            modules: &modules.iter().map(|(&id,values)|(id,values.as_slice())).collect(),
            requirement_criteria: &requirements.iter().map(String::as_str).collect::<Vec<_>>(), expected_first: None,
        }, &owners.iter().map(|(&id, files)| (id, files.as_slice())).collect(), &repositories)
            .map_err(|error| format!("修正报告未通过派单校验：{error}"))?;
    }
    let at = now();
    let audit = json!({"at":at,"operator":"user","binding":state.binding,"call":state.calls,"stage":phase,"revision":current,"original":original,"replacement":report,
        "previous_error":state.last_error,"previous_phase_progress":checkpoint.receipts.get(phase_progress::RECEIPT)});
    if state.config.task_type == "code" && phase == RunPhase::PlanAssignments && canonical["action"] == "dispatch"
        && phase_progress::awaiting_revised_plan(&checkpoint) {
        checkpoint.receipts.get_mut(phase_progress::RECEIPT).unwrap()["blocked"] = Value::Null;
    }
    state.pending = Some(report.clone());
    state.pending_phase = Some(phase);
    state.invalid_report = None;
    state.invalid_report_phase = None;
    state.report_repairs = 0;
    state.last_error.clear();
    checkpoint.phase = phase;
    // Only an explicit, validated operator correction may release this stop.
    // Attempt and arbitration counters remain in the checkpoint.
    managed_limits::clear_escalation(&mut checkpoint);
    let name = format!("{}-{current}.json", state.calls);
    commit(directory, state, &checkpoint, audit, &name)?;
    Ok(
        json!({"saved":true,"at":at,"audit":format!("report-corrections/{name}"),"calls":state.calls}),
    )
}

fn commit(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    audit: Value,
    name: &str,
) -> Result<(), String> {
    save_json(
        &directory.join("report-update.json"),
        &json!({"workflow":state,"checkpoint":checkpoint,"audit":audit,"name":name}),
    )
    .map_err(err)?;
    recover(directory)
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
