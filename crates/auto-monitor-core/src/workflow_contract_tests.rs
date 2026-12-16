use super::*;
use crate::run_checkpoint::{RunBinding, RunBudget};

fn requirements() -> Vec<Requirement> {
    draft(&json!({"spec":[
        {"id":"R1","criterion_id":"main:1","requirement":"交付公开行为","acceptance":"返回指定结果","check_ids":["behavior"]},
        {"id":"R2","criterion_id":"req:1:1","requirement":"完成验收","acceptance":"验证完整流程","check_ids":["regression"]}
    ]})).unwrap().unwrap()
}

fn task(id: &str, dependencies: &[&str], criteria: &[&str]) -> RunTask {
    serde_json::from_value(json!({"id":id,"depends_on":dependencies,"criterion_ids":criteria}))
        .unwrap()
}

fn checkpoint() -> RunCheckpoint {
    let mut state = RunCheckpoint {
        binding: RunBinding {
            run_id: "run".into(),
            candidate_id: "candidate".into(),
            input_revision: "input".into(),
        },
        phase: RunPhase::Review,
        tasks: vec![
            task("BUILD", &[], &["main:1"]),
            task("VERIFY", &["BUILD"], &["main:1", "req:1:1"]),
        ],
        accepted: vec![],
        budget: RunBudget {
            authorized: Default::default(),
            used: serde_json::from_value(json!({"calls":7})).unwrap(),
        },
        receipts: Default::default(),
    };
    freeze_requirements(&mut state, requirements(), vec![]).unwrap();
    pass(&mut state);
    state
}

fn pass(state: &mut RunCheckpoint) {
    let id = state.next_pending().unwrap().id.clone();
    finish_verification(state,json!({"passed":true,"tree":"verified-tree","task_id":id,
        "binding":state.binding,"spec_version":version(state),"checks":[{"check_id":"behavior","passed":true}]})).unwrap();
}

fn raise(state: &mut RunCheckpoint) {
    review(state,&json!({"action":"revise","issues":[{"id":"I-1","ref_requirement":"R1","severity":"blocker","evidence":"src/main.rs:10 实际行为未满足要求","status":"open"}]})).unwrap();
}

#[test]
fn new_incremental_coverage_rules_require_all_changed_lines() {
    let mut state = checkpoint();
    state.receipts.remove(SPEC);
    state.phase = RunPhase::Plan;
    let mut report = json!({"spec":requirements()});
    report["spec"][0]["diff_coverage"] = json!({"check_id":"behavior","paths":["src"]});
    let proposed = draft(&report).unwrap().unwrap();
    assert_eq!(
        proposed[0].diff_coverage.as_ref().unwrap().minimum_percent,
        100
    );
    validate_new_coverage_rules(&state, &proposed).unwrap();

    report["spec"][0]["diff_coverage"]["minimum_percent"] = json!(80);
    let historical = draft(&report).unwrap().unwrap();
    assert!(validate_new_coverage_rules(&state, &historical)
        .unwrap_err()
        .contains("100%"));
    freeze_requirements(&mut state, historical.clone(), vec![]).unwrap();
    validate_new_coverage_rules(&state, &historical).unwrap();
    report["spec"][0]["diff_coverage"]["paths"] = json!(["src/lib.rs"]);
    let narrowed = draft(&report).unwrap().unwrap();
    assert!(validate_new_coverage_rules(&state, &narrowed).is_err());
}

