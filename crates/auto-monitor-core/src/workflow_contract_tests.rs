use super::*;
use crate::run_checkpoint::{RunBinding, RunBudget};

#[test]
fn replanning_resolves_referenced_scripts_without_replacing_explicit_changes() {
    let mut state = checkpoint();
    let original = json!({"id":"A-8","source":"printf original"});
    let syntax = json!({"id":"A-2","source":"printf syntax"});
    let unused = json!({"id":"A-4","source":"printf unused"});
    state.receipts.insert(TESTS.into(), json!([original, syntax, unused]));
    let proposal = json!({"spec":[{"id":"R1","criterion_id":"main:1",
        "requirement":"保留原检查","acceptance":"检查脚本完整",
        "check_ids":["A-8"],"precheck_ids":["A-2:syntax"]}],
        "acceptance_tests":[{"id":"A-8","source":"printf changed"}]});
    let requirements = draft(&proposal).unwrap().unwrap();
    let resolved = replanning_tests(&state, &proposal, &requirements).unwrap();
    assert_eq!(json!(resolved), json!([proposal["acceptance_tests"][0], syntax]));
    assert_eq!(state.receipts[TESTS], json!([original, syntax, unused]));

    let explicit = json!({"acceptance_tests":[original]});
    assert_eq!(json!(replanning_tests(&state, &explicit, &[]).unwrap()), json!([original]));

    let mut oversized = proposal.clone();
    oversized["acceptance_tests"] = json!((10..40).map(|id| {
        json!({"id":format!("A-{id}"),"source":"printf new"})
    }).collect::<Vec<_>>());
    assert!(replanning_tests(&state, &oversized, &requirements).unwrap_err().contains("最多 30 个"));
}

#[test]
fn shared_interfaces_are_bound_to_the_frozen_spec() {
    let mut state = checkpoint();
    let mut report = json!({"spec":state.receipts[SPEC]["requirements"], "shared_interfaces":[]});
    let rows = draft(&report).unwrap().unwrap();
    assert!(shared_interfaces(&report, &rows).unwrap().is_empty());
    let numbers: Vec<_> = rows.iter().map(|row| requirement_number(&row.id)).collect();
    report["shared_interfaces"] = json!([{"id":"input","contract":"返回当前任务的结构化输入","requirements":numbers}]);
    let valid = shared_interfaces(&report, &rows).unwrap();
    let original = state.clone();
    assert!(freeze_requirements_with_interfaces(&mut state, rows.clone(), vec![], valid.clone()).is_err());
    assert_eq!(state, original);
    state.binding.input_revision = "new-input".into();
    freeze_requirements_with_interfaces(&mut state, rows.clone(), vec![], valid).unwrap();
    assert_eq!(state.receipts[SPEC]["shared_interfaces"], report["shared_interfaces"]);
    state.receipts.insert(CHANGE.into(), json!({
        "request":{"ref_requirements":["R1"],"change":"澄清首条结果","reason":"核对输入"},
        "ruling":{"approved":true,"reason":"批准首条范围"}
    }));
    let mut changed_rows = rows.clone();
    changed_rows[0].requirement = "返回经过澄清的输入".into();
    report["shared_interfaces"][0]["contract"] = json!("更新两条需求共同依赖的返回结构");
    let changed_interfaces = shared_interfaces(&report, &changed_rows).unwrap();
    let before = state.clone();
    assert!(freeze_requirements_with_interfaces(&mut state, changed_rows, vec![], changed_interfaces)
        .unwrap_err().contains("未获变更批准"));
    assert_eq!(state, before);
    report["shared_interfaces"][0]["requirements"][0] = json!("T-999");
    assert!(shared_interfaces(&report, &rows).is_err());
}

#[test]
fn reviewer_dependencies_require_distinct_existing_acyclic_requirements() {
    let original = json!({"spec":[
        {"id":"R1","criterion_id":"main:1","requirement":"原始数据","acceptance":"数据可读","check_ids":[]},
        {"id":"R2","criterion_id":"main:2","requirement":"汇总数据","acceptance":"核对总数","check_ids":[]}
    ]});
    let mut report = original.clone();
    report["spec"][1]["depends_on"] = json!(["T-1"]);
    assert!(draft(&report).unwrap().is_some());
    assert!(json!(draft(&original).unwrap())[0].get("depends_on").is_none());
    report["spec"][0]["depends_on"] = json!(["T-2"]);
    assert!(draft(&report).err().unwrap().contains("cycle"));
    report["spec"][0]["depends_on"] = json!(["T-3"]);
    assert!(draft(&report).err().unwrap().contains("T-3"));
    report["spec"][0]["depends_on"] = json!(["T-2", "T-2"]);
    assert!(draft(&report).err().unwrap().contains("重复编号"));
    report["spec"][0]["depends_on"] = json!([]);
    report["spec"][0]["criterion_id"] = json!("main:2");
    assert!(draft(&report).unwrap().is_some());
}

