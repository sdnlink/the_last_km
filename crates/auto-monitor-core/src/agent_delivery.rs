//! Capture exact candidate trees and publish independently accepted changes.
use super::*;
use std::io::Read;

#[path = "source_publication.rs"]
mod source_publication;

pub(super) fn recover_source_publication(directory: &Path) -> Result<(), String> {
    if !directory.join("source-publication.json").exists() {
        return Ok(());
    }
    let state = read(directory)?;
    source_publication::recover(directory, state.source_root(), &state.source_branch)
}

pub(crate) fn publication_ready(root: &Path, run: &Path) -> Result<bool, String> {
    source_publication::ready(root, run)
}

pub(super) fn publication_queue(state: &WorkflowState, run: &Path) -> Result<Value, String> {
    source_publication::queue_status(state.source_root(), run)
}

pub(super) const INTEGRATION: &str = "/publication/integration";
pub(super) const OBJECTIVE_REFRESH: &str = "/publication/objective-refresh";

#[derive(Deserialize, Serialize)]
pub(super) struct Integration {
    pub binding: RunBinding,
    pub repository: String,
    pub task_id: String,
    pub spec_version: Value,
    pub source: String,
    pub commit: String,
    pub tree: String,
    pub review: Value,
    pub result: Option<Value>,
}

impl Integration {
    pub fn current(
        checkpoint: &RunCheckpoint,
        state: &WorkflowState,
    ) -> Result<Option<Self>, String> {
        let Some(row) = checkpoint.receipts.get(INTEGRATION) else {
            return Ok(None);
        };
        let staged: Self = serde_json::from_value(row.clone()).map_err(err)?;
        Ok((staged.binding == state.binding
            && staged.repository == state.active_repository
            && checkpoint
                .next_pending()
                .is_some_and(|task| task.id == staged.task_id)
            && staged.spec_version == *crate::workflow_contract::version(checkpoint))
        .then_some(staged))
    }
}

fn report_intact(result: &Value) -> bool {
    let Some(path) = result["report"]
        .as_str()
        .map(Path::new)
        .filter(|path| path.is_file() && history::safe_path(path).is_ok())
    else {
        return false;
    };
    let Ok(mut expected) = serde_json::to_vec(result) else {
        return false;
    };
    // save_json writes the snapshot followed by a newline.
    expected.push(b'\n');
    let mut actual = Vec::new();
    fs::File::open(path)
        .and_then(|file| {
            file.take(expected.len() as u64 + 1)
                .read_to_end(&mut actual)
        })
        .is_ok()
        && actual == expected
}

// AM-CONTRACT FDE-03: 核对已接收版本仍对应完整的控制器原报告和产物。
pub(super) fn verify_final_evidence(delivery: &Value) -> Result<(), String> {
    let controller = &delivery["controller_check"];
    let Some(expected) = controller["report_sha256"].as_str() else {
        return Ok(());
    };
    let path = Path::new(controller["report"].as_str().ok_or("缺少客观检查原报告路径")?);
    history::safe_path(path)?;
    if crate::execution_evidence::file_hash(path).as_deref() != Ok(expected) {
        return Err("客观检查原报告缺失或已变化".into());
    }
    let integration = &delivery["integration"];
    if !integration.is_null() && !report_intact(integration) {
        return Err("合入回归原报告缺失或已变化".into());
    }
    for result in [controller, integration].into_iter().filter(|result| !result.is_null()) {
        for (path, hash) in result["artifact_hashes"].as_object().ok_or("缺少检查产物摘要")? {
            let file = Path::new(path);
            history::safe_path(file)?;
            let expected = hash.as_str().ok_or("检查产物摘要无效")?;
            if crate::execution_evidence::file_hash(file).as_deref() != Ok(expected) {
                return Err(format!("已接收的检查产物缺失或已变化：{path}"));
            }
        }
    }
    Ok(())
}

// AM-CONTRACT PUB-04: 记录控制器实际检查涉及的每份产物，供提交及合入复核。
pub(super) fn check_artifact_hashes(checks: &[Value]) -> Result<BTreeMap<String, String>, String> {
    checks.iter()
        .flat_map(|result| result["artifact_paths"].as_array().into_iter().flatten())
        .map(|path| {
            let path = path.as_str().ok_or("客观检查的证据路径无效")?;
            let file = Path::new(path);
            history::safe_path(file)?;
            Ok((path.to_owned(), crate::execution_evidence::file_hash(file)?))
        })
        .collect()
}

