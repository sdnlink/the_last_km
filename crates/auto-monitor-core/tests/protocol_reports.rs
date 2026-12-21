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
        "module_ids": [],
        "retired_task_ids": [],
        "plan": [],
        "modules": [],
        "execution_results": [],
        "issue_resolutions": []
    })
}

#[test]
fn a_structured_detail_report_can_exceed_two_mib_without_truncation() {
    let mut value = report("submit_detail");
    let solution = "界".repeat(750_000);
    value["design_details"] = json!({"T-1":{"solution":solution,"verification":"实测"}});
    assert!(value.to_string().len() > 2 * 1024 * 1024);
    let parsed = parse(&value, ProtocolStage::PlanAssignments).unwrap();
    assert_eq!(parsed.value()["design_details"], value["design_details"]);
}

#[test]
fn only_reviewer_acceptance_can_select_the_next_coverage_handoff() {
    for mode in [json!("continue"), json!("coverage"), Value::Null] {
        let mut value = report("accept");
        value["after_accept"] = mode;
        assert!(parse(&value, ProtocolStage::Review).is_ok());
    }
    for mode in [json!("plan"), json!(true), json!(2), json!({})] {
        let mut value = report("accept");
        value["after_accept"] = mode;
        assert!(parse(&value, ProtocolStage::Review).is_err());
    }
    for (action, stage) in [("submit",ProtocolStage::Execute), ("dispatch",ProtocolStage::Plan),
        ("accept",ProtocolStage::Coverage), ("revise",ProtocolStage::Review), ("replan",ProtocolStage::Recover)] {
        let mut value = report(action);
        value["after_accept"] = json!("coverage");
        assert!(parse(&value, stage).is_err(), "{action} {stage:?}");
    }
}

