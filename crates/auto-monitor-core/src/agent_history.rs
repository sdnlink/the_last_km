//! Read-only business views and small immutable review records. No role decisions here.
use super::*;
use crate::execution::{run_with_limits, ExecutionOptions, ExecutionRequest, ExecutionTimeouts};
use crate::execution_evidence::{digest, file_hash};
use serde::{Deserialize, Serialize};

#[path = "agent_audit_maintenance.rs"]
mod maintenance;
const INDEX: &str = "git-audit.json";
const TRANSACTION: &str = "git-audit-transaction.json";
#[derive(Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct AuditIndex {
    #[serde(default = "version")]
    version: u8,
    #[serde(default)]
    repositories: BTreeMap<String, AuditRepository>,
}
fn version() -> u8 {
    1
}
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct AuditRepository {
    reference: String,
    head: String,
    records: Vec<AuditRecord>,
    #[serde(default)]
    archive: Option<Archive>,
}
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct AuditRecord {
    id: String,
    commit: String,
    sha256: String,
}
#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Archive {
    head: String,
    sha256: String,
    at: u64,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Transaction {
    before: AuditIndex,
    after: AuditIndex,
    repository: String,
}
pub(crate) fn hex(value: &str) -> bool {
    [40, 64].contains(&value.len())
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
pub(crate) fn safe_path(path: &Path) -> Result<(), String> {
    if path.ancestors().any(Path::is_symlink) {
        return Err("审计记录路径包含符号链接，保留现场".into());
    }
    Ok(())
}
pub(crate) fn document<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    safe_path(path)?;
    let info = fs::metadata(path).map_err(err)?;
    if !info.is_file() || info.len() > 16 * 1024 * 1024 {
        return Err("审计记录不是普通文件或超过 16 MiB".into());
    }
    serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)
}
fn references(directory: &Path, repository: &str) -> (String, String) {
    let key = digest(format!("{}\n{repository}", directory.display()).as_bytes());
    (
        format!("refs/auto-monitor-audit/{}", &key[..20]),
        format!("refs/heads/auto-monitor-audit/{}", &key[..20]),
    )
}
fn validate(directory: &Path, state: &WorkflowState, index: &AuditIndex) -> Result<(), String> {
    if index.version != 1 {
        return Err("审计记录版本不受支持".into());
    }
    for (name, repo) in &index.repositories {
        state.repository(name)?;
        let (current, old) = references(directory, name);
        if ![current, old].contains(&repo.reference)
            || !hex(&repo.head)
            || repo.records.iter().any(|r| {
                r.id.len() != 64
                    || !hex(&r.id)
                    || !hex(&r.commit)
                    || r.sha256.len() != 64
                    || !hex(&r.sha256)
            })
            || repo
                .records
                .iter()
                .map(|r| &r.id)
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != repo.records.len()
            || repo
                .archive
                .as_ref()
                .is_some_and(|a| a.head != repo.head || a.sha256.len() != 64 || !hex(&a.sha256))
        {
            return Err("审计引用、版本或记录绑定无效".into());
        }
    }
    Ok(())
}
fn index(directory: &Path, state: &WorkflowState) -> Result<AuditIndex, String> {
    let path = directory.join(INDEX);
    safe_path(&path)?;
    let index = if path.exists() {
        document(&path)?
    } else {
        AuditIndex {
            version: 1,
            ..Default::default()
        }
    };
    validate(directory, state, &index)?;
    Ok(index)
}
pub(crate) fn run_git(
    root: &Path,
    args: &[&str],
    input: Option<&[u8]>,
) -> Result<crate::execution::LimitedExecutionResult, String> {
    run_git_with_output_limit(root, args, input, 2 * 1024 * 1024)
}

