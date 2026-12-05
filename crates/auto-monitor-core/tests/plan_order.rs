use auto_monitor_core::planning::order_plan;
use serde_json::{json, Value};
use std::collections::BTreeSet;

fn contract(id: &str, depends_on: &[&str]) -> Value {
    json!({
        "id": id,
        "module_id": "M18",
        "file": "src/planning.rs",
        "symbol": "order_plan",
        "objective": format!("核对 {id} 合同"),
        "inputs": "持久化合同",
        "outputs": "原始合同字段",
        "boundaries": ["使用显式依赖"],
        "verification": ["Given an original contract | When reordered | Then all fields equal the input"],
        "depends_on": depends_on,
        "delivery_scope": "function",
        "criterion_ids": ["M18:1"],
        "check_ids": ["obs-plan-order"],
        "test_files": [],
        "publication_check_ids": [],
        "dispatch_requirements": {"workspace": "project_worktree", "tests": []},
        "review_test": null
    })
}

#[test]
fn forward_reference_selects_the_earliest_newly_ready_task() {
    let mut verify = contract("VERIFY", &["IMPLEMENT", "ACCEPTED"]);
    verify["kind"] = json!("verification");
    verify["publication_source_task"] = json!("IMPLEMENT");
    let implement = contract("IMPLEMENT", &["ACCEPTED"]);
    let independent = contract("INDEPENDENT", &[]);
    let input = vec![verify.clone(), implement.clone(), independent.clone()];

    assert_eq!(
        order_plan(&input, &BTreeSet::from(["ACCEPTED"])).unwrap(),
        vec![implement.clone(), verify.clone(), independent.clone()]
    );
    assert_eq!(input, vec![verify, implement, independent]);
}

#[test]
fn ordering_does_not_infer_edges_from_other_contract_fields() {
    let mut verify = contract("VERIFY", &[]);
    verify["kind"] = json!("verification");
    verify["publication_source_task"] = json!("IMPLEMENT");
    let input = vec![verify, contract("IMPLEMENT", &[])];

    assert_eq!(order_plan(&input, &BTreeSet::new()).unwrap(), input);
}

#[test]
fn undeclared_prerequisite_reports_the_dependent_and_missing_id() {
    let input = [
        contract("READY", &[]),
        contract("VERIFY", &["READY", "MISSING"]),
    ];

    let error = order_plan(&input, &BTreeSet::new()).expect_err("a missing ID cannot be ordered");
    assert_eq!(error.issues[0].path, "plan[1].depends_on");
    assert_eq!(error.issues[0].task_id.as_deref(), Some("VERIFY"));
    assert!(error.issues[0].message.contains("undeclared prerequisite"));
    assert!(error.issues[0].message.contains("MISSING"));
}

#[test]
fn a_cycle_rejects_the_whole_plan_even_after_a_ready_task() {
    let input = [
        contract("READY", &[]),
        contract("VERIFY", &["IMPLEMENT"]),
        contract("IMPLEMENT", &["VERIFY"]),
    ];

    let error = order_plan(&input, &BTreeSet::new()).expect_err("a cyclic plan cannot be ordered");
    assert_eq!(error.issues[0].path, "plan[1].depends_on");
    assert_eq!(error.issues[0].task_id.as_deref(), Some("VERIFY"));
    assert!(error.issues[0].message.contains("dependency cycle"));
    assert!(error.issues[0].message.contains("VERIFY"));
    assert!(error.issues[0].message.contains("IMPLEMENT"));
}
