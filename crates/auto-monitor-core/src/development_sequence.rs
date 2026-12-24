// AM-CONTRACT F14: 输入RunCheckpoint；返回借用的当前input_revision及spec_version准备批准Vec；不筛仓库，仓库调用方继续隔离；缺批准返回空；不改历史账本；验收：FIX4
// AM-CONTRACT F15: 输入检查点及剩余计划；成功Result<()>；按仓校验四阶段，全局最后必须只读验证；任何实施前所有仓准备齐全且直接依赖各仓契约；仅剩验证依赖本仓当前版本已接收实施记录；失败Err，不改检查点；验收：FIX2,FIX3,FIX4
// AM-CONTRACT F16: 输入源码根目录和相对文件名；返回Result<String>的固定头部策略摘要；路径、UTF8或布局问题返回Err；只读源码，不按行首删除正文；验收：FIX1
// AM-CONTRACT F17: 输入当前仓源码根、派单及检查点；返回本仓当前版本的前置批准借用Vec；校验阶段、accepted和该仓原始产物摘要；不得以其他仓批准替代；失败Err；无状态写入；验收：FIX4
// AM-CONTRACT F18: 输入当前仓根目录与可变检查点；成功Result<()>；实施前复核全部涉及仓库准备批准及原始产物；相同派单/版本/仓库基线不覆盖，旧契约策略拒绝重采；仅新基线写receipts，失败不调用Worker；验收：FIX1,FIX4
// AM-CONTRACT F19: 输入当前仓根、不可变检查点及变更路径；返回Result<Option<Value>>，准备阶段为带仓库/版本/摘要/策略的待审核行，其余None；固定头部标记、原文、函数清单和改动范围全部校验；失败Err；只读；验收：FIX1,FIX4
// AM-CONTRACT F20: 输入根目录、可变检查点、实际变更及Reviewer消息；返回Result<()>；先重验候选和提交，准备批准按仓/阶段/版本、实施回执按仓/任务/版本幂等登记；不同绑定不能覆盖；写同一receipts事务，失败不登记accepted；验收：FIX3,FIX4
// AM-CONTRACT F23: 输入已经过合同校验的派单或控制器批准Value；返回repository字符串，旧记录缺字段或null缺省main；不读磁盘、不改状态；非法外部字段由上游合同校验拒绝；验收：FIX4
// AM-CONTRACT F24: 输入检查点、单仓剩余任务切片及仓库名；成功Result<()>；只选本仓当前版本准备批准，核对顺序、映射和依赖；验证须有前序实施或本仓已接收实施回执；不要求每仓重复全局最终验证；失败Err，不写状态；验收：FIX3,FIX4
// AM-CONTRACT F25: 输入当前源码根和检查点；返回Result<()>；确定本轮全部涉及仓库，使用控制器登记roots及各仓当前批准校验完整准备链和摘要；缺root、缺批准、错误版本或篡改返回Err；只读，不触发角色调用；验收：FIX4
// AM-CONTRACT F26: 输入检查点及仓库名；返回bool；仅input_revision/spec_version/仓库/已接收task_id及Reviewer accept候选全部绑定的implementation记录为true；缺失、旧版本、异仓、未接收或坏绑定均false；不修改账本；验收：FIX3
// AM-CONTRACT P1: fields和validate_repository_plan保留原阶段门，错误报告任务、字段、预期及实际值；不修改报告，不替代角色验收。验收PLAN1
// AM-CONTRACT T8B: accept以除review正文外的产物身份及相同候选判断幂等，原批准不改写；摘要或关闭记录修正可续办，不同任务、候选、产物或版本仍拒绝。验收T8-2
//! Ordered development artifacts, reviewed prerequisites and immutable function inventory.
use crate::run_checkpoint::{RunCheckpoint, RunTask};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, BTreeSet}, fs, path::Path};

