// AM-CONTRACT C1: 输入检查点；返回有效检查选择与历史策略只读上下文Result<Value,String>；不再宣告未启用的接收后路由或执行配置能力；检查合同无效时沿原路径返回Err；不写状态，integration_checks保持原行为；验收：CLEAN1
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

pub(crate) fn context(state: &RunCheckpoint) -> Result<Value,String> {
    let task=state.next_pending();
    Ok(json!({"version":CAPABILITIES,
        "current_task":task.map(|task|&task.id),"integration_check_ids":task.map(|task|integration_checks(state,task)).transpose()?,
        "verification_requirements":task.map(|task|verification_requirements(state,task)).transpose()?,
        "after_accept":task.and_then(|task|task.contract.get("after_accept")),"followup":state.receipts.get(FOLLOWUP),
        "approved_configuration":state.receipts.get(CONFIGURATION)}))
}
