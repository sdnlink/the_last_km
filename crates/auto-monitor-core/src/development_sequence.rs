//! Ordered development artifacts, reviewed prerequisites and immutable function inventory.
use crate::run_checkpoint::{RunCheckpoint, RunTask};
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, path::Path};

pub const REQUIRED: &str = "/development/required";
pub const ROOT: &str = "/development/root";
const APPROVALS: &str = "/development/approvals";
const BASELINE: &str = "/development/baseline";
pub const CONTRACT: &str = include_str!("../../../auto_monitor/development_sequence_contract.json");
pub const PREPARATION: [&str; 4] = [
    "design_document",
    "scaffold",
    "pseudocode",
    "function_contracts",
];
const STAGES: [&str; 6] = [
    "design_document",
    "scaffold",
    "pseudocode",
    "function_contracts",
    "implementation",
    "verification",
];
const LIMIT: u64 = 2 * 1024 * 1024;

fn require(ok: bool, message: &str) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(format!("开发阶段门禁：{message}"))
    }
}
fn text(value: &Value) -> bool {
    value.as_str().is_some_and(|value| {
        !value.trim().is_empty() && value.chars().count() <= 16000 && !value.contains('\0')
    })
}
fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn ids(value: &Value) -> bool {
    value.as_array().is_some_and(|values| {
        !values.is_empty()
            && values.len() <= 200
            && values
                .iter()
                .all(|value| text(value) && value.as_str().unwrap().chars().count() <= 512)
            && values
                .iter()
                .map(|value| value.as_str().unwrap())
                .collect::<BTreeSet<_>>()
                .len()
                == values.len()
    })
}
fn strings(value: &Value) -> BTreeSet<&str> {
    array(value).iter().filter_map(Value::as_str).collect()
}
fn relative(name: &str) -> Result<(), String> {
    require(
        !name.is_empty()
            && name.chars().count() <= 512
            && !name.contains(['\\', ':'])
            && !name.starts_with('/')
            && !name.chars().any(|c| c < ' ')
            && name
                .split('/')
                .all(|part| !["", ".", "..", ".git"].contains(&part)),
        "产物和源码须为规范项目相对路径",
    )
}

/// The metadata is optional for non-code tasks; code orchestration requires it.
pub fn fields(task: &Value) -> Result<&str, String> {
    let stage = task["development_stage"]
        .as_str()
        .ok_or("开发阶段门禁：代码派单须明确 development_stage；旧任务请保留候选并重新规划")?;
    require(STAGES.contains(&stage), "未知 development_stage")?;
    let artifact = task["development_artifact"]
        .as_str()
        .ok_or("开发阶段门禁：须填写 development_artifact")?;
    require(
        (stage == "verification") == (task["kind"] == "verification"),
        "verification 必须是只读验证派单",
    )?;
    if PREPARATION.contains(&stage) {
        relative(artifact)?;
        require(
            artifact.ends_with(".json")
                && task["file"] == artifact
                && task["delivery_scope"] == "function"
                && array(&task["test_files"]).is_empty(),
            "准备派单须使用当前 JSON 产物和 function 范围，不能修改验收测试",
        )?;
    } else {
        require(artifact.is_empty(), "实施和验证不能另行声明准备产物")?;
    }
    Ok(stage)
}
fn current(state: &RunCheckpoint) -> Vec<&Value> {
    state
        .receipts
        .get(APPROVALS)
        .map(array)
        .unwrap_or(&[])
        .iter()
        .filter(|row| {
            row["input_revision"] == state.binding.input_revision
                && &row["spec_version"] == crate::workflow_contract::version(state)
        })
        .collect()
}