#[test]
fn planned_fix_and_omitted_issue_never_close_without_verified_explicit_decision() {
    let mut state = checkpoint();
    raise(&mut state);
    respond(
        &mut state,
        &json!({"responses":[{"id":"I-1","decision":"fix","evidence":"返回可写实施阶段修正分支"}]}),
    )
    .unwrap();
    assert_eq!(
        context(&state).unwrap()["issues"]["I-1"]["status"],
        "fix_planned"
    );
    let closure = json!({"action":"accept","issues":[],"issue_closures":[{"id":"I-1","evidence":"核对真实修复与检查","candidate_tree":"verified-tree"}]});
    assert!(review(&mut state, &closure).is_err());
    pass(&mut state);
    assert_eq!(
        context(&state).unwrap()["issues"]["I-1"]["status"],
        "fix_submitted"
    );
    assert!(review(&mut state, &json!({"action":"accept","issues":[]})).is_err());
    let mut stale = closure.clone();
    stale["issue_closures"][0]["candidate_tree"] = json!("old-tree");
    assert!(review(&mut state, &stale).is_err());
    review(&mut state, &closure).unwrap();
    assert_eq!(
        context(&state).unwrap()["issues"]["I-1"]["status"],
        "resolved"
    );
}

#[test]
fn referee_order_to_fix_is_not_a_completed_repair() {
    let mut state = checkpoint();
    raise(&mut state);
    respond(
        &mut state,
        &json!({"responses":[{"id":"I-1","decision":"dispute","evidence":"请求核对冻结需求"}]}),
    )
    .unwrap();
    rule(
        &mut state,
        &json!({"rulings":[{"id":"I-1","decision":"fix","reason":"需求明确，需要真实修复"}]}),
    )
    .unwrap();
    assert_eq!(state.phase, RunPhase::Execute);
    assert_eq!(
        context(&state).unwrap()["issues"]["I-1"]["status"],
        "fix_planned"
    );
    assert!(review(&mut state, &json!({"action":"accept","issues":[]})).is_err());
}

#[test]
fn spec_change_migrates_issues_invalidates_acceptance_and_preserves_history_and_budget() {
    let mut state = checkpoint();
    state.accepted.push("BUILD".into());
    pass(&mut state);
    raise(&mut state);
    let key = ledger_key(&state).unwrap();
    let mut old = ledger(&state).unwrap();
    old.rounds = 3;
    old.issues.insert(
        "I-2".into(),
        Issue {
            id: "I-2".into(),
            ref_requirement: Some("R2".into()),
            severity: Severity::Minor,
            evidence: "未受影响的记录".into(),
            status: Status::Open,
            file: None,
            kind: None,
        },
    );
    state.receipts.insert(key.clone(), json!(old));
    let old_version = version(&state).as_str().unwrap().to_owned();
    state.receipts.insert(CHANGE.into(),json!({"request":{"ref_requirements":["R1"],"change":"澄清公开行为","reason":"保持验收范围"},"ruling":{"approved":true,"reason":"批准"}}));
    let mut next = requirements();
    next[0].requirement = "交付澄清后的公开行为".into();
    freeze_requirements(&mut state, next, vec![]).unwrap();
    assert_ne!(version(&state), &json!(old_version));
    assert_eq!(state.accepted, vec!["BUILD"]);
    assert_eq!(state.budget.used["calls"], 7);
    assert!(!state.receipts.contains_key(GATE));
    assert_eq!(state.receipts[&key]["rounds"], 3);
    assert_eq!(
        state.receipts[&key]["issues"]["I-1"]["status"],
        "superseded"
    );
    assert_eq!(state.receipts[&key]["issues"]["I-2"]["status"], "open");
    assert_eq!(
        state.receipts["/contract/revalidation"]["pending"]["BUILD"],
        json!(["main:1"])
    );
    assert_eq!(state.next_pending().unwrap().id, "VERIFY");
    assert!(state
        .receipts
        .keys()
        .any(|id| id.starts_with(&format!("/contract/issues-history/{old_version}/"))));
    pass(&mut state);
    review(&mut state, &json!({"action":"accept","issues":[]})).unwrap();
    assert_eq!(
        state.receipts["/contract/revalidation"]["pending"],
        json!({})
    );
}

#[test]
fn stale_acceptance_blocks_unrelated_dependents_until_covering_revalidation() {
    let mut state = checkpoint();
    state.accepted.push("BUILD".into());
    state
        .tasks
        .insert(1, task("UNRELATED", &["BUILD"], &["req:1:1"]));
    state.receipts.insert(
        "/contract/revalidation".into(),
        json!({"pending":{"BUILD":["main:1"]}}),
    );
    assert_eq!(state.next_pending().unwrap().id, "VERIFY");
    state.receipts.get_mut("/contract/revalidation").unwrap()["pending"] = json!({});
    assert_eq!(state.next_pending().unwrap().id, "UNRELATED");
}

