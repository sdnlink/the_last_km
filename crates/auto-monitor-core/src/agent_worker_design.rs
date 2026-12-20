//! Durable Worker detail submissions in the existing planning phase.
use crate::execution_evidence::digest;
use crate::run_checkpoint::RunCheckpoint;
use crate::workflow_contract::{self, WORK_PLAN};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

// AM-CONTRACT WD-01: 获取本规格尚未提交详设的第一条 T，并提供其冻结需求。
pub(super) fn next(state: &RunCheckpoint) -> Option<(String, &Value)> {
    let plan = workflow_contract::planning_spec(state)?;
    let details = plan["worker_details"].as_object()?;
    plan["spec"].as_array()?.iter().filter_map(|row| {
        let number = workflow_contract::requirement_number(row["id"].as_str()?);
        (!details.contains_key(&number)).then_some((number, row))
    }).min_by(|(left, _), (right, _)| left.len().cmp(&right.len()).then_with(|| left.cmp(right)))
}

// AM-CONTRACT WD-06: 逐条与总体审核使用同一详设字段约束。
pub(super) fn validate_detail(number: &str, detail: &Value) -> Result<(), String> {
    if detail.as_object().is_none_or(|fields| fields.keys().any(|key| {
        !matches!(key.as_str(), "solution" | "verification" | "files_touched")
    }))
        || ["solution", "verification"].iter().any(|field| {
            detail[*field].as_str().is_none_or(|text| text.trim().is_empty() || text.len() > 8000)
        })
    {
        return Err(format!("{number} 详设须填写 solution 和 verification"));
    }
    if let Some(scope) = detail.get("files_touched") {
        let scope: BTreeMap<String, Vec<String>> = serde_json::from_value(scope.clone())
            .map_err(|_| format!("{number} 的 files_touched 须按仓库填写相对文件清单"))?;
        if scope.values().any(|paths| {
            !super::project_pipeline::valid_paths(paths)
                || paths.iter().any(|path| path.len() > 512 || path.contains(':'))
                || paths.iter().collect::<BTreeSet<_>>().len() != paths.len()
        }) {
            return Err(format!("{number} 的 files_touched 含无效或重复的文件路径"));
        }
    }
    Ok(())
}

pub(super) fn requires_file_scope(state: &RunCheckpoint) -> bool {
    workflow_contract::planning_spec(state).is_some_and(|plan| plan["require_file_scope"] == true)
}

// AM-CONTRACT WD-02: 校验当前 Worker 报告仅含本条详设，写检查点及原始报告记录。
pub(super) fn store(state: &mut RunCheckpoint, report: &Value) -> Result<(), String> {
    let (number, _) = next(state).ok_or("当前没有待提交的 Worker 详设")?;
    if report["spec_version"] != *workflow_contract::version(state) {
        return Err("逐条详设须原样返回当前 spec_version".into());
    }
    let details = report["design_details"].as_object().ok_or("缺少逐条详设 design_details")?;
    if details.len() != 1 || !details.contains_key(&number) {
        return Err(format!("本轮只接收 {number} 的详设"));
    }
    let detail = &details[&number];
    validate_detail(&number, detail)?;
    if requires_file_scope(state) && detail.get("files_touched").is_none() {
        return Err(format!("{number} 详设须登记 files_touched"));
    }
    let raw = report_digest(report);
    let plan = state.receipts.get_mut(WORK_PLAN).expect("current worker plan");
    plan["worker_details"][&number] = detail.clone();
    plan["last_worker_detail_report"] = json!(raw);
    state.receipts.insert(format!("/planning/worker-design/{raw}"), json!({"requirement":number,"report":report}));
    Ok(())
}

// AM-CONTRACT WD-07: 使用不受规划信封规范化影响的字段标识同一份逐条报告。
fn report_digest(report: &Value) -> String {
    digest(json!([report["input_revision"], report["spec_version"], report["action"],
        report["design_details"], report["summary"], report["evidence"]]).to_string().as_bytes())
}

// AM-CONTRACT WD-05: 判断逐条提交是否已落盘、外层仍保留原报告。
pub(super) fn already_routed(state: &RunCheckpoint, report: &Value) -> bool {
    report["action"] == "submit_detail" && workflow_contract::planning_spec(state)
        .is_some_and(|plan| plan["last_worker_detail_report"] == report_digest(report))
}

// AM-CONTRACT WD-08: 汇总时须先完成全部当前需求，再交现有方案验证。
pub(super) fn require_complete(state: &RunCheckpoint) -> Result<(), String> {
    if let Some((number, _)) = next(state) {
        return Err(format!("Worker 仍需单独提交 {number} 的详设，全部完成后才可汇总派单"));
    }
    Ok(())
}

