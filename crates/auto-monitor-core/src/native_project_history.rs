//! Project-owned version records for ordinary folders, independent of task retention.
use crate::{agent_workflow::git, execution_evidence::digest};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

const HEAD: &str = "refs/heads/main";

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn root(data: &Path, project: &Path) -> PathBuf {
    data.join("native-projects")
        .join(digest(project.as_os_str().as_encoded_bytes()))
}

fn check_path(path: &Path) -> Result<(), String> {
    if path.ancestors().any(Path::is_symlink) {
        return Err("项目历史路径包含符号链接".into());
    }
    Ok(())
}

pub(crate) struct Publication {
    _lock: File,
    repository: PathBuf,
}

pub(crate) fn publication(data: &Path, project: &Path) -> Result<Publication, String> {
    let root = root(data, project);
    let repository = root.join("versions.git");
    check_path(&repository)?;
    fs::create_dir_all(&root).map_err(err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).map_err(err)?;
    }
    let file = root.join("publish.lock");
    check_path(&file)?;
    let lock = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(file)
        .map_err(err)?;
    lock.lock().map_err(err)?;
    if !repository.join("HEAD").is_file() {
        fs::create_dir_all(&repository).map_err(err)?;
        git(
            &repository,
            &["-c", "init.templateDir=", "init", "--bare", "-b", "main"],
        )?;
    }
    Ok(Publication {
        _lock: lock,
        repository,
    })
}

impl Publication {
    pub(crate) fn record(&self, source: &Path) -> Result<(), String> {
        let head = git(source, &["rev-parse", "HEAD"])?;
        let reference = format!("{head}:refs/heads/versions/{head}");
        let latest = format!("+{head}:{HEAD}");
        git(
            &self.repository,
            &[
                "fetch",
                "--atomic",
                "--no-tags",
                "--no-write-fetch-head",
                source.to_str().ok_or("项目快照路径编码无效")?,
                &reference,
                &latest,
            ],
        )?;
        Ok(())
    }
}

pub(crate) fn seed(data: &Path, project: &Path, source: &Path) -> Result<bool, String> {
    let repository = root(data, project).join("versions.git");
    check_path(&repository)?;
    if !repository.join("HEAD").is_file() {
        return Ok(false);
    }
    let head = git(
        &repository,
        &["for-each-ref", "--format=%(objectname)", HEAD],
    )?;
    if head.is_empty() {
        return Ok(false);
    }
    git(
        source,
        &[
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            repository.to_str().ok_or("项目历史路径编码无效")?,
            &head,
        ],
    )?;
    git(source, &["update-ref", "HEAD", &head])?;
    git(source, &["reset", "--mixed", "HEAD"])?;
    Ok(true)
}

pub(crate) fn operate(data: &Path, payload: &Value) -> Result<Value, String> {
    let path = payload["path"]
        .as_str()
        .map(Path::new)
        .filter(|path| path.is_absolute())
        .ok_or("请选择已登记项目的绝对路径")?;
    let project = path.canonicalize().map_err(err)?;
    let root = root(data, &project);
    let repository = root.join("versions.git");
    check_path(&repository)?;
    match payload["action"].as_str().unwrap_or("list") {
        "list" => {
            if !repository.join("HEAD").is_file() {
                return Ok(json!({"path":project,"versions":[]}));
            }
            let records = git(
                &repository,
                &[
                    "for-each-ref",
                    "--count=100",
                    "--sort=-creatordate",
                    "--format=%(objectname)%09%(creatordate:iso-strict)%09%(subject)",
                    "refs/heads/versions/",
                ],
            )?;
            let versions: Vec<_> = records.lines().filter_map(|line| {
                let mut fields = line.splitn(3, '\t');
                Some(json!({"commit":fields.next()?,"at":fields.next()?,"summary":fields.next()?}))
            }).collect();
            Ok(json!({"path":project,"versions":versions}))
        }
        "restore" => {
            let hash = payload["commit"]
                .as_str()
                .filter(|hash| {
                    matches!(hash.len(), 40 | 64)
                        && hash
                            .bytes()
                            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
                })
                .ok_or("请选择已登记的项目版本")?;
            if !repository.join("HEAD").is_file() {
                return Err("项目尚无已验收历史".into());
            }
            let _guard = publication(data, &project)?;
            let reference = format!("refs/heads/versions/{hash}");
            git(&repository, &["show-ref", "--verify", &reference])?;
            let restored = root.join("restored").join(hash);
            check_path(&restored)?;
            if restored.exists() {
                if git(&restored, &["rev-parse", "HEAD"])? != hash
                    || !git(&restored, &["--no-optional-locks", "status", "--porcelain"])?
                        .is_empty()
                {
                    return Err("已恢复的工作副本有修改，保留现场".into());
                }
            } else {
                fs::create_dir_all(restored.parent().ok_or("恢复目录无效")?).map_err(err)?;
                git(
                    &repository,
                    &[
                        "worktree",
                        "add",
                        "--detach",
                        restored.to_str().ok_or("恢复目录编码无效")?,
                        hash,
                    ],
                )?;
            }
            Ok(json!({"commit":hash,"workspace":restored}))
        }
        _ => Err("未知项目历史操作".into()),
    }
}