#[test]
fn business_dependencies_require_all_prerequisite_deliveries_even_after_restart() {
    let mut state = checkpoint();
    let mut frozen = state.receipts[SPEC]["requirements"].clone();
    frozen[1]["depends_on"] = json!([requirement_number(frozen[0]["id"].as_str().unwrap())]);
    state.receipts.get_mut(SPEC).unwrap()["requirements"] = frozen.clone();
    let first = &frozen[0]["criterion_id"];
    let second = &frozen[1]["criterion_id"];
    let mut plan = vec![
        json!({"id":"preparation","development_stage":"design_document","depends_on":[],"criterion_ids":[first,second]}),
        json!({"id":"first","depends_on":["preparation"],"criterion_ids":[first]}),
        json!({"id":"module-check","kind":"verification","delivery_scope":"module","depends_on":["first"],"criterion_ids":[first]}),
        json!({"id":"second","depends_on":["module-check"],"criterion_ids":[second]}),
        json!({"id":"final","kind":"verification","delivery_scope":"requirement","depends_on":["second"],"criterion_ids":[first,second]})
    ];
    assert!(validate_assignment_dependencies(&state, &plan).is_ok());
    plan[3]["depends_on"] = json!(["first"]);
    assert!(validate_assignment_dependencies(&state, &plan).unwrap_err().contains("second"));
    plan[3]["depends_on"] = json!(["preparation"]);
    let mut only_preparation = plan.clone();
    only_preparation.drain(1..3);
    assert!(validate_assignment_dependencies(&state, &only_preparation).unwrap_err().contains("second"));
    plan[3]["depends_on"] = json!(["module-check"]);
    assert!(validate_assignment_dependencies(&state, &[json!({"id":"combined","depends_on":[],"criterion_ids":[first,second]})]).is_err());
    state.tasks = serde_json::from_value(json!(plan[..3])).unwrap();
    state.accepted = vec!["preparation".into(),"first".into(),"module-check".into()];
    let before = state.clone();
    assert!(validate_assignment_dependencies(&state, &plan[3..]).is_ok());
    assert_eq!(state, before);
}

#[test]
fn preparation_rounds_preserve_cumulative_failures_and_cannot_restart_on_candidate_or_path_changes() {
    let mut state = checkpoint();
    let task = &mut state.tasks[0];
    task.contract.insert("development_stage".into(), json!("design_document"));
    task.contract.insert("development_artifact".into(), json!("docs/design.json"));
    let ledger_id = ledger_key(&state).unwrap();
    state.receipts.insert(ledger_id.clone(), json!({"issues":{},"responses":{},"rulings":{},"rounds":9}));
    let budget = state.budget.clone();
    assert!(may_attempt(&state, 5).unwrap());
    for _ in 0..5 { finish_verification(&mut state,json!({"passed":true,"checks":[]})).unwrap(); }
    assert_eq!(state.receipts[&ledger_id]["rounds"],14);
    assert_eq!(state.budget,budget);
    assert!(!may_attempt(&state, 5).unwrap());
    state.binding.candidate_id="different-candidate".into();
    state.tasks[0].contract.insert("development_artifact".into(),json!("docs/renamed.json"));
    assert!(!may_attempt(&state, 5).unwrap());
    state.tasks[0].contract.insert("development_stage".into(),json!("scaffold"));
    assert!(may_attempt(&state, 5).unwrap());
    state.receipts.get_mut(&ledger_id).unwrap()["repeated_gate_failures"]=json!(3);
    assert!(!may_attempt(&state, 5).unwrap());
    state.tasks[0].contract.remove("development_stage");
    assert!(!may_attempt(&state, 5).unwrap());
    state.tasks.clear();
    assert!(preparation_round_key(&state).is_none());
}