#[test]
fn spec_migration_failure_is_atomic_when_revalidation_has_no_owner() {
    let mut state = checkpoint();
    state.accepted.push("BUILD".into());
    state.tasks[1] = task("VERIFY", &["BUILD"], &["req:1:1"]);
    state.receipts.insert(CHANGE.into(),json!({"request":{"ref_requirements":["R1"],"change":"修订","reason":"澄清"},"ruling":{"approved":true,"reason":"批准"}}));
    let mut next = requirements();
    next[0].requirement = "澄清后的要求".into();
    let before = state.clone();
    assert!(freeze_requirements(&mut state, next, vec![])
        .unwrap_err()
        .contains("剩余计划"));
    assert_eq!(state, before);
}

#[test]
fn replanning_cannot_retire_required_revalidation() {
    let mut state = checkpoint();
    state.accepted.push("BUILD".into());
    state.receipts.insert(
        "/contract/revalidation".into(),
        json!({"pending":{"BUILD":["main:1"]}}),
    );
    state.tasks[1] = task("VERIFY", &["BUILD"], &["req:1:1"]);
    assert!(freeze(&mut state, &json!({"spec":requirements()}))
        .unwrap_err()
        .contains("不能删除或缩小"));
}

#[test]
fn new_input_carries_unresolved_issues_and_consumed_rounds_without_resetting_history() {
    let mut state = checkpoint();
    raise(&mut state);
    let old_key = ledger_key(&state).unwrap();
    state.binding.input_revision = "new-input".into();
    freeze_requirements(&mut state, requirements(), vec![]).unwrap();
    let new_key = ledger_key(&state).unwrap();
    assert_ne!(old_key, new_key);
    assert_eq!(state.receipts[&new_key]["issues"]["I-1"]["status"], "open");
    assert_eq!(
        state.receipts[&new_key]["rounds"],
        state.receipts[&old_key]["rounds"]
    );
    assert_eq!(state.budget.used["calls"], 7);
    assert!(!state.receipts.contains_key(GATE));
}

#[test]
fn user_revision_replans_after_arbitration_and_requires_new_verification() {
    let mut state = checkpoint();
    state.accepted.push("BUILD".into());
    pass(&mut state);
    raise(&mut state);
    let old_key = ledger_key(&state).unwrap();
    state.receipts.get_mut(&old_key).unwrap()["rounds"] = json!(5);
    state.receipts.insert(REQUIRED.into(), json!(true));
    state.receipts.insert(
        CHANGE.into(),
        json!({
            "request":{"ref_requirements":["R2"],"change":"另一个范围","reason":"先前的角色请求"},
            "ruling":{"approved":true,"reason":"按原输入裁定"}
        }),
    );
    // The previous plan is complete when the operator adds the revision.
    state.tasks.truncate(1);
    state.binding.input_revision = "operator-revision".into();
    let mut next = requirements();
    next[0].requirement = "按用户补充的仲裁结果修正公开行为".into();

    // Reviewer validates the draft before Worker can add any assignments.
    let mut draft = state.clone();
    draft.phase = RunPhase::Plan;
    freeze_requirements(&mut draft, next.clone(), vec![]).unwrap();
    assert_eq!(draft.accepted, vec!["BUILD"]);
    assert_eq!(
        draft.receipts["/contract/revalidation"]["pending"]["BUILD"],
        json!(["main:1"])
    );

    state.phase = RunPhase::SpecCheck;
    freeze_requirements(&mut state, next.clone(), vec![]).unwrap();
    assert_eq!(state.accepted, vec!["BUILD"]);
    assert_eq!(state.budget.used["calls"], 7);
    assert_eq!(state.receipts[&old_key]["rounds"], 5);
    assert_eq!(
        state.receipts["/contract/revalidation"]["pending"]["BUILD"],
        json!(["main:1"])
    );
    assert!(!state.receipts.contains_key(CHANGE));
    assert!(state
        .receipts
        .contains_key(&format!("{CHANGE}/{}", version(&state).as_str().unwrap())));
    assert!(validate_revalidation_scope(&state).is_err());
    state.phase = RunPhase::Coverage;
    state
        .tasks
        .push(task("VERIFY", &["BUILD"], &["main:1", "req:1:1"]));
    freeze(&mut state, &json!({"spec":next})).unwrap();
    assert!(may_attempt(&state, 5).unwrap());
    assert!(!verified(&state));
}

