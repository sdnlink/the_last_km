//! Durable Worker detail submissions in the existing planning phase.
use crate::execution_evidence::digest;
use crate::run_checkpoint::RunCheckpoint;
use crate::workflow_contract::{self, WORK_PLAN};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const REQUIRED: &str = "/planning/per-item-design-version";

pub(crate) fn required(state: &RunCheckpoint) -> bool {
    state.receipts.get(REQUIRED).and_then(Value::as_u64) == Some(1)
}

pub(super) fn pending(state: &RunCheckpoint) -> Option<&Value> {
    let plan = workflow_contract::planning_spec(state)?;
    plan.get("pending_detail").filter(|detail| {
        detail.is_object() && plan["spec_version"] == *workflow_contract::version(state)
    })
}

// AM-CONTRACT WD-01: 获取本规格尚未提交详设的第一条 T，并提供其冻结需求。
pub(super) fn next(state: &RunCheckpoint) -> Option<(String, &Value)> {
    let plan = workflow_contract::planning_spec(state)?;
    let details = plan["worker_details"].as_object()?;
    let serial = required(state);
    if serial && pending(state).is_some() {
        return None;
    }
    plan["spec"].as_array()?.iter().filter_map(|row| {
        let number = workflow_contract::requirement_number(row["id"].as_str()?);
        let ready = if serial {
            plan["approved_details"][&number].is_null()
                && row["depends_on"].as_array().into_iter().flatten().all(|dependency| {
                    dependency.as_str().is_some_and(|id| !plan["approved_details"][id].is_null())
                })
        } else {
            !details.contains_key(&number)
        };
        ready.then_some((number, row))
    }).min_by(|(left, _), (right, _)| left.len().cmp(&right.len()).then_with(|| left.cmp(right)))
}

// AM-CONTRACT DF-01: 校验当前 T 的必填文本类型与非空约束，不写入回执。
fn validate_detail_text(number: &str, detail: &Value, field: &str) -> Result<(), String> {
    detail[field]
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .map(|_| ())
        .ok_or_else(|| format!("{number} 详设 {field} 须填写非空字符串"))
}

