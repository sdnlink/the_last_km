// AM-CONTRACT PE-02: 使用应用数据目录的受管清单补齐各仓的执行配置，合并冲突时保留入参。
// AM-CONTRACT PE-03: 读取有限大小的版本化清单，缺少清单沿用已有入口。
// AM-CONTRACT PE-04: 合并同名配置时允许同值，冲突仅报告键名。
// AM-CONTRACT PE-07: 打开后核对文件类型、Unix 身份和读取上限，拒绝竞态中的配置替换。
use crate::{agent_workflow::AgentTask, coverage_collection::Collector};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const FILE: &str = "project-pipeline-execution.json";
const MAX_CONFIG_BYTES: usize = 256 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Configuration {
    version: u32,
    projects: BTreeMap<PathBuf, Execution>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Execution {
    #[serde(default)]
    checks: BTreeMap<String, String>,
    #[serde(default)]
    coverage_collectors: BTreeMap<String, Collector>,
    #[serde(default)]
    build_environment: BTreeMap<String, String>,
}

pub(super) fn apply(directory: &Path, config: &mut AgentTask) -> Result<(), String> {
    let projects = read(&directory.join(FILE))?;
    if projects.is_empty() {
        return Ok(());
    }
    let mut combined = Execution {
        checks: config.checks.clone(),
        coverage_collectors: config.coverage_collectors.clone(),
        build_environment: config.build_environment.clone(),
    };
    for root in std::iter::once(&config.cwd).chain(config.repositories.values()) {
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        if directory.starts_with(&root) {
            return Err("项目流水线执行配置须位于全部任务仓库之外的应用数据目录".into());
        }
        if let Some(project) = projects.get(&root) {
            merge(&mut combined.checks, &project.checks)?;
            merge(
                &mut combined.coverage_collectors,
                &project.coverage_collectors,
            )?;
            merge(&mut combined.build_environment, &project.build_environment)?;
        }
    }
    config.checks = combined.checks;
    config.coverage_collectors = combined.coverage_collectors;
    config.build_environment = combined.build_environment;
    Ok(())
}

fn read(path: &Path) -> Result<BTreeMap<PathBuf, Execution>, String> {
    read_with(path, |options, path| options.open(path))
}

fn read_with(
    path: &Path,
    open: impl FnOnce(&fs::OpenOptions, &Path) -> std::io::Result<fs::File>,
) -> Result<BTreeMap<PathBuf, Execution>, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(format!("无法读取应用数据目录中的 {FILE}：{error}")),
    };
    if !metadata.is_file() || metadata.len() > MAX_CONFIG_BYTES as u64 {
        return Err(format!("{FILE} 须为不超过 256 KiB 的普通文件"));
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = open(&options, path).map_err(|error| format!("无法打开 {FILE}：{error}"))?;
    let opened = file
        .metadata()
        .map_err(|error| format!("无法核对 {FILE}：{error}"))?;
    if !opened.is_file() {
        return Err(format!("{FILE} 须为普通文件"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if opened.dev() != metadata.dev() || opened.ino() != metadata.ino() || opened.nlink() != 1 {
            return Err(format!("{FILE} 在读取前被替换或含硬链接"));
        }
    }
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("无法读取 {FILE}：{error}"))?;
    if bytes.len() > MAX_CONFIG_BYTES {
        return Err(format!("{FILE} 超过 256 KiB"));
    }
    let configuration: Configuration = serde_json::from_slice(&bytes).map_err(|error| {
        format!(
            "{FILE} 格式无效，出错行 {} 列 {}",
            error.line(),
            error.column()
        )
    })?;
    if configuration.version != 1
        || configuration
            .projects
            .keys()
            .any(|root| !root.is_absolute())
    {
        return Err(format!("{FILE} 须使用版本 1 和项目根目录的绝对路径"));
    }
    Ok(configuration.projects)
}

fn merge<T: PartialEq + Clone>(
    target: &mut BTreeMap<String, T>,
    source: &BTreeMap<String, T>,
) -> Result<(), String> {
    for (id, value) in source {
        match target.entry(id.clone()) {
            std::collections::btree_map::Entry::Occupied(entry) if entry.get() != value => {
                return Err(format!("项目流水线执行配置的键 {id} 有冲突，请核对 {FILE}"));
            }
            entry => {
                entry.or_insert_with(|| value.clone());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "am-execution-profile-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }

        fn project(&self, name: &str) -> PathBuf {
            let root = self.0.join(name);
            fs::create_dir(&root).unwrap();
            root
        }

        fn config(&self) -> AgentTask {
            serde_json::from_value(json!({
                "requirement":"验证任务检查配置",
                "cwd":self.project("main"), "repositories":{"api":self.project("api")},
                "worker":{}, "reviewer":{}, "checks":{"custom":"local check"}
            }))
            .unwrap()
        }

        fn save(&self, record: serde_json::Value) {
            fs::write(self.0.join(FILE), record.to_string()).unwrap();
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn combines_only_matching_repositories_without_overriding_task_values() {
        let fixture = Fixture::new();
        let mut config = fixture.config();
        let api = config.repositories["api"].clone();
        let other = fixture.project("other");
        apply(&fixture.0, &mut config).unwrap();
        assert_eq!(config.checks.len(), 1);
        let profile = json!({"version":1,"projects":{
            (config.cwd.to_str().unwrap()):{"checks":{"build":"build","custom":"local check"},
                "build_environment":{"CC":"clang"}},
            (api.to_str().unwrap()):{"checks":{"tests":"test"},
                "coverage_collectors":{"tests":{"profdata":"/llvm-profdata","cov":"/llvm-cov","binaries":["test-bin"]}}},
            (other.to_str().unwrap()):{"checks":{"ignored":"unrelated"}}
        }});
        fixture.save(profile.clone());
        apply(&fixture.0, &mut config).unwrap();
        apply(&fixture.0, &mut config).unwrap();
        assert_eq!(
            config.checks.keys().map(String::as_str).collect::<Vec<_>>(),
            ["build", "custom", "tests"]
        );
        let collector = config.coverage_collectors["tests"].clone();
        assert_eq!(serde_json::to_value(&collector).unwrap()["binaries"], json!(["test-bin"]));
        assert_eq!(config.build_environment["CC"], "clang");

        let mut conflicting = profile;
        let repository = api.to_str().unwrap();
        conflicting["projects"][repository]["checks"]["build"] = json!("other build");
        conflicting["projects"][repository]["checks"]["additional"] = json!("new check");
        fixture.save(conflicting);
        assert!(apply(&fixture.0, &mut config)
            .unwrap_err()
            .contains("build 有冲突"));
        assert!(!config.checks.contains_key("additional"));
        assert_eq!(config.checks["build"], "build");

        for (section, key, value) in [
            (
                "coverage_collectors",
                "tests",
                json!({"profdata":"/llvm-profdata","cov":"/llvm-cov","binaries":["replacement"]}),
            ),
            ("build_environment", "CC", json!("replacement")),
        ] {
            let mut profile = json!({"version":1,"projects":{
                (repository):{"checks":{"additional":"another check"}}
            }});
            profile["projects"][repository][section][key] = value;
            fixture.save(profile);
            assert!(apply(&fixture.0, &mut config)
                .unwrap_err()
                .contains(&format!("{key} 有冲突")));
            assert!(!config.checks.contains_key("additional"));
            assert!(config.coverage_collectors["tests"] == collector);
            assert_eq!(config.build_environment["CC"], "clang");
        }
    }

    #[test]
    fn rejects_invalid_nonregular_and_project_owned_profiles() {
        let fixture = Fixture::new();
        let mut config = fixture.config();
        let file = fixture.0.join(FILE);
        for payload in [
            json!({"version":2,"projects":{}}),
            json!({"version":1,"projects":{"relative":{}}}),
        ] {
            fixture.save(payload);
            assert!(apply(&fixture.0, &mut config)
                .unwrap_err()
                .contains("版本 1"));
        }
        fixture.save(json!({"version":1,"projects":{},"unknown":"private value"}));
        let error = apply(&fixture.0, &mut config).unwrap_err();
        assert!(error.contains("格式无效"));
        assert!(!error.contains("private value"));
        fs::write(&file, vec![b' '; MAX_CONFIG_BYTES + 1]).unwrap();
        assert!(apply(&fixture.0, &mut config)
            .unwrap_err()
            .contains("256 KiB"));
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert!(apply(&fixture.0, &mut config)
            .unwrap_err()
            .contains("普通文件"));
        #[cfg(unix)]
        {
            fs::remove_dir(&file).unwrap();
            let target = fixture.0.join("target.json");
            fs::write(&target, br#"{"version":1,"projects":{}}"#).unwrap();
            std::os::unix::fs::symlink(target, &file).unwrap();
            assert!(apply(&fixture.0, &mut config)
                .unwrap_err()
                .contains("普通文件"));
        }
        let root_data = config.cwd.join("data");
        fs::create_dir(&root_data).unwrap();
        fs::write(
            root_data.join(FILE),
            json!({"version":1,"projects":{
                (config.cwd.to_str().unwrap()):{"checks":{"tests":"test"}}
            }})
            .to_string(),
        )
        .unwrap();
        assert!(apply(&root_data, &mut config)
            .unwrap_err()
            .contains("仓库之外"));
        assert!(!config.checks.contains_key("tests"));
    }

    #[test]
    fn rejects_unreadable_configuration_and_growth_after_metadata() {
        let fixture = Fixture::new();
        let path = fixture.0.join(FILE);
        let baseline = json!({"version":1,"projects":{}});
        fixture.save(baseline.clone());
        assert!(read(&path.join("child"))
            .err()
            .unwrap()
            .contains("无法读取"));
        let error = read_with(&path, |options, path| {
            fs::remove_file(path)?;
            options.open(path)
        })
        .err()
        .unwrap();
        assert!(error.contains("无法打开"));
        fixture.save(baseline.clone());
        let error = read_with(&path, |options, path| {
            fs::write(path, vec![b' '; MAX_CONFIG_BYTES + 1])?;
            options.open(path)
        })
        .err()
        .unwrap();
        assert!(error.contains("超过 256 KiB"));
        fixture.save(baseline);
        assert!(read(&path).unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_opening_a_replaced_file_or_hard_link() {
        let fixture = Fixture::new();
        let path = fixture.0.join(FILE);
        let baseline = json!({"version":1,"projects":{}});
        fixture.save(baseline.clone());
        let replacement = fixture.0.join("replacement");
        fs::copy(&path, &replacement).unwrap();
        let error = read_with(&path, |options, path| {
            fs::rename(&replacement, path)?;
            options.open(path)
        })
        .err()
        .unwrap();
        assert!(error.contains("在读取前被替换或含硬链接"));
        fs::hard_link(&path, &replacement).unwrap();
        assert!(read(&path)
            .err()
            .unwrap()
            .contains("在读取前被替换或含硬链接"));
        fs::remove_file(replacement).unwrap();
        let error = read_with(&path, |options, path| {
            fs::remove_file(path)?;
            fs::create_dir(path)?;
            options.open(path)
        })
        .err()
        .unwrap();
        assert!(error.contains("须为普通文件"));
        fs::remove_dir(&path).unwrap();
        fixture.save(baseline);
        assert!(read(&path).unwrap().is_empty());
    }

    #[test]
    fn configures_managed_checks_before_validating_and_reuses_the_task_configuration() {
        let fixture = Fixture::new();
        let mut config = fixture.config();
        config.task_type = "documentation".into();
        for root in std::iter::once(&config.cwd).chain(config.repositories.values()) {
            fs::write(
                root.join(super::super::FILE),
                br#"{"version":2,"required_checks":["docs"]}"#,
            )
            .unwrap();
        }
        assert!(super::super::configure(&mut config, Some(&fixture.0))
            .err()
            .unwrap()
            .contains("缺少策略规定的检查"));
        fixture.save(json!({"version":1,"projects":{
            (config.cwd.to_str().unwrap()):{"checks":{"docs":"check docs"}}
        }}));
        assert_eq!(
            super::super::configure(&mut config, Some(&fixture.0))
                .unwrap()
                .len(),
            2
        );
        assert!(config.managed_plan);
        assert_eq!(config.checks["docs"], "check docs");
        fixture.save(json!({"version":1,"projects":{
            (config.cwd.to_str().unwrap()):{"checks":{"docs":"replacement"}}
        }}));
        assert!(super::super::configure(&mut config, None).is_ok());
        assert_eq!(config.checks["docs"], "check docs");
    }
}
