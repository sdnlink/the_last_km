// AM-CONTRACT MP-01: 最终清单按 Git 祖先关系更新当前验收版本的准备交付状态，保留原阶段回执。
// AM-CONTRACT SPS-01: 严格项目在审核前校验准备产物路径与冻结策略一致。
//! Repository selection is mechanical; Reviewer defines the assignment and dependencies.
use super::*;

pub(super) fn main_repository() -> String {
    "main".into()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RepositoryWorkspace {
    pub source_root: PathBuf,
    pub source_branch: String,
    pub task_branch: String,
    pub workspace: PathBuf,
}

#[derive(Default)]
pub(super) struct SetupGuard {
    created: Vec<(RepositoryWorkspace, String)>,
    complete: bool,
}
impl SetupGuard {
    pub(super) fn remember(&mut self, repo: RepositoryWorkspace) -> Result<(), String> {
        let baseline = git(&repo.workspace, &["rev-parse", "HEAD"])?;
        self.created.push((repo, baseline));
        Ok(())
    }
    pub(super) fn complete(&mut self) {
        self.complete = true;
    }
}
impl Drop for SetupGuard {
    fn drop(&mut self) {
        if self.complete {
            return;
        }
        for (repo, baseline) in self.created.iter().rev() {
            if git(&repo.workspace, &["rev-parse", "HEAD"]).ok().as_ref() != Some(baseline)
                || git(&repo.workspace, &["status", "--porcelain"])
                    .ok()
                    .is_none_or(|status| !status.is_empty())
            {
                continue;
            }
            if git(
                &repo.source_root,
                &["worktree", "remove", &repo.workspace.to_string_lossy()],
            )
            .is_ok()
            {
                let _ = git(&repo.source_root, &["branch", "-d", &repo.task_branch]);
            }
        }
    }
}

impl WorkflowState {
    pub fn source_root(&self) -> &Path {
        self.repository_workspaces
            .get(&self.active_repository)
            .map(|repo| repo.source_root.as_path())
            .unwrap_or(&self.config.cwd)
    }
    pub fn repository(&self, name: &str) -> Result<RepositoryWorkspace, String> {
        if let Some(repo) = self.repository_workspaces.get(name) {
            return Ok(repo.clone());
        }
        if name == "main" && self.repository_workspaces.is_empty() {
            return Ok(RepositoryWorkspace {
                source_root: self.config.cwd.clone(),
                source_branch: self.source_branch.clone(),
                task_branch: self.task_branch.clone(),
                workspace: self.workspace.clone(),
            });
        }
        Err(format!("派单指定了未登记仓库：{name}"))
    }
}

pub(super) fn validate(config: &AgentTask) -> Result<(), String> {
    if config.repositories.len() > 30 {
        return Err("附加仓库最多 30 个".into());
    }
    let mut roots = std::collections::BTreeSet::new();
    let mut names = std::collections::BTreeSet::from(["main".to_owned()]);
    roots.insert(config.cwd.canonicalize().map_err(err)?);
    for (name, root) in &config.repositories {
        if !names.insert(name.to_ascii_lowercase())
            || name.is_empty()
            || name.len() > 64
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        {
            return Err("附加仓库名称须为 1–64 个字母、数字、横线或下划线；main 为主仓库".into());
        }
        if !root.is_absolute() || !root.is_dir() || !root.join(".git").exists() {
            return Err(format!("仓库 {name} 须使用现有 Git 根目录的绝对路径"));
        }
        if !roots.insert(root.canonicalize().map_err(err)?) {
            return Err(format!("仓库 {name} 与另一仓库指向同一路径"));
        }
        let actual = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"])?)
            .canonicalize()
            .map_err(err)?;
        if actual != root.canonicalize().map_err(err)? {
            return Err(format!("仓库 {name} 未指向 Git 根目录"));
        }
        git(root, &["rev-parse", "--verify", "HEAD"])
            .map_err(|_| format!("仓库 {name} 尚无首次 Git 提交，请先准备该仓库的基线"))?;
        git(root, &["symbolic-ref", "--short", "HEAD"])
            .map_err(|_| format!("仓库 {name} 处于 detached HEAD，请先切换到交付分支"))?;
    }
    Ok(())
}

/// Keep the original branch, and use a clean main checkout for each delivery.
pub(super) fn main_branch(root: &Path, expected: &str) -> Result<String, String> {
    let current = git(root, &["symbolic-ref", "--short", "HEAD"])?;
    if current == "main" {
        return Ok(current);
    }
    if let Some(reason) = source_checkout_blocker(root, expected)? {
        return Err(reason.into());
    }
    if git(root, &["show-ref", "--verify", "refs/heads/main"]).is_ok() {
        git(root, &["switch", "main"])?;
    } else {
        git(root, &["switch", "-c", "main"])?;
    }
    Ok("main".into())
}

/// Resolve a removed legacy ref only when main contains the last accepted delivery.
/// Reading a task does not rewrite its reports or an unfinished publication intent.
pub(super) fn resolve_missing_source_branches(
    directory: &Path,
    state: &mut WorkflowState,
) -> Result<(), String> {
    if directory.join("source-publication.json").exists() {
        return Ok(());
    }
    let repos = if state.repository_workspaces.is_empty() {
        BTreeMap::from([("main".into(), state.repository("main")?)])
    } else {
        state.repository_workspaces.clone()
    };
    for (name, mut repo) in repos {
        if repo.source_branch == "main"
            || git(&repo.source_root, &["show-ref", "--verify", &format!("refs/heads/{}", repo.source_branch)]).is_ok()
        {
            continue;
        }
        let commit = state.deliveries.iter().rev().find(|row| {
            row["kind"] == "accepted" && row["repository"].as_str().unwrap_or("main") == name
        }).and_then(|row| row["commit"].as_str());
        let Some(commit) = commit else { continue };
        if git(&repo.source_root, &["symbolic-ref", "--short", "HEAD"])? != "main"
            || !git(&repo.source_root, &["merge-base", "--is-ancestor", commit, "refs/heads/main"]).is_ok()
        {
            continue;
        }
        repo.source_branch = "main".into();
        if name == state.active_repository {
            state.source_branch = repo.source_branch.clone();
        }
        state.repository_workspaces.insert(name, repo);
    }
    Ok(())
}

pub(super) fn initialize(
    directory: &Path,
    state: &mut WorkflowState,
    setup: &mut SetupGuard,
) -> Result<(), String> {
    state.repository_workspaces.insert(
        "main".into(),
        RepositoryWorkspace {
            source_root: state.config.cwd.clone(),
            source_branch: state.source_branch.clone(),
            task_branch: state.task_branch.clone(),
            workspace: state.workspace.clone(),
        },
    );
    for (name, root) in &state.config.repositories {
        let workspace = directory.join("repositories").join(name).join("checkout");
        fs::create_dir_all(workspace.parent().unwrap()).map_err(err)?;
        let source_branch = git(root, &["symbolic-ref", "--short", "HEAD"])?;
        git(root, &["rev-parse", "--verify", "HEAD"])
            .map_err(|_| format!("仓库 {name} 尚无首次 Git 提交，请先准备该仓库的基线"))?;
        let task_branch = format!("{}-{name}", state.task_branch);
        git(
            root,
            &[
                "worktree",
                "add",
                "-b",
                &task_branch,
                workspace.to_str().ok_or("附加工作副本路径无效")?,
            ],
        )?;
        let repo = RepositoryWorkspace {
            source_root: root.clone(),
            source_branch,
            task_branch,
            workspace,
        };
        setup.remember(repo.clone())?;
        state.repository_workspaces.insert(name.clone(), repo);
    }
    Ok(())
}

pub(super) fn validate_plan(state: &WorkflowState, report: &Value) -> Result<(), String> {
    for task in report["plan"].as_array().into_iter().flatten() {
        let name = task
            .get("repository")
            .map(|value| value.as_str().ok_or("repository 须为仓库名称"))
            .transpose()?
            .unwrap_or("main");
        state.repository(name)?;
        if let Some(policy) = state.project_policies.get(name).filter(|policy| {
            state.config.task_type == "code"
                && policy.requires_design_file_scope()
                && task["development_stage"].as_str().is_some_and(|stage| {
                    crate::development_sequence::PREPARATION.contains(&stage)
                })
        }) {
            let artifact = task["development_artifact"].as_str().unwrap_or_default();
            let mut protected = std::iter::once(project_pipeline::FILE)
                .chain(policy.protected_paths.iter().map(String::as_str))
                .chain(state.config.coverage_collectors.values()
                    .flat_map(crate::coverage_collection::Collector::test_files).map(String::as_str));
            let exempt = policy.coverage.as_ref().is_some_and(|coverage| {
                coverage.exempt_paths.iter().any(|path| project_pipeline::includes(artifact, path))
            });
            if !exempt || protected.any(|path| project_pipeline::includes(artifact, path)) {
                let id = task["id"].as_str().unwrap_or("未知派单");
                return Err(format!("准备派单 {id} 的产物 {name}/{artifact} 须位于项目覆盖率豁免范围，且不得修改保护路径或冻结测试"));
            }
        }
    }
    Ok(())
}

pub(super) fn prepare(
    directory: &Path,
    state: &mut WorkflowState,
    checkpoint: &RunCheckpoint,
) -> Result<(), String> {
    if state.repository_workspaces.is_empty() {
        state
            .repository_workspaces
            .insert("main".into(), state.repository("main")?);
        persist(directory, state)?;
    }
    let planning = matches!(
        checkpoint.phase,
        RunPhase::Plan | RunPhase::PlanAssignments | RunPhase::Coverage
    );
    if planning {
        for repo in state.repository_workspaces.values() {
            restore(repo)?;
        }
    }
    if !planning && checkpoint.phase != RunPhase::Execute {
        return Ok(());
    }
    let name = if planning {
        "main"
    } else {
        checkpoint
            .next_pending()
            .and_then(|task| task.contract.get("repository"))
            .and_then(Value::as_str)
            .unwrap_or("main")
    }
    .to_owned();
    let repo = state.repository(&name)?;
    restore(&repo)?;
    if state.active_repository != name || state.workspace != repo.workspace {
        state.active_repository = name;
        state.workspace = repo.workspace;
        state.source_branch = repo.source_branch;
        state.task_branch = repo.task_branch;
        persist(directory, state)?;
    }
    Ok(())
}
fn restore(repo: &RepositoryWorkspace) -> Result<(), String> {
    if !repo.workspace.exists() {
        git(
            &repo.source_root,
            &[
                "worktree",
                "add",
                repo.workspace.to_str().ok_or("工作副本路径无效")?,
                &repo.task_branch,
            ],
        )?;
    }
    if git(&repo.workspace, &["symbolic-ref", "--short", "HEAD"])? != repo.task_branch {
        return Err(format!(
            "工作副本分支与仓库登记不符：{}",
            repo.workspace.display()
        ));
    }
    Ok(())
}

pub(super) fn candidate_id(state: &WorkflowState, tree: &str) -> String {
    if state.active_repository == "main" {
        tree.into()
    } else {
        format!("{}:{tree}", state.active_repository)
    }
}

// AM-CONTRACT FDR-01: 只读核对当前输入版本的已接收交付证据。
pub(crate) fn verify_final_evidence(state: &WorkflowState) -> Result<(), String> {
    for row in state.deliveries.iter().filter(|row| {
        row["kind"] == "accepted" && row["input_revision"] == state.binding.input_revision
    }) {
        delivery::verify_final_evidence(row).map_err(|error| {
            format!("派单 {} 的交付证据无法核对，保留现场：{error}", row["task_id"])
        })?;
    }
    Ok(())
}

// AM-CONTRACT TRACE-02: 由已接收记录生成需求、冻结设计、原始检查与提交的追溯。
pub(super) fn complete(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
) -> Result<(), String> {
    if checkpoint
        .receipts
        .get("/contract/revalidation")
        .and_then(|row| row["pending"].as_object())
        .is_some_and(|pending| !pending.is_empty())
    {
        return Err("需求变更后仍有历史验收待复验，不能完成交付".into());
    }
    if checkpoint.tasks.is_empty()
        || checkpoint.accepted.len() != checkpoint.tasks.len()
        || checkpoint.accepted.iter().any(|id| {
            !state
                .deliveries
                .iter()
                .any(|row| row["kind"] == "accepted" && row["task_id"] == id.as_str())
        })
    {
        return Err("交付检查点缺少对应的已接收派单记录，保留现场等待核对".into());
    }
    let acceptance = acceptance::status(state, checkpoint);
    if acceptance::custom(&state.config)
        && ["modules", "requirements"].iter().any(|field| {
            acceptance[field]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["status"] != "accepted")
        })
    {
        return Err("模块或逐条需求缺少已接收的有效交付证据，保留现场等待复核".into());
    }
    let mut versions = Vec::new();
    let mut deliveries: Vec<_> = state.deliveries.iter()
        .filter(|row| row["kind"] == "accepted")
        .cloned()
        .collect();
    let prior_artifacts = crate::artifact_archive::read(directory)?;
    let repos = if state.repository_workspaces.is_empty() {
        BTreeMap::from([("main".into(), state.repository("main")?)])
    } else {
        state.repository_workspaces.clone()
    };
    for (name, repo) in repos {
        let commit = git(&repo.source_root, &["rev-parse", &repo.task_branch])?;
        let mut accepted: Vec<_> = deliveries.iter_mut()
            .filter(|row| row["repository"].as_str().unwrap_or("main") == name)
            .collect();
        if let Some(latest) = accepted.last().filter(|row| row["available"] == true) {
            for result in latest["checks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| row["status"] == "passed" && row["exit_code"] == 0)
            {
                if let Some(receipt) = state.execution_receipts.iter().rev().find(|receipt| {
                    receipt.repository_id == name
                        && receipt.source_tree == latest["tree"]
                        && receipt.original == *result
                }) {
                    if !receipt.has_all_artifact_references() {
                        return Err(format!(
                            "仓库 {name} 的已接收回执缺少声明的原始产物，保留现场等待补验"
                        ));
                    }
                    for (path, hash) in &receipt.artifacts {
                        if crate::execution_evidence::file_hash(Path::new(path))
                            .ok()
                            .as_ref()
                            != Some(hash)
                            && crate::artifact_archive::resolve(
                                directory,
                                &prior_artifacts,
                                Path::new(path),
                                hash,
                            )
                            .is_none()
                        {
                            return Err(format!(
                                "仓库 {name} 的验收产物在审查后发生变化或丢失，保留现场：{path}"
                            ));
                        }
                    }
                } else {
                    return Err(format!(
                        "仓库 {name} 缺少与已接收检查对应的原始回执，保留现场等待核对"
                    ));
                }
            }
        }
        if accepted
            .last()
            .is_some_and(|row| row["commit"].as_str() != Some(commit.as_str()))
        {
            return Err(format!(
                "仓库 {name} 的任务分支在审查后发生变化，保留现场等待复核"
            ));
        }
        let tree = git(
            &repo.source_root,
            &["rev-parse", &format!("{commit}^{{tree}}")],
        )?;
        let source_head = git(
            &repo.source_root,
            &["rev-parse", &format!("refs/heads/{}", repo.source_branch)],
        )?;
        let present_in_source = git(&repo.source_root, &["merge-base", &commit, &source_head])
            .is_ok_and(|base| base == commit);
        if state.config.auto_merge
            && !state.deferred_merge
            && !accepted.is_empty()
            && !present_in_source
        {
            return Err(format!(
                "仓库 {name} 的原分支不再包含已接收版本，保留现场等待核对"
            ));
        }
        if repo.workspace.exists()
            && candidate_tree(
                &repo.workspace,
                &directory.join(format!("final-{name}-index")),
            )? != tree
        {
            return Err(format!(
                "仓库 {name} 的工作副本在审查后发生变化，保留现场等待复核"
            ));
        }
        for row in &mut accepted {
            let preparation_commit = row["commit"].as_str().filter(|_| {
                state.config.task_type == "code"
                    && state.directory_project.is_none()
                    && row["input_revision"] == state.binding.input_revision
                    && row["development_stage"].as_str().is_some_and(|stage| {
                        crate::development_sequence::PREPARATION.contains(&stage)
                    })
            });
            if preparation_commit.is_some_and(|commit| {
                git(&repo.source_root, &["merge-base", commit, &source_head])
                    .is_ok_and(|base| base == commit)
            }) {
                row["available"] = json!(true);
                row["merged"] = json!(true);
            }
        }
        versions.push(json!({"repository":name,"source_root":repo.source_root,"source_branch":repo.source_branch,"source_head":source_head,"present_in_source":present_in_source,"task_branch":repo.task_branch,"commit":commit,"tree":tree,"deliveries":accepted}));
    }
    let workspaces: Vec<_> = state
        .repository_workspaces
        .values()
        .map(|repo| repo.workspace.clone())
        .chain(std::iter::once(state.workspace.clone()))
        .collect();
    let artifact_archive =
        crate::artifact_archive::preserve(directory, &state.execution_receipts, &workspaces)?;
    let freezes = checkpoint.receipts.iter().filter_map(|(key, value)| {
        key.strip_prefix(plan_freeze::FROZEN).filter(|suffix| suffix.starts_with('/')).map(|_| value)
    }).collect::<Vec<_>>();
    let trace = deliveries.iter().map(|delivery| {
        let repository = delivery["repository"].as_str().unwrap_or("main");
        let checks = state.execution_receipts.iter().filter(|receipt| {
            receipt.repository_id == repository && receipt.source_tree == delivery["tree"].as_str().unwrap_or("")
                && delivery["checks"].as_array().is_some_and(|checks| checks.contains(&receipt.original))
        }).map(|receipt| json!({"id":receipt.check_id,"artifacts":receipt.artifacts})).collect::<Vec<_>>();
        json!({"assignment":delivery["task_id"],"input_revision":delivery["input_revision"],
            "criteria":delivery["criterion_ids"],"design_freeze":delivery["design_freeze"],
            "repository":repository,"commit":delivery["commit"],"tree":delivery["tree"],
            "accepted_at":delivery["accepted_at"],"checks":checks,"controller_check":delivery["controller_check"],
            "acceptance_evidence":delivery["acceptance_evidence"],
            "publication_checks":delivery["publication_checks"],
            "available":delivery["available"]})
    }).collect::<Vec<_>>();
    let manifest = json!({"version":1,"binding":state.binding,"completed_at":now(),"accepted":checkpoint.accepted,"repositories":versions,"artifact_archive":artifact_archive,"available":deliveries.iter().all(|row|row["available"]==true),"merged":deliveries.iter().all(|row|row["merged"]==true),"publication":"per_assignment","acceptance":acceptance,"design_freezes":freezes,"traceability":trace});
    let history = directory.join("delivery-manifests");
    fs::create_dir_all(&history).map_err(err)?;
    save_json(
        &history.join(format!("{}.json", state.binding.input_revision)),
        &manifest,
    )
    .map_err(err)?;
    save_json(&directory.join("delivery-manifest.json"), &manifest).map_err(err)
}

pub(super) fn cleanup(directory: &Path, state: &WorkflowState) -> Result<Value, String> {
    let repos = if state.repository_workspaces.is_empty() {
        BTreeMap::from([("main".into(), state.repository("main")?)])
    } else {
        state.repository_workspaces.clone()
    };
    let mut rows = Vec::new();
    for (name, repo) in repos {
        if !repo.workspace.exists() {
            rows.push(json!({"repository":name,"removed":false,"already_removed":true}));
            continue;
        }
        let head = git(&repo.workspace, &["rev-parse", "HEAD"])?;
        if git(
            &repo.source_root,
            &["merge-base", &repo.source_branch, &head],
        )? != head
        {
            return Err(format!("仓库 {name} 的交付尚未合入原分支，保留工作副本"));
        }
        if !git(&repo.workspace, &["status", "--porcelain"])?.is_empty() {
            return Err(format!("仓库 {name} 的工作副本存在未提交文件，保留现场"));
        }
        git(
            &repo.source_root,
            &[
                "worktree",
                "remove",
                repo.workspace.to_str().ok_or("工作副本路径无效")?,
            ],
        )?;
        rows.push(json!({"repository":name,"removed":true,"head":head}));
    }
    let result = json!({"removed":rows.iter().any(|row|row["removed"]==true),"already_removed":rows.iter().all(|row|row["already_removed"]==true),"repositories":rows,"removed_at":now(),"evidence_retained":true});
    save_json(&directory.join("workspace-cleanup.json"), &result).map_err(err)?;
    Ok(result)
}
