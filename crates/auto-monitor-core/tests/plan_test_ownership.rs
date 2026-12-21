use auto_monitor_core::planning::{validate_plan_with_test_ownership, PlanContext, PlanError};
use auto_monitor_core::protocol::{parse_report, ExpectedBindings, ProtocolReport, ProtocolStage};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn report(contested_paths: &[&str]) -> ProtocolReport {
    parse_report(
        &json!({
            "version": 1, "action": "dispatch", "summary": "Complete plan",
            "task_id": "", "candidate_id": "candidate", "input_revision": "revision",
            "wait_condition": "", "requests": [], "evidence": [], "blockers": [],
            "module_ids": [], "retired_task_ids": [], "modules": [],
            "execution_results": [], "issue_resolutions": [],
            "plan": [
                {
                    "id": "B", "module_id": "core", "file": "src/lib.rs", "symbol": "save",
                    "objective": "Save snapshots", "inputs": "a snapshot", "outputs": "saved bytes",
                    "boundaries": ["Edit only the declared source and test."],
                    "verification": ["Given a snapshot | When saving | Then the file equals the input bytes"],
                    "depends_on": ["A"], "delivery_scope": "module",
                    "criterion_ids": ["core:2"], "check_ids": ["check-b"],
                    "test_files": ["tests/b.rs"], "edit_files": ["src/lib.rs"],
                    "review_test": null
                },
                {
                    "id": "C", "module_id": "core", "file": "src/load.rs", "symbol": "load",
                    "objective": "Verify snapshot loading", "inputs": "saved bytes", "outputs": "loaded snapshot",
                    "boundaries": ["Use existing checks for regression coverage."],
                    "verification": ["Given a saved snapshot | When loading | Then the result contains the original task ID"],
                    "depends_on": ["B"], "delivery_scope": "requirement",
                    "criterion_ids": ["core:2", "req:1:1"],
                    "check_ids": ["check-a", "check-b", "check-c"], "test_files": contested_paths,
                    "publication_check_ids": [], "dispatch_requirements": null
                }
            ]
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

fn validate(report: &ProtocolReport) -> Result<&[Value], PlanError> {
    validate_plan_with_test_ownership(
        report,
        &PlanContext {
            accepted: &BTreeMap::from([("A", &["core:1"][..])]),
            modules: &BTreeMap::from([("core", &["core:1", "core:2"][..])]),
            requirement_criteria: &["req:1:1"],
            expected_first: Some(&report.value()["plan"][0]),
        },
        &BTreeMap::from([("A", &["tests/a.rs"][..])]),
    )
}

fn assert_conflict(path: &str, owner: &str) {
    let parsed = report(&[path]);
    let error = validate(&parsed).unwrap_err();
    assert_eq!(error.issues.len(), 1, "{error}");
    let issue = &error.issues[0];
    assert_eq!(issue.path, "plan[1].test_files");
    assert_eq!(issue.task_id.as_deref(), Some("C"));
    assert!(
        issue
            .message
            .contains(&format!("{path:?} already belongs to {owner}")),
        "{issue}"
    );
}

#[test]
fn rejects_test_path_owned_by_an_accepted_assignment() {
    assert_conflict("tests/a.rs", "A");
}

#[test]
fn rejects_test_path_owned_by_another_pending_assignment() {
    assert_conflict("tests/b.rs", "B");
}

#[test]
fn allows_shared_regression_checks_with_a_distinct_test_and_preserves_contracts() {
    let parsed = report(&["tests/c.rs"]);
    let tasks = validate(&parsed).unwrap();
    assert_eq!(tasks, parsed.value()["plan"].as_array().unwrap());
    assert!(std::ptr::eq(&tasks[1], &parsed.value()["plan"][1]));
    assert_eq!(tasks[1]["test_files"], json!(["tests/c.rs"]));
    assert_eq!(
        tasks[1]["check_ids"],
        json!(["check-a", "check-b", "check-c"])
    );
}

fn parse_value(value: Value) -> ProtocolReport {
    parse_report(
        &value.to_string(),
        ProtocolStage::Plan,
        ExpectedBindings {
            task_id: "",
            candidate_id: "candidate",
            input_revision: "revision",
        },
    )
    .unwrap()
}

#[test]
fn preparation_cannot_claim_a_single_implementation_requirement() {
    let mut value = report(&["tests/c.rs"]).value().clone();
    value["plan"][0]["requirement_number"] = json!("T-1");
    let parsed = parse_value(value);
    assert!(validate(&parsed).unwrap_err().to_string().contains("requirement_number"));
}

#[test]
fn identical_relative_test_names_in_distinct_repositories_do_not_share_ownership() {
    let mut value = report(&["tests/b.rs"]).value().clone();
    value["plan"][1]["repository"] = json!("api");
    let parsed = parse_value(value);
    assert!(validate(&parsed).is_ok());
}

#[test]
fn accepted_test_ownership_remains_local_to_its_registered_repository() {
    let mut value = report(&["tests/c.rs"]).value().clone();
    value["plan"][0]["test_files"] = json!(["tests/a.rs"]);
    let parsed = parse_value(value.clone());
    let validate_scoped = |parsed: &ProtocolReport| {
        auto_monitor_core::planning::validate_plan_with_repository_test_ownership(
            parsed,
            &PlanContext {
                accepted: &BTreeMap::from([("A", &["core:1"][..])]),
                modules: &BTreeMap::from([("core", &["core:1", "core:2"][..])]),
                requirement_criteria: &["req:1:1"],
                expected_first: None,
            },
            &BTreeMap::from([("A", &["tests/a.rs"][..])]),
            &BTreeMap::from([("A", "api")]),
        )
        .map(|_| ())
    };
    assert!(validate_scoped(&parsed).is_ok());
    value["plan"][0]["repository"] = json!("api");
    let parsed = parse_value(value);
    assert!(validate_scoped(&parsed)
        .unwrap_err()
        .to_string()
        .contains("already belongs to A"));
}