/// Validate a complete remaining plan, including accepted prerequisites of this input version.
pub fn validate_plan(state: &RunCheckpoint, tasks: &[Value]) -> Result<(), String> {
    let completed = current(state);
    require(
        completed.len() <= PREPARATION.len()
            && completed
                .iter()
                .enumerate()
                .all(|(index, row)| row["stage"] == PREPARATION[index]),
        "已保存批准的阶段顺序无效",
    )?;
    require(
        completed.iter().all(|row| {
            row["task_id"]
                .as_str()
                .is_some_and(|id| state.accepted.iter().any(|accepted| accepted == id))
        }),
        "阶段批准没有对应已接收派单",
    )?;
    let mut cursor = completed.len();
    let mut previous = completed.last().and_then(|row| row["task_id"].as_str());
    let mut artifacts: BTreeSet<_> = completed
        .iter()
        .filter_map(|row| row["artifact"].as_str())
        .collect();
    let mut criteria = BTreeSet::new();
    for task in tasks {
        criteria.extend(strings(&task["criterion_ids"]));
    }
    if let Some(first) = completed.first() {
        criteria.extend(strings(&first["document"]["criterion_ids"]));
    }
    let mut implemented = false;
    for task in tasks {
        let stage = fields(task)?;
        if cursor < PREPARATION.len() {
            require(
                strings(&task["criterion_ids"]) == criteria,
                "每个准备阶段须覆盖本轮全部编号需求",
            )?;
            require(
                stage == PREPARATION[cursor],
                &format!("必须先安排 {}，不能进入 {stage}", PREPARATION[cursor]),
            )?;
            require(
                artifacts.insert(task["development_artifact"].as_str().unwrap()),
                "每个阶段须使用不同产物",
            )?;
            require(
                previous.is_none_or(|id| strings(&task["depends_on"]).contains(id)),
                "准备阶段须显式依赖上个已评审阶段",
            )?;
            previous = task["id"].as_str();
            cursor += 1;
        } else {
            require(!PREPARATION.contains(&stage), "准备阶段不能重复或混入实施")?;
            require(
                previous.is_some_and(|id| strings(&task["depends_on"]).contains(id)),
                "实施和验证须显式依赖 function_contracts 派单",
            )?;
            if stage == "implementation" {
                implemented = true;
            } else {
                require(
                    implemented || !completed.is_empty() && state.accepted.len() > completed.len(),
                    "不能在任何实施派单之前验收",
                )?;
            }
        }
    }
    require(
        cursor == PREPARATION.len(),
        "计划缺少文档、框架、伪代码或函数契约阶段",
    )?;
    require(
        tasks
            .iter()
            .any(|task| task["development_stage"] == "verification"),
        "计划须保留最终只读验证派单",
    )
}
fn read(root: &Path, name: &str) -> Result<Vec<u8>, String> {
    relative(name)?;
    let path = root.join(name);
    let metadata =
        fs::metadata(&path).map_err(|error| format!("开发阶段产物缺失 {name}：{error}"))?;
    require(
        metadata.is_file()
            && metadata.len() <= LIMIT
            && path.canonicalize().map_err(|e| e.to_string())? == path,
        "产物或源码超过 2 MiB、符号链接或越界",
    )?;
    fs::read(path).map_err(|e| e.to_string())
}
fn checksum(bytes: &[u8]) -> String {
    crate::execution_evidence::digest(bytes)
}
fn prefix(name: &str) -> &'static str {
    if ["py", "pyi", "rb", "sh"].contains(
        &Path::new(name)
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or(""),
    ) {
        "#"
    } else {
        "//"
    }
}
fn code(root: &Path, name: &str) -> Result<String, String> {
    let source = String::from_utf8(read(root, name)?).map_err(|e| e.to_string())?;
    let stripped: String = source
        .split_inclusive('\n')
        .filter(|line| !line.trim_start().starts_with(prefix(name)))
        .collect();
    Ok(checksum(stripped.as_bytes()))
}
fn task(state: &RunCheckpoint) -> Result<Value, String> {
    serde_json::to_value(state.next_pending().ok_or("开发阶段门禁：缺少当前派单")?)
        .map_err(|e| e.to_string())
}
fn predecessors<'a>(
    root: &Path,
    task: &Value,
    state: &'a RunCheckpoint,
) -> Result<Vec<&'a Value>, String> {
    let stage = fields(task)?;
    let count = PREPARATION
        .iter()
        .position(|name| *name == stage)
        .unwrap_or(PREPARATION.len());
    let prior = current(state);
    require(
        prior.len() >= count
            && prior
                .iter()
                .take(count)
                .enumerate()
                .all(|(index, row)| row["stage"] == PREPARATION[index]),
        "前置阶段尚未逐项审核通过",
    )?;
    for row in prior.iter().take(count) {
        require(
            row["task_id"]
                .as_str()
                .is_some_and(|id| state.accepted.iter().any(|accepted| accepted == id)),
            "前置阶段尚未登记接收",
        )?;
        let name = row["artifact"].as_str().ok_or("开发阶段批准缺少产物路径")?;
        require(
            row["sha256"] == checksum(&read(root, name)?),
            &format!("已审核产物发生变化，须重新评审：{name}"),
        )?;
    }
    Ok(prior.into_iter().take(count).collect())
}
fn targets(task: &Value) -> Vec<(&str, &str)> {
    if task["targets"].is_array() {
        array(&task["targets"])
            .iter()
            .map(|row| {
                (
                    row["file"].as_str().unwrap_or(""),
                    row["symbol"].as_str().unwrap_or(""),
                )
            })
            .collect()
    } else {
        vec![(
            task["file"].as_str().unwrap_or(""),
            task["symbol"].as_str().unwrap_or(""),
        )]
    }
}
fn implementation(task: &Value, prior: &[&Value]) -> Result<(), String> {
    let inventory: BTreeSet<_> = array(&prior[3]["document"]["functions"])
        .iter()
        .map(|row| {
            (
                row["file"].as_str().unwrap_or(""),
                row["symbol"].as_str().unwrap_or(""),
            )
        })
        .collect();
    require(
        targets(task)
            .iter()
            .all(|target| inventory.contains(target)),
        "实现函数不在已审核框架及伪代码清单中",
    )
}

