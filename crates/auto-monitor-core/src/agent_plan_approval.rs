// AM-CONTRACT FLOW-13: 当前确认只允许由人操作并匹配保存的审批版本。 验收 FLOW3。
//! The operator authorizes an exact requirement and assignment revision.
use super::*;
use std::collections::BTreeSet;

pub(crate) const REQUIRED: &str = "/approval/required";
const APPROVED: &str = "/approval/plan";
const SIGNOFF: &str = "/approval/module";
const RESUME: &str = "/approval/resume";

fn approved_plan(checkpoint: &RunCheckpoint) -> &Value {
    checkpoint.receipts.get(APPROVED).unwrap_or(&Value::Null)
}

fn snapshot(state: &WorkflowState, checkpoint: &RunCheckpoint) -> Value {
    let contract = crate::workflow_contract::context_for_approval(checkpoint);
    let mut value = json!({
        "input_revision":state.binding.input_revision,"requirement":state.config.requirement,
        "attachments":state.config.attachments,"catalog":acceptance::catalog(&state.config),
        "tasks":checkpoint.tasks,"contract":contract,"checks":state.config.checks,
        "coverage_collectors":state.config.coverage_collectors,
        "protected_paths":state.config.protected_paths,"execution_inputs":state.config.execution_inputs,
        "build_environment_digest":version(&json!(state.config.build_environment)),
        "auto_merge":state.config.auto_merge,"repositories":state.config.repositories,
        "source":state.repository_workspaces.iter().map(|(id,repo)|(id,&repo.source_branch)).collect::<BTreeMap<_,_>>(),
        "manual_module_acceptance":if state.config.task_type == "code" {&[][..]} else {&state.config.manual_module_acceptance[..]}
    });
    if !state.project_policies.is_empty() {
        value["project_policies"] = json!(state.project_policies);
    }
    if state.config.task_type == "design" {
        value["design_brief"] = json!(state.config.design_brief);
        value["design_project_review"] = checkpoint.receipts.get(design::PROJECT_REVIEW)
            .cloned().unwrap_or(Value::Null);
    }
    value
}

fn version(value: &Value) -> String {
    crate::execution_evidence::digest(value.to_string().as_bytes())
}

fn plan_status(state: &WorkflowState, checkpoint: &RunCheckpoint) -> Value {
    let previous = approved_plan(checkpoint);
    if let Some(reason) = managed_limits::reason(checkpoint) {
        return json!({"status":"escalated","reason":reason,"revision":previous["revision"],"plan":previous["plan"]});
    }
    if checkpoint.phase == RunPhase::Execute {
        let candidate = snapshot(state, checkpoint);
        let revision = version(&candidate);
        if previous["revision"].as_str() != Some(&revision) {
            return json!({
                "status":if state.config.task_type == "code" {"planning"} else {"plan_pending"},"revision":revision,
                "change":previous.is_object(),"plan":candidate,"previous":previous.get("plan")
            });
        }
    }
    if let Some(signoff) = checkpoint.receipts.get(SIGNOFF).filter(|row| {
        state.config.task_type != "code" && row["binding"] == json!(state.binding)
            && row["approved_at"].is_null()
            && checkpoint.phase == RunPhase::Review
            && state.pending.is_some()
    }) {
        return json!({"status":"module_pending","signoff":signoff,"revision":signoff["revision"]});
    }
    if previous.is_object() {
        json!({"status":"approved","revision":previous["revision"],"plan":previous["plan"],"approved_at":previous["approved_at"],"source":previous["source"]})
    } else {
        json!({"status":"planning"})
    }
}

pub(super) fn status(state: &WorkflowState, checkpoint: &RunCheckpoint, detail: bool) -> Value {
    if !state.config.managed_plan {
        return Value::Null;
    }
    let mut status = plan_status(state, checkpoint);
    if !detail {
        let row = status.as_object_mut().unwrap();
        row.remove("plan");
        row.remove("previous");
        row.remove("signoff");
    }
    status
}

pub(super) fn pending(state: &WorkflowState, checkpoint: &RunCheckpoint) -> bool {
    state.config.managed_plan && status(state, checkpoint, false)["status"] == "plan_pending"
}

