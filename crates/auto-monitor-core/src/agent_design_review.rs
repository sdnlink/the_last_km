//! Per-requirement review receipts for the native coverage handoff.
use crate::execution_evidence::digest;
use crate::run_checkpoint::RunCheckpoint;
use crate::workflow_contract;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) const RECEIPT: &str = "/planning/design-review";

// AM-CONTRACT PG13: 旧详设仅在原独立接收证据完整且需求默认字段等价时复用批准。
fn original_detail_approval(state: &RunCheckpoint, number: &str, version: &Value, requirement: &Value, detail: &Value, decision: &Value) -> bool {
    let Ok(current) = serde_json::from_value::<workflow_contract::Requirement>(requirement.clone()) else { return false; };
    state.receipts.iter().filter(|(key, _)| key.starts_with("/planning/worker-design-review/")).any(|(_, row)| {
        let submission = &row["submission"];
        let original = &submission["requirement"];
        let equivalent = serde_json::from_value::<workflow_contract::Requirement>(original.clone())
            .is_ok_and(|previous| json!(previous) == json!(current));
        equivalent && row["spec_version"] == *version
            && row["report"]["spec_version"] == *version
            && row["report"]["input_revision"] == state.binding.input_revision
            && row["report"]["action"] == "accept_detail"
            && row["report"]["design_reviews"][number] == *decision
            && submission["number"] == number && submission["detail"] == *detail
            && submission["sha256"] == decision["sha256"]
            && decision["sha256"] == super::worker_design::detail_digest(version, original, detail)
    })
}

// AM-CONTRACT DREV-03: 仅提供与当前待审方案相符的逐条审核回执。
pub(super) fn current(state: &RunCheckpoint) -> Option<&Value> {
    let proposal = state.receipts.get(workflow_contract::PROPOSAL)?;
    state.receipts.get(RECEIPT)
        .filter(|receipt| receipt["spec_version"] == *workflow_contract::version(state)
            && receipt["proposal"] == digest(proposal.to_string().as_bytes()))
}

// AM-CONTRACT SREV-01: 只读取得当前顺序审核的下一条待审详设。
pub(super) fn next(review: &Value) -> Option<(&str, &Value)> {
    if review["sequential"] != true {
        return None;
    }
    review["requirements"].as_object()?.iter()
        .filter(|(_, row)| row["review"]["verdict"] != "accept")
        .min_by_key(|(number, _)| number.len())
        .map(|(number, row)| (number.as_str(), row))
}

// AM-CONTRACT SREV-04: 用原角色结论的业务字段识别同一已提交的逐条报告。
fn report_digest(report: &Value) -> String {
    digest(json!([report["input_revision"],report["spec_version"],report["action"],
        report["design_reviews"],report["summary"],report["requests"]]).to_string().as_bytes())
}

// AM-CONTRACT SREV-03: 识别检查点已接收、外层尚未消费的同一逐条详设结论。
pub(super) fn already_routed(state: &RunCheckpoint, report: &Value) -> bool {
    report["action"] == "accept_detail"
        && current(state).is_some_and(|receipt| receipt["last_report"] == report_digest(report))
}