/// Capture the comment-only baseline before Worker, preserving it across report repair.
pub fn prepare(root: &Path, state: &mut RunCheckpoint) -> Result<(), String> {
    if state.receipts.get(REQUIRED) != Some(&json!(true)) {
        return Ok(());
    }
    let task = task(state)?;
    let stage = fields(&task)?;
    let prior = predecessors(root, &task, state)?;
    if stage == "implementation" {
        implementation(&task, &prior)?;
    }
    if state.receipts.get(BASELINE).is_some_and(|row| {
        row["task_id"] == task["id"]
            && row["input_revision"] == state.binding.input_revision
            && &row["spec_version"] == crate::workflow_contract::version(state)
    }) {
        return Ok(());
    }
    let mut source = serde_json::Map::new();
    if stage == "function_contracts" {
        for row in array(&prior[1]["document"]["functions"]) {
            let name = row["file"].as_str().ok_or("函数清单缺少路径")?;
            source.insert(name.into(), json!(code(root, name)?));
        }
    }
    state.receipts.insert(
        BASELINE.into(),
        json!({"task_id":task["id"],"input_revision":state.binding.input_revision,
        "spec_version":crate::workflow_contract::version(state),"source":source}),
    );
    Ok(())
}
fn exact(value: &Value, keys: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
    })
}
fn inventory(value: &Value, stage: &str) -> Result<(), String> {
    let functions = array(&value["functions"]);
    if stage == "design_document" {
        return require(functions.is_empty(), "文档阶段的函数清单须为空");
    }
    require(!functions.is_empty(), "框架之后须列出所有涉及函数")?;
    let mut seen = BTreeSet::new();
    let mut target_set = BTreeSet::new();
    let mut covered = BTreeSet::new();
    for row in functions {
        require(
            exact(
                row,
                &[
                    "id",
                    "file",
                    "symbol",
                    "signature",
                    "criterion_ids",
                    "steps",
                    "comment",
                ],
            ),
            "函数清单字段不完整或存在未知字段",
        )?;
        require(
            ["id", "file", "symbol", "signature"]
                .iter()
                .all(|key| text(&row[*key]))
                && row["id"].as_str().unwrap().chars().count() <= 128
                && seen.insert(row["id"].as_str().unwrap())
                && target_set.insert((
                    row["file"].as_str().unwrap(),
                    row["symbol"].as_str().unwrap(),
                )),
            "函数编号、位置或签名无效或重复",
        )?;
        relative(row["file"].as_str().unwrap())?;
        require(
            ids(&row["criterion_ids"])
                && strings(&row["criterion_ids"]).is_subset(&strings(&value["criterion_ids"])),
            "函数引用未知验收编号",
        )?;
        covered.extend(strings(&row["criterion_ids"]));
        require(
            row["steps"].is_array()
                && array(&row["steps"]).len() <= 200
                && array(&row["steps"]).iter().all(text)
                && row["comment"].is_string(),
            "函数步骤或注释格式无效",
        )?;
        require(
            if stage == "scaffold" {
                array(&row["steps"]).is_empty()
            } else {
                !array(&row["steps"]).is_empty()
            },
            "伪代码须在框架通过后逐函数补齐",
        )?;
        require(
            if stage == "function_contracts" {
                text(&row["comment"])
            } else {
                row["comment"] == ""
            },
            "函数注释须在伪代码通过后逐函数补齐",
        )?;
    }
    require(
        covered == strings(&value["criterion_ids"]),
        "函数清单没有覆盖全部编号需求",
    )
}
fn identity(rows: &Value) -> Vec<Value> {
    array(rows).iter().map(|row|json!({"id":row["id"],"file":row["file"],"symbol":row["symbol"],"signature":row["signature"],"criterion_ids":row["criterion_ids"]})).collect()
}

