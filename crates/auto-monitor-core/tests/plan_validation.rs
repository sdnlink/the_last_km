use auto_monitor_core::planning::{validate_plan, PlanContext};
use auto_monitor_core::protocol::{parse_report, ExpectedBindings, ProtocolReport, ProtocolStage};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn report(tasks: Value) -> ProtocolReport {
    parse_report(
        &json!({
            "version":1, "action":"dispatch", "summary":"Complete plan",
            "task_id":"", "candidate_id":"candidate", "input_revision":"revision",
            "wait_condition":"", "requests":[], "evidence":[], "blockers":[],
            "module_ids":[], "retired_task_ids":[], "modules":[], "plan":tasks,
            "execution_results":[], "issue_resolutions":[]
        })
        .to_string(),
        ProtocolStage::Plan,
        ExpectedBindings {
            task_id: "",
            candidate_id: "candidate",
            input_revision: "revision",
        },
    )
    .unwrap()
}

fn valid_tasks() -> Value {
    json!([
        {
            "id":"BUILD", "module_id":"core", "file":"src/lib.rs", "symbol":"core::save",
            "objective":"保存中文任务", "inputs":"a snapshot", "outputs":"persisted snapshot",
            "boundaries":["Edit only the declared source files."],
            "verification":["Given a snapshot | When saving | Then the file equals the input bytes"],
            "depends_on":["BASE"], "delivery_scope":"module",
            "criterion_ids":["core:2"], "check_ids":["check:1"], "test_files":["tests/save.rs"],
            "edit_files":["src/lib.rs"], "publication_check_ids":["check:1"],
            "dispatch_requirements":{
                "workspace":"project_worktree",
                "tests":[{"check_id":"check:1","path":"tests/save.rs","blob":"0123456789abcdef0123456789abcdef01234567"}]
            },
            "review_test":{"path":"tests/save.rs","source":"#[test] fn save() { assert!(verify_saved_snapshot()); }"}
        },
        {
            "kind":"verification", "id":"FINAL", "module_id":"release", "file":"src/bin.rs", "symbol":"main",
            "objective":"Verify release", "inputs":"saved snapshots", "outputs":"observed result",
            "boundaries":["Use an isolated directory."],
            "verification":["The installed program loads the snapshot and reports its task ID."],
            "depends_on":["BUILD"], "delivery_scope":"requirement",
            "criterion_ids":["release:1","req:1:1"], "check_ids":["check:2"], "test_files":[],
            "edit_files":[], "publication_check_ids":[], "dispatch_requirements":null,
            "review_test":null, "publication_source_task":null
        }
    ])
}

#[test]
fn assignment_handoff_accepts_only_supported_next_stages() {
    for mode in [json!("continue"), json!("coverage")] {
        let mut tasks = valid_tasks();
        tasks[0]["after_accept"] = mode;
        let parsed = report(tasks);
        with_context(None, |context| validate_plan(&parsed, context)).unwrap();
    }
    for mode in [json!("plan"), Value::Null, json!(true), json!({})] {
        let mut tasks = valid_tasks();
        tasks[0]["after_accept"] = mode;
        rejects(tasks, &[("plan[0].after_accept", Some("BUILD"), "expected continue or coverage")]);
    }
}

#[test]
fn large_preparation_inventory_keeps_explicit_paths_without_expanding_implementation() {
    for stage in ["scaffold", "function_contracts"] {
        for count in [23, 200, 201] {
            let mut tasks = valid_tasks();
            tasks[0]["development_stage"] = json!(stage);
            tasks[0]["development_artifact"] = json!("docs/preparation.json");
            tasks[0]["file"] = json!("docs/preparation.json");
            tasks[0]["delivery_scope"] = json!("function");
            tasks[0]["test_files"] = json!([]);
            tasks[0]["review_test"] = Value::Null;
            tasks[0]["dispatch_requirements"] = Value::Null;
            tasks[0]["edit_files"] = json!((0..count).map(|i|format!("src/f{i}.rs")).collect::<Vec<_>>());
            let parsed = report(tasks);
            let result = with_context(None, |context|validate_plan(&parsed, context));
            assert_eq!(result.is_ok(), count<=200, "{stage}/{count}: {result:?}");
        }
    }
    let mut tasks = valid_tasks();
    tasks[0]["edit_files"] = json!((0..21).map(|i|format!("src/f{i}.rs")).collect::<Vec<_>>());
    rejects(tasks, &[("plan[0].edit_files", Some("BUILD"), "invalid list or list entries")]);
}