#[test]
fn managed_review_uses_finding_identity_and_does_not_block_on_out_of_scope_issues() {
    let mut state = checkpoint();
    state.receipts.insert(crate::agent_workflow::plan_approval::REQUIRED.into(), json!(true));
    review(&mut state, &json!({"action":"accept","issues":[{
        "id":"I-1","ref_requirement":"unknown","severity":"blocker","evidence":"额外的样式建议","status":"open"
    }]})).unwrap();
    assert_eq!(context(&state).unwrap()["issues"]["I-1"]["severity"], "minor");
    for (id,evidence) in [("I-2","实际输出未满足验收项"),("I-3","换一种说法描述同一错误")] {
        state.phase=RunPhase::Review;
        review(&mut state, &json!({"action":"revise","issues":[{
            "id":id,"ref_requirement":"R1","severity":"blocker","evidence":evidence,
            "status":"open","file":"src/main.rs","kind":"logic"
        }]})).unwrap();
    }
    assert_eq!(state.phase, RunPhase::Arbitrate);
    assert_eq!(context(&state).unwrap()["disputes"][0]["issue"]["id"], "I-2");
}

#[test]
fn acceptance_script_shell_preserves_old_receipts_and_binds_new_versions() {
    let original=json!([{"id":"A-1","source":"exit 0"}]);
    let posix=acceptance_tests(&json!({"acceptance_tests":original})).unwrap();
    assert_eq!(json!(posix),original);
    let windows=acceptance_tests(&json!({"acceptance_tests":[{"id":"A-1","source":"exit 0","shell":"powershell"}]})).unwrap();
    assert_ne!(posix,windows);
    let mut state = checkpoint();
    let mut spec=requirements();
    spec[0].check_ids.push("A-1".into());
    // Build the original frozen revision with the legacy script shape.
    state.receipts.remove(SPEC);
    freeze_requirements(&mut state,spec.clone(),posix).unwrap();
    state.binding.input_revision = "new-shell".into();
    assert_eq!(revised_requirements(&state,&spec,&windows).unwrap().unwrap(),BTreeSet::from(["R1".into()]));
}

#[test]
fn staged_checks_preserve_final_obligations_and_historical_fallback() {
    let state = checkpoint();
    let mut assignment = task("PREP", &[], &["main:1", "req:1:1"]);
    assignment.contract.insert("delivery_scope".into(), json!("module"));
    assignment.contract.insert("check_ids".into(), json!(["behavior"]));
    let checks = verification_requirements(&state, &assignment).unwrap();
    assert_eq!(checks.iter().flat_map(|row| row.check_ids.clone()).collect::<Vec<_>>(), ["behavior"]);
    assert_eq!(requirements_for(&state, &assignment).unwrap().len(), 2);
    assignment.contract.insert("delivery_scope".into(), json!("requirement"));
    assert_eq!(verification_requirements(&state, &assignment).unwrap()[1].check_ids, ["regression"]);
    assignment.contract.insert("delivery_scope".into(), json!("module"));
    assignment.contract.insert("check_ids".into(), json!([]));
    assert_eq!(verification_requirements(&state, &assignment).unwrap()[1].check_ids, ["regression"]);
}