/// Validate before review and publication. Structural checks never replace semantic Reviewer review.
pub fn submission(
    root: &Path,
    state: &RunCheckpoint,
    changed: &[String],
) -> Result<Option<Value>, String> {
    if state.receipts.get(REQUIRED) != Some(&json!(true)) {
        return Ok(None);
    }
    let task = task(state)?;
    let stage = fields(&task)?;
    let prior = predecessors(root, &task, state)?;
    let baseline = state
        .receipts
        .get(BASELINE)
        .ok_or("开发阶段门禁：缺少轮前基线")?;
    require(
        baseline["task_id"] == task["id"]
            && baseline["input_revision"] == state.binding.input_revision
            && &baseline["spec_version"] == crate::workflow_contract::version(state),
        "轮前基线与当前任务版本不一致",
    )?;
    if !PREPARATION.contains(&stage) {
        if stage == "implementation" {
            implementation(&task, &prior)?;
        }
        for row in array(&prior[3]["document"]["functions"]) {
            let file = row["file"].as_str().ok_or("函数清单缺少路径")?;
            let source = String::from_utf8(read(root, file)?).map_err(|e| e.to_string())?;
            let marker = format!(
                "{} AM-CONTRACT {}: {}",
                prefix(file),
                row["id"].as_str().unwrap(),
                row["comment"].as_str().unwrap()
            );
            require(
                source.contains(row["signature"].as_str().unwrap())
                    && source.lines().any(|line| line.trim() == marker),
                "实现或验证不能删除已审核函数签名和契约注释",
            )?;
        }
        return Ok(None);
    }
    let name = task["development_artifact"].as_str().unwrap();
    let bytes = read(root, name)?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("开发阶段产物 JSON 无效：{e}"))?;
    require(
        exact(
            &value,
            &["version", "stage", "criterion_ids", "content", "functions"],
        ) && value["version"].as_u64() == Some(1)
            && value["stage"] == stage
            && ids(&value["criterion_ids"])
            && text(&value["content"])
            && value["functions"].is_array()
            && array(&value["functions"]).len() <= 200,
        "阶段产物字段、版本或内容无效",
    )?;
    require(
        strings(&value["criterion_ids"]) == strings(&task["criterion_ids"]),
        "阶段产物须逐项覆盖派单验收编号",
    )?;
    inventory(&value, stage)?;
    if ["pseudocode", "function_contracts"].contains(&stage) {
        require(
            identity(&value["functions"]) == identity(&prior[1]["document"]["functions"]),
            "框架后不得静默修改函数、签名或需求映射",
        )?;
    }
    if stage == "function_contracts" {
        require(
            array(&value["functions"])
                .iter()
                .map(|row| &row["steps"])
                .eq(array(&prior[2]["document"]["functions"])
                    .iter()
                    .map(|row| &row["steps"])),
            "注释阶段不得改写已审核伪代码",
        )?;
    }
    let mut allowed = BTreeSet::from([name]);
    if ["scaffold", "function_contracts"].contains(&stage) {
        for row in array(&value["functions"]) {
            let file = row["file"].as_str().unwrap();
            allowed.insert(file);
            let source = String::from_utf8(read(root, file)?).map_err(|e| e.to_string())?;
            require(
                source.contains(row["signature"].as_str().unwrap()),
                "真实框架缺少声明的函数签名",
            )?;
            if stage == "function_contracts" {
                let marker = format!(
                    "{} AM-CONTRACT {}: {}",
                    prefix(file),
                    row["id"].as_str().unwrap(),
                    row["comment"].as_str().unwrap()
                );
                require(
                    source.lines().any(|line| line.trim() == marker),
                    "源码缺少对应函数的完整契约注释",
                )?;
                require(
                    baseline["source"][file] == code(root, file)?,
                    "函数契约阶段只允许修改单行注释，不能提前实施业务",
                )?;
            }
        }
    }
    require(
        changed.iter().all(|name| allowed.contains(name.as_str())),
        "准备阶段修改了不允许的文件",
    )?;
    Ok(Some(
        json!({"stage":stage,"task_id":task["id"],"input_revision":state.binding.input_revision,
        "spec_version":crate::workflow_contract::version(state),"artifact":name,"sha256":checksum(&bytes),"document":value}),
    ))
}

