//! User acceptance contracts. Only validate structure and project accepted evidence.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequirementDefinition {
    pub id: String,
    pub text: String,
    pub module_ids: Vec<String>,
    #[serde(default)]
    pub evidence_paths: Vec<String>,
    #[serde(default)]
    pub checks: Vec<String>,
}

pub(super) fn custom(config: &AgentTask) -> bool {
    config.managed_plan || !config.modules.is_empty() || !config.requirements.is_empty()
}

pub(super) fn validate(config: &AgentTask) -> Result<(), String> {
    crate::module_ledger::validate_definitions(&config.modules)
        .map_err(|error| format!("模块配置无效：{error}"))?;
    if config.requirements.len() > 200
        || serde_json::to_vec(&config.requirements).map_err(err)?.len() > 128 * 1024
    {
        return Err("逐条需求最多 200 项，总计不能超过 128 KiB".into());
    }
    if config.checks.len() > 200
        || config.checks.iter().any(|(id, command)| {
            id.trim().is_empty()
                || id.len() > 512
                || id.contains('\0')
                || command.trim().is_empty()
                || command.len() > 16000
                || command.contains('\0')
        })
    {
        return Err("检查配置最多 200 项，编号和命令不能为空或包含 NUL".into());
    }
    let catalog = catalog(config);
    let modules: BTreeSet<_> = catalog["modules"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|module| module["id"].as_str())
        .collect();
    let manual: BTreeSet<_> = config.manual_module_acceptance.iter().map(String::as_str).collect();
    if manual.len() != config.manual_module_acceptance.len()
        || !manual.is_subset(&modules)
        || (!manual.is_empty() && !config.managed_plan)
    {
        return Err("人工签收须启用方案确认，并引用唯一的已登记模块".into());
    }
    let mut seen = BTreeSet::new();
    for requirement in &config.requirements {
        if !stable_id(&requirement.id)
            || !seen.insert(&requirement.id)
            || requirement.text.trim().is_empty()
            || requirement.text.chars().count() > 2000
            || requirement.text.contains('\0')
            || requirement.module_ids.is_empty()
            || requirement.module_ids.len() > 30
            || requirement.evidence_paths.len() > 30
            || requirement.checks.len() > 30
        {
            return Err(
                "逐条需求须有唯一稳定编号、正文和 1–30 个模块，证据及检查各最多 30 项".into(),
            );
        }
        if requirement
            .module_ids
            .iter()
            .any(|id| !modules.contains(id.as_str()))
            || requirement.module_ids.iter().collect::<BTreeSet<_>>().len()
                != requirement.module_ids.len()
        {
            return Err(format!("需求 {} 引用了未知或重复模块", requirement.id));
        }
        if requirement
            .evidence_paths
            .iter()
            .any(|path| !relative_file(path))
        {
            return Err(format!(
                "需求 {} 的证据须为项目内相对文件路径",
                requirement.id
            ));
        }
    }
    for item in catalog["modules"]
        .as_array()
        .unwrap()
        .iter()
        .chain(catalog["requirements"].as_array().unwrap())
    {
        if strings(item, "checks").any(|id| !config.checks.contains_key(id)) {
            return Err(format!("验收项 {} 引用了未登记检查", item["id"]));
        }
    }
    Ok(())
}

fn stable_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}
fn relative_file(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 2000
        && !path.contains(['\0', ':', '*', '?'])
        && !path.starts_with(['/', '\\'])
        && !path
            .split(['/', '\\'])
            .any(|part| part.is_empty() || part == ".." || part == ".")
}
fn strings<'a>(item: &'a Value, field: &str) -> impl Iterator<Item = &'a str> {
    item[field]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