fn with_context<T>(first: Option<&Value>, operation: impl FnOnce(&PlanContext<'_>) -> T) -> T {
    let accepted = BTreeMap::from([("BASE", &["core:1"][..])]);
    let modules = BTreeMap::from([
        ("core", &["core:1", "core:2"][..]),
        ("release", &["release:1"][..]),
    ]);
    operation(&PlanContext {
        accepted: &accepted,
        modules: &modules,
        requirement_criteria: &["req:1:1"],
        expected_first: first,
    })
}

fn rejects(tasks: Value, expected: &[(&str, Option<&str>, &str)]) {
    let parsed = report(tasks);
    let error = with_context(None, |context| validate_plan(&parsed, context)).unwrap_err();
    for &(path, id, message) in expected {
        assert!(
            error.issues.iter().any(|issue| issue.path == path
                && issue.task_id.as_deref() == id
                && issue.message == message),
            "missing ({path}, {id:?}, {message:?}) in {error}"
        );
    }
}

#[test]
fn prerequisite_implementation_can_leave_module_criteria_to_dependent_verification() {
    let mut plan = valid_tasks();
    plan[0]["development_stage"] = json!("implementation");
    plan[0]["development_artifact"] = json!("");
    plan[0]["delivery_scope"] = json!("function");
    plan[0]["criterion_ids"] = json!(["req:1:1"]);
    let mut module = plan[1].clone();
    module["id"] = json!("MODULE");
    module["module_id"] = json!("core");
    module["delivery_scope"] = json!("module");
    module["criterion_ids"] = json!(["core:1", "core:2"]);
    plan[1]["depends_on"] = json!(["BUILD", "MODULE"]);
    plan.as_array_mut().unwrap().insert(1, module);

    let parsed = report(plan.clone());
    with_context(None, |context| validate_plan(&parsed, context)).unwrap();
    plan[1]["depends_on"] = json!(["BASE"]);
    rejects(plan, &[("plan[0].criterion_ids", Some("BUILD"), "must reference its own module criteria for \"core\"")]);
}

#[test]
fn accepts_and_preserves_complete_ordered_contracts_and_accepted_coverage() {
    let tasks = valid_tasks();
    let parsed = report(tasks.clone());
    let result = with_context(Some(&tasks[0]), |context| validate_plan(&parsed, context)).unwrap();
    assert_eq!(result, tasks.as_array().unwrap());
    assert!(std::ptr::eq(&result[0], &parsed.value()["plan"][0]));
    assert_eq!(result[0]["id"], "BUILD");
    assert_eq!(result[1]["id"], "FINAL");
}

#[test]
fn final_assignment_can_cover_two_hundred_requirement_and_check_ids() {
    let mut tasks = valid_tasks();
    let requirements: Vec<_> = (1..=200).map(|id| format!("req:r{id}:1")).collect();
    let checks: Vec<_> = (1..=200).map(|id| format!("check:{id}")).collect();
    tasks[1]["criterion_ids"] = json!(std::iter::once("release:1".to_owned())
        .chain(requirements.clone())
        .collect::<Vec<_>>());
    tasks[1]["check_ids"] = json!(checks);
    tasks[1]["publication_check_ids"] = tasks[1]["check_ids"].clone();
    let parsed = report(tasks);
    with_context(None, |context| {
        let refs: Vec<_> = requirements.iter().map(String::as_str).collect();
        let context = PlanContext {
            requirement_criteria: &refs,
            ..*context
        };
        assert!(validate_plan(&parsed, &context).is_ok());
    });
}

#[test]
fn compares_registered_first_assignment_after_normalization_and_preserves_input() {
    let mut tasks = valid_tasks();
    let first = tasks[0].as_object_mut().unwrap();
    first.remove("publication_check_ids");
    first.remove("dispatch_requirements");
    first.remove("review_test");
    let registered = tasks[0].clone();

    for (field, value) in [
        ("publication_check_ids", json!([])),
        ("dispatch_requirements", Value::Null),
        ("review_test", Value::Null),
        ("publication_source_task", Value::Null),
        ("edit_files", json!(["src/lib.rs", "tests/save.rs"])),
    ] {
        let mut submitted = tasks.clone();
        submitted[0][field] = value;
        let parsed = report(submitted.clone());
        let validated =
            with_context(Some(&registered), |context| validate_plan(&parsed, context)).unwrap();
        assert_eq!(validated, submitted.as_array().unwrap(), "{field}");
        assert_eq!(validated[0]["id"], "BUILD");
        assert_eq!(validated[1]["id"], "FINAL");
    }
}

#[test]
fn reports_missing_and_mistyped_nested_fields() {
    let mut tasks = valid_tasks();
    tasks[0].as_object_mut().unwrap().remove("inputs");
    rejects(
        tasks,
        &[("plan[0].inputs", Some("BUILD"), "required field is missing")],
    );

    let mut tasks = valid_tasks();
    tasks[0]["boundaries"] = json!([false]);
    rejects(
        tasks,
        &[(
            "plan[0].boundaries",
            Some("BUILD"),
            "invalid list or list entries",
        )],
    );

    let mut tasks = valid_tasks();
    tasks[0]["dispatch_requirements"]["tests"] =
        json!([{"check_id":"check:1","path":"tests/save.rs","blob":7}]);
    rejects(
        tasks,
        &[(
            "plan[0].dispatch_requirements.tests",
            Some("BUILD"),
            "expected distinct selected publication checks with exact test paths and Git blob IDs",
        )],
    );

    let mut tasks = valid_tasks();
    tasks[0]["review_test"]["path"] = json!("tests/elsewhere.rs");
    rejects(
        tasks,
        &[(
            "plan[0].review_test",
            Some("BUILD"),
            "expected a declared test path and 1–8192 bytes of source",
        )],
    );

    let mut tasks = valid_tasks();
    tasks[0]["extra"] = json!("unknown");
    rejects(tasks, &[("plan[0].extra", Some("BUILD"), "unknown field")]);

    let mut tasks = valid_tasks();
    tasks[0] = json!(42);
    rejects(tasks, &[("plan[0]", None, "assignment must be an object")]);
}

#[test]
fn rejects_invalid_ids_unknown_modules_and_delivery_scope() {
    let mut tasks = valid_tasks();
    tasks[0]["id"] = json!("BUILD:1");
    rejects(
        tasks,
        &[("plan[0].id", Some("BUILD:1"), "invalid assignment ID")],
    );

    let mut tasks = valid_tasks();
    tasks[0]["module_id"] = json!("other");
    rejects(
        tasks,
        &[(
            "plan[0].module_id",
            Some("BUILD"),
            "unknown module \"other\"",
        )],
    );

    let mut tasks = valid_tasks();
    tasks[0]["delivery_scope"] = json!("project");
    rejects(
        tasks,
        &[(
            "plan[0].delivery_scope",
            Some("BUILD"),
            "invalid delivery scope",
        )],
    );
}

#[test]
fn distinguishes_duplicate_missing_forward_and_cyclic_dependencies() {
    let mut tasks = valid_tasks();
    tasks[1]["id"] = json!("BUILD");
    rejects(
        tasks,
        &[("plan[1].id", Some("BUILD"), "duplicate assignment ID")],
    );

    let mut tasks = valid_tasks();
    tasks[0]["id"] = json!("BASE");
    rejects(
        tasks,
        &[("plan[0].id", Some("BASE"), "duplicate assignment ID")],
    );

    let mut tasks = valid_tasks();
    tasks[0]["depends_on"] = json!(["MISSING"]);
    rejects(
        tasks,
        &[(
            "plan[0].depends_on",
            Some("BUILD"),
            "missing prerequisite \"MISSING\"",
        )],
    );

    let mut tasks = valid_tasks();
    tasks[0]["depends_on"] = json!(["FINAL"]);
    tasks[1]["depends_on"] = json!(["BASE"]);
    rejects(
        tasks,
        &[(
            "plan[0].depends_on",
            Some("BUILD"),
            "forward dependency \"FINAL\" must appear earlier",
        )],
    );

    let mut tasks = valid_tasks();
    tasks[0]["depends_on"] = json!(["FINAL"]);
    rejects(
        tasks,
        &[(
            "plan[1].depends_on",
            Some("FINAL"),
            "dependency cycle through \"BUILD\"",
        )],
    );
}

#[test]
fn requires_known_own_and_complete_criteria() {
    let mut tasks = valid_tasks();
    tasks[0]["criterion_ids"] = json!(["core:2", "unknown:1"]);
    tasks[1]["criterion_ids"] = json!(["release:1", "req:1:1", "release:99"]);
    rejects(
        tasks,
        &[
            (
                "plan[0].criterion_ids",
                Some("BUILD"),
                "unknown acceptance criterion \"unknown:1\"",
            ),
            (
                "plan[1].criterion_ids",
                Some("FINAL"),
                "unknown acceptance criterion \"release:99\"",
            ),
        ],
    );

    let mut tasks = valid_tasks();
    tasks[0]["criterion_ids"] = json!(["release:1"]);
    rejects(
        tasks,
        &[(
            "plan[0].criterion_ids",
            Some("BUILD"),
            "must reference its own module criteria for \"core\"",
        )],
    );

    let mut tasks = valid_tasks();
    tasks[1]["criterion_ids"] = json!(["release:1"]);
    rejects(
        tasks,
        &[("plan", None, "unplanned acceptance criteria: req:1:1")],
    );
}

#[test]
fn requires_exact_first_assignment_and_final_requirement_delivery() {
    let mut tasks = valid_tasks();
    tasks[0]["delivery_scope"] = json!("requirement");
    rejects(
        tasks,
        &[(
            "plan[0].delivery_scope",
            Some("BUILD"),
            "requirement delivery must be the final assignment",
        )],
    );

    let mut tasks = valid_tasks();
    tasks[1]["delivery_scope"] = json!("module");
    rejects(
        tasks,
        &[(
            "plan[1].delivery_scope",
            Some("FINAL"),
            "complete plan must end with requirement verification/delivery",
        )],
    );

    let mut tasks = valid_tasks();
    let first = tasks[0].clone();
    tasks[0]["outputs"] = json!("different output");
    let parsed = report(tasks);
    let error = with_context(Some(&first), |context| validate_plan(&parsed, context)).unwrap_err();
    assert_eq!(error.issues.len(), 1);
    assert_eq!(error.issues[0].path, "plan[0]");
    assert_eq!(
        error.issues[0].message,
        "complete plan must start with the exact current/next assignment"
    );
}

#[test]
fn validates_integration_targets_and_verification_write_boundaries() {
    let mut tasks = valid_tasks();
    let build = tasks[0].as_object_mut().unwrap();
    build.remove("file");
    build.remove("symbol");
    build.insert("kind".into(), json!("integration"));
    build.insert("integration_scope".into(), json!("save-flow"));
    build.insert(
        "atomic_reason".into(),
        json!("Producer and consumer must agree on the same wire format."),
    );
    build.insert(
        "targets".into(),
        json!([
            {"file":"src/lib.rs","symbol":"core::save"},
            {"file":"src/bin.rs","symbol":"main"}
        ]),
    );
    build.insert("edit_files".into(), json!([]));
    let parsed = report(tasks.clone());
    assert_eq!(
        with_context(None, |context| validate_plan(&parsed, context)).unwrap(),
        tasks.as_array().unwrap()
    );
    tasks[0]["targets"][1]["file"] = json!("src/lib.rs");
    rejects(
        tasks,
        &[(
            "plan[0].targets[1].file",
            Some("BUILD"),
            "integration targets must use distinct files",
        )],
    );

    let mut tasks = valid_tasks();
    tasks[1]["edit_files"] = json!(["src/bin.rs"]);
    rejects(
        tasks,
        &[(
            "plan[1].edit_files",
            Some("FINAL"),
            "expected exact project-relative paths for an implementation assignment",
        )],
    );
}

#[test]
fn validates_structured_assertions_in_english_and_chinese() {
    for description in [
        "Given a snapshot | When saving",
        "Given a snapshot | When saving | Then tests pass",
        "Given a snapshot | When | Then the file equals the input bytes",
        "给定任务快照 | 当保存时",
        "给定任务快照 | 当保存时 | 则测试通过",
        "给定任务快照 | 当 | 则磁盘字节等于输入",
        "ＧＩＶＥＮ a snapshot ｜ WHEN saving ｜ THEN tests pass",
    ] {
        let mut tasks = valid_tasks();
        // Another concrete assertion must not mask a malformed structured one.
        tasks[0]["verification"]
            .as_array_mut()
            .unwrap()
            .push(json!(description));
        rejects(
            tasks,
            &[(
                "plan[0].verification",
                Some("BUILD"),
                "fill in the setup, operation and observable expected result",
            )],
        );
    }
    for description in [
        "Given a snapshot | When saving | Then the file equals the input bytes",
        "给定任务快照 | 当保存时 | 则磁盘字节等于输入",
        "给定任务快照 | 当保存时 | 磁盘字节等于输入",
    ] {
        let mut tasks = valid_tasks();
        tasks[0]["verification"] = json!([description]);
        let parsed = report(tasks.clone());
        assert_eq!(
            with_context(None, |context| validate_plan(&parsed, context)).unwrap(),
            tasks.as_array().unwrap(),
        );
    }
}

#[test]
fn assignment_limit_counts_normalized_contract_using_reference_json_spacing() {
    let mut tasks = valid_tasks();
    // Python json.dumps(ensure_ascii=False) gives 16,017 raw bytes and
    // 16,000 after removing the test path from edit_files.
    tasks[0]["edit_files"] = json!(["src/lib.rs", "tests/save.rs"]);
    let wide = "界".repeat(1500);
    tasks[0]["boundaries"] = json!([
        wide,
        wide,
        wide,
        format!("条\"\\\t\x01{}", "x".repeat(1000)),
        "x".repeat(692)
    ]);
    let parsed = report(tasks.clone());
    assert_eq!(
        with_context(None, |context| validate_plan(&parsed, context)).unwrap(),
        tasks.as_array().unwrap(),
    );

    tasks[0]["boundaries"][4] = json!("x".repeat(693));
    assert!(tasks[0].to_string().len() < 16_000);
    rejects(
        tasks,
        &[("plan[0]", Some("BUILD"), "assignment exceeds 16 KiB")],
    );
}

#[test]
fn complete_plan_limit_counts_original_json_with_reference_spacing() {
    let fixture = valid_tasks();
    let wide = "界".repeat(1500);
    let mut tasks: Vec<_> = (0..140)
        .map(|index| {
            let mut task = fixture[0].clone();
            task["id"] = json!(format!("B{index:03}"));
            task["verification"] =
                json!([format!("Saving row {index:03} writes the snapshot bytes.")]);
            // Python json.dumps(ensure_ascii=False) gives 2,097,152 bytes
            // for the complete input including the final verification.
            let padding = 713 + usize::from(index < 48);
            task["boundaries"] = json!([wide, wide, wide, "x".repeat(padding)]);
            task
        })
        .collect();
    let mut final_task = fixture[1].clone();
    final_task["depends_on"] = json!(["B139"]);
    tasks.push(final_task);
    let parsed = report(json!(tasks));
    assert_eq!(
        with_context(None, |context| validate_plan(&parsed, context)).unwrap(),
        tasks.as_slice(),
    );

    tasks[0]["boundaries"][3] = json!("x".repeat(715));
    let oversized = json!(tasks);
    assert_eq!(oversized.to_string().len(), 2_090_113);
    rejects(oversized, &[("plan", None, "complete plan exceeds 2 MiB")]);
}

#[test]
fn rejects_generic_verification_with_mathematical_bold_given() {
    let mut tasks = valid_tasks();
    tasks[0]["verification"] = json!(["𝐆𝐈𝐕𝐄𝐍 a snapshot | When saving | Then tests pass"]);
    rejects(
        tasks,
        &[(
            "plan[0].verification",
            Some("BUILD"),
            "fill in the setup, operation and observable expected result",
        )],
    );
}

#[test]
fn accepts_and_preserves_concrete_verification_with_mathematical_bold_given() {
    let mut tasks = valid_tasks();
    tasks[0]["verification"] =
        json!(["𝐆𝐈𝐕𝐄𝐍 a snapshot | When saving | Then the file equals the input bytes"]);
    let parsed = report(tasks.clone());
    let validated =
        with_context(Some(&tasks[0]), |context| validate_plan(&parsed, context)).unwrap();
    assert_eq!(validated, tasks.as_array().unwrap());
    assert_eq!(validated[0]["id"], "BUILD");
    assert_eq!(validated[1]["id"], "FINAL");
}
