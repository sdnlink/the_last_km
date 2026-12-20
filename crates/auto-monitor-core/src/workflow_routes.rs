// AM-CONTRACT FLOW-01: 读取并缓存唯一活动规则，拒绝非法内置规则。 验收 FLOW1。
// AM-CONTRACT FLOW-02: 解析活动阶段或已登记的兼容别名。 验收 FLOW1。
// AM-CONTRACT FLOW-03: 核对阶段、授权角色和事件。 验收 FLOW1。
// AM-CONTRACT FLOW-04: 在持久化前验证该授权事件允许所选后继。 验收 FLOW2。
use crate::run_checkpoint::RunPhase;
use serde::Deserialize;
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Deserialize)]
struct Routing {
    workflow: Workflow,
}

#[derive(Deserialize)]
struct Workflow {
    version: u32,
    aliases: BTreeMap<String, String>,
    stages: BTreeMap<String, Stage>,
}

#[derive(Deserialize)]
pub(crate) struct Stage {
    pub role: Option<String>,
    pub report: Option<String>,
    pub(crate) routes: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

fn workflow() -> &'static Workflow {
    static ROUTES: OnceLock<Workflow> = OnceLock::new();
    ROUTES.get_or_init(|| {
        let routing: Routing = serde_json::from_str(include_str!("../../../pipeline/routing.yaml"))
            .expect("内置流程路由数据无效");
        let workflow = routing.workflow;
        assert_eq!(workflow.version, 1, "不支持内置流程路由版本");
        assert!(
            workflow
                .aliases
                .values()
                .all(|name| workflow.stages.contains_key(name))
                && workflow
                    .stages
                    .values()
                    .all(|stage| stage.routes.values().all(|actions| actions
                        .values()
                        .flatten()
                        .all(|name| workflow.stages.contains_key(name)))),
            "内置流程路由引用未知阶段"
        );
        workflow
    })
}

pub(crate) fn stage(name: &str) -> Option<&'static Stage> {
    let workflow = workflow();
    workflow
        .stages
        .get(workflow.aliases.get(name).map_or(name, String::as_str))
}

pub(crate) fn allows(stage_name: &str, role: &str, action: &str) -> bool {
    stage(stage_name)
        .and_then(|stage| stage.routes.get(role))
        .is_some_and(|actions| actions.contains_key(action))
}

pub(crate) fn transition(
    from: RunPhase,
    role: &str,
    action: &str,
    to: RunPhase,
) -> Result<RunPhase, String> {
    let source = from.workflow_stage();
    let target = to.workflow_stage();
    if stage(source)
        .and_then(|stage| stage.routes.get(role))
        .and_then(|actions| actions.get(action))
        .is_some_and(|targets| targets.iter().any(|name| name == target))
    {
        Ok(to)
    } else {
        Err(format!(
            "当前流水线未登记交接 {source}/{role}/{action} → {target}"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_rejects_unregistered_role_action_and_destination() {
        assert_eq!(
            transition(RunPhase::Execute, "Worker", "submit", RunPhase::Verify).unwrap(),
            RunPhase::Verify
        );
        assert_eq!(
            transition(RunPhase::Waiting, "Human", "resume-wait", RunPhase::Review).unwrap(),
            RunPhase::Review
        );
        assert_eq!(
            transition(RunPhase::Waiting, "Watchdog", "ready", RunPhase::Verify).unwrap(),
            RunPhase::Verify
        );
        for (from, actor, action, to) in [
            (RunPhase::Execute, "Reviewer", "submit", RunPhase::Verify),
            (
                RunPhase::Review,
                "Reviewer",
                "accept",
                RunPhase::PlanAssignments,
            ),
            (RunPhase::Waiting, "Watchdog", "ready", RunPhase::Done),
            (
                RunPhase::Waiting,
                "Human",
                "approve-plan",
                RunPhase::Execute,
            ),
        ] {
            assert!(transition(from, actor, action, to)
                .unwrap_err()
                .contains("未登记交接"));
        }
    }
}
