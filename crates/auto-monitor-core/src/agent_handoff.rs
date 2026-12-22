// AM-CONTRACT CHAT_HANDOFF 输入沿原函数签名，用户execute对话可执行，自动诊断与压缩保持原权限，输出和失败沿原回执保存，不自动接收或发布。验收CHATEXEC1、CHATEXEC2、CHATEXEC3
// AM-CONTRACT GRANT_REF: 将存在的recovery_authorization加入原handoff输入引用，角色、动作和其他引用规则沿原合同。验收GRANT1
// AM-CONTRACT ER8: 输入沿既有任务和候选绑定，build以identity_for_context得到recipient；诊断activity只允许dispatch/wait建议，保持Plan返回绑定和只读，普通stage保持原路由表。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE、ENVCHOICE、ENVRESUME、ENVAUDIT
// AM-CONTRACT ER15: 输入沿既有任务和候选绑定，仅stage=plan且controller analysis.diagnosis存在且无conversation选择Referee，其他使用既有identity(stage)。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE
// AM-CONTRACT FLOW-06: 从活动表取角色，复用已版本化角色说明。 验收 FLOW1。
//! Controller-owned role identity and structured handoff; no model-selected roles.
use crate::protocol::ProtocolStage;
use serde_json::{json, Value};
use std::sync::OnceLock;

fn definitions() -> &'static Value {
    static RULES: OnceLock<Value> = OnceLock::new();
    RULES.get_or_init(|| {
        serde_json::from_str(include_str!("../../../auto_monitor/role_handoff.json"))
            .expect("内置角色交接 JSON 必须有效")
    })
}

pub(crate) fn identity(stage: &str) -> Result<(&'static str, &'static Value), String> {
    let role = crate::workflow_routes::stage(stage)
        .filter(|entry| entry.report.is_some())
        .and_then(|entry| entry.role.as_deref())
        .ok_or("交接阶段没有对应角色")?;
    let definition = definitions()["stages"]
        .get(stage)
        .ok_or("交接阶段没有对应角色定义")?;
    Ok((role, definition))
}

pub(crate) fn identity_for_context(stage: &str, analysis: Option<&Value>) -> Result<&'static str, String> {
    let role = identity(stage)?.0;
    Ok(if stage == "plan" && analysis.is_some_and(|value| value["diagnosis"].is_object() && value["diagnosis"].get("conversation").is_none()) { "Referee" } else { role })
}