// AM-CONTRACT PUB-01: Git 写入前，只接受当前候选的控制器报告及原始检查证据。
fn verify_objective_evidence(checkpoint: &RunCheckpoint, repository: &str, tree: &str) -> Result<(), String> {
    let gate = checkpoint.receipts.get(crate::workflow_contract::GATE).ok_or("缺少客观检查回执")?;
    if !crate::workflow_contract::verified(checkpoint)
        || gate["tree"] != tree
        || gate["repository"] != repository
    {
        return Err("客观检查不属于当前源码候选、仓库、派单或规格".into());
    }
    if !report_intact(gate) {
        return Err("客观检查原报告缺失或已变化".into());
    }
    let checks = gate["checks"].as_array().ok_or("缺少客观检查明细")?;
    if checks.is_empty() || checks.iter().any(|row| row["passed"] != true) {
        return Err("客观检查明细有缺项或失败".into());
    }
    let hashes = check_artifact_hashes(checks)?;
    if gate["artifact_hashes"] != json!(hashes) {
        return Err("客观检查原始产物摘要发生变化".into());
    }
    Ok(())
}

// AM-CONTRACT PUB-02: 保留审核和失效的证据，沿现有 Verify 复查原候选。
fn defer_objective_evidence(
    directory: &Path, state: &mut WorkflowState, checkpoint: &mut RunCheckpoint,
    report: &Value, tree: &str, reason: &str,
) -> Result<Publication, String> {
    let key = crate::workflow_contract::GATE;
    let invalid = checkpoint.receipts.get(key);
    let id = crate::execution_evidence::digest(json!([invalid, reason]).to_string().as_bytes());
    checkpoint.receipts.insert(format!("{OBJECTIVE_REFRESH}/{id}"), json!({"gate":invalid,"reason":reason,"at":now()}));
    checkpoint.receipts.insert(OBJECTIVE_REFRESH.into(), json!({
        "binding":state.binding,"task_id":report["task_id"],"tree":tree,"repository":state.active_repository,
        "spec_version":crate::workflow_contract::version(checkpoint),"review":report
    }));
    checkpoint.phase = crate::workflow_routes::transition(RunPhase::Review, "Tool", "refresh_evidence", RunPhase::Verify)?;
    save_run(&state.checkpoint_directory, checkpoint).map_err(err)?;
    state.last_error = format!("交付前的客观证据须重新核对：{reason}");
    state.pending = None;
    state.pending_phase = None;
    persist(directory, state)?;
    Ok(Publication::Deferred)
}

// AM-CONTRACT PUB-05: 复检查验同一绑定后复用审核，检查失败时仍沿返工路径。
pub(super) fn refreshed_review(state: &RunCheckpoint) -> Option<Value> {
    let gate = state.receipts.get(crate::workflow_contract::GATE)?;
    is_objective_refresh(state, gate).then(|| state.receipts[OBJECTIVE_REFRESH]["review"].clone())
}

// AM-CONTRACT PUB-06: 只认可初次证据所绑定的同仓、同派单及同树复验通过。
pub(crate) fn is_objective_refresh(state: &RunCheckpoint, gate: &Value) -> bool {
    gate["passed"] == true && state.receipts.get(OBJECTIVE_REFRESH).is_some_and(|refresh| {
        ["binding","task_id","repository","spec_version","tree"].iter().all(|field| refresh[*field] == gate[*field])
    })
}

pub(crate) fn candidate_tree(workspace: &Path, index: &Path) -> Result<String, String> {
    let mut command = crate::execution::background_command("git");
    command
        .arg("-C")
        .arg(workspace)
        .env("GIT_INDEX_FILE", crate::paths::external_path(index))
        .args(["read-tree", "HEAD"]);
    if !command.status().map_err(err)?.success() {
        return Err("无法创建候选暂存区".into());
    }
    for args in [&["add", "-A"][..], &["write-tree"][..]] {
        let output = crate::execution::background_command("git")
            .arg("-C")
            .arg(workspace)
            .env("GIT_INDEX_FILE", crate::paths::external_path(index))
            .args(args)
            .output()
            .map_err(err)?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stderr).into());
        }
        if args[0] == "write-tree" {
            return Ok(String::from_utf8_lossy(&output.stdout).trim().into());
        }
    }
    unreachable!()
}
#[derive(PartialEq)]
pub(super) enum Publication {
    Published,
    Deferred,
    SourceBlocked(String),
    FrozenEvidenceBlocked(String),
}

impl Publication {
    /// Automatic acceptance may advance only after publication has completed.
    pub(super) fn require_published(self) -> Result<bool, String> {
        match self {
            Self::Published => Ok(true),
            Self::Deferred => Ok(false),
            Self::SourceBlocked(reason) | Self::FrozenEvidenceBlocked(reason) => Err(reason),
        }
    }
}

