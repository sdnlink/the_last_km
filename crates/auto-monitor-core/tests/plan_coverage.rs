use auto_monitor_core::planning::remember_draft;
use auto_monitor_core::protocol::{parse_report, ExpectedBindings, ProtocolStage};
use auto_monitor_core::run_checkpoint::{
    create_run, open_run, save_run, RunBinding, RunCheckpoint, RunPhase, RunTask,
};
use auto_monitor_core::supervisor::{
    planning_context, publication_gate, route_coverage, CoverageCriteria, CoverageRoute,
    PlanningRole, PublicationGate, RouteError,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

static SEQUENCE: AtomicUsize = AtomicUsize::new(0);

struct Run {
    path: PathBuf,
    binding: RunBinding,
    worker: Vec<RunTask>,
}

impl Run {
    fn new(phase: RunPhase, tasks: Vec<Value>, accepted: &[&str]) -> Self {
        let path = std::env::temp_dir().join(format!(
            "plan-coverage-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let binding = RunBinding {
            run_id: "run".into(),
            candidate_id: "candidate-A".into(),
            input_revision: "A".into(),
        };
        let mut state: RunCheckpoint = serde_json::from_value(json!({
            "binding": binding, "phase": phase, "tasks": tasks, "accepted": accepted,
            "budget": {"authorized":{"calls":40}, "used":{"calls":3}}, "receipts": {}
        }))
        .unwrap();
        if accepted.contains(&"BASE") {
            state
                .receipts
                .insert("BASE".into(), json!({"original": "accepted receipt"}));
        }
        create_run(&path, &state).unwrap();
        Self {
            path,
            binding,
            worker: Vec::new(),
        }
    }

    fn route(
        &mut self,
        role: PlanningRole<'_>,
        report: Value,
    ) -> Result<CoverageRoute, RouteError> {
        let result = route(&self.path, &self.binding, role, report);
        if let Ok(CoverageRoute::Execute { first }) = &result {
            self.worker.push(first.clone());
        }
        result
    }

    fn state(&self) -> RunCheckpoint {
        open_run(&self.path, &self.binding).unwrap()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn route(
    path: &PathBuf,
    binding: &RunBinding,
    role: PlanningRole<'_>,
    report: Value,
) -> Result<CoverageRoute, RouteError> {
    route_coverage(
        path,
        binding,
        role,
        &report.to_string(),
        &CoverageCriteria {
            modules: &BTreeMap::from([("core", &["core:1"][..])]),
            requirement_criteria: &["req:1:1"],
        },
    )
}

fn contract(id: &str, dependencies: &[&str], test: &str) -> Value {
    json!({
        "id": id, "module_id":"core", "file":"src/lib.rs", "symbol":"save",
        "objective":"保存及校验快照", "inputs":"original bytes", "outputs":"saved snapshot",
        "boundaries":["Use an isolated directory."],
        "verification":["Given a snapshot | When saving | Then the file equals the original bytes"],
        "depends_on":dependencies, "delivery_scope":"function", "criterion_ids":["core:1"],
        "check_ids":["local"], "test_files":[test], "edit_files":["src/lib.rs"],
        "dispatch_requirements":{"workspace":"project_worktree","tests":[]},
        "publication_check_ids":[], "review_test":null
    })
}

fn verification(dependencies: &[&str]) -> Value {
    json!({
        "kind":"verification", "id":"VERIFY", "module_id":"core", "file":"src/lib.rs", "symbol":"load",
        "objective":"Verify saved snapshots", "inputs":"saved bytes", "outputs":"observed bytes",
        "boundaries":["Use an isolated directory."],
        "verification":["Given the saved file | When loading | Then its ID equals the original ID"],
        "depends_on":dependencies, "delivery_scope":"requirement",
        "criterion_ids":["core:1","req:1:1"], "check_ids":["local"], "test_files":[],
        "edit_files":[], "publication_check_ids":[], "dispatch_requirements":null,
        "review_test":null, "publication_source_task":null
    })
}

fn message(revision: &str, action: &str, plan: Value) -> Value {
    json!({
        "version":1, "action": action, "summary":"Reviewer observation",
        "task_id":"", "candidate_id":"", "input_revision":revision,
        "wait_condition":"", "requests":[], "evidence":[], "blockers":[],
        "module_ids":[], "retired_task_ids":[], "modules":[], "plan":plan,
        "execution_results":[], "issue_resolutions":[]
    })
}

fn proposal(outcome: CoverageRoute) -> Value {
    let CoverageRoute::Review(report) = outcome else {
        panic!("expected independent coverage review");
    };
    report.into_value()
}

#[test]
fn coverage_cannot_approve_a_stored_plan_missing_a_reviewer_dependency() {
    let mut run = Run::new(RunPhase::Coverage, vec![], &[]);
    let mut state = run.state();
    let mut spec = json!([
        {"id":"R1","criterion_id":"core:1","requirement":"保存快照","acceptance":"原文可读","check_ids":[]},
        {"id":"R2","criterion_id":"req:1:1","requirement":"读取快照","acceptance":"内容一致","check_ids":[],"depends_on":["T-1"]}
    ]);
    for row in spec.as_array_mut().unwrap() {
        for field in ["precheck_ids", "green_checks", "red_checks", "acceptance_paths"] {
            row[field] = json!([]);
        }
    }
    let mut plan = message("A", "dispatch", json!([contract("SAVE", &[], "tests/save.rs"), verification(&[])]));
    plan["spec"] = spec.clone();
    state.receipts.insert("/contract/spec".into(),
        json!({"input_revision":"A","version":"frozen","requirements":spec}));
    state.receipts.insert("/planning/proposal".into(), plan.clone());
    save_run(&run.path, &state).unwrap();

    let error = run.route(
        PlanningRole::CoverageReviewer { proposal: &plan },
        message("A", "accept", json!([])),
    ).err().unwrap();
    assert!(error.to_string().contains("须通过 depends_on 等待前置需求 T-1"));
    assert_eq!(run.state(), state);
    assert!(run.worker.is_empty());
}

#[test]
fn coverage_persists_check_configuration_and_stage_mapping_only_after_acceptance() {
    let mut preparation=contract("PREP", &[], "tests/prep.rs");
    preparation["check_ids"]=json!(["business"]);
    preparation["integration_check_ids"]=json!(["business"]);
    preparation["after_accept"]=json!("coverage");
    let followup=verification(&["PREP"]);
    let mut run=Run::new(RunPhase::Plan,vec![],&[]);
    let before=run.state();
    let mut report=message("A","dispatch",json!([preparation,followup]));
    report["execution_configuration"]=json!({"version":1,"checks":{"business":"test -s app.txt"}});
    let pending=proposal(run.route(PlanningRole::Planner,report).unwrap());
    assert!(!run.state().receipts.contains_key("/contract/execution-configuration"));
    let mut invalid=message("A","accept",json!([]));
    invalid["execution_configuration"]=json!({"version":1,"unknown":"not supported"});
    let waiting=run.state();
    assert!(run.route(PlanningRole::CoverageReviewer{proposal:&pending},invalid).is_err());
    assert_eq!(run.state(),waiting);
    run.route(PlanningRole::CoverageReviewer{proposal:&pending},message("A","accept",json!([]))).unwrap();
    let saved=run.state();
    assert_eq!(saved.phase,RunPhase::Execute);
    assert_eq!(saved.tasks[0].contract["integration_check_ids"],json!(["business"]));
    assert_eq!(saved.tasks[0].contract["after_accept"],"coverage");
    assert_eq!(saved.receipts["/contract/checks"]["business"],"test -s app.txt");
    assert_eq!(saved.receipts["/contract/execution-configuration"]["binding"],json!(run.binding));
    assert_eq!(saved.budget,before.budget);
    assert!(saved.accepted.is_empty(),"配置通过不等于业务交付接收");
}

#[test]
fn approved_forward_references_preserve_contracts_and_dispatch_the_prerequisite() {
    let mut run = Run::new(RunPhase::Plan, vec![], &[]);
    let implement = contract("IMPLEMENT", &[], "tests/implement.rs");
    let verify = verification(&["IMPLEMENT"]);
    let draft = message("A", "dispatch", json!([verify, implement]));
    let report = parse_report(
        &draft.to_string(),
        ProtocolStage::Plan,
        ExpectedBindings {
            task_id: "",
            candidate_id: "",
            input_revision: "A",
        },
    )
    .unwrap();
    remember_draft(&run.path, &report).unwrap();

    let pending = proposal(
        run.route(
            PlanningRole::Planner,
            message("A", "dispatch", json!([{"id":"VERIFY"},{"id":"IMPLEMENT"}])),
        )
        .unwrap(),
    );
    let expected = json!([implement, verify]);
    assert_eq!(pending["plan"], expected);
    assert!(run.worker.is_empty());
    let state = run.state();
    assert_eq!(state.phase, RunPhase::Coverage);
    assert!(state.next_pending().is_none());
    assert_eq!(planning_context(&state).proposal, Some(&pending));

    let mut repairing = state.clone();
    repairing.receipts.insert(
        "/publication/check-gate".into(),
        json!({"repairing":true,"review":{"summary":"保留原审核"}}),
    );
    auto_monitor_core::run_checkpoint::save_run(&run.path, &repairing).unwrap();

    let role = PlanningRole::CoverageReviewer { proposal: &pending };
    assert!(matches!(
        run.route(role, message("B", "accept", json!([]))),
        Err(RouteError::Protocol(_))
    ));
    assert!(run.worker.is_empty());
    run.route(role, message("A", "accept", json!([]))).unwrap();
    assert_eq!(run.worker.len(), 1);
    assert_eq!(serde_json::to_value(&run.worker[0]).unwrap(), implement);
    let state = run.state();
    assert_eq!(state.phase, RunPhase::Execute);
    assert_eq!(state.receipts["/publication/check-gate"]["repairing"], false);
    assert_eq!(state.receipts["/publication/check-gate"]["review"]["summary"], "保留原审核");
    assert_eq!(serde_json::to_value(state.tasks).unwrap(), expected);
}

#[test]
fn existing_owners_and_dependency_cycles_block_dispatch() {
    let mut run = Run::new(
        RunPhase::Plan,
        vec![
            contract("BASE", &[], "tests/base.rs"),
            contract("RETAINED", &["BASE"], "tests/retained.rs"),
        ],
        &["BASE"],
    );
    let before = run.state();
    for (path, owner) in [("tests/base.rs", "BASE"), ("tests/retained.rs", "RETAINED")] {
        let result = run.route(
            PlanningRole::Planner,
            message(
                "A",
                "dispatch",
                json!([
                    contract("COMPETING", &[], path),
                    verification(&["COMPETING", "RETAINED"])
                ]),
            ),
        );
        let Err(RouteError::Plan(error)) = result else {
            panic!("expected a plan error: {result:?}");
        };
        assert!(
            error
                .issues
                .iter()
                .any(|issue| issue.task_id.as_deref() == Some("COMPETING")
                    && issue.path.ends_with(".test_files")
                    && issue.message.contains(path)
                    && issue.message.contains(owner)),
            "{error}"
        );
        assert_eq!(run.state(), before);
        assert!(run.worker.is_empty());
    }
    let result = run.route(
        PlanningRole::Planner,
        message(
            "A",
            "dispatch",
            json!([
                contract("CYCLE_A", &["CYCLE_B"], "tests/a.rs"),
                contract("CYCLE_B", &["CYCLE_A"], "tests/b.rs"),
                verification(&["RETAINED"])
            ]),
        ),
    );
    let Err(RouteError::Plan(error)) = result else {
        panic!("expected a cycle error: {result:?}");
    };
    assert!(error
        .issues
        .iter()
        .any(|issue| issue.path.ends_with(".depends_on")
            && issue.message.contains("cycle")
            && issue.message.contains("CYCLE_A")
            && issue.message.contains("CYCLE_B")));
    assert_eq!(run.state(), before);
    assert!(run.worker.is_empty());
}

#[test]
fn coverage_feedback_reopens_planning_and_preserves_retained_pending_work() {
    let retained = contract("RETAINED", &[], "tests/retained.rs");
    let mut run = Run::new(RunPhase::Plan, vec![retained.clone()], &[]);
    let first = proposal(
        run.route(
            PlanningRole::Planner,
            message("A", "dispatch", json!([verification(&["RETAINED"])])),
        )
        .unwrap(),
    );
    assert_eq!(
        first["plan"],
        json!([retained, verification(&["RETAINED"])])
    );
    let requests = vec![
        "补上重载后的原始字节断言".to_string(),
        "保留任务顺序".to_string(),
    ];
    let mut rejection = message("A", "revise", json!([]));
    rejection["requests"] = json!(requests);
    assert_eq!(
        run.route(
            PlanningRole::CoverageReviewer { proposal: &first },
            rejection.clone()
        )
        .unwrap(),
        CoverageRoute::Replan { requests }
    );
    let state = run.state();
    assert_eq!(state.phase, RunPhase::Plan);
    assert_eq!(planning_context(&state).feedback, Some(&rejection));
    assert!(planning_context(&state).proposal.is_none());
    assert!(run.worker.is_empty());

    let mut repaired = verification(&["RETAINED"]);
    repaired["verification"] = json!(["Given a saved file | When loading it | Then all loaded bytes equal the original snapshot bytes"]);
    let second = proposal(
        run.route(
            PlanningRole::Planner,
            message("A", "dispatch", json!([repaired])),
        )
        .unwrap(),
    );
    assert_eq!(second["plan"], json!([retained, repaired]));
    assert!(matches!(
        run.route(
            PlanningRole::CoverageReviewer { proposal: &first },
            message("A", "accept", json!([]))
        ),
        Err(RouteError::NoCoverageProposal)
    ));
    assert!(run.worker.is_empty());
    run.route(
        PlanningRole::CoverageReviewer { proposal: &second },
        message("A", "accept", json!([])),
    )
    .unwrap();
    assert_eq!(run.worker.len(), 1);
    assert_eq!(serde_json::to_value(&run.worker[0]).unwrap(), retained);
}

#[test]
fn publication_gate_persists_new_input_and_accepted_predecessors() {
    let base = contract("BASE", &[], "tests/base.rs");
    let old_task = contract("OLD", &["BASE"], "tests/old.rs");
    let run = Run::new(
        RunPhase::Review,
        vec![base.clone(), old_task.clone()],
        &["BASE"],
    );
    let before = run.state();
    let mut publications = 0;
    let mut publish = |revision: &str, input: &Value| {
        let result = publication_gate(&run.path, &run.binding, revision, input);
        if matches!(result, Ok(PublicationGate::Current)) {
            publications += 1;
        }
        result
    };
    let latest = json!({"requirement":"新增输入完整正文", "directions":["保留 BASE"]});
    let gate = publish("B", &latest).unwrap();
    assert_eq!(publish("B", &latest).unwrap(), gate);
    assert!(matches!(
        publish("A", &Value::Null),
        Err(RouteError::Superseded)
    ));
    assert_eq!(publications, 0);
    let PublicationGate::Replan { directory, binding } = gate else {
        panic!("expected replan");
    };
    assert_eq!(binding.input_revision, "B");
    assert_eq!(binding.run_id, run.binding.run_id);
    assert!(binding.candidate_id.is_empty());
    let recovered = open_run(&directory, &binding).unwrap();
    assert_eq!(recovered.phase, RunPhase::Plan);
    assert_eq!(recovered.accepted, ["BASE"]);
    assert_eq!(recovered.receipts["BASE"], before.receipts["BASE"]);
    assert_eq!(recovered.budget, before.budget);
    assert_eq!(planning_context(&recovered).input, Some(&latest));
    assert_eq!(run.state(), before);

    let review = proposal(
        route(
            &directory,
            &binding,
            PlanningRole::Planner,
            message("B", "dispatch", json!([verification(&["OLD", "BASE"])])),
        )
        .unwrap(),
    );
    assert_eq!(
        review["plan"],
        json!([old_task, verification(&["OLD", "BASE"])])
    );
    assert_eq!(review["input_revision"], "B");
}

#[test]
fn publication_gate_recovers_from_original_binding_after_a_second_input_update() {
    let base = contract("BASE", &[], "tests/base.rs");
    let run = Run::new(RunPhase::Review, vec![base.clone()], &["BASE"]);
    let original_receipt = run.state().receipts["BASE"].clone();
    let input_b = json!({"requirement":"B"});
    let input_c = json!({"requirement":"完整输入 C", "directions":["保留 BASE"]});
    let mut publications = 0;
    let mut publish = |revision, input: &Value| {
        let gate = publication_gate(&run.path, &run.binding, revision, input);
        if matches!(gate, Ok(PublicationGate::Current)) {
            publications += 1;
        }
        gate
    };

    // Save B, then resume using the original A directory and binding.
    let PublicationGate::Replan {
        directory: directory_b,
        binding: binding_b,
    } = publish("B", &input_b).unwrap()
    else {
        panic!("expected B to be saved");
    };
    let saved_b = open_run(&directory_b, &binding_b).unwrap();
    assert_eq!(planning_context(&saved_b).input, Some(&input_b));
    let gate = publish("C", &input_c).unwrap();
    assert_eq!(publish("C", &input_c).unwrap(), gate);
    assert!(matches!(
        publish("A", &Value::Null),
        Err(RouteError::Superseded)
    ));
    assert!(matches!(
        publish("B", &input_b),
        Err(RouteError::Superseded)
    ));
    assert_eq!(publications, 0);

    let PublicationGate::Replan { directory, binding } = gate else {
        panic!("expected C to be saved");
    };
    assert_eq!(binding.input_revision, "C");
    assert_eq!(binding.run_id, run.binding.run_id);
    assert!(binding.candidate_id.is_empty());
    assert_eq!(open_run(&directory_b, &binding_b).unwrap(), saved_b);
    let recovered = open_run(&directory, &binding).unwrap();
    assert_eq!(recovered.phase, RunPhase::Plan);
    assert_eq!(planning_context(&recovered).input, Some(&input_c));
    assert_eq!(recovered.accepted, ["BASE"]);
    assert_eq!(serde_json::to_value(&recovered.tasks[0]).unwrap(), base);
    assert_eq!(recovered.receipts["BASE"], original_receipt);

    let review = proposal(
        route(
            &directory,
            &binding,
            PlanningRole::Planner,
            message("C", "dispatch", json!([verification(&["BASE"])])),
        )
        .unwrap(),
    );
    assert_eq!(review["plan"], json!([verification(&["BASE"])]));
    assert_eq!(review["input_revision"], "C");
}
