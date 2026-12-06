//! Native access to imported Python audit records. Original checkpoints are never rewritten.
use crate::{
    agent_workflow::history::{self, document, hex, output, ref_head, safe_path},
    execution_evidence::{digest, file_hash},
    legacy_import,
    storage::save_json,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
struct Context {
    root: PathBuf,
    source: PathBuf,
    project: PathBuf,
    key: String,
    history: Value,
    snapshot: Value,
    local: Value,
}
fn context(directory: &Path, id: &str) -> Result<Context, String> {
    let snapshot = legacy_import::read(directory, id)?;
    let root = directory.join("native-legacy").join(id);
    safe_path(&root)?;
    let source = PathBuf::from(snapshot["origin"].as_str().ok_or("旧任务来源无效")?);
    safe_path(&source)?;
    let mut history = snapshot["state"]["git_history"].clone();
    if let Some(expected) = snapshot["files"]["git-history.json"].as_str() {
        let path = root.join("original/git-history.json");
        if file_hash(&path)? != expected {
            return Err("导入的 Git 审计元数据摘要不匹配".into());
        }
        history = document(&path)?;
    }
    if !history.is_object() {
        return Err("旧任务没有保存 Git 审计元数据".into());
    }
    let project = PathBuf::from(history["project"].as_str().ok_or("旧审计缺少项目路径")?);
    if !project.is_absolute() || project.ancestors().any(Path::is_symlink) {
        return Err("旧审计项目路径无效".into());
    }
    let actual = PathBuf::from(output(&project, &["rev-parse", "--show-toplevel"], None)?);
    if actual.canonicalize().map_err(|e| e.to_string())?
        != project.canonicalize().map_err(|e| e.to_string())?
    {
        return Err("旧审计项目未指向 Git 根目录".into());
    }
    let source_project = PathBuf::from(
        snapshot["state"]["cwd"]
            .as_str()
            .ok_or("旧任务缺少原项目路径")?,
    );
    if source_project.canonicalize().map_err(|e| e.to_string())?
        != project.canonicalize().map_err(|e| e.to_string())?
    {
        return Err("旧审计与任务项目不一致".into());
    }
    let key = digest(source.to_string_lossy().as_bytes())[..20].to_owned();
    let old = format!("refs/heads/auto-moniter/{key}");
    let current = format!("refs/auto-moniter/{key}");
    if ![old, current.clone()].iter().any(|s| history["ref"] == *s)
        || !history["head"].as_str().is_some_and(hex)
    {
        return Err("旧审计引用或提交不属于此任务".into());
    }
    let path = root.join("audit-maintenance.json");
    safe_path(&path)?;
    let local = if path.exists() {
        document(&path)?
    } else {
        json!({"version":1,"key":key,"reference":history["ref"],"head":history["head"],"archive":null})
    };
    if local["version"] != 1
        || local["key"] != key
        || local["head"] != history["head"]
        || ![format!("refs/heads/auto-moniter/{key}"), current]
            .iter()
            .any(|s| local["reference"] == *s)
    {
        return Err("旧审计管理记录与导入来源不一致".into());
    }
    Ok(Context {
        root,
        source,
        project,
        key,
        history,
        snapshot,
        local,
    })
}
fn record_candidates(value: &Value) -> Vec<Value> {
    let mut rows = Vec::new();
    for row in value["state"]["rounds"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(value["state"]["records"].as_array().into_iter().flatten())
    {
        if row["git_checkpoint"].is_object() {
            rows.push(row["git_checkpoint"].clone());
        }
    }
    for field in ["last_worker", "last_record"] {
        if value["state"]["git_history"][field].is_object() {
            rows.push(value["state"]["git_history"][field].clone());
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    rows.retain(|r| seen.insert(digest(r.to_string().as_bytes())));
    rows
}
pub(crate) fn business(directory: &Path, id: &str) -> Result<Value, String> {
    let ctx = context(directory, id)?;
    let mut records = record_candidates(&ctx.snapshot);
    for field in ["last_worker", "last_record"] {
        if ctx.history[field].is_object() && !records.contains(&ctx.history[field]) {
            records.push(ctx.history[field].clone());
        }
    }
    let rows:Vec<_>=records.into_iter().map(|r|json!({"id":format!("{}-{}",r["round"],r["role"].as_str().unwrap_or("record")),"title":"历史 Git 结论","module_id":"legacy","repository":"main","status":"historical","accepted":false,"accepted_at":null,"delivery_id":digest(r.to_string().as_bytes()),"commit":r["commit"],"merged":false,"checks":[],"evidence":[],"current":false})).collect();
    Ok(json!({"at":now(),"assignments":rows,"native_acceptance":false,"historical":true}))
}
pub(crate) fn record(directory: &Path, id: &str, request: &Value) -> Result<Value, String> {
    let ctx = context(directory, id)?;
    let mut records = record_candidates(&ctx.snapshot);
    for field in ["last_worker", "last_record"] {
        if ctx.history[field].is_object() && !records.contains(&ctx.history[field]) {
            records.push(ctx.history[field].clone());
        }
    }
    let row = records
        .iter()
        .find(|r| request["delivery_id"] == digest(r.to_string().as_bytes()))
        .ok_or("Git 结论编号不属于导入的旧任务")?;
    let commit = row["commit"]
        .as_str()
        .filter(|s| hex(s))
        .ok_or("旧结论提交号无效")?;
    let record = row["record"].as_str().ok_or("旧结论缺少文件路径")?;
    let parts: Vec<_> = record.split('/').collect();
    if parts.len() != 4
        || ![".auto-monitor", ".auto-moniter"].contains(&parts[0])
        || parts[1] != "history"
        || parts[2] != ctx.key
    {
        return Err("结论文件不属于此任务".into());
    }
    let (round, file_role) = parts[3].split_once('-').ok_or("旧结论文件名无效")?;
    let role = file_role
        .strip_suffix(".json")
        .filter(|s| ["worker", "reviewer"].contains(s))
        .ok_or("旧结论角色无效")?;
    if !round.bytes().all(|c| c.is_ascii_digit())
        || round.parse::<u64>().ok() != row["round"].as_u64()
        || row["role"] != role
    {
        return Err("旧结论文件与轮次不匹配".into());
    }
    let current = format!("refs/auto-moniter/{}", ctx.key);
    let old = format!("refs/heads/auto-moniter/{}", ctx.key);
    let reference = if ref_head(&ctx.project, &current)?.is_some() {
        current
    } else if ref_head(&ctx.project, &old)?.is_some() {
        old
    } else {
        return Err("审计引用已归档，请恢复后查看结论".into());
    };
    output(
        &ctx.project,
        &["merge-base", "--is-ancestor", commit, &reference],
        None,
    )?;
    let content: Value = serde_json::from_str(&output(
        &ctx.project,
        &["show", &format!("{commit}:{record}")],
        None,
    )?)
    .map_err(|_| "Git 中的旧结论不是有效 JSON")?;
    if content["run"] != ctx.key
        || content["role"] != role
        || content["round"] != row["round"]
        || !content["result"].is_object()
    {
        return Err("Git 结论与旧任务绑定不匹配".into());
    }
    let metadata = output(
        &ctx.project,
        &["show", "-s", "--format=%ct%n%an%n%s", commit],
        None,
    )?;
    let fields: Vec<_> = metadata.splitn(3, '\n').collect();
    if fields.len() != 3 {
        return Err("旧提交元数据无效".into());
    }
    let patch = history::run_git(
        &ctx.project,
        &[
            "show",
            "--format=",
            "--no-ext-diff",
            "--no-textconv",
            commit,
            "--",
        ],
        None,
    )?;
    if !patch.status.success() && patch.interruption != Some("output limit") {
        return Err("无法读取旧提交差异".into());
    }
    let mut conclusion = json!({"legacy_content":content});
    conclusion[role] = present_result(role, &content["result"]);
    let current_branch =
        output(&ctx.project, &["symbolic-ref", "--short", "HEAD"], None).unwrap_or_default();
    let current_contains = history::run_git(
        &ctx.project,
        &["merge-base", "--is-ancestor", commit, "HEAD"],
        None,
    )?;
    Ok(
        json!({"at":now(),"historical":true,"native_acceptance":false,"repository":"main","source_branch":current_branch,"present_in_source":current_contains.status.success()&&current_contains.interruption.is_none(),"commit":commit,"tree":output(&ctx.project,&["rev-parse",&format!("{commit}^{{tree}}")],None)?,"committed_at":fields[0].parse::<u64>().ok(),"author":fields[1],"subject":fields[2],"files":output(&ctx.project,&["diff-tree","--root","--no-commit-id","--name-status","-r",commit],None)?,"patch":String::from_utf8_lossy(&patch.stdout),"patch_truncated":patch.interruption.is_some(),"audit":{"status":"historical_verified","reference":reference,"content":conclusion}}),
    )
}
pub(crate) fn maintain(directory: &Path, id: &str, request: &Value) -> Result<Value, String> {
    let mut ctx = context(directory, id)?;
    let operation = request["operation"].as_str().unwrap_or("list");
    if !["list", "migrate", "cleanup", "restore"].contains(&operation) {
        return Err("未知旧审计操作".into());
    }
    let apply = request["apply"].as_bool().unwrap_or(false);
    if apply && operation == "list" {
        return Err("引用列表为只读操作".into());
    }
    let old = format!("refs/heads/auto-moniter/{}", ctx.key);
    let current = format!("refs/auto-moniter/{}", ctx.key);
    let head = ctx.history["head"].as_str().unwrap();
    let old_head = ref_head(&ctx.project, &old)?;
    let new_head = ref_head(&ctx.project, &current)?;
    let changed = [&old_head, &new_head]
        .iter()
        .any(|h| h.as_deref().is_some_and(|s| s != head));
    let source_state = ctx.source.join("state.json");
    let source_hash = if source_state.exists() {
        Some(file_hash(&source_state)?)
    } else {
        None
    };
    let checkpoint_changed = source_hash
        .as_ref()
        .is_some_and(|s| ctx.snapshot["files"]["state.json"] != *s);
    let pending = [
        "process.json",
        "publication.json",
        "work-checkpoint.json",
        "resume-error.json",
    ]
    .iter()
    .any(|f| ctx.source.join(f).exists() || ctx.source.join(f).is_symlink());
    let in_use = output(&ctx.project, &["worktree", "list", "--porcelain"], None)?
        .lines()
        .any(|line| line == format!("branch {old}"));
    let mut locks = Vec::new();
    let mut locked = false;
    if ctx.source.is_dir() {
        for name in ["guardian.lock", "supervisor.lock"] {
            let path = ctx.source.join(name);
            if !path.exists() {
                if name == "supervisor.lock" {
                    locked = true;
                }
                continue;
            }
            safe_path(&path)?;
            let file = fs::File::open(&path).map_err(|e| e.to_string())?;
            if file.try_lock().is_err() {
                locked = true;
            }
            locks.push(file);
        }
    }
    let final_report = if let Some(expected) = ctx.snapshot["files"]["report.json"].as_str() {
        let path = ctx.root.join("original/report.json");
        if file_hash(&path)? != expected {
            return Err("旧结束报告摘要不匹配".into());
        }
        let report: Value = document(&path)?;
        report["status"] == "done"
            && report["rounds"].as_u64().is_some()
            && report["summary"].is_string()
            && report["stop_reason"].is_string()
    } else {
        false
    };
    let blocked = !final_report
        || changed
        || checkpoint_changed
        || pending
        || in_use
        || locked
        || ctx.snapshot["state"]["status"] != "done";
    let eligible = !blocked
        && match operation {
            "migrate" => old_head.is_some(),
            "cleanup" => new_head.is_some() && old_head.is_none(),
            "restore" => !ctx.local["archive"].is_null(),
            _ => false,
        };
    let reason = if changed {
        "审计引用已被外部修改"
    } else if checkpoint_changed {
        "旧任务已在导入后变化，请重新导入"
    } else if pending || locked {
        "旧监督进程或恢复事务仍占用现场"
    } else if in_use {
        "旧审计分支仍被工作副本使用"
    } else if ctx.snapshot["state"]["status"] != "done" {
        "仅维护已完成旧任务，保留可恢复任务"
    } else if !final_report {
        "旧任务缺少完整结束报告，保留审计引用"
    } else if eligible {
        "可执行"
    } else {
        "无需处理"
    };
    let revision = digest(
        json!([
            operation,
            ctx.local,
            ctx.history,
            source_hash,
            old_head,
            new_head,
            blocked
        ])
        .to_string()
        .as_bytes(),
    );
    if apply && request["revision"] != revision {
        return Err("旧审计状态已变化，请重新预览".into());
    }
    let mut errors = Vec::new();
    let mut applied = false;
    if apply && eligible {
        let result = (|| -> Result<(), String> {
            let path = ctx.root.join("audit-maintenance.json");
            safe_path(&path)?;
            if operation == "migrate" {
                if new_head.is_none() {
                    output(
                        &ctx.project,
                        &["update-ref", &current, head, &"0".repeat(head.len())],
                        None,
                    )?;
                }
                ctx.local["reference"] = json!(current);
                save_json(&path, &ctx.local).map_err(|e| e.to_string())?;
                output(&ctx.project, &["update-ref", "-d", &old, head], None)?;
            } else {
                let bundle = ctx.root.join(format!("audit-{head}.bundle"));
                safe_path(&bundle)?;
                if operation == "cleanup" {
                    if !bundle.exists() {
                        let temporary = bundle.with_extension("bundle.tmp");
                        safe_path(&temporary)?;
                        if temporary.exists() {
                            return Err("旧审计归档暂存文件仍在，请核对后继续".into());
                        }
                        output(
                            &ctx.project,
                            &[
                                "bundle",
                                "create",
                                temporary.to_str().ok_or("归档路径无效")?,
                                &current,
                            ],
                            None,
                        )?;
                        history::verify_bundle(&ctx.root, &ctx.project, &temporary)?;
                        fs::OpenOptions::new()
                            .read(true)
                            .write(true)
                            .open(&temporary)
                            .map_err(|e| e.to_string())?
                            .sync_all()
                            .map_err(|e| e.to_string())?;
                        fs::rename(&temporary, &bundle).map_err(|e| e.to_string())?;
                    } else {
                        history::verify_bundle(&ctx.root, &ctx.project, &bundle)?;
                    }
                    let heads = output(
                        &ctx.project,
                        &[
                            "bundle",
                            "list-heads",
                            bundle.to_str().ok_or("归档路径无效")?,
                        ],
                        None,
                    )?;
                    if !heads.lines().any(|s| s == format!("{head} {current}")) {
                        return Err("旧归档与任务绑定不匹配".into());
                    }
                    ctx.local["reference"] = json!(current);
                    ctx.local["archive"] =
                        json!({"head":head,"sha256":file_hash(&bundle)?,"at":now()});
                    save_json(&path, &ctx.local).map_err(|e| e.to_string())?;
                    output(&ctx.project, &["update-ref", "-d", &current, head], None)?;
                } else {
                    if ctx.local["archive"]["head"] != head
                        || ctx.local["archive"]["sha256"] != file_hash(&bundle)?
                    {
                        return Err("旧归档摘要不匹配".into());
                    }
                    history::verify_bundle(&ctx.root, &ctx.project, &bundle)?;
                    let heads = output(
                        &ctx.project,
                        &[
                            "bundle",
                            "list-heads",
                            bundle.to_str().ok_or("归档路径无效")?,
                        ],
                        None,
                    )?;
                    if !heads.lines().any(|s| s == format!("{head} {current}")) {
                        return Err("旧归档与任务绑定不匹配".into());
                    }
                    output(
                        &ctx.project,
                        &["bundle", "unbundle", bundle.to_str().ok_or("归档路径无效")?],
                        None,
                    )?;
                    if new_head.is_none() {
                        output(
                            &ctx.project,
                            &["update-ref", &current, head, &"0".repeat(head.len())],
                            None,
                        )?;
                    }
                    ctx.local["reference"] = json!(current);
                    ctx.local["archive"] = Value::Null;
                    save_json(&path, &ctx.local).map_err(|e| e.to_string())?;
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => applied = true,
            Err(error) => errors.push(json!({"repository":"main","error":error})),
        }
    }
    Ok(
        json!({"at":now(),"operation":operation,"revision":revision,"applied":apply,"repositories":[{"repository":"main","reference":ctx.local["reference"],"head":head,"status":if changed{"changed"}else if old_head.is_some()||new_head.is_some(){"live"}else if !ctx.local["archive"].is_null(){"archived"}else{"missing"},"selected":eligible,"reason":reason}],"changed_repositories":if applied{vec!["main"]}else{vec![]},"errors":errors,"original_checkpoints_changed":false,"business_branches_changed":false,"evidence_retained":true,"native_acceptance":false}),
    )
}

fn present_result(role: &str, result: &Value) -> Value {
    let mut shown = result.clone();
    let rejected = role == "reviewer"
        && (result["watcher_result"]["status"] == "rejected"
            || result["gaps"].as_array().is_some_and(|gaps| {
                gaps.iter()
                    .filter_map(Value::as_str)
                    .any(|s| s.starts_with("Audit issue update rejected:"))
            }));
    if rejected {
        shown["reported_summary"] = result["summary"].clone();
        shown["summary"] = json!("历史审计更新未被接收，请核对原始处理结果");
    }
    shown
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_rejected_legacy_audit_update_is_not_presented_as_an_accepted_closure() {
        let original = json!({"summary":"关闭 AUD-1","watcher_result":{"status":"rejected","reasons":["evidence missing"]}});
        let shown = present_result("reviewer", &original);
        assert_eq!(shown["reported_summary"], original["summary"]);
        assert!(shown["summary"].as_str().unwrap().contains("未被接收"));
        assert_eq!(shown["watcher_result"], original["watcher_result"]);
        assert_eq!(present_result("worker", &original), original);
    }
}
