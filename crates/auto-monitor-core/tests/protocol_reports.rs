use auto_monitor_core::protocol::{
    parse_report, ExpectedBindings, ProtocolError, ProtocolStage, VERSION,
};
use serde_json::{json, Value};

const TASK: &str = "task-中文";
const CANDIDATE: &str = "candidate-123";
const REVISION: &str = "revision-456";

fn bindings<'a>(
    task_id: &'a str,
    candidate_id: &'a str,
    input_revision: &'a str,
) -> ExpectedBindings<'a> {
    ExpectedBindings {
        task_id,
        candidate_id,
        input_revision,
    }
}

fn report(action: &str) -> Value {
    json!({
        "version": VERSION,
        "action": action,
        "summary": "报告结论",
        "task_id": TASK,
        "candidate_id": CANDIDATE,
        "wait_condition": if action == "wait" { "等待明确外部条件" } else { "" },
        "input_revision": REVISION,
        "requests": if action == "revise" || action == "replan" { json!(["请补充实际证据"]) } else { json!([]) },
        "evidence": ["证据/输出.log"],
        "blockers": [],
        "module_ids": ["M3"],
        "retired_task_ids": [],
        "plan": [],
        "modules": [],
        "execution_results": [],
        "issue_resolutions": []
    })
}

fn parse(
    value: &Value,
    stage: ProtocolStage,
) -> Result<auto_monitor_core::protocol::ProtocolReport, ProtocolError> {
    parse_report(
        &value.to_string(),
        stage,
        bindings(TASK, CANDIDATE, REVISION),
    )
}

#[test]
fn accepts_each_stage_action_and_rejects_actions_from_other_stages() {
    let cases = [
        (ProtocolStage::Plan, &["dispatch", "wait"][..], "submit"),
        (
            ProtocolStage::Execute,
            &["submit", "replan", "wait"][..],
            "accept",
        ),
        (
            ProtocolStage::Review,
            &["accept", "revise", "dispatch", "wait"][..],
            "retry_worker",
        ),
        (
            ProtocolStage::Coverage,
            &["accept", "revise"][..],
            "dispatch",
        ),
        (
            ProtocolStage::Recover,
            &["retry_worker", "retry_reviewer", "replan", "wait"][..],
            "accept",
        ),
    ];
    for (stage, allowed_actions, forbidden) in cases {
        for action in allowed_actions {
            assert!(
                parse(&report(action), stage).is_ok(),
                "{stage:?} should allow {action}"
            );
        }
        assert_eq!(
            parse(&report(forbidden), stage).unwrap_err(),
            ProtocolError::InvalidAction
        );
    }
}

#[test]
fn rejects_invalid_json_non_objects_and_incomplete_or_unknown_top_level_fields() {
    assert!(matches!(
        parse_report(
            "{",
            ProtocolStage::Execute,
            bindings(TASK, CANDIDATE, REVISION)
        ),
        Err(ProtocolError::InvalidJson(_))
    ));
    assert!(matches!(
        parse_report(
            "[]",
            ProtocolStage::Execute,
            bindings(TASK, CANDIDATE, REVISION)
        ),
        Err(ProtocolError::InvalidFormat(_))
    ));

    let mut missing = report("submit");
    missing.as_object_mut().unwrap().remove("summary");
    assert!(matches!(
        parse(&missing, ProtocolStage::Execute),
        Err(ProtocolError::InvalidFormat(_))
    ));

    let mut unknown = report("submit");
    unknown["unexpected"] = json!(true);
    assert!(matches!(
        parse(&unknown, ProtocolStage::Execute),
        Err(ProtocolError::InvalidFormat(_))
    ));
}

#[test]
fn rejects_each_binding_mismatch_without_repairing_it() {
    for key in ["task_id", "candidate_id", "input_revision"] {
        let mut changed = report("submit");
        changed[key] = json!("different");
        assert_eq!(
            parse(&changed, ProtocolStage::Execute).unwrap_err(),
            ProtocolError::BindingMismatch,
            "{key}"
        );
    }
    assert!(parse_report(
        &report("submit").to_string(),
        ProtocolStage::Execute,
        bindings("", "", ""),
    )
    .is_err());
    let mut empty = report("submit");
    empty["task_id"] = json!("");
    empty["candidate_id"] = json!("");
    empty["input_revision"] = json!("");
    assert!(parse_report(
        &empty.to_string(),
        ProtocolStage::Execute,
        bindings("", "", "")
    )
    .is_ok());
}

#[test]
fn distinguishes_unsupported_version_values() {
    for version in [json!(2), json!(true), json!("1")] {
        let mut changed = report("submit");
        changed["version"] = version;
        assert_eq!(
            parse(&changed, ProtocolStage::Execute).unwrap_err(),
            ProtocolError::UnsupportedVersion
        );
    }
}