// AM-CONTRACT WD-06: 逐条与总体审核使用同一详设字段约束。
pub(super) fn validate_detail(number: &str, detail: &Value) -> Result<(), String> {
    let fields = detail.as_object().ok_or_else(|| format!("{number} 详设须为 JSON 对象"))?;
    if let Some(field) = fields.keys().find(|key| {
        !matches!(key.as_str(), "input" | "expected_output" | "solution" | "verification" | "conclusion" | "files_touched")
    }) {
        return Err(format!("{number} 详设含未登记字段 {field}，请按本轮报告模板填写"));
    }
    for field in ["solution", "verification"] {
        validate_detail_text(number, detail, field)?;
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
    let (number, requirement) = next(state).ok_or("当前没有待提交的 Worker 详设")?;
    if report["spec_version"] != *workflow_contract::version(state) {
        return Err("逐条详设须原样返回当前 spec_version".into());
    }
    let details = report["design_details"].as_object().ok_or("缺少逐条详设 design_details")?;
    if details.len() != 1 || !details.contains_key(&number) {
        return Err(format!("本轮只接收 {number} 的详设"));
    }
    let detail = &details[&number];
    validate_detail(&number, detail)?;
    let pending = if required(state) {
        for field in ["input", "expected_output", "conclusion"] {
            validate_detail_text(&number, detail, field)?;
        }
        Some(json!({"number":number,"requirement":requirement,"detail":detail,
            "sha256":detail_digest(&report["spec_version"], requirement, detail)}))
    } else {
        None
    };
    if requires_file_scope(state) && detail.get("files_touched").is_none() {
        return Err(format!("{number} 详设须登记 files_touched"));
    }
    let raw = report_digest(report);
    let plan = state.receipts.get_mut(WORK_PLAN).expect("current worker plan");
    plan["worker_details"][&number] = detail.clone();
    plan["last_worker_detail_report"] = json!(raw);
    if let Some(pending) = pending {
        plan["pending_detail"] = pending;
    }
    state.receipts.insert(format!("/planning/worker-design/{raw}"), json!({"requirement":number,"report":report}));
    Ok(())
}

pub(super) fn detail_digest(version: &Value, requirement: &Value, detail: &Value) -> String {
    digest(json!([version, requirement, detail]).to_string().as_bytes())
}

// AM-CONTRACT DET-REVIEW: 核对当前条目的原摘要、角色结论和版本，保留原始回执。
pub(super) fn review(state: &mut RunCheckpoint, report: &Value) -> Result<(String, bool), String> {
    let pending = pending(state).ok_or("缺少待审核详设")?;
    let number = pending["number"].as_str().ok_or("待审详设缺少编号")?.to_owned();
    let accepted = report["action"] == "accept_detail";
    let decision = &report["design_reviews"][&number];
    let requirement = &pending["requirement"];
    if report["spec_version"] != *workflow_contract::version(state)
        || !matches!(report["action"].as_str(), Some("accept_detail" | "revise"))
        || report["design_reviews"].as_object().is_none_or(|rows| rows.len() != 1)
        || !report["execution_configuration"].is_null()
        || decision.as_object().is_none_or(|fields| fields.len() != 3)
        || decision["sha256"] != pending["sha256"]
        || pending["sha256"] != detail_digest(&report["spec_version"], requirement, &pending["detail"])
        || decision["verdict"] != if accepted { "accept" } else { "revise" }
        || decision["evidence"].as_str().is_none_or(|text| text.trim().is_empty() || text.len() > 8000)
        || !accepted && !report["requests"].as_array().into_iter().flatten()
            .any(|request| request.as_str().is_some_and(|text| !text.trim().is_empty()))
    {
        return Err(format!("当前须单独审核 {number}，返回当前 spec_version、原样 sha256、对应 verdict 和具体 evidence；退回须填写 requests"));
    }
    let row = json!({"spec_version":report["spec_version"],"submission":pending,"report":report});
    let history = digest(row.to_string().as_bytes());
    let plan = state.receipts.get_mut(WORK_PLAN).expect("current worker plan");
    plan.as_object_mut().expect("worker plan object").remove("pending_detail");
    if accepted {
        plan["approved_details"][&number] = decision.clone();
        if state.receipts.get("/planning/feedback").is_some_and(|feedback| {
            feedback["design_reviews"][&number]["verdict"] == "revise"
        }) {
            state.receipts.remove("/planning/feedback");
        }
    } else {
        plan["worker_details"].as_object_mut().expect("worker details object").remove(&number);
    }
    state.receipts.insert(format!("/planning/worker-design-review/{history}"), row);
    Ok((number, accepted))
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
    if required(state) {
        let plan = workflow_contract::planning_spec(state).ok_or("缺少当前规格的逐条详设队列")?;
        let rows = plan["spec"].as_array().ok_or("缺少冻结的 Reviewer 需求")?;
        if pending(state).is_some() || rows.iter().any(|row| {
            row["id"].as_str().is_none_or(|id| plan["approved_details"][workflow_contract::requirement_number(id)].is_null())
        }) {
            return Err("全部逐条详设经 Reviewer 接收后才可汇总派单".into());
        }
    }
    if let Some((number, _)) = next(state) {
        return Err(format!("Worker 仍需单独提交 {number} 的详设，全部完成后才可汇总派单"));
    }
    Ok(())
}

// AM-CONTRACT WD-03: 汇总派单必须使用同版本原详设，并由现有派单验收继续处理。
pub(crate) fn assemble(state: &RunCheckpoint, proposal: &mut Value) -> Result<(), String> {
    let Some(plan) = workflow_contract::planning_spec(state) else {
        return if required(state) { require_complete(state) } else { Ok(()) };
    };
    require_complete(state)?;
    let Some(details) = plan["worker_details"].as_object() else {
        return if required(state) { Err("缺少当前规格的 Worker 详设".into()) } else { Ok(()) };
    };
    if proposal["spec_version"] != *workflow_contract::version(state) {
        return Err("汇总派单须原样返回当前 spec_version".into());
    }
    let reviewed = plan["spec"].as_array().ok_or("缺少冻结的 Reviewer 需求")?;
    let tasks = proposal["plan"].as_array_mut().ok_or("缺少完整汇总派单")?;
    if required(state) {
        for task in tasks.iter_mut().filter(|task| task["development_stage"] == "implementation") {
            if task.get("requirement_number").is_some_and(|number| !number.is_string()) {
                return Err(format!("实施派单 {} 的 requirement_number 须为 T 编号字符串", task["id"]));
            }
            let mut matches = reviewed.iter().filter_map(|row| {
                let number = workflow_contract::requirement_number(row["id"].as_str()?);
                covers(task, row, &number).then_some(number)
            });
            let Some(number) = matches.next().filter(|_| matches.next().is_none()) else {
                return Err(format!("实施派单 {} 须用 requirement_number 绑定一条已审核且与 criterion_ids 匹配的需求", task["id"]));
            };
            task["requirement_number"] = json!(number);
        }
        for row in reviewed {
            let number = workflow_contract::requirement_number(row["id"].as_str().ok_or("冻结需求缺少编号")?);
            let has_implementation = tasks.iter().any(|task| task["development_stage"] == "implementation" && task["requirement_number"] == number)
                || state.tasks.iter().any(|task| state.accepted.contains(&task.id)
                    && task.contract.get("requirement_number").and_then(Value::as_str) == Some(number.as_str()));
            let is_prerequisite = reviewed.iter().any(|later| later["depends_on"].as_array()
                .is_some_and(|parents| parents.iter().any(|parent| parent == &number)));
            let has_verification = tasks.iter().any(|task| {
                task["development_stage"] == "verification" && covers(task, row, &number)
                    && (!is_prerequisite || task["delivery_scope"] != "requirement")
            });
            if !(has_implementation || has_verification) {
                return Err(format!("已审核的 {number} 缺少开发或只读验收派单"));
            }
        }
    }
    let mut selected = BTreeMap::new();
    for row in reviewed {
        let number = workflow_contract::requirement_number(row["id"].as_str().ok_or("冻结需求缺少编号")?);
        if tasks.iter().any(|task| covers(task, row, &number)) {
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

pub(crate) fn covers(task: &Value, row: &Value, number: &str) -> bool {
    task["requirement_number"].as_str().is_none_or(|target| target == number)
        && task["criterion_ids"].as_array().is_some_and(|ids| ids.contains(&row["criterion_id"]))
}

// AM-CONTRACT DS-04: 将实施派单的可写路径限制在其关联 T 的清单内。
fn validate_dispatch_scope(requirements: &[Value], tasks: &[Value], details: &Value) -> Result<(), String> {
    for task in tasks.iter().filter(|task| task["development_stage"] == "implementation") {
        let repository = task["repository"].as_str().unwrap_or("main");
        let mut allowed = BTreeSet::new();
        let mut numbers = Vec::new();
        for requirement in requirements {
            let id = requirement["id"].as_str().ok_or("冻结需求缺少编号")?;
            let number = workflow_contract::requirement_number(id);
            if !covers(task, requirement, &number) { continue; }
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
    if let Some(plan) = state.receipts.get_mut(WORK_PLAN) {
        for (number, _) in report["design_reviews"].as_object().into_iter().flatten()
            .filter(|(_, row)| row["verdict"] == "revise")
        {
            if let Some(details) = plan["worker_details"].as_object_mut() { details.remove(number); }
            if let Some(approved) = plan["approved_details"].as_object_mut() { approved.remove(number); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_checkpoint::{RunBinding, RunBudget, RunPhase};

    #[test]
    fn detail_format_accepts_long_text_and_reports_invalid_fields() {
        let mut detail = json!({"solution":"方案", "verification":"验证"});
        detail["solution"] = json!("界".repeat(3_000));
        detail["verification"] = json!("验".repeat(3_100));
        validate_detail("T-10", &detail).unwrap();
        detail["solution"] = json!([]);
        assert!(validate_detail("T-10", &detail).unwrap_err().contains("T-10 详设 solution 须填写非空字符串"));
        detail["solution"] = json!("方案");
        detail["verification"] = json!(" ");
        assert!(validate_detail("T-10", &detail).unwrap_err().contains("verification 须填写非空字符串"));
        assert!(validate_detail("T-10", &json!([])).unwrap_err().contains("JSON 对象"));
        detail["unexpected"] = json!(true);
        assert!(validate_detail("T-10", &detail).unwrap_err().contains("未登记字段 unexpected"));
    }

    #[test]
    fn dependent_detail_waits_for_approval_and_invalid_messages_leave_no_receipt() {
        let mut state: RunCheckpoint = serde_json::from_value(json!({
            "binding":{"run_id":"detail","input_revision":"input","candidate_id":"candidate"},
            "phase":"plan_assignments","tasks":[],"accepted":[],"budget":{"authorized":{},"used":{}},
            "receipts":{
                (REQUIRED):1,"/contract/spec":{"input_revision":"input","version":"v1"},
                (WORK_PLAN):{"input_revision":"input","spec_version":"v1","worker_details":{},"approved_details":{},
                    "spec":[{"id":"R1","criterion_id":"main:1","depends_on":["T-2"]},{"id":"R2","criterion_id":"main:1"}]}
            }
        })).unwrap();
        assert_eq!(next(&state).unwrap().0, "T-2");
        let mut report = json!({"input_revision":"input","spec_version":"v1","action":"submit_detail",
            "design_details":{"T-2":{"solution":"读取","verification":"核对结果"}}});
        for (field, value) in [("input","原始记录"),("expected_output","正确文本"),("conclusion","方案可用")] {
            assert!(store(&mut state, &report).unwrap_err().contains(field));
            report["design_details"]["T-2"][field] = json!(value);
        }
        report["design_details"]["T-2"]["conclusion"] = json!("界".repeat(2_667));
        store(&mut state, &report).unwrap();
        assert_eq!(pending(&state).unwrap()["detail"]["conclusion"], report["design_details"]["T-2"]["conclusion"]);
        assert!(next(&state).is_none());
        assert!(require_complete(&state).is_err());
        let mut decision = json!({"action":"accept_detail","spec_version":"v1",
            "design_reviews":{"T-2":{"sha256":"stale","verdict":"accept","evidence":"检查实际设计"}}});
        let before = state.clone();
        assert!(review(&mut state, &decision).is_err());
        assert_eq!(state, before);
        decision["design_reviews"]["T-2"]["sha256"] = pending(&state).unwrap()["sha256"].clone();
        assert_eq!(review(&mut state, &decision).unwrap(), ("T-2".into(), true));
        assert_eq!(next(&state).unwrap().0, "T-1");
        assert_eq!(state.budget, before.budget);
        report["design_details"] = json!({"T-1":report["design_details"]["T-2"]});
        store(&mut state, &report).unwrap();
        decision["design_reviews"] = json!({"T-1":{"sha256":pending(&state).unwrap()["sha256"],
            "verdict":"accept","evidence":"读取前置设计并核对输入输出"}});
        assert_eq!(review(&mut state, &decision).unwrap(), ("T-1".into(), true));
        let mut proposal = json!({"spec_version":"v1","plan":[
            {"id":"BUILD","development_stage":"implementation","criterion_ids":["main:1"]},
            {"id":"VERIFY","development_stage":"verification","delivery_scope":"requirement","criterion_ids":["main:1"]}
        ]});
        assert!(assemble(&state, &mut proposal).unwrap_err().contains("requirement_number"));
        proposal["plan"][0]["requirement_number"] = json!({"id":"T-2"});
        assert!(assemble(&state, &mut proposal).unwrap_err().contains("编号字符串"));
        proposal["plan"][0]["requirement_number"] = json!("T-1");
        assert!(assemble(&state, &mut proposal).unwrap_err().contains("T-2 缺少开发或只读验收派单"));
        proposal["plan"][0]["requirement_number"] = json!("T-2");
        assemble(&state, &mut proposal).unwrap();
        assert_eq!(proposal["design_details"].as_object().unwrap().len(), 2);
    }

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