#[test]
fn structured_worker_can_replan_without_changing_frozen_requirements() {
    let mut state = checkpoint();state.phase = RunPhase::Execute;
    let mut report = json!({"action":"replan","spec_version":version(&state),"requests":["准备阶段只验文档，保留后续完整业务验收"]});
    verify_report(&state, &report).unwrap();
    report["spec"] = state.receipts[SPEC]["requirements"].clone();verify_report(&state, &report).unwrap();
    report["spec"][0]["acceptance"] = json!("弱化验收");
    assert!(verify_report(&state, &report).unwrap_err().contains("修改冻结需求"));
    report["action"]=json!("dispatch");assert!(verify_report(&state, &report).unwrap_err().contains("执行阶段须返回"));
}

#[test]
fn obsolete_future_gates_recheck_the_saved_candidate_without_resetting_budget() {
    let mut state=checkpoint();state.phase=RunPhase::Execute;
    state.tasks[0].contract.insert("criterion_ids".into(),json!(["main:1","req:1:1"]));
    state.tasks[0].contract.insert("delivery_scope".into(),json!("module"));
    state.tasks[0].contract.insert("check_ids".into(),json!(["behavior"]));
    let old=json!({"binding":state.binding,"spec_version":version(&state),"task_id":"BUILD","passed":false,
        "tree":"saved-tree","checks":[{"check_id":"regression","passed":false,"detail":"后续 App 尚未实现"}]});
    finish_verification(&mut state,old.clone()).unwrap();let before=state.budget.clone();
    assert!(recheck_staged_candidate(&mut state).unwrap());assert_eq!(state.phase,RunPhase::Verify);assert_eq!(state.budget,before);
    assert!(state.receipts.iter().any(|(key,value)|key.starts_with("/contract/verification-history/")&&value==&old));
    assert!(!recheck_staged_candidate(&mut state).unwrap());
    pass(&mut state);assert_eq!(context(&state).unwrap()["issues"]["gate:regression"]["status"],"superseded");
    assert_eq!(state.budget,before);
    let mut real=old;real["checks"][0]["check_id"]=json!("behavior");finish_verification(&mut state,real).unwrap();
    assert!(!recheck_staged_candidate(&mut state).unwrap());
}

#[test]
fn staged_recovery_accepts_a_renumbered_checked_tree_but_refuses_other_bindings() {
    let mut state=checkpoint();state.phase=RunPhase::Execute;
    state.tasks[0].contract.insert("criterion_ids".into(),json!(["main:1","req:1:1"]));
    state.tasks[0].contract.insert("delivery_scope".into(),json!("module"));
    state.tasks[0].contract.insert("check_ids".into(),json!(["behavior"]));
    let old=json!({"binding":state.binding,"spec_version":version(&state),"task_id":"BUILD","repository":"main",
        "passed":false,"tree":"submitted-tree","checks":[{"check_id":"regression","passed":false}]});
    finish_verification(&mut state,old).unwrap();
    state.binding.candidate_id="submitted-tree".into();
    let original=state.clone();
    for field in ["run_id","input_revision"] {
        let mut stale=original.clone();stale.receipts.get_mut(GATE).unwrap()["binding"][field]=json!("other");
        let before=stale.clone();assert!(!recheck_staged_candidate(&mut stale).unwrap());assert_eq!(stale,before);
    }
    let mut wrong_repository=original.clone();wrong_repository.receipts.get_mut(GATE).unwrap()["repository"]=json!("other");
    assert!(!recheck_staged_candidate(&mut wrong_repository).unwrap());
    let mut wrong_tree=original.clone();wrong_tree.binding.candidate_id="other-tree".into();assert!(!recheck_staged_candidate(&mut wrong_tree).unwrap());
    assert!(recheck_staged_candidate(&mut state).unwrap());
    let mut client=original;client.tasks[0].contract.insert("repository".into(),json!("client"));
    client.binding.candidate_id="client:submitted-tree".into();client.receipts.get_mut(GATE).unwrap()["repository"]=json!("client");
    assert!(recheck_staged_candidate(&mut client).unwrap());
}