// AM-CONTRACT AUTO-01: 仅在待派发代码阶段保存已审核的方案，重复执行保留原记录。
pub(super) fn freeze_automatic_plan(state: &WorkflowState, checkpoint: &mut RunCheckpoint) -> bool {
    if state.config.task_type != "code" || !state.config.managed_plan || checkpoint.phase != RunPhase::Execute {
        return false;
    }
    let plan = snapshot(state, checkpoint);
    let revision = version(&plan);
    let previous = approved_plan(checkpoint);
    if previous["revision"] == revision {
        return false;
    }
    let record = json!({"revision":revision,"plan":plan,"approved_at":now(),"source":"reviewer"});
    checkpoint.receipts.insert(format!("{APPROVED}/{revision}"), record.clone());
    checkpoint.receipts.insert(APPROVED.into(), record);
    true
}

pub(super) fn approve(
    state: &WorkflowState,
    checkpoint: &mut RunCheckpoint,
    action: &str,
    payload: &Value,
) -> Result<Value, String> {
    if !state.config.managed_plan || state.config.task_type == "code" {
        return Err("当前任务未启用方案确认".into());
    }
    if payload
        .get("resume")
        .is_some_and(|value| !value.is_boolean())
    {
        return Err("确认后继续须为布尔值".into());
    }
    let current = status(state, checkpoint, true);
    let expected = if action == "approve-plan" {
        "plan_pending"
    } else {
        "module_pending"
    };
    if current["status"] != expected || current["revision"] != payload["revision"] {
        return Err("待确认内容已变化，请刷新后核对当前版本".into());
    }
    crate::workflow_routes::transition(checkpoint.phase, "Human", action, checkpoint.phase)?;
    let revision = current["revision"].as_str().ok_or("缺少确认版本")?;
    let at = now();
    if action == "approve-plan" {
        let record = json!({"revision":revision,"approved_at":at,"plan":current["plan"]});
        checkpoint
            .receipts
            .insert(format!("{APPROVED}/{revision}"), record.clone());
        checkpoint.receipts.insert(APPROVED.into(), record);
    } else {
        if state.config.task_type == "design" && current["signoff"]["module_id"] == design::CONCEPT {
            let options = current["signoff"]["design"]["options"].as_array().ok_or("缺少已验收的设计方案")?;
            let choice = payload["design_option"].as_str().ok_or("请先选择设计方案")?;
            if !options.iter().any(|option| option == choice) {
                return Err("所选方案不在已独立验收的备选图纸中".into());
            }
            checkpoint.receipts.insert(design::SELECTION.into(), json!({
                "option":choice,"revision":revision,"binding":state.binding,"approved_at":at,
            }));
        }
        checkpoint
            .receipts
            .get_mut(SIGNOFF)
            .ok_or("缺少模块验收记录")?["approved_at"] = json!(at);
    }
    if payload["resume"] == true {
        checkpoint.receipts.insert(
            RESUME.into(),
            json!({"input_revision":state.binding.input_revision}),
        );
    }
    Ok(
        json!({"approved":true,"revision":revision,"approved_at":at,"resume_requested":payload["resume"] == true}),
    )
}

pub(crate) fn resume_requested(directory: &Path) -> Result<bool, String> {
    let state = read(directory)?;
    if !state.config.managed_plan {
        return Ok(false);
    }
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    Ok(checkpoint
        .receipts
        .get(RESUME)
        .is_some_and(|intent| intent["input_revision"] == state.binding.input_revision))
}

pub(super) fn consume_resume_request(checkpoint: &mut RunCheckpoint) {
    checkpoint.receipts.remove(RESUME);
}

/// Bind manual signoff to the exact candidate and independent Reviewer report.
pub(super) fn requires_signoff(
    state: &WorkflowState,
    checkpoint: &mut RunCheckpoint,
    report: &Value,
    tree: &str,
) -> bool {
    if !state.config.managed_plan || state.config.task_type == "code" {
        return false;
    }
    let Some(task) = checkpoint.next_pending() else {
        return false;
    };
    let scope = task.contract.get("delivery_scope").and_then(Value::as_str);
    let mut module = task.contract.get("module_id").and_then(Value::as_str);
    if design::uses_milestone_review(checkpoint) {
        match (scope, module) {
            (Some("requirement"), _) => module = Some(design::DELIVERY),
            (Some("module"), Some(design::CONCEPT)) => {}
            _ => return false,
        }
    } else if scope != Some("module") || !module.is_some_and(|id| {
            state
                .config
                .manual_module_acceptance
                .iter()
                .any(|m| m == id)
        })
    {
        return false;
    }
    let plan_revision = approved_plan(checkpoint)["revision"].clone();
    let payload = json!({"binding":state.binding,"plan_revision":plan_revision,
        "module_id":module,"task_id":task.id,"tree":tree,"review":report,
        "execution_results":checkpoint.receipts.get(&task.id).map(|receipt|&receipt["execution_results"])});
    let revision = version(&payload);
    if let Some(saved) = checkpoint
        .receipts
        .get(SIGNOFF)
        .filter(|entry| entry["revision"] == revision)
    {
        return saved["approved_at"].is_null();
    }
    let mut entry = payload;
    if state.config.task_type == "design" {
        if let Some(evidence) = checkpoint.receipts
            .get(crate::workflow_contract::GATE)
            .filter(|gate| gate["tree"] == tree && gate["passed"] == true)
            .and_then(|gate| gate["checks"].as_array())
            .and_then(|checks| checks.iter().find(|check| check["check_id"] == design::CHECK))
        {
            entry["design"] = evidence["design"].clone();
        }
    }
    entry["revision"] = json!(revision);
    checkpoint.receipts.insert(SIGNOFF.into(), entry);
    true
}