// AM-CONTRACT AM-RPT-GIT: 使用受控 Git 进程读取已绑定的审计正文，保留原始超时与退出状态。
fn run_git_with_output_limit(
    root: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    output_limit: usize,
) -> Result<crate::execution::LimitedExecutionResult, String> {
    run_with_limits(
        &ExecutionRequest {
            program: "git".into(),
            cwd: root.into(),
            args: ["-c", "commit.gpgSign=false", "-c", "core.fsmonitor=false"]
                .into_iter()
                .chain(args.iter().copied())
                .map(|value| crate::paths::external_argument(value).into())
                .collect(),
            environment: vec![
                ("GIT_OPTIONAL_LOCKS".into(), "0".into()),
                ("GIT_TERMINAL_PROMPT".into(), "0".into()),
                ("GIT_PAGER".into(), "cat".into()),
                ("GIT_AUTHOR_NAME".into(), "Auto Monitor".into()),
                ("GIT_AUTHOR_EMAIL".into(), "auto-monitor@localhost".into()),
                ("GIT_COMMITTER_NAME".into(), "Auto Monitor".into()),
                (
                    "GIT_COMMITTER_EMAIL".into(),
                    "auto-monitor@localhost".into(),
                ),
            ],
        },
        ExecutionOptions::from(ExecutionTimeouts {
            turn_timeout: Duration::from_secs(30),
            idle_timeout: Duration::from_secs(30),
        })
        .with_input(input)
        .with_output_limit(output_limit),
        |_| {},
    )
    .map_err(err)
}
pub(crate) fn output(root: &Path, args: &[&str], input: Option<&[u8]>) -> Result<String, String> {
    let result = run_git(root, args, input)?;
    if !result.status.success() || result.interruption.is_some() {
        return Err(format!(
            "无法完成 Git 审计操作（退出码 {:?}，中断 {:?}），请检查仓库和原始记录",
            result.status.code(),
            result.interruption
        ));
    }
    Ok(String::from_utf8_lossy(&result.stdout).trim().into())
}
pub(crate) fn ref_head(root: &Path, reference: &str) -> Result<Option<String>, String> {
    let result = run_git(root, &["rev-parse", "--verify", "--quiet", reference], None)?;
    if result.interruption.is_some() {
        return Err("读取审计引用超时或输出超限".into());
    }
    if result.status.success() {
        let head = String::from_utf8_lossy(&result.stdout).trim().to_owned();
        if !hex(&head) {
            return Err("Git 审计引用的提交号无效".into());
        }
        Ok(Some(head))
    } else if result.status.code() == Some(1) {
        Ok(None)
    } else {
        Err("无法读取审计引用，请检查 Git 仓库".into())
    }
}
fn payload(root: &Path, record: &AuditRecord) -> Result<Value, String> {
    let result = run_git_with_output_limit(
        root,
        &["show", &format!("{}:record.json", record.commit)],
        None,
        0,
    )?;
    if !result.status.success() || result.interruption.is_some() {
        return Err("无法读取 Git 内审查结论，请检查仓库和原始记录".into());
    }
    if digest(&result.stdout) != record.sha256 {
        return Err("Git 内审查结论摘要不匹配".into());
    }
    serde_json::from_slice(&result.stdout).map_err(err)
}