pub const REQUIRED: &str = "/development/required";
pub const ROOT: &str = "/development/root";
pub const ROOTS: &str = "/development/roots";
const IMPLEMENTATIONS: &str = "/development/implementations";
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
    let check = |ok: bool, field: &str, expected: &str| require(ok, &format!(
        "派单 {}（development_stage={}）字段 {field} 应为 {expected}，实际为 {}",
        task["id"], task["development_stage"], task[field]));
    let stage = task["development_stage"]
        .as_str()
        .ok_or("开发阶段门禁：代码派单须明确 development_stage；旧任务请保留候选并重新规划")?;
    require(STAGES.contains(&stage), "未知 development_stage")?;
    let artifact = task["development_artifact"]
        .as_str()
        .ok_or_else(|| format!("开发阶段门禁：派单 {} 字段 development_artifact 须为字符串；准备阶段填 JSON 相对路径，implementation/verification 填空字符串，实际为 {}", task["id"], task["development_artifact"]))?;
    require(
        (stage == "verification") == (task["kind"] == "verification"),
        "verification 必须是只读验证派单",
    )?;
    if PREPARATION.contains(&stage) {
        relative(artifact)?;
        check(artifact.ends_with(".json"), "development_artifact", "以 .json 结尾的项目相对路径")?;
        check(task["file"] == artifact, "file", artifact)?;
        check(task["delivery_scope"] == "function", "delivery_scope", "function")?;
        check(array(&task["test_files"]).is_empty(), "test_files", "[]（准备阶段不能修改验收测试）")?;
    } else {
        check(artifact.is_empty(), "development_artifact", "空字符串（实施和验证不能另行声明准备产物）")?;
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
    require(tasks.last().is_some_and(|row| row["development_stage"] == "verification"), "计划最后一项 development_stage 必须是只读 verification")?;
    let completed = current(state);
    let mut groups: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    for task in tasks { groups.entry(repository(task)).or_default().push(task.clone()); }
    for row in &completed { groups.entry(repository(row)).or_default(); }
    for (repo, group) in &groups { validate_repository_plan(state, group, repo)?; }
    let mut contracts = BTreeMap::new();
    for row in &completed {
        if row["stage"] == "function_contracts" { contracts.insert(repository(row), row["task_id"].as_str().unwrap_or("")); }
    }
    for task in tasks {
        if task["development_stage"] == "function_contracts" { contracts.insert(repository(task), task["id"].as_str().unwrap_or("")); }
    }
    let mut implementing = false;
    for task in tasks {
        let stage = fields(task)?;
        require(!implementing || !PREPARATION.contains(&stage), "所有仓库准备阶段完成后才能开始任何实施")?;
        if stage == "implementation" {
            implementing = true;
            require(contracts.len() == groups.len() && contracts.values().all(|id| strings(&task["depends_on"]).contains(id)), "实施须显式依赖每个仓库的 function_contracts")?;
        }
    }
    Ok(())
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
    Ok(crate::source_contracts::inspect_contracts(&read(root, name)?, name)?.0)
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
    let prior: Vec<_> = current(state).into_iter().filter(|row| repository(row) == repository(task)).collect();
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
        global_prepared(root, state)?;
    }
    if stage == "verification" {
        require(accepted_implementation(state, repository(&task)), "当前仓库及需求版本缺少已接收实施记录，须恢复重规划")?;
        global_prepared(root, state)?;
    }
    if state.receipts.get(BASELINE).is_some_and(|row| {
        row["task_id"] == task["id"]
            && row["input_revision"] == state.binding.input_revision
            && &row["spec_version"] == crate::workflow_contract::version(state)
            && repository(row) == repository(&task)
    }) {
        require(stage != "function_contracts" || state.receipts[BASELINE]["source_policy"] == 2,
            "旧函数契约基线不能自动重采，请保留候选并恢复重规划")?;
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
        "spec_version":crate::workflow_contract::version(state),"source":source,"source_policy":2,"repository":repository(&task),
        "input_tree":state.receipts.get("/worker/input-tree")}),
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
        if stage == "verification" {
            require(accepted_implementation(state, repository(&task)), "当前仓库及需求版本缺少已接收实施记录，不能验收")?;
            global_prepared(root, state)?;
        }
        if stage == "implementation" {
            implementation(&task, &prior)?;
            global_prepared(root, state)?;
        }
        for row in array(&prior[3]["document"]["functions"]) {
            let file = row["file"].as_str().ok_or("函数清单缺少路径")?;
            let source = String::from_utf8(read(root, file)?).map_err(|e| e.to_string())?;
            let present = if prior[3]["source_policy"] == 2 {
                let marker = crate::source_contracts::marker(source.as_bytes(), file, row["id"].as_str().unwrap(), row["comment"].as_str().unwrap())?;
                crate::source_contracts::inspect_contracts(source.as_bytes(), file)?.1.contains(&marker)
            } else {
                let marker = format!("{} AM-CONTRACT {}: {}", prefix(file), row["id"].as_str().unwrap(), row["comment"].as_str().unwrap());
                source.lines().any(|line| line.trim() == marker)
            };
            require(
                source.contains(row["signature"].as_str().unwrap()) && present,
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
                let marker = crate::source_contracts::marker(source.as_bytes(), file, row["id"].as_str().unwrap(), row["comment"].as_str().unwrap())?;
                require(
                    crate::source_contracts::inspect_contracts(source.as_bytes(), file)?.1.contains(&marker),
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
        "spec_version":crate::workflow_contract::version(state),"repository":repository(&task),"source_policy":2,"artifact":name,"sha256":checksum(&bytes),"document":value}),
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
            && text(&review["candidate_id"]) && (task["development_stage"] != "implementation" || review["candidate_id"] == state.binding.candidate_id),
        "只有当前 Reviewer 结论能批准开发阶段",
    )?;
    if let Some(mut row) = submission(root, state, changed)? {
        row["review"] = review.clone();
        let mut approved = state.receipts.get(APPROVALS).cloned().unwrap_or(json!([]));
        let existing = array(&approved).iter().find(|entry| {
            entry["input_revision"] == state.binding.input_revision
                && entry["spec_version"] == row["spec_version"]
                && entry["stage"] == row["stage"] && repository(entry) == repository(&row)
        });
        require(
            existing.is_none_or(|entry| {
                let mut comparable = entry.clone();
                comparable["review"] = row["review"].clone();
                comparable == row && entry["review"]["action"] == "accept"
                    && entry["review"]["candidate_id"] == review["candidate_id"]
            }),
            "同一版本阶段已有不同任务、产物或候选的批准，须核对原批准身份",
        )?;
        if existing.is_none() {
            approved
                .as_array_mut()
                .ok_or("开发阶段批准记录无效")?
                .push(row);
        }
        state.receipts.insert(APPROVALS.into(), approved);
    } else if task["development_stage"] == "implementation" {
        let row = json!({"task_id":task["id"],"input_revision":state.binding.input_revision,"spec_version":crate::workflow_contract::version(state),
            "repository":repository(&task),"candidate_id":review["candidate_id"],"review":review});
        let mut records = state.receipts.get(IMPLEMENTATIONS).cloned().unwrap_or(json!([]));
        require(records.is_array(), "实施接收账本格式无效")?;
        if !array(&records).contains(&row) { records.as_array_mut().unwrap().push(row); }
        state.receipts.insert(IMPLEMENTATIONS.into(), records);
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

fn repository(task: &Value) -> &str {
    task["repository"].as_str().unwrap_or("main")
}

// AM-CONTRACT PCF-02: 准备派单缺少编号时给出派单和本仓库预期范围。
fn validate_repository_plan(state: &RunCheckpoint, tasks: &[Value], repository: &str) -> Result<(), String> {
    let completed: Vec<_> = current(state).into_iter().filter(|row| self::repository(row) == repository).collect();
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
            let declared = strings(&task["criterion_ids"]);
            if declared != criteria {
                let expected = criteria.iter().copied().collect::<Vec<_>>().join("、");
                let actual = declared.iter().copied().collect::<Vec<_>>().join("、");
                let id = task["id"].as_str().unwrap_or(stage);
                require(false, &format!("准备派单 {id} 的 criterion_ids 应为 [{expected}]，实际为 [{actual}]"))?;
            }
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
                &format!("派单 {} 字段 depends_on 须显式包含 function_contracts 派单 {}，实际为 {}",
                    task["id"], previous.unwrap_or("<缺失>"), task["depends_on"]),
            )?;
            if stage == "implementation" {
                implemented = true;
            } else {
                require(
                    implemented || accepted_implementation(state, repository),
                    "不能在任何实施派单之前验收",
                )?;
            }
        }
    }
    require(
        cursor == PREPARATION.len(),
        "计划缺少文档、框架、伪代码或函数契约阶段",
    )?;
    Ok(())
}

