//! Explicit permanent task deletion. The short-lived journal is removed on success; no archive is created.
use super::*;
use crate::{
    agent_workflow::{self, git},
    execution_evidence::digest,
};
use std::collections::BTreeSet;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Repository {
    source: PathBuf,
    workspace: PathBuf,
    branch: String,
    refs: Vec<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Deletion {
    version: u32,
    id: String,
    repositories: Vec<Repository>,
    paths: Vec<PathBuf>,
    attachments: Vec<PathBuf>,
    #[serde(default)]
    caches: Vec<PathBuf>,
    #[serde(default)]
    projects: Vec<PathBuf>,
}
fn safe(path: &Path) -> Result<(), String> {
    if path.ancestors().any(Path::is_symlink) {
        return Err(format!("任务清理路径包含符号链接：{}", path.display()));
    }
    Ok(())
}
fn remove(path: &Path) -> Result<(), String> {
    safe(path)?;
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_dir() => {
            #[cfg(target_os = "linux")]
            for line in fs::read_to_string("/proc/self/mountinfo")
                .map_err(message)?
                .lines()
            {
                if let Some(mount) = line.split_whitespace().nth(4) {
                    let mount = mount
                        .replace("\\040", " ")
                        .replace("\\011", "\t")
                        .replace("\\134", "\\");
                    if Path::new(&mount).starts_with(path) {
                        return Err(format!("任务清理目录中仍有挂载点，请卸载后重试：{mount}"));
                    }
                }
            }
            fs::remove_dir_all(path).map_err(message)
        }
        Ok(_) => fs::remove_file(path).map_err(message),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(message(e)),
    }
}