#[cfg(test)]
#[test]
fn audit_payload_round_trips_a_review_larger_than_two_mib() {
    let project = super::project_pipeline::edge_tests::Project::new();
    let root = &project.0;
    let state = project.state();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"review","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}
    })).unwrap();
    let mut delivery = json!({"task_id":"T-1","commit":project.git(&["rev-parse", "HEAD"])});
    let review = json!({"action":"accept","detail":"界".repeat(750_000)});
    record(root, &state, &checkpoint, &review, None, &mut delivery).unwrap();
    let saved_index = index(root, &state).unwrap();
    let entry = &saved_index.repositories["main"].records[0];
    let saved = payload(root, entry).unwrap();
    assert_eq!(saved["reviewer"], review);
    record(root, &state, &checkpoint, &review, None, &mut delivery).unwrap();
    let mut invalid = entry.clone();
    invalid.sha256 = "0".repeat(64);
    assert!(payload(root, &invalid).unwrap_err().contains("摘要不匹配"));
    invalid.commit = "0".repeat(40);
    assert!(payload(root, &invalid).unwrap_err().contains("无法读取"));
}
/// Recover a recorded ref/index transaction without invoking a role or altering business HEAD.
fn recover(directory: &Path, state: &WorkflowState) -> Result<(), String> {
    let path = directory.join(TRANSACTION);
    safe_path(&path)?;
    if !path.exists() {
        return Ok(());
    }
    let tx: Transaction = document(&path)?;
    validate(directory, state, &tx.before)?;
    validate(directory, state, &tx.after)?;
    let after = tx
        .after
        .repositories
        .get(&tx.repository)
        .ok_or("审计事务缺少仓库")?;
    let root = state.repository(&tx.repository)?.source_root;
    let current = index(directory, state)?;
    if current != tx.before && current != tx.after {
        return Err("审计索引在事务期间发生变化，保留事务".into());
    }
    let last = after.records.last().ok_or("审计事务缺少结论")?;
    payload(&root, last)?;
    if last.commit != after.head || after.reference != references(directory, &tx.repository).0 {
        return Err("审计事务引用绑定无效".into());
    }
    let old = tx
        .before
        .repositories
        .get(&tx.repository)
        .map(|r| r.head.as_str());
    match ref_head(&root, &after.reference)? {
        Some(actual) if actual == after.head => {}
        actual if actual.as_deref() == old => {
            output(
                &root,
                &[
                    "update-ref",
                    &after.reference,
                    &after.head,
                    old.unwrap_or(&"0".repeat(after.head.len())),
                ],
                None,
            )?;
        }
        _ => return Err("审计引用已被外部修改，保留事务等待核对".into()),
    }
    save_json(&directory.join(INDEX), &tx.after).map_err(err)?;
    fs::remove_file(path).map_err(err)
}
pub(super) fn delivery_id(delivery: &Value) -> String {
    digest(
        json!([
            delivery["repository"].as_str().unwrap_or("main"),
            delivery["task_id"],
            delivery["commit"],
            delivery["input_revision"]
        ])
        .to_string()
        .as_bytes(),
    )
}
pub(super) fn record(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    review: &Value,
    automatic_check: Option<&Value>,
    delivery: &mut Value,
) -> Result<(), String> {
    recover(directory, state)?;
    let before = index(directory, state)?;
    let name = &state.active_repository;
    let root = state.repository(name)?.source_root;
    let id = delivery_id(delivery);
    let reviewer = if automatic_check.is_some() { &Value::Null } else { review };
    if let Some(repo) = before.repositories.get(name) {
        if let Some(saved) = repo.records.iter().find(|r| r.id == id) {
            let saved = payload(&root, saved)?;
            if saved["binding"] != json!(state.binding)
                || saved["reviewer"] != *reviewer
                || automatic_check.is_some_and(|check| saved["automatic_check"] != *check)
                || saved["delivery"]["commit"] != delivery["commit"]
                || saved["delivery"]["tree"] != delivery["tree"]
            {
                return Err("已保存审查结论与当前候选不同，保留原记录".into());
            }
            delivery["accepted_at"] = saved["delivery"]["accepted_at"].clone();
            return Ok(());
        }
    }
    let (reference, _) = references(directory, name);
    let previous = before.repositories.get(name);
    if previous.is_some_and(|p| p.reference != reference || p.archive.is_some()) {
        return Err("审计引用已归档或仍为旧分支，请先迁移或恢复后继续".into());
    }
    if ref_head(&root, &reference)?.as_deref() != previous.map(|p| p.head.as_str()) {
        return Err("审计引用已被外部修改，保留候选".into());
    }
    let mut value = json!({"version":1,"id":id,"binding":state.binding,"repository":name,"call":state.calls,"delivery":delivery,"assignment":checkpoint.next_pending(),"worker":checkpoint.receipts.get(delivery["task_id"].as_str().unwrap_or("")),"reviewer":reviewer,"evidence_hashes":state.execution_receipts.iter().filter(|r|r.repository_id==*name&&r.source_tree==delivery["tree"].as_str().unwrap_or("")&&delivery["checks"].as_array().is_some_and(|checks|checks.contains(&r.original))).collect::<Vec<_>>()});
    if let Some(check) = automatic_check {
        value["automatic_check"] = check.clone();
    }
    let bytes = serde_json::to_vec(&value).map_err(err)?;
    let blob = output(&root, &["hash-object", "-w", "--stdin"], Some(&bytes))?;
    let tree = output(
        &root,
        &["mktree"],
        Some(format!("100644 blob {blob}\trecord.json\n").as_bytes()),
    )?;
    let mut args = vec!["commit-tree", &tree];
    if let Some(prior) = previous {
        args.extend(["-p", &prior.head]);
    }
    let assignment = delivery["task_id"].as_str().unwrap_or("");
    let title = if automatic_check.is_some() {
        format!("保存界面设计检查结论 {assignment}")
    } else {
        format!("保存原生审查结论：{assignment}")
    };
    args.extend(["-m", &title]);
    let commit = output(&root, &args, None)?;
    let mut after = before.clone();
    let repo = after
        .repositories
        .entry(name.clone())
        .or_insert(AuditRepository {
            reference,
            head: String::new(),
            records: vec![],
            archive: None,
        });
    repo.head = commit.clone();
    repo.records.push(AuditRecord {
        id,
        commit,
        sha256: digest(&bytes),
    });
    safe_path(&directory.join(TRANSACTION))?;
    save_json(
        &directory.join(TRANSACTION),
        &Transaction {
            before,
            after,
            repository: name.clone(),
        },
    )
    .map_err(err)?;
    recover(directory, state)
}
pub(super) fn business(state: &WorkflowState, checkpoint: &RunCheckpoint) -> Value {
    let rows:Vec<_>=checkpoint.tasks.iter().map(|task|{
        let delivery=state.deliveries.iter().rev().find(|r|r["kind"]=="accepted"&&r["task_id"]==task.id);
        let checks=delivery.and_then(|d|d["checks"].as_array()).cloned().unwrap_or_default();
        let accepted=checkpoint.accepted.contains(&task.id);
        let required:Vec<_>=task.contract.get("check_ids").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        let mut latest=BTreeMap::new();for check in &checks{if let Some(id)=check["check_id"].as_str(){latest.insert(id,check);}}
        let passing=|check:&&Value|check["status"]=="passed"&&check["exit_code"]==0;
        let repository = task.contract.get("repository").and_then(Value::as_str).unwrap_or("main");
        let workspace = state.repository(repository).ok().map(|repo| repo.workspace);
        let files: std::collections::BTreeSet<_> = checks.iter()
            .filter(|check| check["status"] == "passed" && check["exit_code"] == 0)
            .flat_map(|check| check["artifacts"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .filter_map(|path| workspace.as_ref().and_then(|root| Path::new(path).strip_prefix(root).ok()))
            .filter(|path| !path.as_os_str().is_empty() && !path.components().any(|part| part == std::path::Component::ParentDir))
            .map(|path| path.to_string_lossy().into_owned()).collect();
        let checks_passed=if required.is_empty(){!latest.is_empty()&&latest.values().all(passing)}else{required.iter().all(|id|latest.get(id).is_some_and(passing))};
        let available=accepted&&delivery.is_some_and(|d|d["available"]==true&&d["commit"].as_str().is_some_and(hex)&&d["evidence"].as_array().is_some_and(|a|!a.is_empty()))&&checks_passed;
        json!({"id":task.id,"title":task.contract.get("objective"),"outputs":task.contract.get("outputs"),"summary":checkpoint.receipts.get(&task.id).and_then(|row|row.get("summary")),"kind":task.contract.get("kind"),"files":files,"repository":task.contract.get("repository").and_then(Value::as_str).unwrap_or("main"),"module_id":task.contract.get("module_id"),"criterion_ids":task.contract.get("criterion_ids"),"depends_on":task.depends_on,"scope":task.contract.get("delivery_scope"),"status":if available{"available"}else if accepted||checkpoint.receipts.contains_key(&task.id){"partial"}else{"pending"},"accepted":accepted,"accepted_at":delivery.map(|d|&d["accepted_at"]),"delivery_id":delivery.map(delivery_id),"commit":delivery.map(|d|&d["commit"]),"merged":delivery.map(|d|&d["merged"]),"checks":checks,"evidence":delivery.map(|d|&d["evidence"]),"current":checkpoint.next_pending().is_some_and(|p|p.id==task.id)&&checkpoint.phase!=RunPhase::Done})
    }).collect();
    json!({"binding":state.binding,"at":now(),"phase":checkpoint.phase,"assignments":rows,"acceptance":acceptance::status(state,checkpoint),"observed":"recorded_acceptance","historical_acceptance_preserved":true,"source_branch":state.source_branch,"task_branch":state.task_branch,"auto_merge":state.config.auto_merge,"workspace":state.workspace})
}
pub(super) fn git_record(
    directory: &Path,
    state: &WorkflowState,
    request: &Value,
) -> Result<Value, String> {
    let id = request["delivery_id"].as_str().ok_or("缺少交付编号")?;
    let delivery = state
        .deliveries
        .iter()
        .find(|d| d["kind"] == "accepted" && delivery_id(d) == id)
        .ok_or("交付编号不属于此任务")?;
    let name = delivery["repository"].as_str().unwrap_or("main");
    let root = state.repository(name)?.source_root;
    let commit = delivery["commit"]
        .as_str()
        .filter(|s| hex(s))
        .ok_or("交付提交号无效")?;
    let tree = output(&root, &["rev-parse", &format!("{commit}^{{tree}}")], None)?;
    if tree != delivery["tree"] {
        return Err("交付提交与保存的候选树不匹配".into());
    }
    let metadata = output(
        &root,
        &["show", "-s", "--format=%H%n%ct%n%an%n%P%n%s", commit],
        None,
    )?;
    let values: Vec<_> = metadata.splitn(5, '\n').collect();
    if values.len() != 5 {
        return Err("提交元数据不完整".into());
    }
    let changes = output(
        &root,
        &[
            "diff-tree",
            "--root",
            "--no-commit-id",
            "--name-status",
            "-r",
            commit,
        ],
        None,
    )?;
    let patch = run_git(
        &root,
        &[
            "show",
            "--format=",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            commit,
            "--",
        ],
        None,
    )?;
    if !patch.status.success() && patch.interruption != Some("output limit") {
        return Err("无法读取提交差异".into());
    }
    let mut audit = json!({"status":"not_recorded"});
    let saved = index(directory, state)?;
    if let Some(repo) = saved.repositories.get(name) {
        if let Some(record) = repo.records.iter().find(|r| r.id == id) {
            let actual = ref_head(&root, &repo.reference)?;
            if actual.as_deref() != Some(&repo.head) {
                audit = json!({"status":if actual.is_none()&&repo.archive.is_some(){"archived"}else{"changed"},"reference":repo.reference});
            } else {
                output(
                    &root,
                    &[
                        "merge-base",
                        "--is-ancestor",
                        &record.commit,
                        &repo.reference,
                    ],
                    None,
                )?;
                let value = payload(&root, record)?;
                if value["id"] != id
                    || value["repository"] != name
                    || delivery_id(&value["delivery"]) != id
                    || value["delivery"]["tree"] != tree
                {
                    return Err("Git 结论与交付绑定不匹配".into());
                }
                audit = json!({"status":"verified","reference":repo.reference,"commit":record.commit,"sha256":record.sha256,"content":value});
            }
        }
    }
    let source = state.repository(name)?;
    let in_source = run_git(
        &root,
        &[
            "merge-base",
            "--is-ancestor",
            commit,
            &format!("refs/heads/{}", source.source_branch),
        ],
        None,
    )?;
    Ok(
        json!({"at":now(),"delivery_id":id,"delivery":delivery,"repository":name,"source_branch":source.source_branch,"present_in_source":in_source.status.success()&&in_source.interruption.is_none(),"commit":commit,"tree":tree,"committed_at":values[1].parse::<u64>().ok(),"author":values[2],"parents":values[3].split_whitespace().collect::<Vec<_>>(),"subject":values[4],"files":changes,"patch":String::from_utf8_lossy(&patch.stdout),"patch_truncated":patch.interruption.is_some(),"audit":audit}),
    )
}
pub(super) fn maintain(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    payload: &Value,
) -> Result<Value, String> {
    maintenance::operate(directory, state, checkpoint, payload)
}

pub(crate) fn verify_bundle(directory: &Path, root: &Path, path: &Path) -> Result<(), String> {
    maintenance::verify(directory, root, path)
}