// AM-CONTRACT WD-03: 汇总派单必须使用同版本原详设，并由现有派单验收继续处理。
pub(crate) fn assemble(state: &RunCheckpoint, proposal: &mut Value) -> Result<(), String> {
    let Some(plan) = workflow_contract::planning_spec(state) else {
        return Ok(());
    };
    let Some(details) = plan["worker_details"].as_object() else {
        return Ok(());
    };
    require_complete(state)?;
    if proposal["spec_version"] != *workflow_contract::version(state) {
        return Err("汇总派单须原样返回当前 spec_version".into());
    }
    let reviewed = plan["spec"].as_array().ok_or("缺少冻结的 Reviewer 需求")?;
    let tasks = proposal["plan"].as_array().ok_or("缺少完整汇总派单")?;
    let mut selected = BTreeMap::new();
    for row in reviewed {
        if tasks.iter().any(|task| task["criterion_ids"].as_array()
            .is_some_and(|ids| ids.contains(&row["criterion_id"])))
        {
            let number = workflow_contract::requirement_number(row["id"].as_str().ok_or("冻结需求缺少编号")?);
            let detail = details.get(&number).ok_or_else(|| format!("缺少 {number} 的已保存详设"))?;
            selected.insert(number, detail);
        }
    }
    let selected = json!(selected);
    if requires_file_scope(state) {
        validate_dispatch_scope(reviewed, tasks, &selected)?;
    }
    if !proposal["design_details"].is_null()
        && proposal["design_details"] != json!({}) && proposal["design_details"] != selected {
        return Err("汇总派单不得改写逐条提交的详设，请保留 design_details 为空".into());
    }
    proposal["design_details"] = selected;
    Ok(())
}

// AM-CONTRACT DS-04: 将实施派单的可写路径限制在其关联 T 的清单内。
fn validate_dispatch_scope(requirements: &[Value], tasks: &[Value], details: &Value) -> Result<(), String> {
    for task in tasks.iter().filter(|task| task["development_stage"] == "implementation") {
        let repository = task["repository"].as_str().unwrap_or("main");
        let mut allowed = BTreeSet::new();
        let mut numbers = Vec::new();
        for requirement in requirements.iter().filter(|requirement| {
            task["criterion_ids"].as_array().is_some_and(|ids| ids.contains(&requirement["criterion_id"]))
        }) {
            let id = requirement["id"].as_str().ok_or("冻结需求缺少编号")?;
            let number = workflow_contract::requirement_number(id);
            let scope = details[&number]["files_touched"].as_object()
                .ok_or_else(|| format!("{number} 缺少已保存的 files_touched"))?;
            allowed.extend(scope.get(repository).and_then(Value::as_array)
                .into_iter().flatten().filter_map(Value::as_str));
            numbers.push(number);
        }
        let paths = task["file"].as_str().into_iter()
            .chain(["edit_files", "test_files"].into_iter().flat_map(|key| {
                task[key].as_array().into_iter().flatten().filter_map(Value::as_str)
            }))
            .chain(task["targets"].as_array().into_iter().flatten()
                .filter_map(|target| target["file"].as_str()));
        for path in paths {
            if !allowed.contains(path) {
                return Err(format!("派单 {} 的 {repository}/{path} 超出 {} 的 files_touched",
                    task["id"].as_str().unwrap_or(""), numbers.join("、")));
            }
        }
    }
    Ok(())
}

