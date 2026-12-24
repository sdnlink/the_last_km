// AM-CONTRACT CONFIG1: 解析version、checks、collector；拒绝未知字段、不合法命令或替换冻结检查；返回合并的只读命令表。 验收：FIX2
// AM-CONTRACT CONFIG2: 先完整验证命令、collector和真实工具，再同次修改回执；失败不写状态；按输入和规格版本绑定并归档历史配置。 验收：FIX2
use crate::run_checkpoint::RunCheckpoint;
use crate::coverage_collection::{Collector, FrozenCollector};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Configuration {
    version: u8,
    #[serde(default)]
    checks: BTreeMap<String, String>,
    #[serde(default)]
    coverage_collectors: BTreeMap<String, Collector>,
    #[serde(default)]
    change_size: Option<ChangeSize>,
}

pub(crate) const CHANGE_SIZE: &str = "/contract/change-size";

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChangeSize {
    pub(crate) max_files: u64,
    pub(crate) max_lines: u64,
    reason: String,
}

// AM-CONTRACT PG2: 只读取当前输入已冻结的正整数规模策略，旧输入不继承批准。
pub(crate) fn change_size(state: &RunCheckpoint) -> Result<Option<ChangeSize>, String> {
    state.receipts.get(CHANGE_SIZE)
        .filter(|row| row["input_revision"] == state.binding.input_revision)
        .map(|row| serde_json::from_value(row["policy"].clone()).map_err(|error| error.to_string()))
        .transpose()
}

fn validate_change_size(state: &RunCheckpoint, policy: Option<&ChangeSize>) -> Result<(), String> {
    if let Some(policy) = policy {
        if policy.max_files == 0 || policy.max_lines == 0 || policy.reason.trim().is_empty() || policy.reason.len() > 4096 {
            return Err("change_size 须包含正整数 max_files/max_lines 和不超过 4096 字节的适用理由 reason".into());
        }
        if change_size(state)?.is_some_and(|previous| previous.max_files != policy.max_files || previous.max_lines != policy.max_lines) {
            return Err("不能替换当前输入已冻结的规模门禁；请走需求变更审核".into());
        }
    }
    Ok(())
}

pub(crate) fn commands(state: &RunCheckpoint, report: &Value) -> Result<BTreeMap<String, String>, String> {
    let mut commands: BTreeMap<String, String> = serde_json::from_value(
        state.receipts.get(super::CHECKS).cloned().unwrap_or_else(|| json!({})),
    ).map_err(|error| error.to_string())?;
    if report["execution_configuration"].is_null() {
        return Ok(commands);
    }
    let configuration: Configuration = serde_json::from_value(report["execution_configuration"].clone())
        .map_err(|error| format!("execution_configuration 无效：{error}"))?;
    validate_change_size(state, configuration.change_size.as_ref())?;
    if configuration.coverage_collectors.values().any(|collector| !matches!(collector, Collector::Llvm(_))) {
        return Err("Node、Python 或浏览器覆盖率采集须通过新任务的项目执行配置登记".into());
    }
    if configuration.version != 1 || configuration.checks.len() > 200
        || configuration.coverage_collectors.len() > 30
        || (configuration.checks.is_empty() && configuration.coverage_collectors.is_empty() && configuration.change_size.is_none()) {
        return Err("执行配置须为 version=1，包含检查、覆盖率采集或规模门禁配置，检查最多 200 项、采集最多 30 项".into());
    }
    for (id, command) in configuration.checks {
        if id.is_empty() || id.len() > 512 || id.chars().any(char::is_whitespace)
            || id.contains('\0') || command.trim().is_empty() || command.len() > 16_384
            || command.contains('\0') || id.starts_with("A-") {
            return Err(format!("执行配置检查 {id} 无效；冻结验收脚本不能通过命令配置替换"));
        }
        if commands.get(&id).is_some_and(|prior| prior != &command) {
            return Err(format!("不能替换已冻结检查 {id}；请走需求变更审核"));
        }
        commands.insert(id, command);
    }
    if commands.len() > 200 || configuration.coverage_collectors.keys().any(|id| !commands.contains_key(id)) {
        return Err("执行配置检查总数超过 200 项或 collector 引用了未登记检查".into());
    }
    Ok(commands)
}

