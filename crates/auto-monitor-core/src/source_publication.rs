//! Expected-ref publication, with a durable checkout intent and Git's own ref lock.
use super::*;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

const JOURNAL: &str = "source-publication.json";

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

fn lock(root: &Path) -> Result<fs::File, String> {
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
    file.try_lock()
        .map_err(|_| "同仓库正在发布其他候选，请保留当前审核后重试".to_owned())?;
    Ok(file)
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
) -> Result<(), String> {
    let _lock = lock(root)?;
    if before == after {
        return Ok(());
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
        return Err("原分支已变化，需重新准备并审核合并候选".into());
    }
    save_json(&directory.join(JOURNAL), &intent).map_err(err)?;
    finish(directory, &intent)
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
    let _lock = lock(root)?;
    finish(directory, &intent)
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
        assert!(publish(&journal, &repo.0, "main", &before, &after).is_err());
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
}