pub(super) fn catalog(config: &AgentTask) -> Value {
    let mut modules = if config.modules.is_empty() {
        vec![
            json!({"id":"main","title":"主模块","acceptance":["完成 requirement 字段定义的业务并实际验证"],"depends_on":[],"checks":[],"files":[]}),
        ]
    } else {
        config.modules.clone()
    };
    for module in &mut modules {
        module["criteria"] = json!(strings(module, "acceptance").enumerate()
            .map(|(index, text)| json!({"id":format!("{}:{}",module["id"].as_str().unwrap(),index+1),"text":text})).collect::<Vec<_>>());
    }
    let requirements = if config.requirements.is_empty() {
        vec![json!({"id":"1","text":"完成当前需求及追加要求（见 requirement 字段）","module_ids":modules.iter().map(|module|&module["id"]).collect::<Vec<_>>(),"evidence_paths":[],"checks":[]})]
    } else {
        config.requirements.iter().map(|req| json!(req)).collect()
    }.into_iter().map(|mut requirement| {
        requirement["criterion_id"] = json!(format!("req:{}:1",requirement["id"].as_str().unwrap()));
        requirement
    }).collect::<Vec<_>>();
    json!({"configured":custom(config),"modules":modules,"requirements":requirements})
}

pub(super) fn module_criteria(catalog: &Value) -> BTreeMap<String, Vec<String>> {
    catalog["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|module| {
            (
                module["id"].as_str().unwrap().to_owned(),
                module["criteria"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|item| item["id"].as_str().unwrap().to_owned())
                    .collect(),
            )
        })
        .collect()
}
pub(super) fn requirement_criteria(catalog: &Value) -> Vec<String> {
    catalog["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["criterion_id"].as_str().unwrap().to_owned())
        .collect()
}

fn verifies(task: &Value, criteria: &[String]) -> bool {
    matches!(
        task["delivery_scope"].as_str(),
        Some("module" | "requirement")
    ) && criteria
        .iter()
        .all(|id| strings(task, "criterion_ids").any(|criterion| criterion == id))
}

/// Custom configuration adds dependency and verification contracts to existing plan validation.
pub(super) fn validate_plan(
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    report: &Value,
) -> Result<(), String> {
    if !custom(&state.config) {
        return Ok(());
    }
    let proposal = if checkpoint.phase == RunPhase::Coverage && report["action"] == "accept" {
        checkpoint
            .receipts
            .get("/planning/proposal")
            .unwrap_or(report)
    } else {
        report
    };
    let Some(plan) = proposal["plan"].as_array().filter(|plan| !plan.is_empty()) else {
        return Ok(());
    };
    let catalog = catalog(&state.config);
    let criteria = module_criteria(&catalog);
    let mut prior: Vec<Value> = checkpoint
        .tasks
        .iter()
        .filter(|task| checkpoint.accepted.contains(&task.id))
        .map(|task| serde_json::to_value(task).expect("serializable contract"))
        .collect();
    for task in plan {
        for module in catalog["modules"].as_array().unwrap() {
            if verifies(task, &criteria[module["id"].as_str().unwrap()]) {
                require_checks(task, strings(module, "checks"))?;
            }
        }
        if let Some(module) = catalog["modules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|module| module["id"] == task["module_id"])
        {
            // A downstream module must explicitly depend on a verified prerequisite milestone.
            for dependency in strings(module, "depends_on") {
                let mut ancestors = BTreeSet::new();
                collect_ancestors(task, &prior, &mut ancestors);
                if !prior.iter().any(|candidate| {
                    ancestors.contains(candidate["id"].as_str().unwrap_or(""))
                        && verifies(candidate, &criteria[dependency])
                }) {
                    return Err(format!(
                        "派单 {} 缺少依赖模块 {dependency} 的验收前置派单",
                        task["id"]
                    ));
                }
            }
            if matches!(
                task["delivery_scope"].as_str(),
                Some("module" | "requirement")
            ) {
                if !verifies(task, &criteria[module["id"].as_str().unwrap()]) {
                    return Err(format!("派单 {} 未覆盖本模块全部验收项", task["id"]));
                }
                require_checks(task, strings(module, "checks"))?;
            }
        }
        if task["delivery_scope"] == "requirement" {
            if task["kind"] != "verification" {
                return Err("最终逐条需求验收须使用只读验证派单".into());
            }
            if !verifies(task, &requirement_criteria(&catalog)) {
                return Err("最终需求验收派单须覆盖全部逐条需求标准".into());
            }
            for requirement in catalog["requirements"].as_array().unwrap() {
                require_checks(task, strings(requirement, "checks"))?;
                for module in strings(requirement, "module_ids") {
                    if !verifies(task, &criteria[module])
                        && !prior
                            .iter()
                            .any(|candidate| verifies(candidate, &criteria[module]))
                    {
                        return Err(format!(
                            "需求 {} 缺少模块 {module} 的验收派单",
                            requirement["id"]
                        ));
                    }
                }
            }
        }
        prior.push(task.clone());
    }
    for (module, ids) in &criteria {
        if !prior.iter().any(|task| {
            verifies(task, ids) && (!state.config.managed_plan
                || (task["module_id"] == *module && task["delivery_scope"] == "module"))
        }) {
            return Err(format!("模块 {module} 缺少覆盖全部验收项的交付派单"));
        }
    }
    Ok(())
}
fn require_checks<'a>(task: &Value, checks: impl Iterator<Item = &'a str>) -> Result<(), String> {
    for id in checks {
        if !strings(task, "check_ids").any(|check| check == id) {
            return Err(format!("派单 {} 缺少配置的检查 {id}", task["id"]));
        }
    }
    Ok(())
}
fn collect_ancestors<'a>(task: &'a Value, prior: &'a [Value], seen: &mut BTreeSet<&'a str>) {
    for id in strings(task, "depends_on") {
        if seen.insert(id) {
            if let Some(parent) = prior.iter().find(|parent| parent["id"] == id) {
                collect_ancestors(parent, prior, seen);
            }
        }
    }
}