fn global_prepared(root: &Path, state: &RunCheckpoint) -> Result<(), String> {
    let active = task(state)?;
    let mut repos: BTreeSet<_> = state.tasks.iter().filter(|row| !state.accepted.contains(&row.id))
        .map(|row| row.contract.get("repository").and_then(Value::as_str).unwrap_or("main")).collect();
    let approved = current(state);
    for row in &approved { repos.insert(repository(row)); }
    for name in repos {
        let bound_root = if name == repository(&active) { root } else {
            Path::new(state.receipts.get(ROOTS).and_then(|roots| roots[name].as_str()).ok_or("全仓准备校验缺少已登记仓库根目录")?)
        };
        let target = json!({"development_stage":"implementation","development_artifact":"","repository":name});
        predecessors(bound_root, &target, state)?;
    }
    Ok(())
}

fn accepted_implementation(state: &RunCheckpoint, repository: &str) -> bool {
    state.receipts.get(IMPLEMENTATIONS).map(array).unwrap_or(&[]).iter().any(|row| {
        row["input_revision"] == state.binding.input_revision && &row["spec_version"] == crate::workflow_contract::version(state)
            && self::repository(row) == repository && row["task_id"].as_str().is_some_and(|id| state.accepted.iter().any(|accepted| accepted == id))
            && text(&row["candidate_id"]) && row["review"]["action"] == "accept" && row["review"]["task_id"] == row["task_id"]
            && row["review"]["candidate_id"] == row["candidate_id"] && row["review"]["input_revision"] == state.binding.input_revision
    })
}
