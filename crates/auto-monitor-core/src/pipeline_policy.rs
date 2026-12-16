//! Durable stage policy shared by planning, publication and continuation.
use super::*;
pub(crate) const CAPABILITIES: &str = "stage-policy-1";
pub(crate) const CONFIGURATION: &str = "/contract/execution-configuration";
pub(crate) const FOLLOWUP: &str = "/planning/after-accept";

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
        } else if assignment.contract.contains_key("integration_check_ids") {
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

/// Approval is append-only: existing global checks and frozen collector identities survive.
pub(crate) fn approve_configuration(state: &mut RunCheckpoint, proposal: &Value) -> Result<(), String> {
    let Some(value)=proposal.get("execution_configuration").filter(|value|!value.is_null()) else {return Ok(());};
    let object=value.as_object().ok_or("execution_configuration 须为对象")?;
    if object.len()!=2 || !object.contains_key("checks") || !object.contains_key("coverage_collectors") {return Err("执行配置须且仅包含 checks 和 coverage_collectors".into());}
    let checks:BTreeMap<String,String>=decode(value,"checks")?;
    if checks.len()>200 || checks.iter().any(|(id,command)|id.trim().is_empty()||id.len()>512||command.trim().is_empty()||command.len()>16000||command.contains('\0')) {return Err("执行配置的检查编号、命令或数量无效".into());}
    let previous:BTreeMap<String,String>=state.receipts.get(CHECKS).map(|value|serde_json::from_value(value.clone()).map_err(|e|e.to_string())).transpose()?.unwrap_or_default();
    if previous.iter().any(|(id,command)|checks.get(id)!=Some(command)) {return Err("覆盖审核不能删除或替换既有全局检查；请通过配置变更流程处理".into());}
    let collectors:BTreeMap<String,crate::coverage_collection::LlvmCollector>=decode(value,"coverage_collectors")?;
    if collectors.len()>30 || collectors.keys().any(|id|!checks.contains_key(id)) {return Err("采集器数量超限或引用未登记检查".into());}
    let frozen=collectors.iter().map(|(id,collector)|collector.freeze().map(|value|(id.clone(),value))).collect::<Result<BTreeMap<_,_>,_>>()?;
    let previous_collectors=state.receipts.get("/contract/coverage-collectors").and_then(Value::as_object);
    if previous_collectors.is_some_and(|previous|previous.iter().any(|(id,value)|json!(frozen.get(id))!=*value)) {return Err("覆盖审核不能替换或删除已冻结采集器".into());}
    state.receipts.insert(CHECKS.into(),json!(checks));
    state.receipts.insert("/contract/coverage-collectors".into(),json!(frozen));
    state.receipts.insert(CONFIGURATION.into(),json!({"input_revision":state.binding.input_revision,"configuration":value}));
    Ok(())
}

pub(crate) fn continuation(state: &mut RunCheckpoint, task: &RunTask, review: &Value) -> Result<(), String> {
    let required=task.contract.get("after_accept").and_then(Value::as_str).unwrap_or("continue");
    let requested=review.get("after_accept").filter(|value|!value.is_null()).and_then(Value::as_str).unwrap_or(required);
    if !["continue","coverage"].contains(&requested) || (required=="coverage" && requested!="coverage") {return Err("接收后路由须遵守已批准的 after_accept".into());}
    if requested=="continue" {return Ok(());}
    let remaining:Vec<_>=state.tasks.iter().filter(|row|!state.accepted.contains(&row.id)).collect();
    if remaining.is_empty() {return Err("最终交付没有剩余派单，不能再次进入 coverage".into());}
    let mut proposal=review.clone();
    proposal["action"]=json!("dispatch");proposal["task_id"]=json!("");proposal["candidate_id"]=json!("");
    proposal["plan"]=json!(remaining);proposal["spec"]=state.receipts[SPEC]["requirements"].clone();
    proposal["acceptance_tests"]=state.receipts.get(TESTS).cloned().unwrap_or(json!([]));
    proposal.as_object_mut().unwrap().remove("after_accept");
    proposal.as_object_mut().unwrap().remove("issues");proposal.as_object_mut().unwrap().remove("issue_closures");proposal.as_object_mut().unwrap().remove("acceptance_evidence");
    state.receipts.insert(PROPOSAL.into(),proposal);
    state.receipts.insert(FOLLOWUP.into(),json!({"accepted_task":task.id,"binding":state.binding,"review":review,"next":"coverage"}));
    state.phase=RunPhase::Coverage;
    Ok(())
}

pub(crate) fn context(state: &RunCheckpoint) -> Result<Value,String> {
    let task=state.next_pending();
    Ok(json!({"version":CAPABILITIES,"supported_assignment_fields":["integration_check_ids","after_accept"],
        "after_accept_values":["continue","coverage"],"execution_configuration_fields":["checks","coverage_collectors"],
        "current_task":task.map(|task|&task.id),"integration_check_ids":task.map(|task|integration_checks(state,task)).transpose()?,
        "verification_requirements":task.map(|task|verification_requirements(state,task)).transpose()?,
        "after_accept":task.and_then(|task|task.contract.get("after_accept")),"followup":state.receipts.get(FOLLOWUP),
        "approved_configuration":state.receipts.get(CONFIGURATION)}))
}