#[test]
fn acceptance_continuation_validates_defaults_overrides_and_terminal_boundaries() {
    let mut state = checkpoint();
    let original = state.clone();
    for value in [json!({}), json!({"after_accept":null}), json!({"after_accept":"continue"})] {
        assert_eq!(pipeline::validate_continuation(&state, &value).unwrap(), "continue");
        assert_eq!(pipeline::continuation(&mut state, &value).unwrap(), None);
        assert_eq!(state, original);
    }
    state.tasks[0].contract.insert("after_accept".into(), json!("coverage"));
    assert_eq!(pipeline::validate_continuation(&state, &Value::Null).unwrap(), "coverage");
    assert_eq!(pipeline::validate_continuation(&state, &json!({"after_accept":null})).unwrap(), "coverage");
    assert_eq!(pipeline::validate_continuation(&state, &json!({"after_accept":"continue"})).unwrap(), "continue");
    let mut automatic = state.clone();
    assert_eq!(pipeline::continuation(&mut automatic, &Value::Null).unwrap(), Some(RunPhase::Coverage));
    assert!(automatic.receipts[PROPOSAL]["summary"].is_string());
    assert_eq!(automatic.receipts[PROPOSAL]["evidence"], json!([]));
    for value in [json!("plan"), json!(true), json!(7), json!({}), json!([])] {
        assert!(pipeline::validate_continuation(&state, &json!({"after_accept":value})).is_err());
    }
    state.tasks[0].contract.insert("after_accept".into(), Value::Null);
    assert!(pipeline::validate_continuation(&state, &Value::Null).is_err());
    state.tasks[0].contract.insert("after_accept".into(), json!("coverage"));
    state.accepted.push("VERIFY".into());
    let before = state.clone();
    assert!(pipeline::continuation(&mut state, &Value::Null).unwrap_err().contains("后续派单"));
    assert_eq!(state, before);
    state.accepted.push("BUILD".into());
    assert!(pipeline::validate_continuation(&state, &Value::Null).unwrap_err().contains("缺少当前派单"));
}

#[test]
fn coverage_continuation_retains_frozen_spec_checks_and_remaining_task_identity() {
    let mut state = checkpoint();
    let before = state.clone();
    let report = json!({"action":"accept","summary":"准备完成，审核后续阶段",
        "evidence":["原候选回执"],"after_accept":"coverage"});
    assert_eq!(pipeline::continuation(&mut state, &report).unwrap(), Some(RunPhase::Coverage));
    let proposal = &state.receipts[PROPOSAL];
    assert_eq!(proposal["plan"], json!([before.tasks[1]]));
    assert_eq!(proposal["spec"], before.receipts[SPEC]["requirements"]);
    assert_eq!(proposal["acceptance_tests"], before.receipts[TESTS]);
    assert_eq!(state.budget, before.budget);
    assert_eq!(state.accepted, before.accepted);
    assert_eq!(state.tasks, before.tasks);
    assert_eq!(state.receipts[pipeline::FOLLOWUP]["binding"], json!(before.binding));
    assert_eq!(state.receipts[pipeline::FOLLOWUP]["spec_version"], *version(&before));
    let context = pipeline::context(&state).unwrap();
    assert_eq!(context["supported_after_accept"], json!(["continue", "coverage"]));
    assert_eq!(context["supports_execution_configuration"], true);
}

#[test]
fn final_requirement_cannot_hide_frozen_checks_with_an_integration_selector() {
    let mut state=checkpoint();
    state.tasks[0].contract.insert("delivery_scope".into(),json!("module"));
    state.tasks[0].contract.insert("check_ids".into(),json!(["preparation"]));
    state.tasks[0].contract.insert("integration_check_ids".into(),json!(["preparation"]));
    let preparation=pipeline::integration_checks(&state,&state.tasks[0]).unwrap();
    assert_eq!(preparation,BTreeSet::from(["preparation".to_owned()]));
    state.accepted.push("BUILD".into());
    state.tasks[1].contract.insert("delivery_scope".into(),json!("requirement"));
    state.tasks[1].contract.insert("integration_check_ids".into(),json!(["preparation"]));
    let final_checks=pipeline::integration_checks(&state,&state.tasks[1]).unwrap();
    assert!(final_checks.contains("behavior"));
    assert!(final_checks.contains("preparation"));
}

