//! Expected-ref publication, with a durable checkout intent and Git's own ref lock.
use super::*;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

const JOURNAL: &str = "source-publication.json";
const BUSY: &str = "同仓库正在发布其他候选，已保留审核等待发布";
#[path = "publication_queue.rs"]
mod queue;

pub(super) enum Outcome {
    Published,
    Waiting(&'static str),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Intent {
    root: PathBuf,
    branch: String,
    before: String,
    after: String,
    before_tree: String,
    after_tree: String,
}

struct RefTransaction {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    committed: bool,
}

impl RefTransaction {
    fn prepare(intent: &Intent, already_updated: bool) -> Result<Self, String> {
        let mut child = crate::execution::background_command("git")
            .arg("-C")
            .arg(&intent.root)
            .args(["-c", "core.hooksPath=/dev/null", "update-ref", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(err)?;
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().ok_or("无法读取 Git 引用事务")?);
        let mut transaction = Self {
            child,
            input,
            output,
            committed: false,
        };
        transaction.send("start", "start: ok")?;
        let operation = if already_updated {
            format!("verify {} {}", intent.branch, intent.after)
        } else {
            format!(
                "update {} {} {}",
                intent.branch, intent.after, intent.before
            )
        };
        writeln!(transaction.input.as_mut().unwrap(), "{operation}").map_err(err)?;
        transaction.send("prepare", "prepare: ok")?;
        Ok(transaction)
    }
    fn send(&mut self, command: &str, expected: &str) -> Result<(), String> {
        let input = self.input.as_mut().ok_or("Git 引用事务已结束")?;
        writeln!(input, "{command}").map_err(err)?;
        input.flush().map_err(err)?;
        let mut line = String::new();
        self.output.read_line(&mut line).map_err(err)?;
        if line.trim() != expected {
            return Err("原分支引用已变化或被占用，拒绝发布旧候选；已保留原工作区和候选".into());
        }
        Ok(())
    }
    fn commit(mut self) -> Result<(), String> {
        self.send("commit", "commit: ok")?;
        self.input.take();
        if !self.child.wait().map_err(err)?.success() {
            return Err("Git 引用事务未提交".into());
        }
        self.committed = true;
        Ok(())
    }
}
impl Drop for RefTransaction {
    fn drop(&mut self) {
        if !self.committed {
            if let Some(input) = self.input.as_mut() {
                let _ = writeln!(input, "abort");
                let _ = input.flush();
            }
            self.input.take();
            let _ = self.child.wait();
        }
    }
}

fn lock(root: &Path) -> Result<Option<fs::File>, String> {
    lock_with(root, fs::File::try_lock)
}

fn lock_with(
    root: &Path,
    acquire: impl FnOnce(&fs::File) -> Result<(), fs::TryLockError>,
) -> Result<Option<fs::File>, String> {
    let common = git(root, &["rev-parse", "--git-common-dir"])?;
    let path = Path::new(&common);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.join("auto-monitor-publication.lock"))
        .map_err(err)?;
    match acquire(&file) {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(err(error)),
    }
}

pub(super) fn ready(root: &Path, run: &Path) -> Result<bool, String> {
    Ok(queue::ready(root, run)? && lock(root)?.is_some())
}

pub(super) fn queue_status(root: &Path, run: &Path) -> Result<Value, String> {
    queue::status(root, run)
}

fn clean_checkout(root: &Path) -> Result<bool, String> {
    let output = crate::execution::background_command("git")
        .arg("-C")
        .arg(root)
        .args(["diff", "--quiet", "--no-ext-diff"])
        .status()
        .map_err(err)?;
    if output.code() != Some(0) && output.code() != Some(1) {
        return Err("无法核对原工作区修改".into());
    }
    Ok(output.success() && git(root, &["ls-files", "--others", "--exclude-standard"])?.is_empty())
}

fn finish(directory: &Path, intent: &Intent) -> Result<(), String> {
    if git(&intent.root, &["symbolic-ref", "HEAD"])? != intent.branch {
        return Err("原工作区分支已变化，保留发布事务等待核对".into());
    }
    let current = git(&intent.root, &["rev-parse", &intent.branch])?;
    if current != intent.before && current != intent.after {
        return Err("原分支出现外部提交，保留工作区和发布事务等待重新核对".into());
    }
    let already_updated = current == intent.after;
    // prepare atomically checks the expected value and holds Git's ref lock
    // until the checkout and commit complete. A time-based lease is not enough.
    let transaction = RefTransaction::prepare(intent, already_updated)?;
    let tree = git(&intent.root, &["write-tree"])?;
    if !clean_checkout(&intent.root)? || (tree != intent.before_tree && tree != intent.after_tree) {
        return Err("原工作区或暂存区存在其他修改，保留发布事务，不覆盖用户内容".into());
    }
    if tree != intent.after_tree {
        git(
            &intent.root,
            &["read-tree", "-u", "-m", &intent.before, &intent.after],
        )?;
    }
    transaction.commit()?;
    fs::remove_file(directory.join(JOURNAL)).map_err(err)
}

pub(super) fn publish(
    directory: &Path,
    root: &Path,
    branch: &str,
    before: &str,
    after: &str,
) -> Result<Outcome, String> {
    if !queue::enter(root, directory, branch, after)? {
        return Ok(Outcome::Waiting(
            "同仓库已有候选先进入发布队列，已保留审核等待",
        ));
    }
    let Some(_lock) = lock(root)? else {
        return Ok(Outcome::Waiting(BUSY));
    };
    if before == after {
        queue::leave(root, directory)?;
        return Ok(Outcome::Published);
    }
    if directory.join(JOURNAL).exists() {
        return Err("存在尚未核对的原分支发布事务".into());
    }
    let intent = Intent {
        root: root.into(),
        branch: format!("refs/heads/{branch}"),
        before: before.into(),
        after: after.into(),
        before_tree: git(root, &["rev-parse", &format!("{before}^{{tree}}")])?,
        after_tree: git(root, &["rev-parse", &format!("{after}^{{tree}}")])?,
    };
    // Ref names originate from Git; reject control characters before the stdin protocol.
    if intent.branch.contains(['\n', '\r', '\0', ' ']) {
        return Err("原分支名称不适用于引用事务".into());
    }
    if git(root, &["rev-parse", &intent.branch])? != before {
        queue::leave(root, directory)?;
        return Ok(Outcome::Waiting("原分支已变化，等待重新准备并审核合并候选"));
    }
    save_json(&directory.join(JOURNAL), &intent).map_err(err)?;
    finish(directory, &intent)?;
    queue::leave(root, directory)?;
    Ok(Outcome::Published)
}

pub(super) fn recover(directory: &Path, root: &Path, branch: &str) -> Result<(), String> {
    let path = directory.join(JOURNAL);
    if !path.exists() {
        return Ok(());
    }
    let intent: Intent = serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)?;
    if intent.root != root || intent.branch != format!("refs/heads/{branch}") {
        return Err("发布事务不属于当前原分支，拒绝恢复".into());
    }
    let _lock = lock(root)?.ok_or(BUSY)?;
    finish(directory, &intent)?;
    queue::leave(root, directory)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Repo(PathBuf);
    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn repo() -> (Repo, String, String) {
        let path = std::env::temp_dir().join(format!(
            "ref-transaction-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
    let path = path.canonicalize().unwrap();
        git(&path, &["init", "-b", "main"]).unwrap();
        git(&path, &["config", "user.name", "Test"]).unwrap();
        git(&path, &["config", "user.email", "test@localhost"]).unwrap();
        fs::write(path.join("file"), "before\n").unwrap();
        git(&path, &["add", "."]).unwrap();
        git(&path, &["commit", "-m", "记录发布前状态"]).unwrap();
        let before = git(&path, &["rev-parse", "HEAD"]).unwrap();
        fs::write(path.join("file"), "after\n").unwrap();
        git(&path, &["add", "."]).unwrap();
        git(&path, &["commit", "-m", "准备发布候选"]).unwrap();
        let after = git(&path, &["rev-parse", "HEAD"]).unwrap();
        git(&path, &["reset", "--hard", &before]).unwrap();
        (Repo(path), before, after)
    }
    #[test]
    fn expected_ref_publication_updates_checkout_and_rejects_stale_approval() {
        let (repo, before, after) = repo();
        let journal = repo.0.join(".git/receipts");
        fs::create_dir(&journal).unwrap();
        fs::write(repo.0.join("file"), "user\n").unwrap();
        git(&repo.0, &["add", "."]).unwrap();
        git(&repo.0, &["commit", "-m", "保留用户提交"]).unwrap();
        let user = git(&repo.0, &["rev-parse", "HEAD"]).unwrap();
        assert!(matches!(
            publish(&journal, &repo.0, "main", &before, &after).unwrap(),
            Outcome::Waiting(_)
        ));
        assert_eq!(git(&repo.0, &["rev-parse", "HEAD"]).unwrap(), user);
        assert_eq!(fs::read_to_string(repo.0.join("file")).unwrap(), "user\n");
        assert!(!journal.join(JOURNAL).exists());
        git(&repo.0, &["reset", "--hard", &before]).unwrap();
        publish(&journal, &repo.0, "main", &before, &after).unwrap();
        assert_eq!(git(&repo.0, &["rev-parse", "HEAD"]).unwrap(), after);
        assert!(git(&repo.0, &["status", "--porcelain"]).unwrap().is_empty());
    }
    #[test]
    fn prepared_git_ref_is_locked_and_interrupted_checkout_recovers() {
        let (repo, before, after) = repo();
        let journal = repo.0.join(".git/receipts");
        fs::create_dir(&journal).unwrap();
        let intent = Intent {
            root: repo.0.clone(),
            branch: "refs/heads/main".into(),
            before: before.clone(),
            after: after.clone(),
            before_tree: git(&repo.0, &["rev-parse", &format!("{before}^{{tree}}")]).unwrap(),
            after_tree: git(&repo.0, &["rev-parse", &format!("{after}^{{tree}}")]).unwrap(),
        };
        save_json(&journal.join(JOURNAL), &intent).unwrap();
        let transaction = RefTransaction::prepare(&intent, false).unwrap();
        assert!(git(&repo.0, &["update-ref", "refs/heads/main", &after, &before]).is_err());
        git(&repo.0, &["read-tree", "-u", "-m", &before, &after]).unwrap();
        drop(transaction);
        assert_eq!(git(&repo.0, &["rev-parse", "HEAD"]).unwrap(), before);
        recover(&journal, &repo.0, "main").unwrap();
        assert_eq!(git(&repo.0, &["rev-parse", "HEAD"]).unwrap(), after);
        assert!(git(&repo.0, &["status", "--porcelain"]).unwrap().is_empty());
        recover(&journal, &repo.0, "main").unwrap();
    }

    #[test]
    fn concurrent_publication_waits_without_creating_a_second_intent() {
        let (repo, before, after) = repo();
        let journal = repo.0.join(".git/receipts");
        fs::create_dir(&journal).unwrap();
        let held = lock(&repo.0).unwrap().unwrap();
        assert!(!ready(&repo.0, &journal).unwrap());
        assert!(matches!(
            publish(&journal, &repo.0, "main", &before, &after).unwrap(),
            Outcome::Waiting(BUSY)
        ));
        assert!(!journal.join(JOURNAL).exists());
        assert_eq!(git(&repo.0, &["rev-parse", "HEAD"]).unwrap(), before);
        drop(held);
        assert!(ready(&repo.0, &journal).unwrap());
        assert!(matches!(
            publish(&journal, &repo.0, "main", &before, &after).unwrap(),
            Outcome::Published
        ));
        assert_eq!(git(&repo.0, &["rev-parse", "HEAD"]).unwrap(), after);
    }

    #[test]
    fn lock_io_failure_remains_an_error_and_releases_the_open_handle() {
        let (repo, before, _) = repo();
        let error = lock_with(&repo.0, |_| {
            Err(fs::TryLockError::Error(std::io::Error::other("测试注入：锁服务不可用")))
        }).unwrap_err();
        assert!(error.contains("锁服务不可用"));
        assert_eq!(git(&repo.0, &["rev-parse", "HEAD"]).unwrap(), before);
        let retry = lock(&repo.0).unwrap();
        assert!(retry.is_some(), "失败后不能保留锁或泄漏占用");
    }

    #[test]
    fn publication_queue_retains_order_across_reopen_and_reclaims_cancelled_or_published_entries() {
        let (repo, before, after) = repo();
        let first = repo.0.join(".git/first");
        let second = repo.0.join(".git/second");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        let held = lock(&repo.0).unwrap().unwrap();
        assert!(matches!(
            publish(&first, &repo.0, "main", &before, &after).unwrap(),
            Outcome::Waiting(_)
        ));
        assert!(matches!(
            publish(&second, &repo.0, "main", &before, &after).unwrap(),
            Outcome::Waiting(_)
        ));
        assert_eq!(queue_status(&repo.0, &first).unwrap()["position"], 1);
        assert_eq!(queue_status(&repo.0, &second).unwrap()["position"], 2);
        assert!(!queue::ready(&repo.0, &second).unwrap());
        assert!(queue::enter(&repo.0, &first, "main", &after).unwrap());
        assert_eq!(
            queue_status(&repo.0, &first).unwrap()["entries"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        drop(held);
        publish(&first, &repo.0, "main", &before, &after).unwrap();
        assert!(ready(&repo.0, &second).unwrap());
        // The second row names an already-published candidate and is reclaimed.
        assert!(queue_status(&repo.0, &second).unwrap()["entries"]
            .as_array()
            .unwrap()
            .is_empty());
        git(&repo.0, &["reset", "--hard", &before]).unwrap();
        queue::enter(&repo.0, &first, "main", &after).unwrap();
        queue::enter(&repo.0, &second, "main", &after).unwrap();
        fs::remove_dir(&first).unwrap();
        assert!(queue::ready(&repo.0, &second).unwrap());
        assert_eq!(queue_status(&repo.0, &second).unwrap()["position"], 1);
        fs::write(
            repo.0.join(".git/auto-monitor-publication-queue.json"),
            "invalid",
        )
        .unwrap();
        assert!(ready(&repo.0, &second).is_err());
        assert_eq!(git(&repo.0, &["rev-parse", "HEAD"]).unwrap(), before);
    }

    #[test]
    fn stopped_queue_owner_releases_its_slot_but_an_unfinished_checkout_keeps_it() {
        let (repo, _, after) = repo();
        let first = repo.0.join(".git/data/native-runs/task-1");
        let second = repo.0.join(".git/data/native-runs/task-2");
        let controls = repo.0.join(".git/data/native-control");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        fs::create_dir_all(&controls).unwrap();
        assert!(queue::enter(&repo.0, &first, "main", &after).unwrap());
        assert!(!queue::enter(&repo.0, &second, "main", &after).unwrap());
        fs::write(first.join(JOURNAL), "pending intent").unwrap();
        save_json(&controls.join("task-1.json"), &json!({"action":"stop"})).unwrap();
        assert!(!queue::ready(&repo.0, &second).unwrap());
        fs::remove_file(first.join(JOURNAL)).unwrap();
        assert!(queue::ready(&repo.0, &second).unwrap());
        assert_eq!(queue_status(&repo.0, &second).unwrap()["position"], 1);
    }

    #[test]
    fn worktrees_share_a_bounded_queue_and_io_failures_keep_existing_entries() {
        let (repo, before, after) = repo();
        let peer = repo.0.join(".git/peer-checkout");
        git(&repo.0, &["worktree", "add", "-b", "peer", peer.to_str().unwrap(), &before]).unwrap();
        let runs = repo.0.join(".git/queued");
        fs::create_dir(&runs).unwrap();
        let mut entries = Vec::new();
        for index in 0..256 {
            let run = runs.join(index.to_string());
            fs::create_dir(&run).unwrap();
            entries.push(json!({"run":run,"branch":"main","candidate":after}));
        }
        let path = repo.0.join(".git/auto-monitor-publication-queue.json");
        save_json(&path, &entries).unwrap();
        assert_eq!(queue_status(&peer, &runs.join("0")).unwrap()["position"], 1);
        let new_run = runs.join("new");
        fs::create_dir(&new_run).unwrap();
        let original = fs::read(&path).unwrap();
        assert!(queue::enter(&peer, &new_run, "main", &after).unwrap_err().contains("已满"));
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(queue_status(&repo.0, &new_run).is_err());
    }
}