/// Record acceptance in the same checkpoint as the existing acceptance ledger.
pub fn accept(
    root: &Path,
    state: &mut RunCheckpoint,
    changed: &[String],
    review: &Value,
) -> Result<(), String> {
    if state.receipts.get(REQUIRED) != Some(&json!(true)) {
        return Ok(());
    }
    let task = task(state)?;
    require(
        review["action"] == "accept"
            && review["task_id"] == task["id"]
            && review["input_revision"] == state.binding.input_revision
            && text(&review["candidate_id"]),
        "只有当前 Reviewer 结论能批准开发阶段",
    )?;
    if let Some(mut row) = submission(root, state, changed)? {
        row["review"] = review.clone();
        let mut approved = state.receipts.get(APPROVALS).cloned().unwrap_or(json!([]));
        let existing = array(&approved).iter().find(|entry| {
            entry["input_revision"] == state.binding.input_revision
                && entry["spec_version"] == row["spec_version"]
                && entry["stage"] == row["stage"]
        });
        require(
            existing.is_none_or(|entry| entry == &row),
            "同一版本阶段已被另一份产物批准",
        )?;
        if existing.is_none() {
            approved
                .as_array_mut()
                .ok_or("开发阶段批准记录无效")?
                .push(row);
        }
        state.receipts.insert(APPROVALS.into(), approved);
    }
    Ok(())
}

pub fn context(state: &RunCheckpoint) -> Value {
    json!({"required":state.receipts.get(REQUIRED)==Some(&json!(true)),"contract":serde_json::from_str::<Value>(CONTRACT).unwrap(),
        "current":state.next_pending().and_then(|task|task.contract.get("development_stage")),"approvals":state.receipts.get(APPROVALS)})
}

/// Common acceptance cannot skip the stage approval even when called outside the main loop.
pub fn require_acceptance(state: &RunCheckpoint) -> Result<(), String> {
    if state.receipts.get(REQUIRED) != Some(&json!(true)) {
        return Ok(());
    }
    let root = state
        .receipts
        .get(ROOT)
        .and_then(Value::as_str)
        .ok_or("开发阶段门禁：缺少源码根目录")?;
    let task = task(state)?;
    submission(Path::new(root), state, &[])?;
    let stage = fields(&task)?;
    if PREPARATION.contains(&stage) {
        require(
            current(state).iter().any(|row| {
                row["stage"] == stage
                    && row["task_id"] == task["id"]
                    && row["review"]["candidate_id"] == state.binding.candidate_id
                    && row["review"]["action"] == "accept"
            }),
            "当前准备阶段缺少绑定候选的 Reviewer 批准，不能登记验收",
        )?;
    }
    Ok(())
}

/// Safe, typed conversion for existing dispatch validation.
pub fn values(tasks: &[RunTask]) -> Vec<Value> {
    tasks
        .iter()
        .map(|task| serde_json::to_value(task).expect("serializable task"))
        .collect()
}

pub(crate) fn preparing(task: &RunTask) -> bool {
    task.contract
        .get("development_stage")
        .and_then(Value::as_str)
        .is_some_and(|stage| PREPARATION.contains(&stage))
}