pub(super) fn check_gate<'a>(
    state: &WorkflowState,
    checkpoint: &'a RunCheckpoint,
) -> Option<&'a Value> {
    let task = checkpoint.next_pending()?;
    checkpoint
        .receipts
        .get(PUBLICATION_CHECK_GATE)
        .filter(|gate| {
            gate["binding"] == json!(state.binding)
                && gate["repository"] == state.active_repository
                && gate["task_id"] == task.id
                && gate["spec_version"] == *crate::workflow_contract::version(checkpoint)
        })
}

// AM-CONTRACT TRACE-03: 冻结证据不符时保留原审核和候选，先修复证据再提交。
pub(super) fn publish(
    directory: &Path,
    state: &mut WorkflowState,
    report: &Value,
    automatic_check: Option<&Value>,
) -> Result<Publication, String> {
    project_pipeline::verify_current(state)?;
    source_publication::recover(directory, state.source_root(), &state.source_branch)?;
    if state.config.task_type == "code" {
        let checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
        crate::development_sequence::require_acceptance(&checkpoint)?;
    }
    if state
        .deliveries
        .iter()
        .any(|row| row["kind"] == "accepted" && row["task_id"] == report["task_id"])
    {
        return Ok(Publication::Published);
    }
    let index = directory.join("publication-index");
    let tree = candidate_tree(&state.workspace, &index)?;
    let captured = state
        .deliveries
        .iter()
        .rev()
        .find(|v| {
            v["kind"] == "candidate"
                && v["repository"].as_str().unwrap_or("main") == state.active_repository
        })
        .and_then(|v| v["tree"].as_str())
        .ok_or("缺少已审查候选")?;
    if captured != tree {
        return Err("审查期间源码变化；已保留审核，不提交不同候选".into());
    }
    if automatic_check.is_some_and(|check| check["tree"] != tree) {
        return Err("界面设计客观检查与当前候选树不同".into());
    }
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    project_pipeline::verify_acceptance(
        state,
        &checkpoint,
        report,
        &tree,
        automatic_check.is_some(),
    )?;
    let task = checkpoint.next_pending().ok_or("缺少被接收派单")?;
    let design_freeze = match plan_freeze::verify_delivery(directory, state, &checkpoint, task) {
        Ok(freeze) => freeze,
        Err(error) => return Ok(Publication::FrozenEvidenceBlocked(format!("无法核对已审核详设：{error}"))),
    };
    let requirement_numbers = design_freeze.as_ref().and_then(|freeze| {
        freeze["requirement_numbers"].as_array()
            .map(|numbers| numbers.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("、"))
            .or_else(|| freeze["number"].as_str().map(str::to_owned))
    });
    let mut publication_checks = None;
    if state.config.task_type == "code" {
        let verified = verify_objective_evidence(&checkpoint, &state.active_repository, &tree)
            .and_then(|()| project_pipeline::publication_checks(state, task)
                .map(|policy| project_pipeline::publication_check_evidence(policy, &checkpoint.receipts[crate::workflow_contract::GATE]))
                .transpose());
        match verified {
            Ok(checks) => publication_checks = checks,
            Err(reason) => {
                return defer_objective_evidence(directory, state, &mut checkpoint, report, &tree, &reason);
            }
        }
    }
    let controller_report_sha256 = if state.config.task_type == "code" {
        let gate = &checkpoint.receipts[crate::workflow_contract::GATE];
        let mut snapshot = serde_json::to_vec(gate).map_err(err)?;
        snapshot.push(b'\n');
        Some(crate::execution_evidence::digest(&snapshot))
    } else {
        None
    };
    let task = checkpoint.next_pending().ok_or("缺少被接收派单")?;
    let results = checkpoint
        .receipts
        .get(&task.id)
        .and_then(|row| row["execution_results"].as_array())
        .cloned()
        .unwrap_or_default();
    let mut latest = BTreeMap::new();
    for result in &results {
        if let Some(id) = result["check_id"].as_str() {
            latest.insert(id, result);
        }
    }
    let mut required = task
        .contract
        .get("check_ids")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    required.extend(
        task.contract
            .get("publication_check_ids")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .cloned(),
    );
    if task.contract.get("delivery_scope").and_then(Value::as_str) == Some("requirement") {
        required.extend(state.config.checks.keys().map(|id| json!(id)));
    }
    let complete = required.iter().all(|value| {
        value
            .as_str()
            .and_then(|id| latest.get(id))
            .is_some_and(|row| row["status"] == "passed" && row["exit_code"] == 0)
    });
    let intact = required.iter().all(|id| {
        let Some(id) = id.as_str() else {
            return false;
        };
        let Some(result) = latest.get(id) else {
            return false;
        };
        state
            .execution_receipts
            .iter()
            .rev()
            .find(|receipt| {
                receipt.check_id == id && receipt.repository_id == state.active_repository
            })
            .is_some_and(|receipt| {
                receipt.source_tree == tree
                    && receipt.original == **result
                    && !receipt.artifacts.is_empty()
                    && receipt.has_all_artifact_references()
                    && receipt.artifacts.iter().all(|(path, hash)| {
                        crate::execution_evidence::file_hash(Path::new(path))
                            .ok()
                            .as_ref()
                            == Some(hash)
                    })
            })
    });
    let paths_intact = acceptance::evidence_paths(&state.config, &task.contract)
        .iter()
        .all(|path| {
            let path = state.workspace.join(path);
            path.is_file()
                && path
                    .canonicalize()
                    .ok()
                    .zip(state.workspace.canonicalize().ok())
                    .is_some_and(|(path, workspace)| path.starts_with(workspace))
                && state.execution_receipts.iter().any(|receipt| {
                    receipt.repository_id == state.active_repository
                        && receipt.source_tree == tree
                        && receipt.original["status"] == "passed"
                        && receipt.original["exit_code"] == 0
                        && results.contains(&receipt.original)
                        && receipt.artifacts.iter().any(|(saved, hash)| {
                            Path::new(saved) == path
                                && crate::execution_evidence::file_hash(&path).ok().as_ref()
                                    == Some(hash)
                        })
                })
        });
    let intact = intact && paths_intact;
    if (state.config.auto_merge || acceptance::custom(&state.config)) && !(complete && intact) {
        let mut checkpoint = checkpoint;
        let previous = check_gate(state, &checkpoint).filter(|row| row["current_tree"] == tree);
        let attempts = previous
            .and_then(|row| row["attempts"].as_u64())
            .unwrap_or(0)
            + 1;
        let original_review = previous
            .map(|row| row["review"].clone())
            .unwrap_or_else(|| report.clone());
        let repair = attempts == 1;
        checkpoint.receipts.insert(PUBLICATION_CHECK_GATE.into(),json!({"status":"not_ready", "binding":state.binding, "repository":state.active_repository,
            "task_id":report["task_id"], "spec_version":crate::workflow_contract::version(&checkpoint),"required_checks":required,"execution_results":results,"current_tree":tree,"checks_complete":complete,"artifacts_intact":intact,"attempts":attempts,
            "repairing":repair, "review":original_review, "latest_review":report, "at":now()}));
        checkpoint.receipts.remove(INTEGRATION);
        if repair {
            checkpoint
                .receipts
                .entry("/worker/input-tree".into())
                .or_insert_with(|| json!(tree));
            checkpoint.phase = RunPhase::Execute;
            state.last_error = "交付缺少与当前候选匹配的原始检查证据，已交给 Worker 补证".into();
        } else {
            checkpoint.phase = RunPhase::Recover;
            state.failed_stage = Some(RunPhase::Review);
            state.last_error =
                "Worker 补证后仍缺少与当前候选匹配的原始检查证据，需要重新规划检查和取证方式"
                    .into();
        }
        state.report_repairs = 0;
        state.invalid_report = None;
        state.invalid_report_phase = None;
        save_run(&state.checkpoint_directory, &checkpoint).map_err(err)?;
        state.pending = None;
        state.pending_phase = None;
        persist(directory, state)?;
        return Ok(Publication::Deferred);
    }
    let head = git(&state.workspace, &["rev-parse", "HEAD"])?;
    let mut commit = head.clone();
    let integration_parent = state.integration_parent.as_ref().filter(|parent| {
        !git(&state.workspace, &["merge-base", parent, &head]).is_ok_and(|base| base == **parent)
    });
    if git(&state.workspace, &["rev-parse", "HEAD^{tree}"])? != tree || integration_parent.is_some()
    {
        let summary = report["summary"].as_str().unwrap_or("交付已验收业务行为");
        let mut parents = vec!["-p", head.as_str()];
        if let Some(parent) = integration_parent {
            parents.extend(["-p", parent.as_str()]);
        }
        let mut args = vec!["-c", "commit.gpgSign=false", "commit-tree", tree.as_str()];
        args.extend(parents);
        let title = requirement_numbers.as_deref().map_or_else(
            || format!("交付原生任务 {}：{summary}", task.id),
            |number| format!("交付 {number}（{}）：{summary}", task.id),
        );
        let message = if state.config.managed_plan {
            let criteria = task.contract.get("criterion_ids").and_then(Value::as_array)
                .into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("、");
            format!("{title}\n\n验收通过：{criteria}\n实施尝试：{} 次",
                managed_limits::attempt_count(&checkpoint))
        } else if requirement_numbers.is_some() {
            title
        } else {
            format!("交付原生任务：{summary}")
        };
        args.extend(["-m", message.as_str()]);
        commit = git(&state.workspace, &args)?;
        git(&state.workspace, &["update-ref", "HEAD", &commit, &head])?;
        git(&state.workspace, &["reset", "--mixed", "HEAD"])?;
    }
    let mut merged = false;
    let mut integration_result = None;
    let hold_design_publication = state.config.task_type == "design" && automatic_check.is_some();
    let hold_preparation = state.config.task_type == "code" && crate::development_sequence::preparing(task);
    if !state.deferred_merge && !hold_preparation {
        let branch = match repositories::main_branch(state.source_root(), &state.source_branch) {
            Ok(branch) => branch,
            Err(reason) => return Ok(Publication::SourceBlocked(reason)),
        };
        state.source_branch = branch.clone();
        if let Some(repo) = state.repository_workspaces.get_mut(&state.active_repository) {
            repo.source_branch = branch;
        }
        state.config.auto_merge = true;
        persist(directory, state)?;
        if let Some(reason) = source_checkout_blocker(state.source_root(), &state.source_branch)? {
            if state.config.managed_plan {
                return Ok(Publication::SourceBlocked(reason.into()));
            }
            return Err(reason.into());
        }
        let source = git(state.source_root(), &["rev-parse", "HEAD"])?;
        let ancestor = crate::execution::background_command("git")
            .arg("-C")
            .arg(&state.workspace)
            .args(["merge-base", "--is-ancestor", &source, &commit])
            .status()
            .map_err(err)?;
        if !ancestor.success() {
            if ancestor.code() != Some(1) {
                return Err("无法核对原分支合并关系".into());
            }
            return prepare_merge(directory, state, &source, &commit);
        }
        if crate::workflow_contract::enabled(&checkpoint) {
            integration_result = Integration::current(&checkpoint, state)?
                .filter(|staged| {
                    staged.commit == commit
                        && staged.tree == tree
                        && (staged.source == source || staged.commit == source)
                        && staged.review == *report
                })
                .and_then(|staged| staged.result)
                .filter(|result| {
                    result["passed"] == true
                        && report_intact(result)
                        && result["artifact_hashes"].as_object().is_some_and(|hashes| {
                            hashes.iter().all(|(path, hash)| {
                                crate::execution_evidence::file_hash(Path::new(path))
                                    .is_ok_and(|current| *hash == current)
                            })
                        })
                        && project_pipeline::publication_checks(state, task)
                            .is_none_or(|policy| project_pipeline::publication_check_evidence(policy, result).is_ok())
                });
            if integration_result.is_none() {
                let staged = Integration {
                    binding: state.binding.clone(),
                    repository: state.active_repository.clone(),
                    task_id: task.id.clone(),
                    spec_version: crate::workflow_contract::version(&checkpoint).clone(),
                    source,
                    commit,
                    tree,
                    review: report.clone(),
                    result: None,
                };
                checkpoint
                    .receipts
                    .insert(INTEGRATION.into(), json!(staged));
                checkpoint.phase = RunPhase::Integrate;
                save_run(&state.checkpoint_directory, &checkpoint).map_err(err)?;
                return Ok(Publication::Deferred);
            }
        }
        if !hold_design_publication {
            if let source_publication::Outcome::Waiting(reason) = source_publication::publish(
                directory,
                state.source_root(),
                &state.source_branch,
                &source,
                &commit,
            )? {
                return Ok(Publication::SourceBlocked(reason.into()));
            }
            merged = true;
        }
    }
    if !hold_design_publication && !hold_preparation {
        directory_project::publish(directory, state)?;
    }
    let mut delivery = json!({"kind":"accepted","repository":state.active_repository,"source_root":state.source_root(),"task_id":report["task_id"],"commit":commit,"tree":tree,"merged":merged,"accepted_at":now(),"input_revision":state.binding.input_revision,"module_id":task.contract.get("module_id"),"criterion_ids":task.contract.get("criterion_ids"),"delivery_scope":task.contract.get("delivery_scope"),"evidence":report["evidence"],"checks":results,"available":complete && intact && !hold_preparation,"development_stage":task.contract.get("development_stage")});
    if let Some(check) = checkpoint.receipts.get(crate::workflow_contract::GATE).filter(|check| {
        check["passed"] == true && check["tree"] == tree && check["task_id"] == task.id
            && check["binding"] == json!(state.binding)
    }) {
        delivery["controller_check"] = json!({"tree":check["tree"],"spec_version":check["spec_version"],
            "report":check["report"],"artifact_hashes":check["artifact_hashes"],
            "checks":check["checks"].as_array().into_iter().flatten().map(|entry|json!({
                "id":entry["check_id"],"exit_code":entry["exit_code"],"passed":entry["passed"],
                "stdout":entry["stdout"],"stderr":entry["stderr"]})).collect::<Vec<_>>()});
        if let Some(sha256) = controller_report_sha256 {
            delivery["controller_check"]["report_sha256"] = json!(sha256);
        }
    }
    if let Some(freeze) = design_freeze {
        delivery["design_freeze"] = freeze;
    }
    if let Some(checks) = publication_checks {
        delivery["publication_checks"] = json!(checks);
    }
    if state.config.managed_plan {
        delivery["approval"] = plan_approval::delivery_receipt(&checkpoint, &report["task_id"]);
        delivery["conclusion"] = json!({"verdict":"passed","summary":report["summary"],
            "attempts":managed_limits::attempt_count(&checkpoint)});
        if automatic_check.is_some() {
            delivery["conclusion"]["reviewed_by"] = json!("automatic_check");
        }
    }
    if let Some(result) = integration_result {
        delivery["integration"] = result;
    }
    if let Some(links) = report.get("acceptance_evidence") {
        delivery["acceptance_evidence"] = links.clone();
    }
    if let Some(project) = state
        .directory_project
        .as_ref()
        .filter(|_| state.active_repository == "main")
    {
        delivery["directory_project"] = json!(project.path);
        delivery["merged"] = json!(false);
        delivery["written_to_directory"] = json!(!hold_design_publication && !hold_preparation);
    }
    history::record(directory, state, &checkpoint, report, automatic_check, &mut delivery,
    )?;
    state.deliveries.push(delivery);
    state.merge_verification = None;
    state.integration_parent = None;
    persist(directory, state)?;
    Ok(Publication::Published)
}