/// A single, contiguous block per module, with a read-only acceptance
/// milestone at its end and a separate final integration check.
pub(crate) fn validate_order(checkpoint: &RunCheckpoint) -> Result<(), String> {
    if !checkpoint.receipts.contains_key(REQUIRED) {
        return Ok(());
    }
    let pending: Vec<_> = checkpoint
        .tasks
        .iter()
        .filter(|task| !checkpoint.accepted.contains(&task.id))
        .collect();
    let Some((last, module_tasks)) = pending.split_last() else {
        return Err("方案缺少最终逐条需求验收派单".into());
    };
    if last.contract.get("delivery_scope").and_then(Value::as_str) != Some("requirement")
        || last.contract.get("kind").and_then(Value::as_str) != Some("verification")
    {
        return Err("方案须以独立的只读逐条需求验收派单结束".into());
    }
    let mut completed = BTreeSet::new();
    let mut current = None;
    for task in module_tasks {
        let module = task
            .contract
            .get("module_id")
            .and_then(Value::as_str)
            .ok_or("派单缺少模块编号")?;
        let repository = task
            .contract
            .get("repository")
            .and_then(Value::as_str)
            .unwrap_or("main");
        if completed.contains(module) || current.is_some_and(|(id, _)| id != module) {
            return Err(format!(
                "模块 {module} 的派单顺序无效。每个模块须连续执行，验收通过后才能进入下一模块"
            ));
        }
        if current.is_some_and(|(_, id)| id != repository) {
            return Err(format!(
                "模块 {module} 跨越多个仓库。请为各仓库分别安排模块验收，再安排整体验收"
            ));
        }
        current = Some((module, repository));
        match task.contract.get("delivery_scope").and_then(Value::as_str) {
            Some("module")
                if task.contract.get("kind").and_then(Value::as_str) == Some("verification") =>
            {
                completed.insert(module);
                current = None;
            }
            Some("module" | "requirement") => {
                return Err("每个模块须以独立的只读模块验收派单结束".into())
            }
            _ => {}
        }
    }
    if let Some((module, _)) = current {
        return Err(format!("模块 {module} 缺少独立的只读模块验收派单"));
    }
    Ok(())
}

pub(crate) fn validate_proposed_checks(
    checkpoint: &RunCheckpoint,
    plan: &Value,
) -> Result<(), String> {
    if !checkpoint.receipts.contains_key(REQUIRED) {
        return Ok(());
    }
    use crate::workflow_contract::{acceptance_tests, CHECKS, TESTS};
    let mut known: BTreeSet<String> = checkpoint
        .receipts
        .get(CHECKS)
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|checks| checks.keys().cloned())
        .collect();
    for test in acceptance_tests(&json!({"acceptance_tests":checkpoint.receipts.get(TESTS)}))? {
        known.insert(format!("{}:syntax", test.id));
        known.insert(test.id);
    }
    if checkpoint.receipts.contains_key(design::REQUIRED) {
        known.insert(design::CHECK.into());
    }
    for assignment in plan.as_array().into_iter().flatten() {
        for field in ["check_ids", "publication_check_ids"] {
            if let Some(id) = assignment[field]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find(|id| !known.contains(*id))
            {
                return Err(format!(
                    "派单 {} 引用了未冻结的检查 {id}，请使用登记的检查或在需求规划中补齐",
                    assignment["id"]
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn delivery_receipt(checkpoint: &RunCheckpoint, task_id: &Value) -> Value {
    let signoff = checkpoint
        .receipts
        .get(SIGNOFF)
        .filter(|row| row["task_id"] == *task_id);
    json!({"plan_revision":approved_plan(checkpoint)["revision"],"manual_approved_at":signoff.map(|row|&row["approved_at"])})
}