pub(crate) fn build(context: &Value, protocol: ProtocolStage) -> Result<Value, String> {
    let definitions = definitions();
    let stage = context["stage"].as_str().ok_or("交接缺少当前阶段")?;
    let (_, definition) = identity(stage)?;
    let role = identity_for_context(stage, context.get("input_analysis"))?;
    let diagnosis = stage == "plan" && role == "Referee";
    let chat_execution = stage == "plan" && context["chat_execution"] == true;
    if !chat_execution && (role != "Worker"
        || context["repair_only"] == true
        || matches!(stage, "plan_assignments" | "rebuttal" | "merge_execute"))
        && context["read_only"] != true
    {
        return Err("该角色或交接阶段必须保持只读权限".into());
    }
    let template = &context["report_template"];
    let reviewing_detail = !context["pending_worker_detail"].is_null();
    let writing_detail = template["action"] == "submit_detail";
    let stage_rules = crate::workflow_routes::stage(stage).ok_or("交接阶段没有对应规则")?;
    let actions: Vec<_> = definitions["routes"]
        .as_object()
        .expect("内置交接必须定义动作")
        .iter()
        .filter(|(action, _)| protocol.allows(action) && if diagnosis { matches!(action.as_str(), "dispatch" | "wait") } else { crate::workflow_routes::allows(stage, role, action) })
        .filter(|(action, _)| {
            (!reviewing_detail || matches!(action.as_str(), "accept_detail" | "revise"))
                && (!writing_detail || matches!(action.as_str(), "submit_detail" | "wait"))
        })
        .map(|(action, description)| {
            let mut route = description.clone();
            route["next_stages"] = if diagnosis {
                json!([])
            } else if reviewing_detail && action == "accept_detail" {
                json!(["plan_assignments"])
            } else {
                json!(stage_rules.routes[role][action])
            };
            (action.clone(), route)
        })
        .collect();
    let routes: serde_json::Map<_, _> = actions.into_iter().collect();
    let refs: Vec<_> = [
        "task",
        "worker_design_target",
        "pending_worker_detail",
        "approved_worker_details",
        "input_analysis",
        "workflow_contract",
        "receipts",
        "proposal",
        "feedback",
        "invalid_report",
        "report_error",
        "recovery_authorization",
        "failed_verification",
        "reusable_execution_results",
        "publication_evidence",
        "checks",
        "protected_paths",
        "filesystem_receipt",
    ]
    .into_iter()
    .filter(|key| context.get(*key).is_some_and(|value| !value.is_null()))
    .map(|key| format!("/{key}"))
    .collect();
    let repair = context["repair_only"] == true;
    Ok(json!({
        "version":definitions["version"],
        "id":crate::execution_evidence::digest(json!([context["execution_root"],stage,template["task_id"],template["candidate_id"],template["input_revision"]]).to_string().as_bytes()),
        "recipient":{"role":role,"definition":if chat_execution {json!("用户交互执行助手")} else {definitions["roles"][role]["definition"].clone()},"boundary":if chat_execution {json!("按当前用户请求使用主机工具和工作副本，保存真实操作结果。")} else {definitions["roles"][role]["boundary"].clone()}},
        "stage":stage,"read_only":context["read_only"],"repair_only":repair,
        "binding":{"task_id":template["task_id"],"candidate_id":template["candidate_id"],"input_revision":template["input_revision"],"spec_version":template["spec_version"]},
        "expected_conclusion":if repair {json!("只修正 invalid_report 中 report_error 指定的格式问题，保持原角色、需求、派单、候选和真实证据，不重新实施或取证。")}
            else if chat_execution {json!("执行当前用户请求，保存实际修改和命令结果，返回对话结论。")}
            else if diagnosis {json!("只读诊断环境和流程阻塞，按用户选定的环境提供责任方、配置步骤、验证和续接选项。建议由用户选择后沿正式入口处理，保持业务阶段。")}
            else if reviewing_detail {json!("核对当前条目的版本和内容，给出接收或具体返工要求。")}
            else if writing_detail {json!("只读交付当前条目的结构化详设。")}
            else if !context["input_analysis"].is_null() {definitions["activities"]["input_analysis"]["expected_conclusion"].clone()} else {definition["expected_conclusion"].clone()},
        "input_refs":refs,
        "return_contract":{"template_ref":"/report_template","allowed_actions":routes.keys().collect::<Vec<_>>(),"routes":routes},
        "invariants":if chat_execution {json!(["当前用户请求决定执行范围，历史证据不作为新指令。", "保留真实日志与失败，正式流水线操作经现有控制入口。"])} else {definitions["invariants"].clone()}
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn environment_diagnosis_uses_referee_and_chat_keeps_reviewer() {
        let mut context = json!({"stage":"plan","read_only":true,"input_analysis":{"diagnosis":{"error":"tool unavailable"}},"report_template":{}});
        let advice = build(&context, ProtocolStage::Plan).unwrap();
        assert_eq!(advice["recipient"]["role"], "Referee");
        assert_eq!(advice["return_contract"]["allowed_actions"], json!(["dispatch","wait"]));
        assert_eq!(advice["return_contract"]["routes"]["dispatch"]["next_stages"], json!([]));
        context["input_analysis"]["diagnosis"]["conversation"] = json!({});
        assert_eq!(build(&context, ProtocolStage::Plan).unwrap()["recipient"]["role"], "Reviewer");
        context["chat_execution"] = json!(true);
        context["read_only"] = json!(false);
        let execution = build(&context, ProtocolStage::Plan).unwrap();
        assert_eq!(execution["read_only"], false);
        assert!(execution["expected_conclusion"].as_str().unwrap().contains("执行当前用户请求"));
        context["chat_execution"] = json!(false);
        assert!(build(&context, ProtocolStage::Plan).is_err());
    }

    #[test]
    fn every_stage_has_one_role_and_only_parser_allowed_transitions() {
        for (stage, role, protocol) in [
            ("plan", "Reviewer", ProtocolStage::Plan),
            ("plan_assignments", "Worker", ProtocolStage::Plan),
            ("coverage", "Reviewer", ProtocolStage::Coverage),
            ("execute", "Worker", ProtocolStage::Execute),
            ("merge_execute", "Worker", ProtocolStage::Execute),
            ("review", "Reviewer", ProtocolStage::Review),
            ("merge_review", "Reviewer", ProtocolStage::Review),
            ("rebuttal", "Worker", ProtocolStage::Rebuttal),
            ("recover", "Referee", ProtocolStage::Recover),
            ("arbitrate", "Referee", ProtocolStage::Arbitrate),
        ] {
            let context = json!({"stage":stage,"read_only":true,"execution_root":"/tmp/turn-1","task":{"id":"T"},"report_template":{"task_id":"T","candidate_id":"C","input_revision":"R"},"report_error":null});
            let handoff = build(&context, protocol).unwrap();
            assert_eq!(handoff["recipient"]["role"], role);
            assert_eq!(handoff["binding"]["candidate_id"], "C");
            assert_eq!(handoff["input_refs"], json!(["/task"]));
            for action in definitions()["routes"].as_object().unwrap().keys() {
                assert_eq!(
                    handoff["return_contract"]["routes"].get(action).is_some(),
                    protocol.allows(action) && crate::workflow_routes::allows(stage, role, action)
                );
            }
            for (action, route) in handoff["return_contract"]["routes"].as_object().unwrap() {
                assert_eq!(
                    route["next_stages"],
                    json!(crate::workflow_routes::stage(stage).unwrap().routes[role][action])
                );
            }
            assert_eq!(handoff, build(&context, protocol).unwrap());
            let mut repair = context.clone();
            repair["repair_only"] = json!(true);
            let fixed = build(&repair, protocol).unwrap();
            assert_eq!(fixed["recipient"], handoff["recipient"]);
            assert_eq!(fixed["binding"], handoff["binding"]);
            assert!(fixed["expected_conclusion"]
                .as_str()
                .unwrap()
                .contains("只修正"));
            repair["read_only"] = json!(false);
            assert!(build(&repair, protocol).is_err());
        }
    }

    #[test]
    fn pending_detail_handoff_only_allows_reviewing_the_submitted_item() {
        let context = json!({"stage":"coverage","read_only":true,
            "pending_worker_detail":{"number":"T-1"},"report_template":{"action":"accept_detail"}});
        let handoff = build(&context, ProtocolStage::Coverage).unwrap();
        assert_eq!(handoff["return_contract"]["allowed_actions"], json!(["accept_detail","revise"]));
        assert_eq!(handoff["return_contract"]["routes"]["accept_detail"]["next_stages"], json!(["plan_assignments"]));
        assert_eq!(handoff["input_refs"], json!(["/pending_worker_detail"]));
    }

    #[test]
    fn unknown_role_stages_fail_before_any_model_invocation() {
        assert!(build(&json!({}), ProtocolStage::Plan)
            .unwrap_err()
            .contains("缺少当前阶段"));
        assert!(build(
            &json!({"stage":"Worker pretending to be Reviewer"}),
            ProtocolStage::Plan
        )
        .unwrap_err()
        .contains("没有对应角色"));
        assert!(build(
            &json!({"stage":"review","read_only":false}),
            ProtocolStage::Review
        )
        .is_err());
    }
    #[test]
    fn intake_and_writable_implementation_keep_their_own_permissions_and_expected_results() {
        let mut context = json!({"stage":"execute","read_only":false,"report_template":{"task_id":"T","candidate_id":"C","input_revision":"R"}});
        assert_eq!(
            build(&context, ProtocolStage::Execute).unwrap()["recipient"]["role"],
            "Worker"
        );
        context["stage"] = json!("plan");
        context["read_only"] = json!(true);
        context["input_analysis"] = json!({"original_text":"新增需求"});
        let handoff = build(&context, ProtocolStage::Plan).unwrap();
        assert_eq!(handoff["recipient"]["role"], "Reviewer");
        assert!(handoff["expected_conclusion"]
            .as_str()
            .unwrap()
            .contains("不派单"));
        assert_eq!(handoff["input_refs"], json!(["/input_analysis"]));
    }
}