// AM-CONTRACT DREV-01: 为同一规格的每条 T 关联具体详设，复用内容完全相同的接收结论。
pub(crate) fn prepare(state: &mut RunCheckpoint, proposal: &Value) -> Result<(), String> {
    let Some(planning) = workflow_contract::planning_spec(state) else { return Ok(()); };
    if !state.receipts.contains_key(crate::development_sequence::REQUIRED) {
        return Ok(());
    }
    let spec = workflow_contract::context_for_approval(state);
    let requirements = spec["spec"]["requirements"].as_array().ok_or("缺少冻结的 Reviewer 需求")?;
    let plan = proposal["plan"].as_array().ok_or("缺少待审核详设")?;
    let serial = super::worker_design::required(state);
    let details = (if serial { &planning["worker_details"] } else { &proposal["design_details"] }).as_object()
        .ok_or("Worker 须在 design_details 逐条提供 T 编号及详设")?;
    let version = workflow_contract::version(state);
    let prior = state.receipts.get(RECEIPT).filter(|prior| prior["spec_version"] == *version);
    let mut rows = BTreeMap::new();
    for requirement in requirements {
        let number = workflow_contract::requirement_number(
            requirement["id"].as_str().ok_or("冻结需求缺少编号")?,
        );
        let tasks: Vec<_> = plan.iter().filter(|task| {
            super::worker_design::covers(task, requirement, &number)
        }).collect();
        if tasks.is_empty() && !serial {
            continue;
        }
        let detail = details.get(&number).ok_or_else(|| format!("design_details 缺少 {number}"))?;
        super::worker_design::validate_detail(&number, detail)?;
        let material = json!([version, requirement, proposal["design"], proposal["diagnosis"],
            proposal["execution_configuration"], detail, tasks]);
        let sha = digest(material.to_string().as_bytes());
        let review = if serial {
            let submitted_requirement = planning["spec"].as_array().into_iter().flatten()
                .find(|row| row["id"] == requirement["id"]).ok_or("逐条详设缺少原始规格")?;
            let detail_sha = super::worker_design::detail_digest(version, submitted_requirement, detail);
            Some(planning["approved_details"].get(&number).filter(|decision| {
                decision["verdict"] == "accept" && (decision["sha256"] == detail_sha
                    || original_detail_approval(state, &number, version, submitted_requirement, detail, decision))
            })
                .ok_or_else(|| format!("{number} 尚未通过逐条详设审核"))?)
        } else {
            prior.map(|old| &old["requirements"][&number]).filter(|row| {
                row["sha256"] == sha && row["review"]["verdict"] == "accept"
            }).map(|row| &row["review"])
        };
        rows.insert(number, json!({"sha256":sha,"requirement":requirement["id"],"detail":detail,"assignments":tasks.iter()
            .map(|task| &task["id"]).collect::<Vec<_>>(),"review":review}));
    }
    if details.keys().any(|number| !rows.contains_key(number)) {
        return Err("design_details 含有本轮方案之外的 T 编号".into());
    }
    state.receipts.insert(RECEIPT.into(), json!({
        "spec_version":version,"proposal":digest(proposal.to_string().as_bytes()),"requirements":rows,
        "sequential":true,"design":proposal["design"],"diagnosis":proposal["diagnosis"]
    }));
    Ok(())
}