fn prepare_merge(
    directory: &Path,
    state: &mut WorkflowState,
    source: &str,
    candidate: &str,
) -> Result<Publication, String> {
    let output = crate::execution::background_command("git")
        .arg("-C")
        .arg(&state.workspace)
        .args(["merge-tree", "--write-tree", candidate, source])
        .output()
        .map_err(err)?;
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    let facts = json!({"source_head":source,"candidate_commit":candidate,"stdout":String::from_utf8_lossy(&output.stdout),"stderr":String::from_utf8_lossy(&output.stderr),"exit_code":output.status.code(),"at":now()});
    if output.status.success() {
        let tree = String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .ok_or("缺少合并树")?
            .to_owned();
        let commit = git(
            &state.workspace,
            &[
                "-c",
                "commit.gpgSign=false",
                "commit-tree",
                &tree,
                "-p",
                candidate,
                "-p",
                source,
                "-m",
                "合并原分支更新并等待独立补验",
            ],
        )?;
        state.merge_verification = Some(facts.clone());
        checkpoint.phase = RunPhase::Execute;
        state.binding.candidate_id = repositories::candidate_id(state, &tree);
        checkpoint.binding = state.binding.clone();
        checkpoint
            .receipts
            .insert("/publication/merge".into(), facts);
        checkpoint.receipts.remove("/worker/input-tree");
        state.checkpoint_directory = directory
            .join("merges")
            .join(format!("{source}-{tree}-{}", state.calls));
        state.pending = None;
        state.pending_phase = None;
        // Journal the intended checkout before changing it, so a crash cannot strand
        // the saved review on a different source tree.
        save_json(
            &directory.join("merge-transaction.json"),
            &json!({"workflow":state,"checkpoint":checkpoint,"before":candidate,"commit":commit}),
        )
        .map_err(err)?;
        recover_merge(directory)?;
        *state = read(directory)?;
        Ok(Publication::Deferred)
    } else if output.status.code() == Some(1) {
        save_json(
            &directory.join("conflict-transaction.json"),
            &json!({"workflow":state,"source":source,"candidate":candidate,"facts":facts}),
        )
        .map_err(err)?;
        recover_conflict(directory)?;
        *state = read(directory)?;
        Ok(Publication::Deferred)
    } else {
        Err(format!(
            "无法生成合并候选：{}",
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

pub(super) fn recover_merge(directory: &Path) -> Result<(), String> {
    let path = directory.join("merge-transaction.json");
    if !path.is_file() {
        return Ok(());
    }
    let transaction: Value = serde_json::from_slice(&fs::read(&path).map_err(err)?).map_err(err)?;
    let mut state: WorkflowState =
        serde_json::from_value(transaction["workflow"].clone()).map_err(err)?;
    let checkpoint: RunCheckpoint =
        serde_json::from_value(transaction["checkpoint"].clone()).map_err(err)?;
    let before = transaction["before"].as_str().ok_or("合并事务缺少原提交")?;
    let commit = transaction["commit"]
        .as_str()
        .ok_or("合并事务缺少目标提交")?;
    let head = git(&state.workspace, &["rev-parse", "HEAD"])?;
    let actual = candidate_tree(&state.workspace, &directory.join("merge-recovery-index"))?;
    let expected = git(&state.workspace, &["rev-parse", "HEAD^{tree}"])?;
    if (head != before && head != commit) || actual != expected {
        return Err("合并恢复发现工作副本被修改，已保留现场".into());
    }
    // Only this managed checkout is reset; the original project is untouched.
    git(&state.workspace, &["reset", "--hard", commit])?;
    fs::create_dir_all(&state.checkpoint_directory).map_err(err)?;
    if state.checkpoint_directory.join("state.json").exists() {
        open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    } else {
        create_run(&state.checkpoint_directory, &checkpoint).map_err(err)?;
    }
    persist(directory, &mut state)?;
    fs::remove_file(path).map_err(err)
}

pub(super) fn recover_conflict(directory: &Path) -> Result<(), String> {
    let path = directory.join("conflict-transaction.json");
    if !path.is_file() {
        return Ok(());
    }
    let mut transaction: Value =
        serde_json::from_slice(&fs::read(&path).map_err(err)?).map_err(err)?;
    let mut state: WorkflowState =
        serde_json::from_value(transaction["workflow"].clone()).map_err(err)?;
    let source = transaction["source"]
        .as_str()
        .ok_or("冲突事务缺少原分支版本")?
        .to_owned();
    let candidate = transaction["candidate"]
        .as_str()
        .ok_or("冲突事务缺少候选版本")?
        .to_owned();
    if git(&state.workspace, &["rev-parse", "HEAD"])? != candidate {
        return Err("冲突恢复发现任务分支已被修改，已保留现场".into());
    }
    if transaction["conflict_tree"].is_null() {
        let merging = git(
            &state.workspace,
            &["rev-parse", "-q", "--verify", "MERGE_HEAD"],
        )
        .ok();
        let output = if let Some(merging) = merging {
            if merging != source {
                return Err("任务工作副本存在另一项未完成合并，已保留现场".into());
            }
            None
        } else {
            let tree =
                candidate_tree(&state.workspace, &directory.join("conflict-recovery-index"))?;
            if tree != git(&state.workspace, &["rev-parse", "HEAD^{tree}"])? {
                return Err("冲突恢复发现新的未提交修改，已保留现场".into());
            }
            Some(
                crate::execution::background_command("git")
                    .arg("-C")
                    .arg(&state.workspace)
                    .args([
                        "-c",
                        "commit.gpgSign=false",
                        "merge",
                        "--no-commit",
                        "--no-ff",
                        &source,
                    ])
                    .output()
                    .map_err(err)?,
            )
        };
        let conflicts = git(
            &state.workspace,
            &["diff", "--name-only", "--diff-filter=U"],
        )?;
        if conflicts.is_empty() {
            return Err(format!(
                "合并未产生可交接的冲突文件，已保留现场：{}",
                output
                    .as_ref()
                    .map(|out| String::from_utf8_lossy(&out.stderr).into_owned())
                    .unwrap_or_default()
            ));
        }
        transaction["conflicts"] = json!(conflicts);
        transaction["resumed_merge"] = json!(output.is_none());
        if let Some(output) = output {
            transaction["stdout"] = json!(String::from_utf8_lossy(&output.stdout));
            transaction["stderr"] = json!(String::from_utf8_lossy(&output.stderr));
        }
        transaction["conflict_tree"] = json!(candidate_tree(
            &state.workspace,
            &directory.join("conflict-recovery-index")
        )?);
        save_json(&path, &transaction).map_err(err)?;
    }
    let tree = transaction["conflict_tree"]
        .as_str()
        .ok_or("冲突事务缺少现场树")?
        .to_owned();
    if candidate_tree(&state.workspace, &directory.join("conflict-recovery-index"))? != tree {
        return Err("冲突现场在恢复前发生变化，保留修改等待核对".into());
    }
    // Clear merge state while retaining conflict markers for the next authorized Worker.
    git(&state.workspace, &["reset", "--mixed", "HEAD"])?;
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    state.integration_parent = Some(source.clone());
    state.merge_verification = None;
    state.binding.candidate_id = repositories::candidate_id(&state, &tree);
    checkpoint.binding = state.binding.clone();
    checkpoint.phase = RunPhase::Plan;
    checkpoint.receipts.insert("/publication/failure".into(),json!({"git":transaction["facts"],"conflicts":transaction["conflicts"],"stdout":transaction["stdout"],"stderr":transaction["stderr"],"resumed_merge":transaction["resumed_merge"]}));
    checkpoint.receipts.remove("/planning/proposal");
    checkpoint.receipts.remove("/worker/input-tree");
    state.checkpoint_directory = directory
        .join("merges")
        .join(format!("{source}-{tree}-{}", state.calls));
    state.pending = None;
    state.pending_phase = None;
    fs::create_dir_all(&state.checkpoint_directory).map_err(err)?;
    if state.checkpoint_directory.join("state.json").exists() {
        open_run(&state.checkpoint_directory, &state.binding).map_err(err)?;
    } else {
        create_run(&state.checkpoint_directory, &checkpoint).map_err(err)?;
    }
    persist(directory, &mut state)?;
    fs::remove_file(path).map_err(err)
}

#[cfg(test)]
mod objective_tests {
    use super::*;
    use crate::run_checkpoint::{RunBudget, RunTask};

    #[test]
    fn final_evidence_recognizes_legacy_deliveries_and_rejects_changed_accepted_artifacts() {
        let root = std::env::temp_dir().join(format!("am-final-pub-{}-{}", std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        assert!(verify_final_evidence(&json!({})).is_ok());
        let report = root.join("verify.json");
        let log = root.join("verify.log");
        let integration = root.join("integration.json");
        fs::write(&report, "verified report").unwrap();
        fs::write(&log, "verified output").unwrap();
        let report_hash = crate::execution_evidence::file_hash(&report).unwrap();
        let log_hash = crate::execution_evidence::file_hash(&log).unwrap();
        let integration_report = json!({"report":integration,"artifact_hashes":{}});
        save_json(&integration, &integration_report).unwrap();
        let mut delivery = json!({"controller_check":{"report":report,"report_sha256":report_hash,
            "artifact_hashes":{(log.to_str().unwrap()):log_hash}}, "integration":integration_report});
        assert!(verify_final_evidence(&delivery).is_ok());
        fs::write(&integration, "changed integration report").unwrap();
        assert!(verify_final_evidence(&delivery).unwrap_err().contains("合入回归原报告"));
        delivery.as_object_mut().unwrap().remove("integration");
        fs::remove_file(&log).unwrap();
        assert!(verify_final_evidence(&delivery).unwrap_err().contains("检查产物缺失"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn publication_rechecks_objective_result_identity_and_individual_verdicts() {
        let root = std::env::temp_dir().join(format!("am-objective-pub-{}-{}", std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        let report = root.join("result.json");
        let mut state = RunCheckpoint {
            binding: RunBinding { run_id: "run".into(), input_revision: "input".into(), candidate_id: "candidate".into() },
            phase: RunPhase::Review,
            tasks: vec![RunTask { id: "BUILD".into(), depends_on: vec![], contract: Default::default() }],
            accepted: vec![],
            budget: RunBudget { authorized: Default::default(), used: Default::default() },
            receipts: BTreeMap::new(),
        };
        let key = crate::workflow_contract::GATE;
        let mut result = json!({"binding":state.binding,"task_id":"BUILD","spec_version":null,"tree":"tree",
            "repository":"main","passed":true,"report":report,"checks":[{"check_id":"git-diff-check","passed":true}],
            "artifact_hashes":{}});
        save_json(&report, &result).unwrap();
        state.receipts.insert(key.into(), result.clone());
        verify_objective_evidence(&state, "main", "tree").unwrap();
        assert!(verify_objective_evidence(&state, "different", "tree").unwrap_err().contains("不属于当前"));
        result["checks"][0]["passed"] = json!(false);
        save_json(&report, &result).unwrap();
        state.receipts.insert(key.into(), result);
        assert!(verify_objective_evidence(&state, "main", "tree").unwrap_err().contains("缺项或失败"));
        fs::remove_dir_all(root).unwrap();
    }
}