#[test]
fn execution_configuration_is_a_proposal_or_coverage_acceptance_not_a_role_override() {
    for (action,stage,allowed) in [("dispatch",ProtocolStage::Plan,true),("accept",ProtocolStage::Coverage,true),
        ("wait",ProtocolStage::Plan,false),("revise",ProtocolStage::Coverage,false),
        ("submit",ProtocolStage::Execute,false),("accept",ProtocolStage::Review,false),
        ("replan",ProtocolStage::Recover,false)] {
        let mut value=report(action);value["execution_configuration"]=json!({"version":1,"checks":{"business":"true"}});
        assert_eq!(parse(&value,stage).is_ok(),allowed,"{stage:?} {action}");
        value["execution_configuration"]=Value::Null;
        assert!(parse(&value,stage).is_ok());
    }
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
fn worker_detail_is_exclusive_to_the_read_only_worker_planning_stage() {
    let mut value = report("submit_detail");
    value["design_details"] = json!({"T-1":{"solution":"实现交付","verification":"核对结果"}});
    assert!(parse(&value, ProtocolStage::PlanAssignments).is_ok());
    assert!(parse(&value, ProtocolStage::Plan).is_err());
    assert!(parse(&value, ProtocolStage::Coverage).is_err());
    value["plan"] = json!([{"id":"BUILD"}]);
    assert!(parse(&value, ProtocolStage::PlanAssignments).is_err());
    value["plan"] = json!([]);
    value["spec"] = json!([{"id":"R1"}]);
    assert!(parse(&value, ProtocolStage::PlanAssignments).is_err());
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
    let nested = json!([{"nested": {"uninterpreted": [1, false, "值"]}}]);
    input["plan"] = nested.clone();
    assert!(parse(&input, ProtocolStage::Execute).is_err(), "Worker 不得携带新派单");
    input["plan"] = json!([]);

    let parsed = parse(&input, ProtocolStage::Execute).unwrap().into_value();
    let mut expected = input;
    expected["retired_task_ids"] = json!([]);
    assert_eq!(parsed, expected);
    let mut planning = report("dispatch");
    planning["plan"] = nested.clone();
    assert_eq!(parse(&planning, ProtocolStage::Plan).unwrap().value()["plan"], nested);
}

#[test]
fn accepts_empty_bindings_and_preserves_all_valid_fields_without_side_effects() {
    let mut input = report("dispatch");
    input["task_id"] = json!("");
    input["candidate_id"] = json!("");
    input["input_revision"] = json!("");
    input["plan"] = json!([{"deep_contract": {"left untouched": true}}]);
    let parsed = parse_report(
        &input.to_string(),
        ProtocolStage::Plan,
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

#[test]
fn rejects_cross_role_payloads_and_preserves_fields_only_in_their_own_stage() {
    for (field, stage, action, payload) in [
        ("plan", ProtocolStage::Plan, "dispatch", json!([{"id":"NEW"}])),
        ("modules", ProtocolStage::Plan, "dispatch", json!([{"id":"M1"}])),
        ("retired_task_ids", ProtocolStage::Plan, "dispatch", json!(["OLD"])),
        ("module_ids", ProtocolStage::Review, "accept", json!(["M1"])),
        ("issue_resolutions", ProtocolStage::Review, "accept", json!([{"id":"AUD-1"}])),
        ("execution_results", ProtocolStage::Execute, "submit", json!([{"check_id":"check"}])),
        ("claims", ProtocolStage::Execute, "submit", json!([{"ref_requirement":"R1"}])),
        ("issues", ProtocolStage::Review, "revise", json!([{"id":"I-1"}])),
        ("issue_closures", ProtocolStage::Review, "accept", json!([{"id":"I-1"}])),
        ("acceptance_evidence", ProtocolStage::Review, "accept", json!([{"ref_requirement":"R1"}])),
        ("responses", ProtocolStage::Rebuttal, "respond", json!([{"id":"I-1"}])),
        ("rulings", ProtocolStage::Arbitrate, "rule", json!([{"id":"I-1"}])),
        ("change_ruling", ProtocolStage::Arbitrate, "rule", json!({"approved":true})),
        ("check_request", ProtocolStage::Arbitrate, "request_check", json!({"check_id":"check"})),
        ("change_request", ProtocolStage::Execute, "request_change", json!({"change":"澄清验收"})),
        ("spec", ProtocolStage::Plan, "dispatch", json!([{"id":"R1"}])),
        ("acceptance_tests", ProtocolStage::Plan, "dispatch", json!([{"id":"A-1"}])),
        ("bug", ProtocolStage::Plan, "dispatch", json!({"observed":"现象"})),
        ("diagnosis", ProtocolStage::Plan, "dispatch", json!({"cause":"原因"})),
        ("design", ProtocolStage::Plan, "dispatch", json!("实施设计")),
    ] {
        let mut owned = report(action);
        owned[field] = payload.clone();
        assert_eq!(parse(&owned, stage).unwrap().value()[field], payload, "{field}");
        let other = if stage == ProtocolStage::Recover { ProtocolStage::Execute } else { ProtocolStage::Recover };
        let mut rejected = report("wait");
        rejected[field] = payload;
        assert!(matches!(parse(&rejected, other), Err(ProtocolError::InvalidFormat(message)) if message.contains(field)), "{field}");
    }
    for (stage, action, field) in [
        (ProtocolStage::Review, "revise", "acceptance_evidence"),
        (ProtocolStage::Arbitrate, "rule", "check_request"),
        (ProtocolStage::Arbitrate, "request_check", "rulings"),
        (ProtocolStage::Execute, "submit", "change_request"),
        (ProtocolStage::Rebuttal, "request_change", "responses"),
        (ProtocolStage::Execute, "submit", "spec"),
        (ProtocolStage::Plan, "wait", "retired_task_ids"),
    ] {
        let mut rejected = report(action);
        rejected[field] = json!(["unexpected"]);
        assert!(parse(&rejected, stage).is_err(), "{field}: {action}");
    }
}

#[test]
fn empty_template_fields_are_compatible_but_scalar_payloads_are_not_authority() {
    for empty in [Value::Null, json!([]), json!({}), json!("")] {
        let mut waiting = report("wait");
        waiting["claims"] = empty;
        assert!(parse(&waiting, ProtocolStage::Recover).is_ok());
    }
    for invalid in [json!(true), json!(false), json!(0), json!("claim"), json!(["claim"]), json!({"claim":true})] {
        let mut waiting = report("wait");
        waiting["claims"] = invalid;
        assert!(parse(&waiting, ProtocolStage::Recover).is_err());
    }
}
