//! Frozen, explicitly authorized checks run outside the implementation worktree.
use crate::{
    agent_workflow::{git, AgentTask},
    execution::{run_with_limits, ExecutionRequest, ExecutionTimeouts},
    execution_evidence::{digest, file_hash},
    storage::save_json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Verification {
    checks: Vec<Check>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Check {
    id: String,
    #[serde(
        default = "main_repository",
        skip_serializing_if = "is_main_repository"
    )]
    repository: String,
    program: PathBuf,
    #[serde(default)]
    args: Vec<String>,
    timeout_seconds: u64,
}

impl Verification {
    pub(super) fn validate(&self, agent: &AgentTask) -> Result<(), String> {
        if !agent.auto_merge {
            return Err("独立演进验证须启用 auto_merge；所有候选在完整验证后才合并".into());
        }
        if self.checks.is_empty() || self.checks.len() > 32 {
            return Err("独立演进验证须配置 1–32 条完整回归命令".into());
        }
        let mut ids = BTreeSet::new();
        let sources = repositories(agent);
        let mut covered = BTreeSet::new();
        for check in &self.checks {
            if !sources.contains_key(&check.repository) {
                return Err(format!(
                    "独立演进检查引用了未登记仓库：{}",
                    check.repository
                ));
            }
            covered.insert(check.repository.as_str());
            if check.id.is_empty()
                || check.id.len() > 64
                || !check
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
                || !ids.insert(&check.id)
                || !check.program.is_absolute()
                || !check.program.is_file()
                || !(1..=3600).contains(&check.timeout_seconds)
                || check.args.iter().any(|v| v.contains('\0'))
            {
                return Err(
                    "演进检查须使用唯一字母数字编号、现有执行器绝对路径和 1–3600 秒超时".into(),
                );
            }
        }
        if sources.keys().any(|name| !covered.contains(name.as_str())) {
            return Err("每个登记仓库须至少配置一条独立演进检查，可通过 repository 指定".into());
        }
        Ok(())
    }

