// AM-CONTRACT STRICT1: owner 与 route 只读加载角色及逐键路由表。
// AM-CONTRACT STRICT3: schema 与 validate 校验版本化信封和载荷，错误携带字段位置。
// AM-CONTRACT STRICT2: escalation 从发送方的已保存轮次计算是否生成升级消息，无文件写入。
use super::{Message, Role, Stage, Status, Verdict};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::HashMap, sync::OnceLock};

#[derive(Deserialize)]
struct Routing {
    owners: HashMap<Stage, Role>,
    routes: Vec<(Stage, Role, Verdict, Stage)>,
}

#[derive(Deserialize)]
pub(super) struct Limits {
    pub stage_rounds: u32,
    pub task_rounds: u32,
    pub stalled_blocker_rounds: u32,
}

static ROUTING: OnceLock<Routing> = OnceLock::new();
static SCHEMAS: OnceLock<(Value, Value)> = OnceLock::new();
static LIMITS: OnceLock<Limits> = OnceLock::new();
const ROUTES: &str = include_str!("../../../pipeline/routing.yaml");

pub(super) fn owner(stage: Stage) -> Option<Role> {
    ROUTING
        .get_or_init(|| serde_json::from_str(ROUTES).expect("内置流水线路由表无效"))
        .owners
        .get(&stage)
        .copied()
}

pub(super) fn route(stage: Stage, actor: Role, verdict: Verdict) -> Option<Stage> {
    ROUTING
        .get_or_init(|| serde_json::from_str(ROUTES).expect("内置流水线路由表无效"))
        .routes
        .iter()
        .find_map(|&(at, from, action, next)| {
            (at == stage && from == actor && action == verdict).then_some(next)
        })
}

pub(super) fn schema(value: &Value) -> Result<(), String> {
    let (envelope, payloads) = SCHEMAS.get_or_init(|| {
        (
            serde_json::from_str(include_str!("../../../pipeline/schema/envelope.json"))
                .expect("内置信封 Schema 无效"),
            serde_json::from_str(include_str!("../../../pipeline/schema/payloads.json"))
                .expect("内置载荷 Schema 无效"),
        )
    });
    validate(value, envelope, "")?;
    let key = format!(
        "{}/{}",
        value["stage"].as_str().unwrap(),
        value["verdict"].as_str().unwrap()
    );
    validate(&value["payload"], &payloads[&key], "/payload")
}

fn validate(value: &Value, rule: &Value, pointer: &str) -> Result<(), String> {
    let error = |keyword: &str| format!("JSON Schema {pointer} 不符合 {keyword}");
    if rule.get("const").is_some_and(|expected| expected != value) {
        return Err(error("const"));
    }
    if rule["enum"]
        .as_array()
        .is_some_and(|options| !options.contains(value))
    {
        return Err(error("enum"));
    }
    if let Some(expected) = rule["type"].as_str() {
        let valid = match expected {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "integer" => value.is_i64() || value.is_u64(),
            _ => false,
        };
        if !valid {
            return Err(error(expected));
        }
    }
    if let Some(properties) = rule["properties"].as_object() {
        let object = value.as_object().expect("内置 properties 必须用于 object");
        for name in rule["required"].as_array().into_iter().flatten() {
            let name = name.as_str().expect("内置 required 必须包含字符串");
            if !object.contains_key(name) {
                return Err(format!("JSON Schema {pointer}/{name} 缺少必填字段"));
            }
        }
        for (name, field) in object {
            if let Some(rule) = properties.get(name) {
                validate(field, rule, &format!("{pointer}/{name}"))?;
            } else if rule["additionalProperties"] == false {
                return Err(format!("JSON Schema {pointer}/{name} 未登记字段"));
            }
        }
    }
    if let Some(rows) = value.as_array().filter(|_| !rule["items"].is_null()) {
        if rule["minItems"]
            .as_u64()
            .is_some_and(|min| (rows.len() as u64) < min)
        {
            return Err(error("minItems"));
        }
        for (index, row) in rows.iter().enumerate() {
            validate(row, &rule["items"], &format!("{pointer}/{index}"))?;
        }
    }
    if let Some(text) = value.as_str() {
        let size = text.chars().count() as u64;
        if rule["minLength"].as_u64().is_some_and(|min| size < min) {
            return Err(error("minLength"));
        }
        if rule["maxLength"].as_u64().is_some_and(|max| size > max) {
            return Err(error("maxLength"));
        }
        if let Some(pattern) = rule["pattern"].as_str() {
            if !regex::Regex::new(pattern)
                .expect("内置 Schema pattern 无效")
                .is_match(text)
            {
                return Err(error("pattern"));
            }
        }
        if rule["format"] == "date-time" && text.parse::<jiff::Timestamp>().is_err() {
            return Err(error("date-time"));
        }
    }
    for (keyword, invalid) in [
        (
            "minimum",
            rule["minimum"]
                .as_f64()
                .zip(value.as_f64())
                .is_some_and(|(limit, n)| n < limit),
        ),
        (
            "maximum",
            rule["maximum"]
                .as_f64()
                .zip(value.as_f64())
                .is_some_and(|(limit, n)| n > limit),
        ),
    ] {
        if invalid {
            return Err(error(keyword));
        }
    }
    Ok(())
}

pub(super) fn escalation(state: &Status, report: &Message) -> Option<&'static str> {
    if report.schema_version.is_none() || report.verdict != Verdict::Reject {
        return None;
    }
    let limits = LIMITS.get_or_init(|| {
        serde_json::from_str(include_str!("../../../pipeline/config.yaml"))
            .expect("内置轮次配置无效")
    });
    let previous = state.position(&report.task_id)?;
    let blockers = report.blockers();
    if previous.total_rejections + 1 >= state.task_rounds.unwrap_or(limits.task_rounds) {
        return Some("派单总返工次数达到上限");
    }
    if previous.rejections.get(&report.stage).copied().unwrap_or(0) + 1
        >= state.stage_rounds.unwrap_or(limits.stage_rounds)
    {
        return Some("阶段返工次数达到上限");
    }
    let repeats = previous
        .blockers
        .get(&report.stage)
        .filter(|&&(count, _)| blockers >= count)
        .map_or(1, |&(_, streak)| streak + 1);
    if blockers > 0 && repeats >= limits.stalled_blocker_rounds {
        return Some("连续两轮 BLOCKER 数量未减少");
    }
    None
}