pub(super) fn evidence_paths(
    config: &AgentTask,
    contract: &serde_json::Map<String, Value>,
) -> Vec<String> {
    if contract.get("delivery_scope").and_then(Value::as_str) != Some("requirement") {
        return Vec::new();
    }
    config
        .requirements
        .iter()
        .flat_map(|req| req.evidence_paths.iter().cloned())
        .collect()
}

/// A planned item stays pending until its reviewed delivery has valid evidence.
pub(super) fn status(state: &WorkflowState, checkpoint: &RunCheckpoint) -> Value {
    if !custom(&state.config) {
        return json!({"configured":false,"modules":[],"requirements":[]});
    }
    let mut catalog = catalog(&state.config);
    for field in ["modules", "requirements"] {
        for item in catalog[field].as_array_mut().unwrap() {
            let ids = if field == "modules" {
                item["criteria"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|criterion| criterion["id"].as_str().unwrap().to_owned())
                    .collect()
            } else {
                vec![item["criterion_id"].as_str().unwrap().to_owned()]
            };
            let evidence: Vec<_> = state
                .deliveries
                .iter()
                .filter(|row| {
                    row["kind"] == "accepted"
                        && row["available"] == true
                        && (field == "modules"
                            || row["input_revision"] == state.binding.input_revision)
                        && checkpoint.accepted.iter().any(|id| row["task_id"] == *id)
                        && checkpoint.receipts
                            .get("/contract/revalidation")
                            .and_then(|record| record["pending"].get(row["task_id"].as_str()?))
                            .is_none()
                        && checkpoint.tasks.iter().any(|task| {
                            row["task_id"] == task.id
                                && verifies(&json!(task), &ids)
                                && (field == "modules"
                                    || task
                                        .contract
                                        .get("delivery_scope")
                                        .is_some_and(|scope| scope == "requirement"))
                        })
                })
                .collect();
            item["status"] = json!(if evidence.is_empty() {
                "pending"
            } else {
                "accepted"
            });
            item["deliveries"] = json!(evidence);
        }
    }
    catalog
}