fn validate_workspace(source: &Path, workspace: &Path, task_branch: &str) -> Result<(), String> {
    safe(source)?;
    safe(workspace)?;
    if !workspace.exists() {
        return Ok(());
    }
    let common_dir = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    if git(workspace, &common_dir)? != git(source, &common_dir)? {
        return Err("任务副本属于其他仓库，清理已停止".into());
    }
    // A detached task checkout is still owned by this task. Do not require its
    // original branch (or the source branch, which may have been renamed) to exist.
    let head = git(workspace, &["rev-parse", "--symbolic-full-name", "HEAD"])?;
    if head != "HEAD" && head != format!("refs/heads/{task_branch}") {
        return Err("任务副本已切换到其他分支，清理已停止".into());
    }
    git(workspace, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    Ok(())
}

fn plan(directory: &Path, record: &Record) -> Result<Deletion, String> {
    let id = &record.task.id;
    validate_id(id)?;
    let run = directory.join("native-runs").join(id);
    let mut repositories = vec![];
    if run.join("workflow.json").exists() {
        let workflow = agent_workflow::read(&run)?;
        if workflow.binding.run_id != *id {
            return Err("任务工作副本编号不匹配，清理已停止".into());
        }
        let expected = format!(
            "auto-monitor/{}-{id}",
            &digest(run.to_string_lossy().as_bytes())[..16]
        );
        let names =
            std::iter::once("main".to_owned()).chain(workflow.config.repositories.keys().cloned());
        for name in names {
            let mut repo = workflow.repository(&name)?;
            repo.source_root =
                crate::paths::external_path(&repo.source_root.canonicalize().map_err(message)?);
            let workspace = if name == "main" {
                run.join("checkout")
            } else {
                run.join("repositories").join(&name).join("checkout")
            };
            let branch = if name == "main" {
                expected.clone()
            } else {
                format!("{expected}-{name}")
            };
            if repo.workspace != workspace
                || repo.task_branch != branch
                || !repo.source_root.is_absolute()
                || repo.source_branch == branch
            {
                return Err("任务工作副本或分支归属不匹配，清理已停止".into());
            }
            validate_workspace(&repo.source_root, &workspace, &branch)?;
            let key = digest(format!("{}\n{name}", run.display()).as_bytes());
            repositories.push(Repository {
                source: repo.source_root,
                workspace,
                branch,
                refs: vec![
                    format!("refs/auto-monitor-audit/{}", &key[..20]),
                    format!("refs/heads/auto-monitor-audit/{}", &key[..20]),
                ],
            });
        }
    } else if run.join("checkout/.git").exists() {
        return Err("任务工作副本缺少归属记录，清理已停止".into());
    }
    let mut paths = vec![];
    for parent in [
        "native-runs",
        "native-logs",
        "native-legacy",
        "native-previews",
        "native-browsers",
    ] {
        paths.push(directory.join(parent).join(id));
    }
    for extension in ["json", "resume"] {
        paths.push(
            directory
                .join("native-control")
                .join(format!("{id}.{extension}")),
        );
    }
    paths.push(directory.join("native-archive").join(format!("{id}.json")));
    paths.push(directory.join("native-tasks").join(format!("{id}.json")));
    for path in &paths {
        safe(path)?;
    }
    // Uploads are content addressed and may be shared. Delete only inputs exclusively referenced by this task.
    let mut attachments = BTreeSet::new();
    collect_values(
        &serde_json::to_value(record).map_err(message)?,
        directory,
        &mut attachments,
    );
    collect_files(&run, directory, &mut attachments)?;
    let mut others = BTreeSet::new();
    for parent in [
        "native-tasks",
        "native-archive",
        "native-runs",
        "native-legacy",
    ] {
        let root = directory.join(parent);
        if !root.exists() {
            continue;
        }
        for item in fs::read_dir(&root).map_err(message)? {
            let path = item.map_err(message)?.path();
            if path.file_stem().and_then(|s| s.to_str()) == Some(id.as_str()) {
                continue;
            }
            collect_files(&path, directory, &mut others)?;
        }
    }
    attachments.retain(|path| !others.contains(path));
    let cache_key = digest(
        directory
            .join("native-previews")
            .join(id)
            .to_string_lossy()
            .as_bytes(),
    );
    let projects: Vec<_> = if let Some(agent) = &record.agent {
        std::iter::once(agent.cwd.clone())
            .chain(agent.repositories.values().cloned())
            .collect()
    } else {
        record
            .commands
            .first()
            .map(|command| vec![command.cwd.clone()])
            .unwrap_or_default()
    };
    let projects: Vec<_> = projects
        .into_iter()
        .map(|project| {
            project
                .canonicalize()
                .map(|path| crate::paths::external_path(&path))
                .unwrap_or(project)
        })
        .collect();
    let caches = projects
        .iter()
        .map(|project| {
            project
                .join("target/auto-monitor-shared")
                .join(&cache_key[..24])
        })
        .collect();
    Ok(Deletion {
        version: 1,
        id: id.clone(),
        repositories,
        paths,
        attachments: attachments.into_iter().collect(),
        caches,
        projects,
    })
}
fn collect_values(value: &Value, directory: &Path, items: &mut BTreeSet<PathBuf>) {
    match value {
        Value::String(text) => {
            let path = Path::new(text);
            if path.parent() == Some(directory.join("attachments").as_path()) {
                items.insert(path.into());
            }
            // UI input receipts can carry the content identifier instead of its absolute resolved path.
            if let Some((hash, ext)) = text.split_once('.') {
                if hash.len() == 64
                    && hash.bytes().all(|c| c.is_ascii_hexdigit())
                    && !ext.is_empty()
                    && ext.bytes().all(|c| c.is_ascii_alphanumeric())
                {
                    let path = directory.join("attachments").join(text);
                    if path.is_file() {
                        items.insert(path);
                    }
                }
            }
        }
        Value::Object(values) => {
            for value in values.values() {
                collect_values(value, directory, items);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_values(value, directory, items);
            }
        }
        _ => {}
    }
}
fn collect_files(
    root: &Path,
    directory: &Path,
    items: &mut BTreeSet<PathBuf>,
) -> Result<(), String> {
    let mut pending = vec![root.to_path_buf()];
    let mut count = 0;
    while let Some(path) = pending.pop() {
        count += 1;
        if count > 100000 {
            return Err("任务附件引用扫描超过上限，清理尚未开始".into());
        }
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(message(e)),
        };
        if meta.is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if [
                "checkout",
                "artifacts",
                "git-audit-archives",
                "repositories",
            ]
            .iter()
            .any(|name| path.file_name().is_some_and(|v| v == *name))
            {
                continue;
            }
            for entry in fs::read_dir(path).map_err(message)? {
                pending.push(entry.map_err(message)?.path());
            }
        } else if path.extension().is_some_and(|ext| ext == "json") {
            if meta.len() > 16 * 1024 * 1024 {
                return Err("任务引用记录超过 16 MiB，清理尚未开始".into());
            }
            if let Ok(value) = serde_json::from_slice::<Value>(&fs::read(path).map_err(message)?) {
                collect_values(&value, directory, items);
            }
        }
    }
    Ok(())
}
fn execute(directory: &Path, job: &Deletion) -> Result<(), String> {
    if job.version != 1 {
        return Err("任务删除事务版本无效".into());
    }
    validate_id(&job.id)?;
    let run = directory.join("native-runs").join(&job.id);
    let expected = format!(
        "auto-monitor/{}-{}",
        &digest(run.to_string_lossy().as_bytes())[..16],
        job.id
    );
    for path in &job.paths {
        let relative = path
            .strip_prefix(directory)
            .map_err(|_| "删除路径不属于当前数据目录")?;
        if relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
            || relative.components().count() != 2
        {
            return Err("删除路径超出任务专属范围".into());
        }
        let parts = relative
            .iter()
            .map(|v| v.to_string_lossy())
            .collect::<Vec<_>>();
        if !([
            "native-runs",
            "native-logs",
            "native-legacy",
            "native-previews",
            "native-browsers",
        ]
        .contains(&parts[0].as_ref())
            && parts[1] == job.id
            || ["native-tasks", "native-archive"].contains(&parts[0].as_ref())
                && parts[1] == format!("{}.json", job.id)
            || parts[0] == "native-control"
                && [format!("{}.json", job.id), format!("{}.resume", job.id)]
                    .contains(&parts[1].to_string()))
        {
            return Err("删除事务目标与任务编号不一致".into());
        }
        safe(path)?;
    }
    for repo in &job.repositories {
        let name = if repo.workspace == run.join("checkout") {
            "main".into()
        } else {
            let relative = repo
                .workspace
                .strip_prefix(run.join("repositories"))
                .map_err(|_| "删除事务工作副本不属于该任务")?;
            let parts = relative.iter().collect::<Vec<_>>();
            if parts.len() != 2 || parts[1] != "checkout" {
                return Err("删除事务工作副本路径无效".into());
            }
            parts[0].to_string_lossy().into_owned()
        };
        let branch = if name == "main" {
            expected.clone()
        } else {
            format!("{expected}-{name}")
        };
        let key = digest(format!("{}\n{name}", run.display()).as_bytes());
        if !repo.source.is_absolute()
            || (repo.source.starts_with(&run)
                && !(name == "main" && repo.source == run.join("directory-source")))
            || repo.branch != branch
            || repo.refs
                != [
                    format!("refs/auto-monitor-audit/{}", &key[..20]),
                    format!("refs/heads/auto-monitor-audit/{}", &key[..20]),
                ]
        {
            return Err("删除事务的 Git 归属无效".into());
        }
        // Recheck ownership when replaying a deletion journal after interruption.
        validate_workspace(&repo.source, &repo.workspace, &repo.branch)?;
    }
    crate::native_supervision::delete_task_schedule(directory, &job.id)?;
    for cache in &job.caches {
        let key = digest(
            directory
                .join("native-previews")
                .join(&job.id)
                .to_string_lossy()
                .as_bytes(),
        );
        if cache.file_name().and_then(|v| v.to_str()) != Some(&key[..24])
            || cache
                .parent()
                .is_none_or(|p| !p.ends_with("target/auto-monitor-shared"))
            || !job
                .repositories
                .iter()
                .map(|repo| &repo.source)
                .chain(job.projects.iter())
                .any(|source| {
                    source.is_absolute()
                        && *cache == source.join("target/auto-monitor-shared").join(&key[..24])
                })
        {
            return Err("删除事务的预览缓存归属无效".into());
        }
        safe(cache)?;
        if cache.exists() {
            let lease = crate::native_cache::exclusive_lease(cache)?;
            remove(cache)?;
            let _ = lease.unlock();
            drop(lease);
            for ext in ["cache.json", "lease"] {
                remove(&cache.with_file_name(format!("{}.{}", &key[..24], ext)))?;
            }
        }
    }
    for repo in &job.repositories {
        safe(&repo.source)?;
        safe(&repo.workspace)?;
        if repo.workspace.exists() {
            git(
                &repo.source,
                &[
                    "worktree",
                    "remove",
                    "--force",
                    repo.workspace.to_str().ok_or("任务副本路径编码无效")?,
                ],
            )?;
        }
        // Git refuses a branch checked out in another worktree; never force that worktree to move.
        if git(
            &repo.source,
            &[
                "for-each-ref",
                "--format=%(refname)",
                &format!("refs/heads/{}", repo.branch),
            ],
        )?
        .lines()
        .any(|r| r == format!("refs/heads/{}", repo.branch))
        {
            git(&repo.source, &["branch", "-D", "--", &repo.branch])?;
        }
        for reference in &repo.refs {
            if let Some(branch) = reference.strip_prefix("refs/heads/") {
                if git(
                    &repo.source,
                    &["for-each-ref", "--format=%(refname)", reference],
                )?
                .lines()
                .any(|r| r == reference)
                {
                    git(&repo.source, &["branch", "-D", "--", branch])?;
                }
            } else {
                git(&repo.source, &["update-ref", "-d", reference])?;
            }
        }
    }
    remove_evolution(directory, &job.id)?;
    for path in &job.paths {
        if !path.starts_with(directory) || path == directory {
            return Err("删除事务包含任务目录外的路径".into());
        }
        remove(path)?;
    }
    for path in &job.attachments {
        if path.parent() != Some(directory.join("attachments").as_path()) {
            return Err("删除事务附件路径无效".into());
        }
        remove(path)?;
    }
    // Remove metadata from earlier automatic retention too, not only the payload bytes.
    let receipts = directory.join("native-retention-receipts");
    if receipts.is_dir() {
        for entry in fs::read_dir(&receipts).map_err(message)? {
            let path = entry.map_err(message)?.path();
            safe(&path)?;
            if !path.is_file() {
                continue;
            }
            let value: Value =
                serde_json::from_slice(&fs::read(&path).map_err(message)?).map_err(message)?;
            if value["path"].as_str().is_some_and(|v| {
                Path::new(v)
                    .components()
                    .nth(1)
                    .is_some_and(|part| part.as_os_str() == job.id.as_str())
            }) {
                remove(&path)?;
            }
        }
    }
    Ok(())
}
fn remove_evolution(directory: &Path, id: &str) -> Result<(), String> {
    let root = directory.join("native-evolutions");
    if !root.exists() {
        return Ok(());
    }
    safe(&root)?;
    for item in fs::read_dir(&root).map_err(message)? {
        let path = item.map_err(message)?.path();
        if path.extension().is_none_or(|v| v != "json") {
            continue;
        }
        safe(&path)?;
        let key = path
            .file_stem()
            .and_then(|v| v.to_str())
            .ok_or("演进记录名称无效")?;
        if key.len() != 64 || !key.bytes().all(|v| v.is_ascii_hexdigit()) {
            return Err("演进记录编号无效，清理已停止".into());
        }
        let mut value: Value =
            serde_json::from_slice(&fs::read(&path).map_err(message)?).map_err(message)?;
        let mut cycles = vec![];
        let current = value["current"]["task_id"] == id;
        let count = value["history"].as_array().map_or(0, Vec::len);
        if current {
            cycles.push((count + 1) as u64);
        }
        if let Some(history) = value["history"].as_array_mut() {
            for row in history.iter().filter(|row| row["task_id"] == id) {
                cycles.push(
                    row["cycle"]
                        .as_u64()
                        .filter(|v| *v > 0)
                        .ok_or("演进轮次编号无效")?,
                );
            }
            for row in history.iter_mut().filter(|row| row["task_id"] == id) {
                *row = json!({"cycle":row["cycle"],"deleted":true});
            }
        }
        if cycles.is_empty() {
            continue;
        }
        for cycle in cycles {
            remove(&path.with_extension("").join(cycle.to_string()))?;
        }
        if current {
            value["current"] = Value::Null;
        }
        if value["current"].is_null()
            && value["history"]
                .as_array()
                .is_none_or(|rows| rows.iter().all(|row| row["deleted"] == true))
        {
            remove(&path.with_extension(""))?;
            remove(&path)?;
        } else {
            if current {
                value["status"] = json!("task_deleted");
            }
            save_json(&path, &value).map_err(message)?;
        }
    }
    Ok(())
}
impl Session {
    pub(super) fn delete_task(
        &self,
        state: &mut SessionState,
        record: Record,
        revision: Option<&str>,
    ) -> Result<Value, String> {
        let directory = self.0.directory.as_ref().ok_or("任务删除需要持久化目录")?;
        if state.running.contains_key(&record.task.id) {
            return Err("请先暂停或停止任务，再完整删除".into());
        }
        self.0.previews.lock().unwrap().remove(&record.task.id);
        let job = plan(directory, &record)?;
        let fingerprint = digest(serde_json::to_vec(&job).map_err(message)?.as_slice());
        if revision.is_some_and(|revision| revision != fingerprint) {
            return Err("任务清理内容已变化，请重新预览".into());
        }
        let sequence = directory.join("native-task-sequence.json");
        if !sequence.exists() {
            let mut highest = 0;
            for parent in ["native-tasks", "native-archive"] {
                let root = directory.join(parent);
                if !root.exists() {
                    continue;
                }
                for item in fs::read_dir(root).map_err(message)? {
                    let path = item.map_err(message)?.path();
                    if let Some(serial) = path
                        .file_stem()
                        .and_then(|v| v.to_str())
                        .and_then(|v| v.strip_prefix("task-"))
                        .and_then(|v| v.parse::<u64>().ok())
                    {
                        highest = highest.max(serial);
                    }
                }
            }
            save_json(
                &sequence,
                &json!({"next":highest.checked_add(1).ok_or("任务编号已用尽")?}),
            )
            .map_err(message)?;
        }
        // Coordinate with normal retention so it cannot re-create a trimmed log during permanent deletion.
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("native-retention.lock"))
            .map_err(message)?;
        lock.try_lock()
            .map_err(|_| "其他任务清理正在执行，请稍后重试")?;
        let root = directory.join("native-delete");
        fs::create_dir_all(&root).map_err(message)?;
        let journal = root.join(format!("{}.json", record.task.id));
        save_json(&journal, &job).map_err(message)?;
        let result = execute(directory, &job);
        let _ = lock.unlock();
        result?;
        fs::remove_file(journal).map_err(message)?;
        let _ = fs::remove_dir(root);
        state.records.retain(|row| row.task.id != record.task.id);
        Ok(
            json!({"deleted":true,"archived":false,"evidence_retained":false,"task_id":record.task.id,"at":crate::native_service_upgrade::now(),"removed_paths":job.paths.len(),"removed_attachments":job.attachments.len()}),
        )
    }
    pub(super) fn deletion_preview(&self, record: &Record) -> Result<Value, String> {
        let directory = self.0.directory.as_ref().ok_or("任务清理需要持久化目录")?;
        let job = plan(directory, record)?;
        Ok(
            json!({"task_id":record.task.id,"revision":digest(serde_json::to_vec(&job).map_err(message)?.as_slice()),"paths":job.paths,"attachments":job.attachments,"workspaces":job.repositories.iter().map(|repo|&repo.workspace).collect::<Vec<_>>(),"permanent":true,"evidence_retained":false}),
        )
    }
}
pub(super) fn recover(directory: &Path) -> Result<(), String> {
    let root = directory.join("native-delete");
    if !root.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(&root).map_err(message)? {
        let path = entry.map_err(message)?.path();
        safe(&path)?;
        let job: Deletion =
            serde_json::from_slice(&fs::read(&path).map_err(message)?).map_err(message)?;
        if path.file_stem().and_then(|s| s.to_str()) != Some(&job.id) {
            return Err("任务删除检查点编号不一致".into());
        }
        execute(directory, &job)?;
        fs::remove_file(path).map_err(message)?;
    }
    fs::remove_dir(root).map_err(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn root() -> Fixture {
        let path = std::env::temp_dir().join(format!(
            "permanent-delete-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Fixture(path.canonicalize().unwrap())
    }
    fn agent_task(root: &Path) -> (Session, PathBuf, PathBuf, String) {
        let source = root.join("source");
        fs::create_dir_all(&source).unwrap();
        git(&source, &["init", "-b", "master"]).unwrap();
        git(&source, &["config", "user.name", "任务删除测试"]).unwrap();
        git(&source, &["config", "user.email", "test@localhost"]).unwrap();
        fs::write(source.join("keep.txt"), "source data").unwrap();
        git(&source, &["add", "."]).unwrap();
        git(&source, &["commit", "-m", "准备任务删除测试数据"]).unwrap();
        let data = root.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let role = json!({"program":std::env::current_exe().unwrap(),"provider":"adapter","args":["--help","{context}","{report}"]});
        let task = session
            .create_task(
                serde_json::from_value(json!({
                    "name":"任务删除测试", "agent":{"requirement":"保留源仓库", "cwd":source,
                        "worker":role, "reviewer":role}
                }))
                .unwrap(),
            )
            .unwrap();
        let id = task["id"].as_str().unwrap().to_owned();
        let workspace = data.join("native-runs").join(&id).join("checkout");
        (session, source, workspace, id)
    }
    fn detach_and_remove_branches(source: &Path, workspace: &Path) {
        let branch = git(workspace, &["symbolic-ref", "--short", "HEAD"]).unwrap();
        git(workspace, &["checkout", "--detach"]).unwrap();
        git(source, &["branch", "-D", &branch]).unwrap();
        git(source, &["branch", "-m", "main"]).unwrap();
    }
    #[test]
    fn deletes_task_checkout_on_its_branch_or_detached_after_branch_cleanup() {
        for detached in [false, true] {
            let root = root();
            let (session, source, workspace, id) = agent_task(&root.0);
            let data = root.0.join("data");
            if detached {
                detach_and_remove_branches(&source, &workspace);
            }
            // Explicit permanent deletion discards task data in either HEAD state.
            fs::write(workspace.join("temporary.txt"), "task-only data").unwrap();
            let preview = session
                .deletion_preview(&session.0.state.lock().unwrap().records[0])
                .unwrap();
            let result = session
                .task_operation(&id, "delete", json!({"revision":preview["revision"]}))
                .unwrap();
            assert_eq!(result["deleted"], true);
            assert!(session.list_tasks().is_empty());
            assert!(!workspace.exists());
            assert!(!data.join("native-runs").join(&id).exists());
            assert!(!data
                .join("native-tasks")
                .join(format!("{id}.json"))
                .exists());
            assert_eq!(
                fs::read_to_string(source.join("keep.txt")).unwrap(),
                "source data"
            );
            assert_eq!(
                git(&source, &["worktree", "list", "--porcelain"])
                    .unwrap()
                    .lines()
                    .filter(|line| line.starts_with("worktree "))
                    .count(),
                1
            );
        }
    }
    #[test]
    fn detached_checkout_deletion_recovers_from_saved_journal() {
        let root = root();
        let (session, source, workspace, id) = agent_task(&root.0);
        let data = root.0.join("data");
        let job = plan(&data, &session.0.state.lock().unwrap().records[0]).unwrap();
        fs::create_dir_all(data.join("native-delete")).unwrap();
        save_json(&data.join("native-delete").join(format!("{id}.json")), &job).unwrap();
        detach_and_remove_branches(&source, &workspace);
        drop(session);
        let reopened = Session::open(&data, &[], vec![]).unwrap();
        assert!(reopened.list_tasks().is_empty());
        assert!(!workspace.exists());
        assert!(!data.join("native-delete").exists());
        assert!(source.join("keep.txt").exists());
    }
    #[test]
    fn preview_and_journal_refuse_checkout_on_another_named_branch() {
        let root = root();
        let (session, source, workspace, id) = agent_task(&root.0);
        let data = root.0.join("data");
        let job = plan(&data, &session.0.state.lock().unwrap().records[0]).unwrap();
        git(&workspace, &["checkout", "-b", "unrelated"]).unwrap();
        assert!(session
            .task_operation(&id, "delete", json!({}))
            .unwrap_err()
            .contains("其他分支"));
        assert!(execute(&data, &job).unwrap_err().contains("其他分支"));
        assert!(workspace.join("keep.txt").exists());
        assert!(source.join("keep.txt").exists());
        assert!(data
            .join("native-tasks")
            .join(format!("{id}.json"))
            .exists());
    }
    #[test]
    fn preview_and_journal_refuse_checkout_replaced_with_foreign_repository() {
        let root = root();
        let (session, source, workspace, id) = agent_task(&root.0);
        let data = root.0.join("data");
        let job = plan(&data, &session.0.state.lock().unwrap().records[0]).unwrap();
        git(
            &source,
            &["worktree", "remove", workspace.to_str().unwrap()],
        )
        .unwrap();
        fs::create_dir_all(&workspace).unwrap();
        git(&workspace, &["init"]).unwrap();
        fs::write(workspace.join("keep.txt"), "foreign data").unwrap();
        assert!(session
            .task_operation(&id, "delete", json!({}))
            .unwrap_err()
            .contains("其他仓库"));
        assert!(execute(&data, &job).unwrap_err().contains("其他仓库"));
        assert_eq!(
            fs::read_to_string(workspace.join("keep.txt")).unwrap(),
            "foreign data"
        );
        assert!(source.join("keep.txt").exists());
    }
    #[test]
    fn interrupted_deletion_finishes_without_creating_an_archive_or_leaving_a_journal() {
        let root = root();
        let directory = &root.0;
        let session = Session::open(directory, &[], vec![]).unwrap();
        let task=session.create_task(serde_json::from_value(json!({"name":"完整清理","modules":[{"name":"command","program":std::env::current_exe().unwrap(),"args":["--help"],"cwd":directory}]})).unwrap()).unwrap();
        let id = task["id"].as_str().unwrap();
        let job = plan(directory, &session.0.state.lock().unwrap().records[0]).unwrap();
        let cache = job.caches[0].clone();
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("old-preview"), "temporary preview").unwrap();
        fs::create_dir_all(directory.join("native-delete")).unwrap();
        save_json(
            &directory.join("native-delete").join(format!("{id}.json")),
            &job,
        )
        .unwrap();
        fs::create_dir_all(directory.join("native-logs").join(id)).unwrap();
        fs::write(
            directory.join("native-logs").join(id).join("old.log"),
            "remove",
        )
        .unwrap();
        let evolution = directory
            .join("native-evolutions")
            .join(format!("{}.json", "a".repeat(64)));
        fs::create_dir_all(evolution.with_extension("").join("1")).unwrap();
        fs::write(
            evolution.with_extension("").join("1/receipt.json"),
            "private task evidence",
        )
        .unwrap();
        save_json(&evolution,&json!({"fingerprint":"a".repeat(64),"current":null,"history":[{"task_id":id,"cycle":1}]})).unwrap();
        // Simulate interruption after one payload directory was removed but before the task record.
        remove(&directory.join("native-logs").join(id)).unwrap();
        drop(session);
        let reopened = Session::open(directory, &[], vec![]).unwrap();
        assert!(reopened.list_tasks().is_empty());
        assert!(!directory.join("native-delete").exists());
        assert!(!evolution.exists());
        assert!(!cache.exists());
        assert!(!evolution.with_extension("").exists());
        assert!(!directory
            .join("native-tasks")
            .join(format!("{id}.json"))
            .exists());
        assert!(!directory
            .join("native-archive")
            .join(format!("{id}.json"))
            .exists());
    }
    #[test]
    fn deletion_journal_cannot_target_another_task_or_a_parent_directory() {
        let root = root();
        let victim = root.0.join("native-logs/task-2");
        fs::create_dir_all(&victim).unwrap();
        fs::write(victim.join("keep"), "keep").unwrap();
        for path in [
            victim.clone(),
            root.0.join("native-logs/task-1/../../native-logs/task-2"),
        ] {
            let job = Deletion {
                version: 1,
                id: "task-1".into(),
                repositories: vec![],
                paths: vec![path],
                attachments: vec![],
                caches: vec![],
                projects: vec![],
            };
            assert!(execute(&root.0, &job).is_err());
            assert!(victim.join("keep").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn command_preview_cleanup_normalizes_the_project_parent_alias() {
        let root = root();
        let project = root.0.join("project");
        fs::create_dir(&project).unwrap();
        std::os::unix::fs::symlink(&root.0, root.0.join("alias")).unwrap();
        let data = root.0.join("data");
        let session = Session::open(&data, &[], vec![]).unwrap();
        let task = session
            .create_task(
                serde_json::from_value(json!({
                    "name":"项目父目录别名",
                    "modules":[{"name":"command","program":std::env::current_exe().unwrap(),
                        "cwd":root.0.join("alias/project"),"args":["--help"]}]
                }))
                .unwrap(),
            )
            .unwrap();
        let job = plan(&data, &session.0.state.lock().unwrap().records[0]).unwrap();
        assert!(job.caches[0].starts_with(&project));
        fs::create_dir_all(&job.caches[0]).unwrap();
        session
            .task_operation(task["id"].as_str().unwrap(), "delete", json!({}))
            .unwrap();
        assert!(!job.caches[0].exists());
        assert!(project.is_dir());
    }
}