pub(crate) fn approve(state: &mut RunCheckpoint, report: &Value) -> Result<(), String> {
    let commands = commands(state, report)?;
    if report["execution_configuration"].is_null() {
        return Ok(());
    }
    let configuration: Configuration = serde_json::from_value(report["execution_configuration"].clone())
        .map_err(|error| error.to_string())?;
    let mut collectors: BTreeMap<String, FrozenCollector> = serde_json::from_value(
        state.receipts.get("/contract/coverage-collectors").cloned().unwrap_or_else(|| json!({})),
    ).map_err(|error| error.to_string())?;
    for (id, collector) in configuration.coverage_collectors {
        let frozen = collector.freeze()?;
        if collectors.get(&id).is_some_and(|prior| json!(prior) != json!(frozen)) {
            return Err(format!("不能替换已冻结 collector {id}；请走需求变更审核"));
        }
        collectors.insert(id, frozen);
    }
    if collectors.len() > 30 {
        return Err("覆盖率采集配置总数不能超过 30 项".into());
    }
    let record = json!({"binding":state.binding,"spec_version":super::version(state),
        "configuration":report["execution_configuration"],"checks":commands,"coverage_collectors":collectors});
    if state.receipts.get(super::pipeline::CONFIGURATION) == Some(&record) {
        return Ok(());
    }
    if let Some(previous) = state.receipts.get(super::pipeline::CONFIGURATION) {
        let digest = crate::execution_evidence::digest(previous.to_string().as_bytes());
        state.receipts.insert(format!("{}/{digest}", super::pipeline::CONFIGURATION), previous.clone());
    }
    if let Some(policy) = configuration.change_size.filter(|_| state.receipts.get(CHANGE_SIZE)
        .is_none_or(|row| row["input_revision"] != state.binding.input_revision)) {
        if let Some(previous) = state.receipts.get(CHANGE_SIZE) {
            let digest = crate::execution_evidence::digest(previous.to_string().as_bytes());
            state.receipts.insert(format!("{CHANGE_SIZE}/{digest}"), previous.clone());
        }
        state.receipts.insert(CHANGE_SIZE.into(), json!({"input_revision":state.binding.input_revision,
            "spec_version":super::version(state),"policy":policy}));
    }
    state.receipts.insert(super::CHECKS.into(), json!(commands));
    state.receipts.insert("/contract/coverage-collectors".into(), json!(collectors));
    state.receipts.insert(super::pipeline::CONFIGURATION.into(), record);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_size_is_reviewed_frozen_and_retained_across_input_changes() {
        let mut state = checkpoint();
        let valid = json!({"execution_configuration":{"version":1,"change_size":{
            "max_files":60,"max_lines":10000,"reason":"完整骨架分阶段审核，累计门禁沿来源共同祖先核对"}}});
        for policy in [json!({"max_files":0,"max_lines":10,"reason":"测试"}),
            json!({"max_files":1,"max_lines":0,"reason":"测试"}),
            json!({"max_files":1,"max_lines":10,"reason":" "}),
            json!({"max_files":1,"max_lines":10,"reason":"x".repeat(4097)}),
            json!({"max_files":-1,"max_lines":10,"reason":"测试"}),
            json!({"max_files":1.5,"max_lines":10,"reason":"测试"}),
            json!({"max_files":1,"max_lines":10,"reason":"测试","base":"new-tree"})] {
            let before = state.clone();
            assert!(approve(&mut state, &json!({"execution_configuration":{"version":1,"change_size":policy}})).is_err());
            assert_eq!(state, before);
        }
        let original = state.clone();
        approve(&mut state, &valid).unwrap();
        let saved = state.clone();
        approve(&mut state, &valid).unwrap();
        assert_eq!(state, saved);
        let mut explanation = valid.clone();
        explanation["execution_configuration"]["change_size"]["reason"] = json!("补充完整规模估算说明，不改变上限");
        approve(&mut state, &explanation).unwrap();
        assert_eq!(state.receipts[CHANGE_SIZE], saved.receipts[CHANGE_SIZE]);
        state = saved.clone();
        let mut replacement = valid.clone();
        replacement["execution_configuration"]["change_size"]["max_lines"] = json!(20000);
        assert!(approve(&mut state, &replacement).unwrap_err().contains("不能替换"));
        assert_eq!(state, saved);
        state.binding.input_revision = "revised-input".into();
        assert!(change_size(&state).unwrap().is_none());
        approve(&mut state, &replacement).unwrap();
        assert_eq!(change_size(&state).unwrap().unwrap().max_lines, 20000);
        assert_eq!(state.budget, original.budget);
        assert!(state.receipts.keys().any(|key| key.starts_with("/contract/change-size/")));
        state.receipts.get_mut(CHANGE_SIZE).unwrap()["policy"] = json!({"invalid":true});
        assert!(change_size(&state).is_err());
    }

    fn checkpoint() -> RunCheckpoint {
        serde_json::from_value(json!({"binding":{"run_id":"run","candidate_id":"tree","input_revision":"input"},
            "phase":"coverage","tasks":[],"accepted":[],"budget":{"authorized":{"calls":40},"used":{"calls":12}},
            "receipts":{"/contract/checks":{"git-diff":"git diff --check"}}})).unwrap()
    }

    #[test]
    fn configuration_validation_rejects_unknown_unresolved_and_replaced_checks_without_writes() {
        let state = checkpoint();
        assert_eq!(commands(&state, &json!({})).unwrap().len(), 1);
        let mut invalid = vec![json!({"version":2,"checks":{"tests":"true"}}),
            json!({"version":1}),json!({"version":1,"unknown":true}),
            json!({"version":1,"checks":{"git-diff":"false"}}),
            json!({"version":1,"coverage_collectors":{"missing":{"profdata":"/missing","cov":"/missing","binaries":["test"]}}}),
            json!({"version":1,"checks":(0..201).map(|index|(format!("test-{index}"),"true")).collect::<BTreeMap<_,_>>()}),
            json!({"version":1,"checks":(0..200).map(|index|(format!("test-{index}"),"true")).collect::<BTreeMap<_,_>>()})];
        for (id, command) in [("", "true"),("bad id", "true"),("nul\0", "true"),("A-10", "true"),("tests", " "),("tests", "\0")] {
            invalid.push(json!({"version":1,"checks":{id:command}}));
        }
        invalid.push(json!({"version":1,"checks":{"x".repeat(513):"true"}}));
        invalid.push(json!({"version":1,"checks":{"tests":"x".repeat(16_385)}}));
        for configuration in invalid {
            let mut candidate = state.clone();
            assert!(approve(&mut candidate, &json!({"execution_configuration":configuration})).is_err());
            assert_eq!(candidate, state);
        }
    }

    #[test]
    fn approved_configuration_retains_history_and_is_idempotent() {
        let mut state = checkpoint();
        let before = state.clone();
        approve(&mut state, &json!({})).unwrap();
        assert_eq!(state, before);
        let first = json!({"execution_configuration":{"version":1,"checks":{"git-diff":"git diff --check","business":"true"}}});
        approve(&mut state, &first).unwrap();
        let saved = state.clone();
        approve(&mut state, &first).unwrap();
        assert_eq!(state, saved);
        approve(&mut state, &json!({"execution_configuration":{"version":1,"checks":{"second":"true"}}})).unwrap();
        assert_eq!(state.budget, before.budget);
        assert_eq!(state.receipts[super::super::pipeline::CONFIGURATION]["binding"], json!(state.binding));
        assert!(state.receipts.keys().any(|key|key.starts_with("/contract/execution-configuration/")));
        assert_eq!(state.receipts[super::super::CHECKS]["business"], "true");
    }

    #[test]
    fn collectors_require_real_tools_and_cannot_replace_frozen_identity() {
        let root = std::env::temp_dir().join(format!("execution-config-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        for name in ["profdata","cov","other"] { std::fs::write(root.join(name), name).unwrap(); }
        let mut state = checkpoint();
        let report = |cov: &str,binaries: Vec<&str>|json!({"execution_configuration":{"version":1,"checks":{"coverage":"true"},
            "coverage_collectors":{"coverage":{"profdata":root.join("profdata"),"cov":root.join(cov),"binaries":binaries}}}});
        for invalid in [report("missing",vec!["binary"]),report("cov",vec![]),report("cov",vec!["../binary"])] {
            let before = state.clone();
            assert!(approve(&mut state, &invalid).is_err());
            assert_eq!(state, before);
        }
        approve(&mut state, &report("cov",vec!["binary"])).unwrap();
        let frozen = state.clone();
        assert!(approve(&mut state, &report("other",vec!["binary"])).is_err());
        assert_eq!(state, frozen);
        let collector: FrozenCollector = serde_json::from_value(state.receipts["/contract/coverage-collectors"]["coverage"].clone()).unwrap();
        collector.verify().unwrap();
        state.receipts.insert("/contract/coverage-collectors".into(),json!((0..30)
            .map(|index|(format!("existing-{index}"),json!(collector))).collect::<BTreeMap<_,_>>()));
        let full=state.clone();
        assert!(approve(&mut state,&report("cov",vec!["binary"])).unwrap_err().contains("总数"));
        assert_eq!(state,full);
        std::fs::remove_dir_all(root).unwrap();
    }
}