#[test]
fn review_boundaries_reject_missing_failed_stale_and_unfrozen_gates_without_writes() {
    use crate::{run_checkpoint::{create_run, open_run}, supervisor::{advance_role, route_report, ReportRole}};
    for variant in ["missing", "failed", "task", "candidate", "input", "spec", "stale-spec", "unfrozen", "no-task"] {
        let mut state = checkpoint();
        let id = state.next_pending().unwrap().id.clone();
        state.receipts.insert(id.clone(), json!({"action":"submit","task_id":id,
            "candidate_id":state.binding.candidate_id,"input_revision":state.binding.input_revision}));
        match variant {
            "missing" => { state.receipts.remove(GATE); }
            "failed" => state.receipts.get_mut(GATE).unwrap()["passed"] = json!(false),
            "task" => state.receipts.get_mut(GATE).unwrap()["task_id"] = json!("OTHER"),
            "candidate" => state.receipts.get_mut(GATE).unwrap()["binding"]["candidate_id"] = json!("old"),
            "input" => state.receipts.get_mut(GATE).unwrap()["binding"]["input_revision"] = json!("old"),
            "spec" => state.receipts.get_mut(GATE).unwrap()["spec_version"] = json!("old"),
            "stale-spec" => state.receipts.get_mut(SPEC).unwrap()["input_revision"] = json!("old"),
            "unfrozen" => { state.receipts.remove(SPEC); state.receipts.insert(REQUIRED.into(), json!(true)); }
            "no-task" => state.accepted = vec!["BUILD".into(), "VERIFY".into()],
            _ => unreachable!(),
        }
        let report = json!({"version":1,"action":"accept","summary":"不能凭自报验收",
            "task_id":id,"candidate_id":state.binding.candidate_id,"input_revision":state.binding.input_revision,
            "spec_version":version(&state),"wait_condition":"","requests":[],"evidence":[],"blockers":[],
            "module_ids":[],"retired_task_ids":[],"plan":[],"modules":[],"execution_results":[],"issue_resolutions":[],"issues":[]});
        let before = state.clone();
        assert!(review(&mut state, &report).is_err(), "{variant}");
        assert_eq!(state, before, "{variant}");
        assert!(crate::supervisor::accept_current_assignment(&mut state).is_err(), "{variant}");
        assert_eq!(state, before, "{variant}");
        assert!(verify_report(&state, &report).is_err(), "{variant}");
        let directory = std::env::temp_dir().join(format!("review-gate-{}-{variant}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        create_run(&directory, &state).unwrap();
        assert!(route_report(&directory, &state.binding, ReportRole::Reviewer, &report.to_string()).is_err(), "{variant}");
        assert!(advance_role(&directory, &state.binding, |_,_,_| panic!("{variant}: 不得调用 Reviewer")).is_err());
        assert_eq!(open_run(&directory, &state.binding).unwrap(), before);
        assert!(!directory.join("routing.json").exists(), "拒收不得写入路由日志");
        std::fs::remove_dir_all(directory).unwrap();
    }
}

#[test]
fn acceptance_ledger_requires_review_phase_and_no_open_blockers() {
    let mut state = checkpoint();
    state.receipts.insert("BUILD".into(), json!({"action":"submit","task_id":"BUILD",
        "candidate_id":state.binding.candidate_id,"input_revision":state.binding.input_revision}));
    state.phase = RunPhase::Execute;
    let before = state.clone();
    assert!(crate::supervisor::accept_current_assignment(&mut state).is_err());
    assert_eq!(state, before);
    state.phase = RunPhase::Review;
    raise(&mut state);
    state.phase = RunPhase::Review;
    let before = state.clone();
    assert!(crate::supervisor::accept_current_assignment(&mut state).unwrap_err().to_string().contains("阻塞问题"));
    assert_eq!(state, before);
    state.receipts.insert(ledger_key(&state).unwrap(), json!({"issues":"损坏的台账"}));
    let before = state.clone();
    assert!(crate::supervisor::accept_current_assignment(&mut state).is_err());
    assert_eq!(state, before);
    state.receipts.remove(&ledger_key(&state).unwrap());
    assert_eq!(crate::supervisor::accept_current_assignment(&mut state).unwrap(), RunPhase::Execute);
    assert_eq!(state.accepted, vec!["BUILD"]);
    // Historical unstructured callers retain their existing route semantics.
    state.receipts.remove(SPEC);
    state.receipts.remove(GATE);
    require_verified(&state).unwrap();
}

#[test]
fn omitted_unresolved_findings_still_count_as_consecutive_acceptance_failure() {
    for resubmit in [false, true] {
        let mut state = checkpoint();
        raise(&mut state);
        assert_eq!(state.phase, RunPhase::Rebuttal);
        if resubmit {
            respond(&mut state, &json!({"responses":[{"id":"I-1","decision":"fix","evidence":"实施修复"}]})).unwrap();
            pass(&mut state);
        }
        state.phase = RunPhase::Review;
        state = serde_json::from_value(json!(state)).unwrap();
        review(&mut state, &json!({"action":"revise","issues":[]})).unwrap();
        assert_eq!(state.phase, RunPhase::Arbitrate);
        assert_eq!(ledger(&state).unwrap().escalated, BTreeSet::from(["I-1".into()]));
    }
}

#[test]
fn an_unbound_historical_blocker_is_preserved_without_inventing_a_requirement() {
    let mut state = checkpoint();
    let mut historical = ledger(&state).unwrap();
    historical.issues.insert("gate:external".into(), serde_json::from_value(json!({
        "id":"gate:external","ref_requirement":null,"severity":"blocker",
        "evidence":"历史控制器检查尚未关闭","status":"open"
    })).unwrap());
    state.receipts.insert(ledger_key(&state).unwrap(), json!(historical));
    review(&mut state, &json!({"action":"revise","issues":[]})).unwrap();
    let after = ledger(&state).unwrap();
    assert_eq!(state.phase, RunPhase::Rebuttal);
    assert!(after.rejected_requirements.is_empty());
    assert!(after.issues["gate:external"].blocking());
    assert!(review(&mut state, &json!({"action":"accept","issues":[]})).is_err());
}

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
    assert!(!may_attempt(&state, 5).unwrap());
    assert!(!verified(&state));
}

#[test]
fn managed_review_uses_finding_identity_and_does_not_block_on_out_of_scope_issues() {
    let mut state = checkpoint();
    state.receipts.insert(crate::agent_workflow::plan_approval::REQUIRED.into(), json!(true));
    review(&mut state, &json!({"action":"accept","issues":[{
        "id":"I-1","ref_requirement":null,"severity":"blocker","evidence":"额外的样式建议","status":"open"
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
fn legacy_preparation_scope_failure_rechecks_once_without_a_worker_or_budget_reset() {
    let mut state = checkpoint();
    state.phase = RunPhase::Execute;
    state.tasks[0].contract.insert("development_stage".into(), json!("design_document"));
    let old = json!({"binding":state.binding,"spec_version":version(&state),"task_id":"BUILD",
        "passed":false,"tree":state.binding.candidate_id,"checks":[
            {"check_id":"git-diff-check","passed":false},
            {"check_id":"change-size","passed":false}]});
    finish_verification(&mut state, old.clone()).unwrap();
    let budget = state.budget.clone();
    assert!(recheck_staged_candidate(&mut state).unwrap());
    assert_eq!(state.phase, RunPhase::Verify);
    assert_eq!(state.budget, budget);
    assert!(state.receipts.values().any(|row| row == &old));
    let mut current = old;
    current["cumulative_checks"] = json!([]);
    finish_verification(&mut state, current).unwrap();
    assert!(!recheck_staged_candidate(&mut state).unwrap(), "新版真实失败不能重复迁移");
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

#[test]
fn repeated_acceptance_failure_arbitrates_even_when_finding_identity_changes() {
    let mut state = checkpoint();
    state.receipts.insert(crate::agent_workflow::plan_approval::REQUIRED.into(), json!(true));
    for (id, file, kind) in [("I-1", "src/a.rs", "logic"), ("I-2", "src/b.rs", "test")] {
        state.phase = RunPhase::Review;
        review(&mut state, &json!({"action":"revise","issues":[{
            "id":id,"ref_requirement":"R1","severity":"major","evidence":file,
            "status":"open","file":file,"kind":kind
        }]})).unwrap();
        state = serde_json::from_value(json!(state)).unwrap();
    }
    assert_eq!(state.phase, RunPhase::Arbitrate);
    assert!(ledger(&state).unwrap().escalated.contains("I-2"));
}

#[test]
fn unknown_acceptance_reference_cannot_advance_or_change_the_ledger() {
    let mut state = checkpoint();
    state.receipts.insert(crate::agent_workflow::plan_approval::REQUIRED.into(), json!(true));
    let before = state.clone();
    assert!(review(&mut state, &json!({"action":"revise","issues":[{
        "id":"I-1","ref_requirement":"unknown","severity":"blocker","evidence":"src/a.rs:1",
        "status":"open","file":"src/a.rs","kind":"logic"
    }]})).is_err());
    assert_eq!(state, before);
}
