//! Explicit service activation after independent promotion, retaining rollback ownership outside the service.
use crate::{
    agent_workflow::{git, AgentTask, WorkflowState},
    native_service_upgrade::{self, ServiceUpgrade},
    storage::save_json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Activation {
    guardian_dir: PathBuf,
    destination: PathBuf,
    artifact: PathBuf,
    #[serde(default = "main_repository")]
    repository: String,
    health_address: std::net::SocketAddr,
    timeout_seconds: u64,
}
fn main_repository() -> String {
    "main".into()
}
impl Activation {
    pub(super) fn validate(&self, agent: &AgentTask) -> Result<(), String> {
        if self.artifact.as_os_str().is_empty()
            || self.artifact.is_absolute()
            || self
                .artifact
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
            || !crate::evolution_verification::repositories(agent).contains_key(&self.repository)
        {
            return Err("自动激活须指定已登记仓库内的相对产物路径，不能包含 ..".into());
        }
        ServiceUpgrade {
            guardian_dir: self.guardian_dir.clone(),
            source: self.destination.clone(),
            destination: self.destination.clone(),
            health_address: self.health_address,
            timeout_seconds: self.timeout_seconds,
        }
        .validate()
    }
    pub(super) fn preflight(&self, run: &Path, workflow: &WorkflowState) -> Result<(), String> {
        let source = workflow
            .repository(&self.repository)?
            .workspace
            .join(&self.artifact);
        crate::native_activation::preflight(
            run,
            &json!({"source":source,"destination":self.destination}),
        )?;
        Ok(())
    }
    pub(super) fn finish(
        &self,
        journal: &Path,
        run: &Path,
        state: &mut Value,
        workflow: &WorkflowState,
        verification: &crate::evolution_verification::Verification,
        agent: &AgentTask,
    ) -> Result<bool, String> {
        let heads = crate::evolution_promotion::accepted_heads(workflow, state)?;
        let bases = crate::evolution_promotion::baselines(state)?;
        let promotion = &state["current"]["promotion"]["repositories"];
        if promotion
            .as_object()
            .is_none_or(|rows| rows.len() != heads.as_object().unwrap().len())
            || heads.as_object().unwrap().iter().any(|(name, head)| {
                promotion[name]["candidate"] != *head
                    || promotion[name]["base"] != bases[name]
                    || promotion[name]["status"] != "merged"
            })
        {
            return Err("服务激活的合并记录与已接收仓库版本不一致，保留现场".into());
        }
        let repo = workflow.repository(&self.repository)?;
        let config = ServiceUpgrade {
            guardian_dir: self.guardian_dir.clone(),
            source: repo.workspace.join(&self.artifact),
            destination: self.destination.clone(),
            health_address: self.health_address,
            timeout_seconds: self.timeout_seconds,
        };
        let elapsed = state["elapsed_seconds"].as_f64().unwrap_or(0.0)
            + state["verification_seconds"].as_f64().unwrap_or(0.0);
        let remaining =
            Duration::from_secs_f64((agent.max_runtime_seconds as f64 - elapsed).max(0.0));
        if remaining.is_zero() {
            return wait(
                journal,
                state,
                "累计时间已耗尽，已保留合并成果；追加预算后继续服务激活",
            );
        }
        let directory = journal
            .parent()
            .and_then(Path::parent)
            .ok_or("演进目录无效")?;
        let control = directory
            .join("native-control")
            .join(format!("{}.json", workflow.binding.run_id));
        let stop = || {
            !matches!(
                crate::control::read_control(&control),
                Ok(None | Some(crate::control::ControlAction::Continue))
            )
        };
        if stop() {
            return wait(journal, state, "收到暂停或停止请求，服务尚未替换");
        }
        let previous_seconds = state["verification_seconds"].as_f64().unwrap_or(0.0);
        let clock = Instant::now();
        let result = (|| {
            let mut record = if let Some(id) = state["current"]["activation"]["id"].as_str() {
                config.result(id)?
            } else {
                let record = config.submit(run)?;
                state["current"]["activation"] = record.clone();
                save_json(journal, state).map_err(|e| e.to_string())?;
                record
            };
            while !native_service_upgrade::terminal(&record)
                && !stop()
                && clock.elapsed() < remaining
            {
                let slice = remaining
                    .saturating_sub(clock.elapsed())
                    .min(Duration::from_secs(1));
                record = native_service_upgrade::wait(&config, record, stop, slice)?;
                state["current"]["activation"] = record.clone();
                state["verification_seconds"] =
                    json!(previous_seconds + clock.elapsed().as_secs_f64());
                save_json(journal, state).map_err(|e| e.to_string())?;
            }
            Ok::<_, String>(record)
        })();
        state["verification_seconds"] = json!(previous_seconds + clock.elapsed().as_secs_f64());
        let record = match result {
            Ok(record) => record,
            Err(error) => return wait(journal, state, &format!("服务激活尚未完成：{error}")),
        };
        state["current"]["activation"] = record.clone();
        save_json(journal, state).map_err(|e| e.to_string())?;
        match record["phase"].as_str() {
            Some("ready") => {
                native_service_upgrade::verify_installed(&record, &self.destination)?;
                // Reuse only intact independent receipts; an interrupted controller must not accept corrupt evidence.
                if !verification.check(agent, journal, state, "candidate", &heads)? {
                    return wait(
                        journal,
                        state,
                        "服务已启动，但独立回归回执需补验；保留已接收候选和原升级请求",
                    );
                }
                for (name, root) in crate::evolution_verification::repositories(&workflow.config) {
                    if git(&root, &["rev-parse", "HEAD"])?
                        != state["current"]["promotion"]["repositories"][&name]["candidate"]
                            .as_str()
                            .ok_or("激活缺少合并版本")?
                        || !git(&root, &["status", "--porcelain"])?.is_empty()
                        || git(&root, &["symbolic-ref", "--short", "HEAD"])?
                            != workflow.repository(&name)?.source_branch
                    {
                        return wait(journal,state,"服务已启动，但原分支或工作区在激活期间发生变化；已保留现场，尚未确认升级完成");
                    }
                }
                Ok(true)
            }
            Some("rolled_back" | "stopped") => {
                rollback(journal, state, workflow)?;
                state["status"] = json!("rolled_back");
                state["reason"] =
                    json!("新服务未启用，已保留原始失败并用新提交恢复基线源码；未重写 Git 历史");
                save_json(journal, state).map_err(|e| e.to_string())?;
                Ok(false)
            }
            Some("recovery_failed") => wait(
                journal,
                state,
                "旧程序已尝试恢复，但健康核验仍失败；请核对升级回执，未再次替换程序或调用模型",
            ),
            _ => wait(
                journal,
                state,
                "服务升级仍由原 Guardian 处理；恢复后读取原请求结果，不重复派发",
            ),
        }
    }
}
fn wait(journal: &Path, state: &mut Value, reason: &str) -> Result<bool, String> {
    state["status"] = json!("waiting");
    state["reason"] = json!(reason);
    save_json(journal, state).map_err(|e| e.to_string())?;
    Ok(false)
}
/// Restore each baseline tree as a child of the promoted candidate, never reset/rebase source history.
fn rollback(journal: &Path, state: &mut Value, workflow: &WorkflowState) -> Result<(), String> {
    let roots = crate::evolution_verification::repositories(&workflow.config);
    let bases = crate::evolution_promotion::baselines(state)?;
    // Check every repository before touching any; a concurrent user change blocks automatic rollback.
    for (name, root) in &roots {
        let repo = workflow.repository(name)?;
        let row = &state["current"]["promotion"]["repositories"][name];
        let candidate = row["candidate"].as_str().ok_or("源码回退缺少候选版本")?;
        let head = git(root, &["rev-parse", "HEAD"])?;
        if git(root, &["symbolic-ref", "--short", "HEAD"])? != repo.source_branch
            || !git(root, &["status", "--porcelain"])?.is_empty()
            || head != candidate
                && Some(head.as_str())
                    != state["current"]["source_rollback"][name]["commit"].as_str()
        {
            return Err(format!(
                "仓库 {name} 在启用失败后有用户修改，自动回退已保留现场"
            ));
        }
        if let Some(commit) = state["current"]["source_rollback"][name]["commit"].as_str() {
            validate_rollback(
                root,
                commit,
                candidate,
                bases[name].as_str().ok_or("源码回退缺少基线")?,
            )?;
        }
    }
    if state["current"]["source_rollback"].is_null() {
        state["current"]["source_rollback"] = json!({});
    }
    for (name, root) in &roots {
        let base = bases[name].as_str().ok_or("源码回退缺少基线")?;
        let candidate = state["current"]["promotion"]["repositories"][name]["candidate"]
            .as_str()
            .ok_or("源码回退缺少候选")?
            .to_owned();
        let tree = git(root, &["rev-parse", &format!("{base}^{{tree}}")])?;
        let commit =
            if let Some(commit) = state["current"]["source_rollback"][name]["commit"].as_str() {
                commit.to_owned()
            } else if git(root, &["rev-parse", &format!("{candidate}^{{tree}}")])? == tree {
                candidate.clone()
            } else {
                git(
                    root,
                    &[
                        "-c",
                        "user.name=auto-monitor",
                        "-c",
                        "user.email=auto-monitor@localhost",
                        "commit-tree",
                        &tree,
                        "-p",
                        &candidate,
                        "-m",
                        "恢复服务升级前的源码",
                    ],
                )?
            };
        validate_rollback(root, &commit, &candidate, base)?;
        state["current"]["source_rollback"][name] =
            json!({"base":base,"candidate":candidate,"commit":commit,"status":"prepared"});
        save_json(journal, state).map_err(|e| e.to_string())?;
        // Recheck immediately before fast-forward; keep any concurrent user changes.
        let head = git(root, &["rev-parse", "HEAD"])?;
        if !git(root, &["status", "--porcelain"])?.is_empty()
            || git(root, &["symbolic-ref", "--short", "HEAD"])?
                != workflow.repository(name)?.source_branch
            || head != candidate && head != commit
        {
            return Err(format!("仓库 {name} 在源码回退前发生变化，已保留现场"));
        }
        if head != commit {
            git(root, &["merge", "--ff-only", &commit])?;
        }
        state["current"]["source_rollback"][name]["status"] = json!("restored");
        save_json(journal, state).map_err(|e| e.to_string())?;
    }
    Ok(())
}
fn validate_rollback(root: &Path, commit: &str, candidate: &str, base: &str) -> Result<(), String> {
    if git(root, &["rev-parse", &format!("{commit}^{{tree}}")])?
        != git(root, &["rev-parse", &format!("{base}^{{tree}}")])?
        || commit != candidate
            && git(root, &["rev-list", "--parents", "-n", "1", commit])?
                != format!("{commit} {candidate}")
    {
        return Err("源码回退提交不匹配已保存的基线树与候选父提交".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn setup() -> (Fixture, PathBuf, Value, WorkflowState) {
        let root = std::env::temp_dir().join(format!(
            "evolution-rollback-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let main = root.join("main");
        let api = root.join("api");
        let mut bases = serde_json::Map::new();
        let mut rows = serde_json::Map::new();
        for (name, path, branch) in [("main", &main, "main"), ("api", &api, "master")] {
            fs::create_dir_all(path).unwrap();
            git(path, &["init", "-b", branch]).unwrap();
            git(path, &["config", "user.name", "源码回退测试"]).unwrap();
            git(path, &["config", "user.email", "test@localhost"]).unwrap();
            fs::write(path.join("app.txt"), "baseline").unwrap();
            git(path, &["add", "."]).unwrap();
            git(path, &["commit", "-m", "准备基线"]).unwrap();
            let base = git(path, &["rev-parse", "HEAD"]).unwrap();
            bases.insert(name.into(), json!(base));
        }
        let role = json!({"program":std::env::current_exe().unwrap(),"provider":"adapter","args":["--help","{context}","{report}"]});
        let agent=serde_json::from_value(json!({"requirement":"保留历史的多仓库源码回退","cwd":main,"repositories":{"api":api},"worker":role,"reviewer":role,"referee":role})).unwrap();
        let run = root.join("data/native-runs/rollback-test");
        crate::agent_workflow::initialize(&run, "rollback-test", agent).unwrap();
        let workflow = crate::agent_workflow::read(&run).unwrap();
        for (name, path) in [("main", &main), ("api", &api)] {
            fs::write(path.join("app.txt"), "candidate").unwrap();
            git(path, &["add", "."]).unwrap();
            git(path, &["commit", "-m", "合入候选"]).unwrap();
            rows.insert(name.into(),json!({"base":bases[name],"candidate":git(path,&["rev-parse","HEAD"]).unwrap(),"status":"merged"}));
        }
        let state = json!({"current":{"source_heads":bases,"promotion":{"status":"merged","repositories":rows}}});
        let journal = root.join("journal.json");
        (Fixture(root), journal, state, workflow)
    }
    #[test]
    fn multi_repository_rollback_retains_history_and_recovers_partial_merge() {
        let (root, journal, mut state, workflow) = setup();
        let main = root.0.join("main");
        let api = root.0.join("api");
        fs::write(main.join(".git/index.lock"), "blocked").unwrap();
        assert!(rollback(&journal, &mut state, &workflow).is_err());
        let api_head = git(&api, &["rev-parse", "HEAD"]).unwrap();
        assert_eq!(
            state["current"]["source_rollback"]["api"]["commit"],
            api_head
        );
        assert_eq!(fs::read_to_string(api.join("app.txt")).unwrap(), "baseline");
        assert_eq!(
            fs::read_to_string(main.join("app.txt")).unwrap(),
            "candidate"
        );
        // Simulate the Git merge completing before the controller saved its status.
        state["current"]["source_rollback"]["api"]["status"] = json!("prepared");
        fs::remove_file(main.join(".git/index.lock")).unwrap();
        rollback(&journal, &mut state, &workflow).unwrap();
        assert_eq!(git(&api, &["rev-parse", "HEAD"]).unwrap(), api_head);
        for (name, path) in [("main", &main), ("api", &api)] {
            let row = &state["current"]["source_rollback"][name];
            let commit = row["commit"].as_str().unwrap();
            let candidate = row["candidate"].as_str().unwrap();
            assert_eq!(
                git(path, &["rev-list", "--parents", "-n", "1", commit]).unwrap(),
                format!("{commit} {candidate}")
            );
            assert_eq!(row["status"], "restored");
        }
        let before = git(&main, &["rev-parse", "HEAD"]).unwrap();
        rollback(&journal, &mut state, &workflow).unwrap();
        assert_eq!(git(&main, &["rev-parse", "HEAD"]).unwrap(), before);
    }
    #[test]
    fn any_user_change_prevents_all_source_rollbacks() {
        let (root, journal, mut state, workflow) = setup();
        let main = root.0.join("main");
        let api = root.0.join("api");
        let before = git(&api, &["rev-parse", "HEAD"]).unwrap();
        fs::write(main.join("user.txt"), "user work").unwrap();
        assert!(rollback(&journal, &mut state, &workflow)
            .unwrap_err()
            .contains("用户修改"));
        assert_eq!(git(&api, &["rev-parse", "HEAD"]).unwrap(), before);
        assert!(state["current"]["source_rollback"].is_null());
        fs::remove_file(main.join("user.txt")).unwrap();
        git(&main, &["checkout", "-b", "user-branch"]).unwrap();
        assert!(rollback(&journal, &mut state, &workflow).is_err());
        assert_eq!(git(&api, &["rev-parse", "HEAD"]).unwrap(), before);
    }
}
