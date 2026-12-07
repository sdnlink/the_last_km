//! Persisted per-repository promotion; never reset a source branch or repeat a merge.
use crate::{
    agent_workflow::{self, git, WorkflowState},
    evolution_verification::repositories,
    storage::save_json,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

pub(super) fn baselines(state: &Value) -> Result<Value, String> {
    let heads = if state["current"]["source_heads"].is_object() {
        state["current"]["source_heads"].clone()
    } else {
        json!({"main":state["current"]["source_head"]})
    };
    let _: BTreeMap<String, String> =
        serde_json::from_value(heads.clone()).map_err(|_| "演进基线版本清单无效")?;
    Ok(heads)
}

pub(super) fn accepted_heads(workflow: &WorkflowState, state: &Value) -> Result<Value, String> {
    let mut heads = baselines(state)?;
    for row in workflow
        .deliveries
        .iter()
        .filter(|row| row["kind"] == "accepted")
    {
        let name = row["repository"].as_str().unwrap_or("main");
        if heads.get(name).is_none() || !row["commit"].is_string() {
            return Err("演进交付引用了未知仓库或缺少提交".into());
        }
        heads[name] = row["commit"].clone();
    }
    Ok(heads)
}

pub(super) fn candidates(workflow: &WorkflowState, state: &Value) -> Result<Value, String> {
    let heads = accepted_heads(workflow, state)?;
    for (name, root) in repositories(&workflow.config) {
        let repository = workflow.repository(&name)?;
        if git(&root, &["rev-parse", &repository.task_branch])?
            != heads[&name].as_str().ok_or("缺少候选仓库版本")?
        {
            return Err(format!(
                "仓库 {name} 的任务分支不再匹配已接收候选，保留现场"
            ));
        }
    }
    Ok(heads)
}

fn allowed(
    workflow: &WorkflowState,
    state: &Value,
    name: &str,
    base: &str,
    candidate: &str,
) -> Result<bool, String> {
    let repo = workflow.repository(name)?;
    let head = git(&repo.source_root, &["rev-parse", "HEAD"])?;
    let saved = &state["current"]["promotion"];
    let recorded = saved["repositories"][name]["candidate"] == candidate
        && saved["repositories"][name]["base"] == base
        || name == "main" && saved["candidate"] == candidate && saved["base"] == base;
    Ok(
        git(&repo.source_root, &["symbolic-ref", "--short", "HEAD"])? == repo.source_branch
            && git(&repo.source_root, &["status", "--porcelain"])?.is_empty()
            && (head == base || head == candidate && recorded)
            && git(&repo.source_root, &["merge-base", base, candidate])? == base,
    )
}

pub(super) fn promote(
    journal: &Path,
    run: &Path,
    state: &mut Value,
    workflow: &mut WorkflowState,
    candidates: &Value,
) -> Result<bool, String> {
    let bases = baselines(state)?;
    let roots = repositories(&workflow.config);
    let task = state["current"]["task_id"]
        .as_str()
        .ok_or("演进任务编号缺失")?
        .to_owned();
    let directory = journal
        .parent()
        .and_then(Path::parent)
        .ok_or("演进日志目录无效")?;
    let promotion = &state["current"]["promotion"];
    if !promotion.is_null()
        && (!promotion.is_object()
            || !promotion["repositories"].is_null() && !promotion["repositories"].is_object())
    {
        return Err("演进合并检查点格式无效，保留所有候选和已合入成果".into());
    }
    if let Some(saved) = state["current"]["promotion"]["repositories"].as_object() {
        if saved.len() != roots.len()
            || roots.keys().any(|name| {
                saved.get(name).is_none_or(|row| {
                    row["base"] != bases[name] || row["candidate"] != candidates[name]
                })
            })
        {
            return Err("演进合并检查点与本轮仓库版本清单不一致，保留现场".into());
        }
    }
    // Validate every source before changing any; repositories do not share an atomic Git ref transaction.
    for name in roots.keys() {
        let base = bases[name].as_str().ok_or("缺少仓库演进基线")?;
        let candidate = candidates[name].as_str().ok_or("缺少仓库候选版本")?;
        if !allowed(workflow, state, name, base, candidate)? {
            return wait(journal,state,format!("仓库 {name} 的原分支、版本或工作区发生变化；已合入的成果保留，其余候选等待核对"));
        }
    }
    if state["current"]["promotion"]["repositories"].is_null() {
        let rows: serde_json::Map<_, _> = roots
            .keys()
            .map(|name| {
                (
                    name.clone(),
                    json!({"base":bases[name],"candidate":candidates[name],"status":"prepared"}),
                )
            })
            .collect();
        state["current"]["promotion"] = json!({"base":bases["main"],"candidate":candidates["main"],"status":"prepared","repositories":rows});
        save_json(journal, state).map_err(|e| e.to_string())?;
    }
    for (name, root) in &roots {
        if !matches!(
            crate::control::read_control(
                directory
                    .join("native-control")
                    .join(format!("{task}.json"))
            ),
            Ok(None | Some(crate::control::ControlAction::Continue))
        ) {
            return wait(
                journal,
                state,
                "独立验证后收到暂停或停止请求；已合入的成果保留，恢复后继续其余仓库".into(),
            );
        }
        let base = bases[name].as_str().unwrap();
        let candidate = candidates[name].as_str().unwrap();
        if !allowed(workflow, state, name, base, candidate)? {
            return wait(
                journal,
                state,
                format!("仓库 {name} 在合并前发生变化；已合入的成果保留，其余候选等待核对"),
            );
        }
        if git(root, &["rev-parse", "HEAD"])? != candidate {
            if let Err(error) = git(root, &["merge", "--ff-only", candidate]) {
                return wait(
                    journal,
                    state,
                    format!("仓库 {name} 尚未合并：{error}；已保留所有候选和合并检查点"),
                );
            }
        }
        state["current"]["promotion"]["repositories"][name]["status"] = json!("merged");
        save_json(journal, state).map_err(|e| e.to_string())?;
        for row in workflow.deliveries.iter_mut().filter(|row| {
            row["kind"] == "accepted" && row["repository"].as_str().unwrap_or("main") == name
        }) {
            row["merged"] = json!(true);
        }
        save_json(&run.join("workflow.json"), workflow).map_err(|e| e.to_string())?;
    }
    state["current"]["promotion"]["status"] = json!("merged");
    save_json(journal, state).map_err(|e| e.to_string())?;
    workflow.deferred_merge = false;
    save_json(&run.join("workflow.json"), workflow).map_err(|e| e.to_string())?;
    state["current"]["cleanup"] = match agent_workflow::cleanup_completed(run) {
        Ok(value) => value,
        Err(error) => json!({"removed":false,"reason":error}),
    };
    Ok(true)
}
fn wait(journal: &Path, state: &mut Value, reason: String) -> Result<bool, String> {
    state["status"] = json!("waiting");
    state["reason"] = json!(reason);
    save_json(journal, state).map_err(|e| e.to_string())?;
    Ok(false)
}