// AM-CONTRACT WD-04: 依据 Reviewer 退回记录重开指定条目，保留原报告及其他详设。
pub(crate) fn reopen(state: &mut RunCheckpoint, report: &Value) {
    if let Some(details) = state.receipts.get_mut(WORK_PLAN)
        .and_then(|plan| plan["worker_details"].as_object_mut())
    {
        for (number, _) in report["design_reviews"].as_object().into_iter().flatten()
            .filter(|(_, row)| row["verdict"] == "revise")
        {
            details.remove(number);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_checkpoint::{RunBinding, RunBudget, RunPhase};

    #[test]
    fn dispatch_is_limited_to_files_declared_for_its_requirements_and_repository() {
        let requirements = json!([{"id":"R1","criterion_id":"a"},{"id":"R2","criterion_id":"b"}]);
        let details = json!({
            "T-1":{"files_touched":{"main":["app.rs"],"api":["handler.rs"]}},
            "T-2":{"files_touched":{"main":["other.rs"]}}
        });
        let mut task = json!({"id":"BUILD","development_stage":"implementation",
            "criterion_ids":["a"],"file":"app.rs","edit_files":["app.rs"]});
        let validate = |task| {
            validate_dispatch_scope(requirements.as_array().unwrap(), &[task], &details)
        };
        assert!(validate(task.clone()).is_ok());
        task["edit_files"] = json!(["other.rs"]);
        assert!(validate(task.clone()).unwrap_err().contains("main/other.rs 超出 T-1"));
        task["criterion_ids"] = json!(["a","b"]);
        assert!(validate(task.clone()).is_ok());
        task["repository"] = json!("api");
        assert!(validate(task.clone()).unwrap_err().contains("api/app.rs"));
        task["file"] = json!("handler.rs");
        task["edit_files"] = json!([]);
        task["test_files"] = json!(["tests.rs"]);
        assert!(validate(task.clone()).unwrap_err().contains("api/tests.rs"));
        task["test_files"] = json!([]);
        task["targets"] = json!([{"file":"external.rs"}]);
        assert!(validate(task).unwrap_err().contains("api/external.rs"));
        for scope in [
            json!(["app.rs"]),
            json!({"main":["../app.rs"]}),
            json!({"main":["app.rs","app.rs"]}),
        ] {
            assert!(validate_detail("T-1", &json!({"solution":"交付","verification":"检查",
                "files_touched":scope})).unwrap_err().contains("files_touched"));
        }
    }

    #[test]
    fn worker_details_use_current_revision_and_cannot_be_replaced_by_dispatch() {
        let mut state = RunCheckpoint {
            binding: RunBinding { run_id: "detail".into(), input_revision: "input".into(), candidate_id: "candidate".into() },
            phase: RunPhase::PlanAssignments,
            tasks: vec![],
            accepted: vec![],
            budget: RunBudget { authorized: Default::default(), used: Default::default() },
            receipts: BTreeMap::from([
                (WORK_PLAN.into(), json!({"input_revision":"input",
                    "spec":[{"id":"R10","criterion_id":"a"},{"id":"R2","criterion_id":"b"}],
                    "worker_details":{}})),
                ("/contract/spec".into(), json!({"input_revision":"input","version":"v1"})),
            ]),
        };
        let mut proposal = json!({"spec_version":"v1","plan":[{"criterion_ids":["a","b"]}]});
        let before = state.clone();
        assert_eq!(next(&state).unwrap().0, "T-2");
        assert!(assemble(&state, &mut proposal).unwrap_err().contains("T-2"));
        let mut legacy = state.clone();
        legacy.receipts.remove(WORK_PLAN);
        assert!(assemble(&legacy, &mut proposal).is_ok());
        reopen(&mut legacy, &json!({"design_reviews":{"T-2":{"verdict":"revise"}}}));
        legacy.receipts.insert(WORK_PLAN.into(), json!({"input_revision":"input"}));
        assert!(assemble(&legacy, &mut proposal).is_ok());
        assert!(validate_detail("T-2", &json!({"solution":"","verification":"实际检查"})).is_err());
        let mut report = json!({"input_revision":"input","spec_version":"wrong",
            "action":"submit_detail","design_details":{"T-2":{"solution":"方案","verification":"检查"}}});
        assert!(store(&mut state, &report).unwrap_err().contains("spec_version"));
        assert_eq!(state, before);
        report["spec_version"] = json!("v1");
        state.receipts.get_mut(WORK_PLAN).unwrap()["require_file_scope"] = json!(true);
        assert!(store(&mut state, &report).unwrap_err().contains("files_touched"));
        state.receipts.get_mut(WORK_PLAN).unwrap()["require_file_scope"] = json!(false);
        store(&mut state, &report).unwrap();
        assert!(already_routed(&state, &report));
        assert_eq!(next(&state).unwrap().0, "T-10");
        report["design_details"] = json!({"T-10":{"solution":"方案2","verification":"检查2"}});
        store(&mut state, &report).unwrap();
        proposal["design_details"] = json!({"T-2":{"solution":"改写","verification":"检查"}});
        assert!(assemble(&state, &mut proposal).unwrap_err().contains("不得改写"));
        proposal["design_details"] = Value::Null;
        proposal["spec_version"] = json!("wrong");
        assert!(assemble(&state, &mut proposal).unwrap_err().contains("spec_version"));
        proposal["spec_version"] = json!("v1");
        assemble(&state, &mut proposal).unwrap();
        assert_eq!(proposal["design_details"]["T-2"]["solution"], "方案");
        proposal["design_details"] = Value::Null;
        proposal["plan"] = json!([{"criterion_ids":["a"]}]);
        assemble(&state, &mut proposal).unwrap();
        assert!(proposal["design_details"]["T-2"].is_null());
        reopen(&mut state, &json!({"design_reviews":{"T-10":{"verdict":"revise"}}}));
        assert_eq!(next(&state).unwrap().0, "T-10");
        assert_eq!(state.receipts[WORK_PLAN]["worker_details"]["T-2"]["solution"], "方案");
        assert_eq!(state.budget, before.budget);
    }
}
