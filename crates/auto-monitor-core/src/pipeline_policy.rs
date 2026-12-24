// AM-CONTRACT ROUTE1: 模块按已声明阶段选择，已接收历史保持原归属；最终requirement始终包含完整冻结检查；上下文声明实际已实现能力。 验收：FIX2
// AM-CONTRACT H1: 输入只读当前检查点和Reviewer报告；按报告非null值、派单默认值、continue的优先级返回路由；缺派单、非法类型或值、coverage无剩余派单均Err；不改状态；发布前调用；验收HANDOFF1,HANDOFF2
// AM-CONTRACT H2: 输入可变检查点与已绑定Reviewer接收报告；校验后continue返回None；coverage保留冻结spec和测试、筛选剩余派单并写入既有proposal及绑定路由回执，返回Some(Coverage)；不写磁盘、预算或accepted，由调用方同次保存；验收HANDOFF1,HANDOFF2
// AM-CONTRACT H3: 输入检查点；输出只读有效检查、continue/coverage路由及version=1执行配置能力，不改变状态；验收HANDOFF3
// AM-CONTRACT C1: 输入检查点；返回有效检查选择与历史策略上下文；阶段选择不缩小最终requirement合同，错误沿原路径返回；不写状态；验收FIX2
//! Durable stage policy shared by planning, publication and continuation.
use super::*;
pub(crate) const CAPABILITIES: &str = "stage-policy-1";
pub(crate) const CONFIGURATION: &str = "/contract/execution-configuration";
pub(crate) const FOLLOWUP: &str = "/planning/after-accept";

pub(crate) fn validate_continuation<'a>(state: &'a RunCheckpoint, report: &'a Value) -> Result<&'a str, String> {
    let task = state.next_pending().ok_or("接收交接缺少当前派单")?;
    let selection = report.get("after_accept").filter(|value| !value.is_null())
        .or_else(|| task.contract.get("after_accept"));
    let mode = match selection {
        None => "continue",
        Some(value) => value.as_str().filter(|mode| matches!(*mode, "continue" | "coverage"))
            .ok_or("after_accept 须为 continue 或 coverage")?,
    };
    if mode == "coverage" && !state.tasks.iter().any(|row| row.id != task.id && !state.accepted.contains(&row.id)) {
        return Err("after_accept=coverage 须保留后续派单；最终验收使用 continue".into());
    }
    Ok(mode)
}

pub(crate) fn continuation(state: &mut RunCheckpoint, report: &Value) -> Result<Option<RunPhase>, String> {
    if validate_continuation(state, report)? == "continue" {
        return Ok(None);
    }
    let task_id = state.next_pending().ok_or("接收交接缺少当前派单")?.id.clone();
    let remaining: Vec<_> = state.tasks.iter()
        .filter(|task| task.id != task_id && !state.accepted.contains(&task.id)).collect();
    let mut proposal = json!({
        "version":1,"action":"dispatch","summary":report["summary"].as_str().unwrap_or("当前交付已接收，审核剩余计划"),
        "task_id":"","candidate_id":"","input_revision":state.binding.input_revision,
        "wait_condition":"","requests":[],"evidence":report["evidence"].as_array().cloned().unwrap_or_default(),"blockers":[],
        "module_ids":[],"retired_task_ids":[],"plan":remaining,"modules":[],
        "execution_results":[],"issue_resolutions":[],
        "spec":state.receipts.get(SPEC).map(|spec| &spec["requirements"]),
        "acceptance_tests":state.receipts.get(TESTS).cloned().unwrap_or_else(|| json!([]))
    });
    if crate::agent_workflow::worker_design::required(state) {
        let receipt = state.receipts.get(crate::agent_workflow::design_review::RECEIPT)
            .filter(|receipt| receipt["spec_version"] == *version(state))
            .ok_or("接收交接缺少当前规格的详设审核记录")?;
        proposal["design"] = receipt["design"].clone();
        proposal["diagnosis"] = receipt["diagnosis"].clone();
        crate::agent_workflow::design_review::prepare(state, &proposal)?;
    }
    let proposal_sha = crate::execution_evidence::digest(proposal.to_string().as_bytes());
    state.receipts.insert(PROPOSAL.into(), proposal);
    state.receipts.insert(FOLLOWUP.into(), json!({
        "binding":state.binding,"task_id":task_id,"spec_version":version(state),
        "after_accept":"coverage","review":report,"proposal":proposal_sha
    }));
    Ok(Some(RunPhase::Coverage))
}

fn declared(task: &RunTask, field: &str) -> BTreeSet<String> {
    task.contract.get(field).and_then(Value::as_array).into_iter().flatten()
        .filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Past acceptance retains its recorded check ownership, not today's criteria expansion.
pub(crate) fn integration_checks(state: &RunCheckpoint, task: &RunTask) -> Result<BTreeSet<String>, String> {
    let mut selected = BTreeSet::new();
    let repository = task.contract.get("repository").and_then(Value::as_str).unwrap_or("main");
    for assignment in state.tasks.iter().filter(|row|row.id==task.id || state.accepted.contains(&row.id)) {
        if assignment.contract.get("repository").and_then(Value::as_str).unwrap_or("main")!=repository {continue;}
        if assignment.id!=task.id {
            selected.extend(declared(assignment,"check_ids"));
            selected.extend(declared(assignment,"publication_check_ids"));
        } else if assignment.contract.get("delivery_scope").and_then(Value::as_str) != Some("requirement")
            && assignment.contract.contains_key("integration_check_ids") {
            selected.extend(declared(assignment,"integration_check_ids"));
        } else {
            for requirement in verification_requirements(state,assignment)? {
                selected.extend(requirement.check_ids);selected.extend(requirement.precheck_ids);
            }
            selected.extend(declared(assignment,"check_ids"));
            selected.extend(declared(assignment,"publication_check_ids"));
        }
    }
    Ok(selected)
}

pub(crate) fn context(state: &RunCheckpoint) -> Result<Value,String> {
    let task=state.next_pending();
    Ok(json!({"version":CAPABILITIES,"supported_after_accept":["continue","coverage"],
        "supports_execution_configuration":true,"execution_configuration_version":1,"supports_change_size":true,
        "current_task":task.map(|task|&task.id),"integration_check_ids":task.map(|task|integration_checks(state,task)).transpose()?,
        "verification_requirements":task.map(|task|verification_requirements(state,task)).transpose()?,
        "after_accept":task.and_then(|task|task.contract.get("after_accept")),"followup":state.receipts.get(FOLLOWUP),
        "approved_configuration":state.receipts.get(CONFIGURATION)}))
}

/// Project the approved command and collector definitions onto the current assignment.
pub(crate) fn execution_context(state: &RunCheckpoint, task: &RunTask, requirements: &[Requirement]) -> Value {
    let mut ids = declared(task, "check_ids");
    ids.extend(declared(task, "publication_check_ids"));
    for requirement in requirements {
        ids.extend(requirement.check_ids.iter().cloned());
        ids.extend(requirement.precheck_ids.iter().cloned());
    }

    let configuration = state.receipts.get(CONFIGURATION).cloned().map(|mut approval| {
        for path in ["/checks", "/coverage_collectors", "/configuration/checks", "/configuration/coverage_collectors"] {
            if let Some(entries) = approval.pointer_mut(path).and_then(Value::as_object_mut) {
                entries.retain(|id, _| ids.contains(id));
            }
        }
        approval
    });
    json!({"current_task":task.id,"approved_configuration":configuration})
}