#[test]
fn validates_top_level_field_types_summary_and_action_requirements() {
    let mut wrong_type = report("submit");
    wrong_type["requests"] = json!("none");
    assert!(matches!(
        parse(&wrong_type, ProtocolStage::Execute),
        Err(ProtocolError::InvalidFormat(_))
    ));

    let mut blank = report("submit");
    blank["summary"] = json!("  \n");
    assert!(matches!(
        parse(&blank, ProtocolStage::Execute),
        Err(ProtocolError::InvalidFormat(_))
    ));

    let mut no_wait_condition = report("wait");
    no_wait_condition["wait_condition"] = json!(" \n ");
    assert!(matches!(
        parse(&no_wait_condition, ProtocolStage::Execute),
        Err(ProtocolError::InvalidFormat(_))
    ));

    let mut no_revision_request = report("revise");
    no_revision_request["requests"] = json!(["", "  "]);
    assert!(matches!(
        parse(&no_revision_request, ProtocolStage::Review),
        Err(ProtocolError::InvalidFormat(_))
    ));
    let mut no_replan_request = report("replan");
    no_replan_request["requests"] = json!([]);
    assert_eq!(
        parse(&no_replan_request, ProtocolStage::Recover).unwrap_err(),
        ProtocolError::InvalidFormat("replan requires a concrete request in requests".into())
    );
}

#[test]
fn adds_only_legacy_retired_task_ids_and_preserves_complete_report_values() {
    let mut input = report("submit");
    input.as_object_mut().unwrap().remove("retired_task_ids");
    input["summary"] = json!("执行失败，保留原始记录");
    input["execution_results"] = json!([
        {
            "check_id": "failed-check",
            "command": "tool --check",
            "status": "failed",
            "exit_code": 7,
            "stdout": "artifacts/failure.stdout",
            "stderr": "artifacts/failure.stderr",
            "artifacts": ["artifacts/failure.stdout", "artifacts/failure.stderr"]
        },
        {
            "check_id": "blocked-check",
            "command": "tool --blocked",
            "status": "blocked",
            "exit_code": null,
            "stdout": "",
            "stderr": "environment missing",
            "artifacts": []
        }
    ]);
    input["plan"] = json!([{"nested": {"uninterpreted": [1, false, "值"]}}]);

    let parsed = parse(&input, ProtocolStage::Execute).unwrap().into_value();
    let mut expected = input;
    expected["retired_task_ids"] = json!([]);
    assert_eq!(parsed, expected);
}

#[test]
fn accepts_empty_bindings_and_preserves_all_valid_fields_without_side_effects() {
    let mut input = report("submit");
    input["task_id"] = json!("");
    input["candidate_id"] = json!("");
    input["input_revision"] = json!("");
    input["plan"] = json!([{"deep_contract": {"left untouched": true}}]);
    let parsed = parse_report(
        &input.to_string(),
        ProtocolStage::Execute,
        bindings("", "", ""),
    )
    .unwrap();
    assert_eq!(parsed.value(), &input);
}

#[test]
fn wait_probes_are_additive_and_reject_commands_unsafe_paths_and_unbounded_probes() {
    for probe in [
        json!({"kind":"path_exists","repository":"main","location":"source","path":".cache/dependencies-ready"}),
        json!({"kind":"tcp_ready","address":"127.0.0.1:8080"}),
        json!({"kind":"tcp_ready","address":"[::1]:3000"}),
        json!({"kind":"retry_after","seconds":15}),
        json!({"kind":"configuration_changed"}),
    ] {
        let mut waiting = report("wait");
        waiting["wait_probe"] = probe.clone();
        assert_eq!(
            parse(&waiting, ProtocolStage::Recover).unwrap().value()["wait_probe"],
            probe
        );
        waiting["action"] = json!("submit");
        assert!(parse(&waiting, ProtocolStage::Execute).is_err());
    }
    for probe in [
        json!({"kind":"command","command":"touch ready"}),
        json!({"kind":"path_exists","repository":"main","location":"source","path":"../secret"}),
        json!({"kind":"path_exists","repository":"main","location":"source","path":"/tmp/secret"}),
        json!({"kind":"path_exists","repository":"main","location":"source","path":"C:\\secret"}),
        json!({"kind":"tcp_ready","address":"localhost:8080"}),
        json!({"kind":"tcp_ready","address":"0.0.0.0:8080"}),
        json!({"kind":"tcp_ready","address":"127.0.0.1:0"}),
        json!({"kind":"retry_after","seconds":0}),
        json!({"kind":"retry_after","seconds":3601}),
        json!({"kind":"budget_available"}),
        json!({"kind":"configuration_changed","command":"ignored"}),
    ] {
        let mut waiting = report("wait");
        waiting["wait_probe"] = probe;
        assert!(
            parse(&waiting, ProtocolStage::Recover).is_err(),
            "{waiting}"
        );
    }
}