    /// Bind reusable receipts to the exact commands, tool binaries and environment.
    fn signature(&self, agent: &AgentTask) -> Result<String, String> {
        let mut executables = BTreeMap::new();
        let mut tools = Vec::new();
        for check in &self.checks {
            if !executables.contains_key(&check.program) {
                executables.insert(check.program.clone(), file_hash(&check.program)?);
            }
            tools.push(executables[&check.program].clone());
        }
        let tool_environment = [
            "HOME",
            "CARGO_HOME",
            "RUSTUP_HOME",
            "RUSTUP_TOOLCHAIN",
            "RUSTFLAGS",
            "CARGO_BUILD_TARGET",
            "CC",
            "CXX",
            "CFLAGS",
            "LDFLAGS",
            "LANG",
            "LC_ALL",
        ]
        .into_iter()
        .map(|name| {
            (
                name,
                std::env::var_os(name).map(|v| v.to_string_lossy().into_owned()),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
        Ok(digest(
            json!({"checks":self,"tools":tools,"environment":agent.build_environment,"repository_context":1,
            "limits":{"memory_mb":agent.memory_mb,"file_size_mb":agent.file_size_mb,"output_bytes":agent.max_output_bytes,"idle_timeout":agent.idle_timeout_seconds},
            "tool_environment":tool_environment,
            "path":std::env::var_os("PATH").map(|v|v.to_string_lossy().into_owned()),
            "os":std::env::consts::OS,"arch":std::env::consts::ARCH})
            .to_string()
            .as_bytes(),
        ))
    }

    pub(super) fn check(
        &self,
        agent: &AgentTask,
        journal: &Path,
        state: &mut Value,
        phase: &str,
        heads: &Value,
    ) -> Result<bool, String> {
        let clock = CheckClock {
            started: Instant::now(),
            previous: state["verification_seconds"].as_f64().unwrap_or(0.0),
        };
        let result = self.check_inner(agent, journal, state, phase, heads, &clock);
        state["verification_seconds"] = json!(clock.total());
        save_json(journal, state).map_err(error)?;
        result
    }

    fn check_inner(
        &self,
        agent: &AgentTask,
        journal: &Path,
        state: &mut Value,
        phase: &str,
        heads: &Value,
        clock: &CheckClock,
    ) -> Result<bool, String> {
        let commits: BTreeMap<String, String> =
            serde_json::from_value(heads.clone()).map_err(error)?;
        let sources = repositories(agent);
        if commits.keys().ne(sources.keys()) {
            return Err("独立演进验证的仓库版本清单不完整".into());
        }
        let commit = commits.get("main").ok_or("缺少主仓库版本")?;
        let signature = self.signature(agent)?;
        let receipt = &state["current"][phase];
        if receipt["commit"] == *commit
            && (receipt["source_heads"] == *heads
                || commits.len() == 1 && receipt["source_heads"].is_null())
            && receipt["signature"] == signature
            && receipt["passed"] == true
            && receipt["results"].as_array().is_some_and(|rows| {
                rows.len() == self.checks.len()
                    && rows.iter().zip(&self.checks).all(|(row, check)| {
                        row["id"] == check.id
                            && row["repository"].as_str().unwrap_or("main") == check.repository
                            && row["passed"] == true
                            && row["source_intact"] == true
                            && row["exit_code"] == 0
                            && ["stdout", "stderr"].iter().all(|key| {
                                row[*key].as_str().is_some_and(|path| {
                                    file_hash(Path::new(path)).ok().as_deref()
                                        == row[format!("{key}_sha256")].as_str()
                                })
                            })
                    })
            })
        {
            return Ok(true);
        }
        let cycle = state["history"].as_array().ok_or("演进历史无效")?.len() + 1;
        let evidence_root = journal.with_extension("");
        let phase_root = evidence_root.join(cycle.to_string()).join(phase);
        fs::create_dir_all(&phase_root).map_err(error)?;
        let mut attempt = state["current"][phase]["attempt"].as_u64().unwrap_or(0);
        let evidence = loop {
            attempt = attempt.checked_add(1).ok_or("演进验证尝试编号溢出")?;
            let directory = phase_root.join(attempt.to_string());
            match fs::create_dir(&directory) {
                Ok(()) => break directory,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(error(err)),
            }
        };
        state["current"][phase] = json!({"commit":commit,"source_heads":heads,"signature":signature,"attempt":attempt,"passed":false,"results":[]});
        save_json(journal, state).map_err(error)?;
        let mut scratches = BTreeMap::new();
        let mut caches = BTreeMap::new();
        let mut leases = Vec::new();
        for (name, commit) in &commits {
            let source = &sources[name];
            let cache_key =
                digest(format!("evolution-verification:{}", journal.display()).as_bytes());
            let cache = crate::native_cache::directory(source, &cache_key[..24])?;
            leases.push(crate::native_cache::exclusive_lease(&cache)?);
            let cache_limit = if agent.max_shared_cache_mb > 0 {
                agent.max_storage_mb.min(agent.max_shared_cache_mb)
            } else {
                agent.max_storage_mb
            };
            crate::native_cache::prune(source, cache_limit * 1024 * 1024, false)?;
            let workspace = cache.join("checkout");
            if workspace.exists() {
                let common = git(
                    &workspace,
                    &["rev-parse", "--path-format=absolute", "--git-common-dir"],
                )?;
                if common
                    != git(
                        source,
                        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
                    )?
                {
                    return Err(format!("仓库 {name} 的演进验证目录不属于原仓库，保留现场"));
                }
                git(
                    source,
                    &["worktree", "remove", "--force", path(&workspace)?],
                )?;
            }
            git(
                source,
                &[
                    "worktree",
                    "add",
                    "--force",
                    "--detach",
                    path(&workspace)?,
                    commit,
                ],
            )?;
            scratches.insert(
                name.clone(),
                Scratch {
                    source,
                    workspace,
                    removed: false,
                },
            );
            fs::create_dir_all(cache.join("cargo")).map_err(error)?;
            caches.insert(name.clone(), cache);
        }
        let workspace_paths: BTreeMap<_, _> = scratches
            .iter()
            .map(|(name, scratch)| (name.clone(), scratch.workspace.clone()))
            .collect();
        let repository_environment = serde_json::to_string(&workspace_paths).map_err(error)?;
        let cache_paths: Vec<_> = caches.values().cloned().collect();
        let mut rows = Vec::new();
        let mut passed = true;
        for (index, check) in self.checks.iter().enumerate() {
            state["verification_seconds"] = json!(clock.total());
            let remaining = agent.max_runtime_seconds as f64
                - state["elapsed_seconds"].as_f64().unwrap_or(0.0)
                - state["verification_seconds"].as_f64().unwrap_or(0.0);
            let quota_error = std::cell::RefCell::new(None::<String>);
            let last_scan = std::cell::RefCell::new(None::<Instant>);
            let stopped = || {
                if last_scan
                    .borrow()
                    .is_none_or(|at| at.elapsed() >= Duration::from_secs(10))
                {
                    *last_scan.borrow_mut() = Some(Instant::now());
                    *quota_error.borrow_mut() = storage_limit(agent, &cache_paths, &evidence_root);
                }
                if quota_error.borrow().is_some() {
                    return true;
                }
                let Some(id) = state["current"]["task_id"].as_str() else {
                    return false;
                };
                let data = journal.parent().and_then(Path::parent).unwrap();
                !matches!(
                    crate::control::read_control(
                        data.join("native-control").join(format!("{id}.json"))
                    ),
                    Ok(None | Some(crate::control::ControlAction::Continue))
                )
            };
            if remaining <= 0.0 || stopped() {
                passed = false;
                state["reason"] = json!(quota_error.borrow().clone().unwrap_or_else(|| {
                    "独立演进验证遇到暂停、停止或累计时间上限；保留原候选，恢复后继续验证".into()
                }));
                break;
            }
            let scratch = &scratches[&check.repository];
            let cargo = caches[&check.repository].join("cargo");
            let request = ExecutionRequest {
                program: check.program.clone(),
                args: check.args.iter().map(Into::into).collect(),
                cwd: scratch.workspace.clone(),
                environment: agent
                    .build_environment
                    .iter()
                    .map(|(k, v)| (k.into(), v.into()))
                    .chain([
                        ("CARGO_TARGET_DIR".into(), cargo.as_os_str().to_owned()),
                        ("CARGO_INCREMENTAL".into(), "0".into()),
                        (
                            "AUTO_MONITOR_REPOSITORIES".into(),
                            repository_environment.clone().into(),
                        ),
                        (
                            "AUTO_MONITOR_REPOSITORY".into(),
                            check.repository.clone().into(),
                        ),
                    ])
                    .collect(),
            };
            let stdout = evidence.join(format!("{index}-{}.stdout", check.id));
            let stderr = evidence.join(format!("{index}-{}.stderr", check.id));
            let result = run_with_limits(
                &request,
                ExecutionTimeouts {
                    turn_timeout: Duration::from_secs_f64(
                        remaining.min(check.timeout_seconds as f64),
                    ),
                    idle_timeout: Duration::from_secs(agent.idle_timeout_seconds),
                }
                .with_stop_request(&stopped)
                .with_output_limit(agent.max_output_bytes)
                .with_process_limits(crate::process_resources::ProcessLimits {
                    memory_bytes: agent.memory_mb * 1024 * 1024,
                    file_bytes: agent.file_size_mb * 1024 * 1024,
                }),
                |_| {},
            );
            state["verification_seconds"] = json!(clock.total());
            let (exit_code, interruption, output, diagnostic) = match result {
                Ok(result) => (
                    result.status.code(),
                    result.interruption,
                    result.stdout,
                    result.stderr,
                ),
                Err(error) => (
                    None,
                    Some("spawn failed"),
                    Vec::new(),
                    error.to_string().into_bytes(),
                ),
            };
            fs::write(&stdout, output).map_err(error)?;
            fs::write(&stderr, diagnostic).map_err(error)?;
            let mut intact = true;
            for (name, scratch) in &scratches {
                intact &= git(&scratch.workspace, &["rev-parse", "HEAD"])? == commits[name]
                    && git(
                        &scratch.workspace,
                        &["status", "--porcelain", "--untracked-files=no"],
                    )?
                    .is_empty();
            }
            let resource_error = quota_error
                .borrow()
                .clone()
                .or_else(|| storage_limit(agent, &cache_paths, &evidence_root));
            let success = exit_code == Some(0)
                && interruption.is_none()
                && intact
                && resource_error.is_none();
            if let Some(reason) = &resource_error {
                state["reason"] = json!(reason);
            }
            rows.push(json!({"id":check.id,"repository":check.repository,"source_heads":heads,"exit_code":exit_code,"interruption":interruption,
                "resource_error":resource_error,
                "source_intact":intact,"stdout":stdout,"stderr":stderr,
                "stdout_sha256":file_hash(&stdout)?,"stderr_sha256":file_hash(&stderr)?,"passed":success}));
            state["current"][phase] = json!({"commit":commit,"source_heads":heads,"signature":signature,"attempt":attempt,"passed":false,"results":rows});
            save_json(&evidence.join("receipt.json"), &state["current"][phase]).map_err(error)?;
            save_json(journal, state).map_err(error)?;
            if !success {
                passed = false;
                break;
            }
        }
        passed = passed && self.signature(agent)? == signature;
        for scratch in scratches.values_mut() {
            scratch.remove()?;
        }
        state["current"][phase] = json!({"commit":commit,"source_heads":heads,"signature":signature,"attempt":attempt,"passed":passed,"results":rows});
        save_json(&evidence.join("receipt.json"), &state["current"][phase]).map_err(error)?;
        if !passed && state["reason"].is_null() {
            state["reason"] = json!(format!(
                "{phase} 独立回归未通过；原分支保持不变，修复环境后以原配置续接"
            ));
        }
        save_json(journal, state).map_err(error)?;
        Ok(passed)
    }
}

fn storage_limit(agent: &AgentTask, caches: &[PathBuf], evidence: &Path) -> Option<String> {
    let checks: [(Vec<PathBuf>, u64, &str); 2] = [
        (
            caches
                .iter()
                .cloned()
                .chain(std::iter::once(evidence.to_owned()))
                .collect(),
            agent.max_storage_mb,
            "独立验证缓存与证据",
        ),
        (
            repositories(agent)
                .values()
                .map(|root| root.join("target/auto-monitor-shared"))
                .collect(),
            agent.max_shared_cache_mb,
            "项目共享缓存",
        ),
    ];
    for (roots, limit, title) in checks {
        if limit == 0 {
            continue;
        }
        let snapshot = crate::native_quota::measure(&roots);
        if snapshot["complete"] != true {
            return Some(format!("{title}统计不完整，保留候选等待重试"));
        }
        if snapshot["bytes"]
            .as_u64()
            .is_none_or(|bytes| bytes >= limit * 1024 * 1024)
        {
            return Some(format!(
                "{title}达到 {limit} MB 上限，释放空间或追加预算后沿原候选继续"
            ));
        }
    }
    None
}

struct Scratch<'a> {
    source: &'a Path,
    workspace: PathBuf,
    removed: bool,
}
impl Scratch<'_> {
    fn remove(&mut self) -> Result<(), String> {
        git(
            self.source,
            &["worktree", "remove", "--force", path(&self.workspace)?],
        )?;
        self.removed = true;
        Ok(())
    }
}
impl Drop for Scratch<'_> {
    fn drop(&mut self) {
        if !self.removed {
            let _ = self.remove();
        }
    }
}
fn path(path: &Path) -> Result<&str, String> {
    path.to_str().ok_or("演进路径编码无效".into())
}
fn error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn main_repository() -> String {
    "main".into()
}
fn is_main_repository(value: &str) -> bool {
    value == "main"
}
pub(super) fn repositories(agent: &AgentTask) -> BTreeMap<String, PathBuf> {
    std::iter::once(("main".into(), agent.cwd.clone()))
        .chain(
            agent
                .repositories
                .iter()
                .map(|(name, root)| (name.clone(), root.clone())),
        )
        .collect()
}

struct CheckClock {
    started: Instant,
    previous: f64,
}
impl CheckClock {
    fn total(&self) -> f64 {
        self.previous + self.started.elapsed().as_secs_f64()
    }
}