// AM-CONTRACT SREV-02: 逐条结论提交后保持 coverage；总体审核、退回和历史提案沿原路由。
pub(crate) fn record(state: &mut RunCheckpoint, report: &Value) -> Result<bool, String> {
    let Some(mut current) = current(state).cloned() else {
        return if report["action"] == "accept_detail" {
            Err("当前方案没有逐条详设审核回执".into())
        } else {
            Ok(false)
        };
    };
    if report["spec_version"] != current["spec_version"] {
        return Err("逐条详设评审须原样返回当前 spec_version".into());
    }
    let continuation = state.receipts.get(crate::workflow_contract::pipeline::FOLLOWUP)
        .is_some_and(|receipt| receipt["proposal"] == current["proposal"]);
    if !continuation && !report["execution_configuration"].is_null()
        && report["execution_configuration"] != state.receipts[workflow_contract::PROPOSAL]["execution_configuration"]
    {
        return Err("当前 Reviewer 结论绑定 Worker 提交的检查配置；请退回修改后再逐条评审".into());
    }
    let decisions = report["design_reviews"].as_object()
        .ok_or("Reviewer 须在 design_reviews 逐条记录详设结论")?;
    if let Some((number, _)) = next(&current) {
        if !matches!(report["action"].as_str(), Some("accept_detail" | "revise"))
            || decisions.len() != 1 || !decisions.contains_key(number)
        {
            return Err(format!("当前须单独审核 {number}，全部逐条审核通过后才能总体接收"));
        }
    } else if report["action"] == "accept_detail" {
        return Err("已无待审详设，Reviewer 须给出总体结论".into());
    } else if current["sequential"] == true && report["action"] == "accept" && !decisions.is_empty() {
        return Err("逐条详设已审核完成，总体接收的 design_reviews 须为空".into());
    }
    let focused = next(&current).map(|(number, _)| number.to_owned());
    let rows = current["requirements"].as_object_mut().expect("controller review rows");
    if decisions.keys().any(|number| !rows.contains_key(number)) {
        return Err("design_reviews 引用了本轮方案之外的 T 编号".into());
    }
    let mut revised = false;
    for (number, row) in rows {
        let Some(decision) = decisions.get(number) else {
            if focused.is_some() || row["review"]["verdict"] == "accept" {
                continue;
            }
            return Err(format!("design_reviews 缺少 {number} 的独立结论"));
        };
        if decision.as_object().is_none_or(|fields| fields.len() != 3)
            || decision["sha256"] != row["sha256"]
            || !matches!(decision["verdict"].as_str(), Some("accept" | "revise"))
            || decision["evidence"].as_str().is_none_or(|text| text.trim().is_empty() || text.len() > 8000)
        {
            return Err(format!("{number} 详设结论须包含原样 sha256、accept 或 revise 及具体 evidence"));
        }
        if row["review"]["verdict"] == "accept" && decision["verdict"] == "accept" {
            continue;
        }
        revised |= decision["verdict"] == "revise";
        row["review"] = decision.clone();
    }
    if revised != (report["action"] == "revise") {
        return Err("总体详设结论须与逐条结论一致，退回须指明受影响的 T 编号".into());
    }
    current["summary"] = report["summary"].clone();
    current["requests"] = report["requests"].clone();
    let pending = report["action"] == "accept_detail";
    if pending {
        current["last_report"] = json!(report_digest(report));
    }
    let history = digest(json!([current,report]).to_string().as_bytes());
    state.receipts.insert(format!("{RECEIPT}/{history}"), json!({
        "spec_version":current["spec_version"],"proposal":current["proposal"],"requirement":focused,"report":report
    }));
    state.receipts.insert(RECEIPT.into(), current);
    Ok(pending)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_checkpoint::{RunBinding, RunBudget, RunPhase};

    #[test]
    fn approved_detail_survives_equivalent_default_fields_only_with_original_review_evidence() {
        let project = super::super::project_pipeline::edge_tests::Project::new();
        let state = project.state();
        let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({"binding":state.binding,
            "phase":"coverage","tasks":[],"accepted":[],"budget":{"authorized":{},"used":{}},"receipts":{}})).unwrap();
        let spec = json!({"spec":[{"id":"R1","criterion_id":"main:1","requirement":"交付文本","acceptance":"核对文本","check_ids":[]}]});
        workflow_contract::freeze_requirements(&mut checkpoint, workflow_contract::draft(&spec).unwrap().unwrap(), vec![]).unwrap();
        let version = workflow_contract::version(&checkpoint).clone();
        let detail = json!({"input":"文本","expected_output":"文件","solution":"写入","verification":"读取","conclusion":"可实施"});
        let original = &spec["spec"][0];
        let sha = super::super::worker_design::detail_digest(&version, original, &detail);
        let decision = json!({"sha256":sha,"verdict":"accept","evidence":"独立核对"});
        let mut normalized = original.clone();
        normalized["depends_on"] = json!([]);
        checkpoint.receipts.insert(crate::development_sequence::REQUIRED.into(), json!(true));
        checkpoint.receipts.insert(super::super::worker_design::REQUIRED.into(), json!(1));
        checkpoint.receipts.insert(workflow_contract::WORK_PLAN.into(), json!({"input_revision":state.binding.input_revision,
            "spec_version":version,"spec":[normalized],"worker_details":{"T-1":detail},"approved_details":{"T-1":decision}}));
        let proposal = json!({"plan":[],"design":"全局设计"});
        assert!(prepare(&mut checkpoint, &proposal).is_err());
        checkpoint.receipts.insert("/planning/worker-design-review/original".into(), json!({"spec_version":version,
            "submission":{"number":"T-1","requirement":original,"detail":detail,"sha256":sha},
            "report":{"input_revision":state.binding.input_revision,"spec_version":version,"action":"accept_detail","design_reviews":{"T-1":decision}}}));
        let valid = checkpoint.clone();
        for (pointer, value) in [("/submission/detail/solution", json!("改写实现")),
            ("/submission/requirement/acceptance", json!("弱化验收")),
            ("/report/input_revision", json!("old")),
            ("/report/action", json!("revise")),
            ("/report/design_reviews/T-1/verdict", json!("revise")),
            ("/submission/sha256", json!("forged"))] {
            let mut invalid = valid.clone();
            *invalid.receipts.get_mut("/planning/worker-design-review/original").unwrap().pointer_mut(pointer).unwrap() = value;
            assert!(prepare(&mut invalid, &proposal).is_err(), "{pointer}");
        }
        let mut invalid = valid.clone();
        invalid.receipts.get_mut(workflow_contract::WORK_PLAN).unwrap()["spec"][0] = Value::Null;
        assert!(!original_detail_approval(&invalid, "T-1", &version, &Value::Null, &detail, &decision));
        invalid = valid.clone();
        invalid.receipts.get_mut("/planning/worker-design-review/original").unwrap()["submission"]["requirement"] = Value::Null;
        assert!(prepare(&mut invalid, &proposal).is_err());
        prepare(&mut checkpoint, &proposal).unwrap();
    }

    #[test]
    fn post_accept_coverage_carries_forward_design_and_accepts_discovered_checks() {
        use crate::workflow_contract::{pipeline, PROPOSAL, WORK_PLAN};
        let mut state: RunCheckpoint = serde_json::from_value(json!({
            "binding":{"run_id":"design","input_revision":"input","candidate_id":"candidate"},
            "phase":"review","accepted":[],"tasks":[
                {"id":"PREP","depends_on":[],"criterion_ids":["main:1"]},
                {"id":"BUILD","depends_on":["PREP"],"criterion_ids":["main:1"],"requirement_number":"T-1"}
            ],"budget":{"authorized":{},"used":{"calls":9}},"receipts":{}
        })).unwrap();
        let spec = json!({"spec":[{"id":"R1","criterion_id":"main:1","requirement":"交付文本",
            "acceptance":"核对实际文本","check_ids":[]}]});
        workflow_contract::freeze_requirements(&mut state, workflow_contract::draft(&spec).unwrap().unwrap(), vec![]).unwrap();
        let requirement = &spec["spec"][0];
        let version = workflow_contract::version(&state).clone();
        let detail = json!({"input":"原始文本","expected_output":"交付文件","solution":"写入文本",
            "verification":"读取对比","conclusion":"准备完成后核对命令"});
        let sha = super::super::worker_design::detail_digest(&version, requirement, &detail);
        state.receipts.insert(crate::development_sequence::REQUIRED.into(), json!(true));
        state.receipts.insert(super::super::worker_design::REQUIRED.into(), json!(1));
        state.receipts.insert(WORK_PLAN.into(), json!({"input_revision":"input","spec_version":version,
            "spec":spec["spec"],"worker_details":{"T-1":detail},"approved_details":{}}));

        let proposal = json!({"plan":state.tasks,"design":"全局接口、数据流和检查矩阵"});
        let before = state.clone();
        let report = json!({"action":"accept","after_accept":"coverage"});
        assert!(pipeline::continuation(&mut state, &report).unwrap_err().contains("缺少当前规格"));
        assert!(prepare(&mut state, &proposal).unwrap_err().contains("T-1 尚未通过"));
        assert_eq!(state, before);
        state.receipts.get_mut(WORK_PLAN).unwrap()["approved_details"]["T-1"] =
            json!({"sha256":sha,"verdict":"accept","evidence":"逐条核对文件边界"});
        prepare(&mut state, &proposal).unwrap();
        assert_eq!(pipeline::continuation(&mut state, &report).unwrap(), Some(RunPhase::Coverage));
        assert_eq!(state.receipts[PROPOSAL]["plan"], json!([state.tasks[1]]));
        assert_eq!(state.receipts[PROPOSAL]["design"], proposal["design"]);
        assert!(next(current(&state).unwrap()).is_none());
        assert_eq!(state.budget, before.budget);
        let reviewer = json!({"action":"accept","spec_version":version,"design_reviews":{},
            "execution_configuration":{"version":1,"checks":{"check":"test -f app.txt"}}});
        assert!(!record(&mut state, &reviewer).unwrap());
        assert_eq!(current(&state).unwrap()["requirements"]["T-1"]["review"]["sha256"], sha);
        let changed = json!({"plan":state.tasks,"design":"重新提交的全局方案"});
        prepare(&mut state, &changed).unwrap();
        state.receipts.insert(PROPOSAL.into(), changed);
        assert!(record(&mut state, &reviewer).unwrap_err().contains("检查配置"));
    }

    #[test]
    fn stale_or_incomplete_design_decisions_leave_checkpoint_intact() {
        let mut state = RunCheckpoint {
            binding: RunBinding {
                run_id: "design".into(), input_revision: "input".into(), candidate_id: "candidate".into(),
            },
            phase: RunPhase::Coverage,
            tasks: vec![],
            accepted: vec![],
            budget: RunBudget { authorized: Default::default(), used: Default::default() },
            receipts: BTreeMap::new(),
        };
        let spec = json!({"spec":[{"id":"R1","criterion_id":"main:1","requirement":"交付文本",
            "acceptance":"核对实际文本","check_ids":[]} ]});
        workflow_contract::freeze_requirements(&mut state, workflow_contract::draft(&spec).unwrap().unwrap(), vec![]).unwrap();
        state.receipts.insert(crate::development_sequence::REQUIRED.into(), json!(true));
        state.receipts.insert(workflow_contract::WORK_PLAN.into(), json!({"input_revision":"input"}));
        let mut proposal = json!({"plan":[{"id":"BUILD","criterion_ids":["main:1"]}]});
        assert!(prepare(&mut state, &proposal).unwrap_err().contains("逐条"));
        proposal["design_details"] = json!({"T-1":{"solution":"写入文本","verification":"读取对比"}});
        prepare(&mut state, &proposal).unwrap();
        state.receipts.insert(workflow_contract::PROPOSAL.into(), proposal.clone());
        let version = workflow_contract::version(&state).clone();
        let hash = state.receipts[RECEIPT]["requirements"]["T-1"]["sha256"].clone();
        let mut report = json!({"action":"accept_detail","spec_version":"invalid","design_reviews":{}});
        let original = state.clone();
        assert!(record(&mut state, &report).unwrap_err().contains("spec_version"));
        report["spec_version"] = version.clone();
        assert!(record(&mut state, &report).unwrap_err().contains("单独审核 T-1"));
        report["design_reviews"]["T-2"] = json!({});
        assert!(record(&mut state, &report).unwrap_err().contains("单独审核 T-1"));
        report["design_reviews"] = json!({"T-1":{"sha256":"obsolete","verdict":"accept","evidence":"核对文本"}});
        assert!(record(&mut state, &report).unwrap_err().contains("原样 sha256"));
        report["design_reviews"]["T-1"]["sha256"] = hash;
        report["design_reviews"]["T-1"]["verdict"] = json!("revise");
        assert!(record(&mut state, &report).unwrap_err().contains("总体详设结论"));
        report["execution_configuration"] = json!({"version":1});
        assert!(record(&mut state, &report).unwrap_err().contains("检查配置"));
        assert_eq!(state, original);
        report["execution_configuration"] = Value::Null;
        report["design_reviews"]["T-1"]["verdict"] = json!("accept");
        assert!(record(&mut state, &report).unwrap());
        assert!(already_routed(&state, &report));
        report["action"] = json!("accept");
        assert!(!already_routed(&state, &report));
        assert!(record(&mut state, &report).unwrap_err().contains("须为空"));
        assert!(!record(&mut state, &json!({"action":"accept","design_reviews":{},"spec_version":version})).unwrap());
        assert_eq!(state.receipts[RECEIPT]["requirements"]["T-1"]["review"]["verdict"], "accept");
        prepare(&mut state, &proposal).unwrap();
        assert_eq!(state.receipts[RECEIPT]["requirements"]["T-1"]["review"]["verdict"], "accept");
        proposal["design_details"]["T-1"]["verification"] = json!("核对新的验证步骤");
        prepare(&mut state, &proposal).unwrap();
        assert!(state.receipts[RECEIPT]["requirements"]["T-1"]["review"].is_null());
    }
}
