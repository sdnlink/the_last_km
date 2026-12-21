use super::*;
use std::io::Read;
use std::path::Component;

#[path = "project_pipeline_execution.rs"]
mod execution;

pub(super) const FILE: &str = ".auto-monitor-pipeline.json";
const MAX_POLICY_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Policy {
    version: u32,
    #[serde(default)]
    pub(super) required_checks: Vec<String>,
    #[serde(default)]
    pub(super) coverage: Option<Coverage>,
    #[serde(default)]
    pub(super) protected_paths: Vec<String>,
    #[serde(default)]
    pub(super) test_reports: BTreeMap<String, TestReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    publication_checks: Option<PublicationChecks>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PublicationChecks {
    build: String,
    lint: String,
    tests: String,
    secret_scan: String,
    security_scan: String,
}

impl PublicationChecks {
    // AM-CONTRACT PC-01: 枚举全部固定类别及其已登记的检查编号。
    pub(super) fn check_ids(&self) -> [(&str, &str); 5] {
        [
            ("build", &self.build), ("lint", &self.lint), ("tests", &self.tests),
            ("secret_scan", &self.secret_scan), ("security_scan", &self.security_scan),
        ]
    }
}

impl Policy {
    pub(super) fn requires_design_file_scope(&self) -> bool {
        self.version >= 2
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TestReport {
    minimum_executed: u64,
    #[serde(default)]
    maximum_skipped: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TestCounts {
    passed: u64,
    failed: u64,
    skipped: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Coverage {
    pub(super) check_id: String,
    pub(super) source_paths: Vec<String>,
    #[serde(default)]
    pub(super) exempt_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    additional_checks: BTreeMap<String, Vec<String>>,
}

impl Coverage {
    // AM-CONTRACT PCG-01: 按主检查和附加检查枚举冻结范围。
    fn groups(&self) -> impl Iterator<Item = (&str, &[String])> + '_ {
        std::iter::once((self.check_id.as_str(), self.source_paths.as_slice())).chain(
            self.additional_checks
                .iter()
                .map(|(id, paths)| (id.as_str(), paths.as_slice())),
        )
    }

    fn sources(&self) -> impl Iterator<Item = &String> + '_ {
        self.groups().flat_map(|(_, paths)| paths)
    }

    // AM-CONTRACT PCG-02: 校验覆盖组的编号、范围及豁免边界。
    fn valid(&self, version: u32) -> bool {
        if version < 2 && !self.additional_checks.is_empty()
            || self.additional_checks.len() > 29
            || self.additional_checks.contains_key(&self.check_id)
            || !valid_paths(&self.exempt_paths)
        {
            return false;
        }
        let mut other_paths: Vec<_> = self.exempt_paths.iter().collect();
        for (id, paths) in self.groups() {
            if !valid_check_id(id)
                || paths.is_empty()
                || !valid_paths(paths)
                || paths.iter().any(|path| {
                    other_paths
                        .iter()
                        .any(|other| includes(path, other) || includes(other, path))
                })
            {
                return false;
            }
            other_paths.extend(paths);
        }
        true
    }
}

fn load(path: &Path) -> Result<Option<Policy>, String> {
    load_with(path, |path| fs::File::open(path))
}

// Keep metadata inspection and opening separate so replacement and growth can
// be reproduced at their exact I/O boundary without a timing-dependent race.
fn load_with(
    path: &Path,
    open: impl FnOnce(&Path) -> std::io::Result<fs::File>,
) -> Result<Option<Policy>, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "无法读取项目流水线策略 {}：{error}",
                path.display()
            ))
        }
    };
    if !metadata.is_file() || metadata.len() > MAX_POLICY_BYTES as u64 {
        return Err(format!(
            "项目流水线策略须为不超过 64 KiB 的普通文件：{}",
            path.display()
        ));
    }
    let mut bytes = Vec::new();
    open(path)
        .and_then(|file| {
            file.take(MAX_POLICY_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(err)?;
    if bytes.len() > MAX_POLICY_BYTES {
        return Err(format!("项目流水线策略超过 64 KiB：{}", path.display()));
    }
    let policy: Policy = serde_json::from_slice(&bytes)
        .map_err(|error| format!("项目流水线策略无效 {}：{error}", path.display()))?;
    if !matches!(policy.version, 1 | 2)
        || policy.required_checks.len() > 30
        || policy.required_checks.iter().any(|id| !valid_check_id(id))
        || policy.publication_checks.as_ref().is_some_and(|checks| {
            checks.check_ids().iter().any(|(_, id)| !valid_check_id(id))
        })
        || !valid_paths(&policy.protected_paths)
        || policy.test_reports.iter().any(|(id, report)| {
            report.minimum_executed == 0 || !(policy.required_checks.contains(id)
                || policy.publication_checks.as_ref().is_some_and(|checks| checks.tests == *id))
        })
        || policy.coverage.as_ref().is_some_and(|coverage| !coverage.valid(policy.version))
    {
        return Err(format!(
            "项目流水线策略的版本、检查编号或路径范围无效：{}",
            path.display()
        ));
    }
    Ok(Some(policy))
}

fn valid_check_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 100
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.:-".contains(&byte))
}

pub(super) fn valid_paths(paths: &[String]) -> bool {
    paths.len() <= 200
        && paths.iter().all(|path| {
            !path.is_empty()
                && !path.contains(['\\', '\0', '*', '?'])
                && Path::new(path)
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)))
                && path
                    .split('/')
                    .all(|part| !matches!(part, "" | "." | ".." | ".git"))
        })
}

pub(super) fn includes(path: &str, prefix: &str) -> bool {
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

impl TestReport {
    pub(super) fn verify(&self, path: &Path, receipt: &Path) -> Result<(), String> {
        self.verify_with(path, receipt, |options, path| options.open(path))
    }

    fn verify_with(
        &self,
        path: &Path,
        receipt: &Path,
        open: impl FnOnce(&fs::OpenOptions, &Path) -> std::io::Result<fs::File>,
    ) -> Result<(), String> {
        let metadata =
            fs::symlink_metadata(path).map_err(|error| format!("缺少本轮测试统计：{error}"))?;
        if !metadata.is_file() || path.ancestors().any(Path::is_symlink) {
            return Err("测试统计须为本轮执行目录内的普通文件".into());
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let file = open(&options, path).map_err(err)?;
        let opened = file.metadata().map_err(err)?;
        if !opened.is_file() {
            return Err("测试统计文件在读取前被替换".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if opened.dev() != metadata.dev()
                || opened.ino() != metadata.ino()
                || opened.nlink() != 1
            {
                return Err("测试统计文件被替换或含硬链接".into());
            }
        }
        let mut bytes = Vec::new();
        file.take(4097).read_to_end(&mut bytes).map_err(err)?;
        if bytes.len() > 4096 {
            return Err("测试统计超过 4 KiB".into());
        }
        let counts: TestCounts =
            serde_json::from_slice(&bytes).map_err(|error| format!("测试统计字段无效：{error}"))?;
        save_json(receipt, &counts).map_err(err)?;
        if counts.failed > 0
            || counts.passed < self.minimum_executed
            || counts.skipped > self.maximum_skipped
        {
            return Err(format!(
                "测试统计未达标：通过 {} 项，失败 {} 项，跳过 {} 项。要求至少通过 {} 项，最多跳过 {} 项",
                counts.passed, counts.failed, counts.skipped, self.minimum_executed, self.maximum_skipped
            ));
        }
        Ok(())
    }
}

fn find(root: &Path) -> Result<Option<Policy>, String> {
    let root = root
        .canonicalize()
        .map_err(|error| format!("无法核对项目目录 {}：{error}", root.display()))?;
    for directory in root.ancestors() {
        if let Some(policy) = load(&directory.join(FILE))? {
            if directory != root {
                return Err(format!(
                    "{} 受上级目录的流水线策略约束，请选择项目根目录 {}",
                    root.display(),
                    directory.display()
                ));
            }
            return Ok(Some(policy));
        }
    }
    Ok(None)
}

pub(crate) fn guard_command(cwd: &Path) -> Result<(), String> {
    if find(cwd)?.is_some() {
        return Err(
            "该项目启用了严格流水线，请将命令登记为 AI 任务的客观检查，从受控任务运行".into(),
        );
    }
    Ok(())
}

pub(super) fn read_policies(
    config: &AgentTask,
    main: &Path,
) -> Result<BTreeMap<String, Policy>, String> {
    let mut policies = BTreeMap::new();
    for (name, root) in std::iter::once(("main", main)).chain(
        config
            .repositories
            .iter()
            .map(|(name, root)| (name.as_str(), root.as_path())),
    ) {
        if let Some(policy) = find(root)? {
            policies.insert(name.to_owned(), policy);
        }
    }
    Ok(policies)
}

// AM-CONTRACT PE-01: 创建时补齐受管执行配置，再按当前仓库策略校验完整任务。
pub(crate) fn configure(
    config: &mut AgentTask,
    setup_directory: Option<&Path>,
) -> Result<BTreeMap<String, Policy>, String> {
    let policies = read_policies(config, &config.cwd)?;
    if let Some(directory) = setup_directory
        .filter(|_| !policies.is_empty() && matches!(config.task_type.as_str(), "code" | "documentation"))
    {
        execution::apply(directory, config)?;
    }
    validate(config, &policies)?;
    if !policies.is_empty() {
        config.managed_plan = true;
    }
    Ok(policies)
}

pub(super) fn validate(
    config: &AgentTask,
    policies: &BTreeMap<String, Policy>,
) -> Result<(), String> {
    if policies.is_empty() {
        return Ok(());
    }
    if policies.len() != config.repositories.len() + 1 {
        return Err("严格流水线的主仓库和附加仓库都须登记项目策略".into());
    }
    if !matches!(
        config.task_type.as_str(),
        "code" | "documentation" | "design"
    ) {
        return Err(
            "该项目的严格流水线当前支持代码、文档和界面设计，请将部署产物作为代码任务验收".into(),
        );
    }
    if config.task_type == "code" && config.development_kind.is_none() {
        return Err("严格代码任务须选择新功能、Bug 修复或重构".into());
    }
    for (repository, policy) in policies {
        if config.task_type == "design" {
            continue;
        }
        if policy.required_checks.is_empty() {
            return Err(format!(
                "仓库 {repository} 的流水线策略须列出至少一项必验检查"
            ));
        }
        for id in &policy.required_checks {
            if !config.checks.contains_key(id) {
                return Err(format!(
                    "仓库 {repository} 缺少策略规定的检查 {id}，请在验收设置登记后继续"
                ));
            }
        }
        if config.task_type == "code" {
            if policy.version == 2 && policy.publication_checks.is_none() {
                return Err(format!("仓库 {repository} 的第 2 版代码策略须配置 publication_checks"));
            }
            if let Some(checks) = &policy.publication_checks {
                for (category, id) in checks.check_ids() {
                    if config.checks.get(id).is_none_or(|command| command.trim().is_empty()) {
                        return Err(format!("仓库 {repository} 的发布检查 {category} 缺少已登记命令 {id}"));
                    }
                }
            }
            let coverage = policy
                .coverage
                .as_ref()
                .ok_or_else(|| format!("仓库 {repository} 的流水线策略缺少代码覆盖范围"))?;
            for (id, _) in coverage.groups() {
                if !config.coverage_collectors.contains_key(id) {
                    return Err(format!("仓库 {repository} 缺少检查 {id} 的受控覆盖率采集配置"));
                }
            }
        }
    }
    Ok(())
}

// AM-CONTRACT PC-02: 选择当前仓库的正式代码发布检查，准备阶段沿原检查范围。
pub(super) fn publication_checks<'a>(
    state: &'a WorkflowState, task: &crate::run_checkpoint::RunTask,
) -> Option<&'a PublicationChecks> {
    if state.config.task_type != "code" || crate::development_sequence::preparing(task) {
        return None;
    }
    state.project_policies.get(&state.active_repository)?.publication_checks.as_ref()
}

// AM-CONTRACT PC-03: 从当前候选的 Tool 结果索引每类发布检查和真实运行证据。
pub(super) fn publication_check_evidence(
    policy: &PublicationChecks, gate: &Value,
) -> Result<BTreeMap<String, Value>, String> {
    let checks = gate["checks"].as_array().ok_or("缺少发布检查结果")?;
    policy.check_ids().into_iter().map(|(category, id)| {
        let mut matches = checks.iter().filter(|row| row["check_id"] == id);
        let result = matches.next().filter(|row| row["passed"] == true && row["exit_code"] == 0
            && row["command"].as_str().is_some_and(|command| !command.trim().is_empty())
            && row["artifact_paths"].as_array().is_some_and(|paths| {
                ["stdout", "stderr"].iter().all(|field| {
                    row[*field].as_str().is_some_and(|path| paths.contains(&row[*field])
                        && gate["artifact_hashes"][path].is_string())
                })
            }))
            .filter(|_| matches.next().is_none())
            .ok_or_else(|| format!("发布检查 {category} 缺少 {id} 的候选通过回执"))?;
        Ok((category.to_owned(), json!({"check_id":id,"exit_code":result["exit_code"],
            "stdout":result["stdout"],"stderr":result["stderr"]})))
    }).collect()
}

pub(crate) fn verify_current(state: &WorkflowState) -> Result<(), String> {
    let main = state.repository("main")?;
    let root = state
        .directory_project
        .as_ref()
        .map_or(main.source_root.as_path(), |project| &project.path);
    let current = read_policies(&state.config, root)?;
    if current != state.project_policies {
        return Err(
            "项目流水线策略已新增、移除或变更，原候选与回执已保留，请按当前策略创建受控续接任务"
                .into(),
        );
    }
    validate(&state.config, &current)
}

pub(super) fn candidate_scope(
    state: &WorkflowState,
    base: &str,
    candidate: &str,
) -> Result<Option<Value>, String> {
    candidate_scope_with(state, base, candidate, git_output)
}

fn candidate_scope_with(
    state: &WorkflowState,
    base: &str,
    candidate: &str,
    mut output: impl FnMut(&Path, &[&str]) -> Result<String, String>,
) -> Result<Option<Value>, String> {
    let Some(policy) = state.project_policies.get(&state.active_repository) else {
        return Ok(None);
    };
    let names = output(
        &state.workspace,
        &[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            base,
            candidate,
            "--",
        ],
    )?;
    let coverage_tests: Vec<_> = state
        .config
        .coverage_collectors
        .values()
        .flat_map(crate::coverage_collection::Collector::test_files)
        .collect();
    let mut invalid: Vec<_> = names
        .split_terminator('\0')
        .filter(|path| {
            if includes(path, FILE)
                || coverage_tests.iter().any(|test| includes(path, test))
                || policy
                    .protected_paths
                    .iter()
                    .any(|protected| includes(path, protected))
            {
                return true;
            }
            match state.config.task_type.as_str() {
                "design" => !includes(path, "design"),
                "documentation" => {
                    !Path::new(path)
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ["md", "mdx", "rst", "adoc", "txt"].contains(&ext))
                        || policy.coverage.as_ref().is_some_and(|coverage| {
                            coverage.sources().any(|scope| includes(path, scope))
                        })
                }
                _ => policy.coverage.as_ref().is_some_and(|coverage| {
                    !coverage
                        .sources()
                        .chain(&coverage.exempt_paths)
                        .any(|scope| includes(path, scope))
                }),
            }
        })
        .take(40)
        .collect();
    let statistics;
    if let Some(coverage) = policy
        .coverage
        .as_ref()
        .filter(|_| state.config.task_type == "code")
    {
        statistics = output(
            &state.workspace,
            &[
                "diff",
                "--numstat",
                "--no-renames",
                "--no-ext-diff",
                "--no-textconv",
                "--diff-filter=AMT",
                "-z",
                base,
                candidate,
                "--",
            ],
        )?;
        invalid.extend(
            statistics
                .split_terminator('\0')
                .filter_map(|row| {
                    row.strip_prefix("-\t-\t").filter(|path| {
                        coverage.sources().any(|scope| includes(path, scope))
                    })
                })
                .take(40usize.saturating_sub(invalid.len())),
        );
    }
    Ok(Some(json!({
        "check_id":"project-pipeline:scope",
        "passed":invalid.is_empty(),
        "paths":invalid,
        "detail":if invalid.is_empty() {"改动符合项目流水线策略"} else {"存在未授权路径或无法测量行覆盖率的生产文件"}
    })))
}

// AM-CONTRACT PCG-03: 当前代码仓库按每个检查生成冻结的 100% 行覆盖门禁。
pub(super) fn coverage_rules(
    state: &WorkflowState,
) -> Vec<crate::workflow_contract::DiffCoverage> {
    if state.config.task_type != "code" {
        return Vec::new();
    }
    state
        .project_policies
        .get(&state.active_repository)
        .and_then(|policy| policy.coverage.as_ref())
        .into_iter()
        .flat_map(Coverage::groups)
        .map(|(id, paths)| crate::workflow_contract::DiffCoverage {
            check_id: id.to_owned(),
            paths: paths.to_vec(),
            minimum_percent: 100,
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    ref_requirement: String,
    check_id: String,
}

pub(super) fn verify_acceptance(
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    report: &Value,
    tree: &str,
    automatic: bool,
) -> Result<(), String> {
    if state.project_policies.is_empty() {
        return Ok(());
    }
    let gate = checkpoint.receipts.get(crate::workflow_contract::GATE)
        .ok_or("严格交付缺少与当前项目、候选和验收版本匹配的客观检查")?;
    if !crate::workflow_contract::verified(checkpoint)
        || gate["tree"] != tree
        || gate["repository"] != state.active_repository
    {
        return Err("严格交付缺少与当前项目、候选和验收版本匹配的客观检查".into());
    }
    if automatic {
        return Ok(());
    }
    let task = checkpoint.next_pending().ok_or("缺少待交付派单")?;
    let requirements = crate::workflow_contract::requirements_for(checkpoint, task)?;
    let links: Vec<Evidence> = serde_json::from_value(report["acceptance_evidence"].clone())
        .map_err(|_| "report-format: Reviewer 须为每条需求填报验收证据 acceptance_evidence")?;
    let linked: BTreeMap<_, _> = links
        .iter()
        .map(|link| (link.ref_requirement.as_str(), link.check_id.as_str()))
        .collect();
    if linked.len() != links.len() || linked.len() != requirements.len() {
        return Err("report-format: 每条当前需求须对应一条验收证据，需求编号不能重复".into());
    }
    let passed: std::collections::BTreeSet<_> = gate["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["passed"] == true)
        .filter_map(|row| row["check_id"].as_str())
        .collect();
    for requirement in requirements {
        if !linked.get(requirement.id.as_str()).is_some_and(|check| {
            passed.contains(check) && requirement.check_ids.iter().any(|id| id == check)
        }) {
            return Err(format!(
                "report-format: 需求 {} 须引用当前候选已通过且关联到该需求的检查",
                requirement.id
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_validation_rejects_unknown_versions_and_unbound_project_checks() {
        let root = std::env::temp_dir().join(format!(
            "am-pipeline-admission-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let subdirectory = root.join("src");
        fs::create_dir_all(&subdirectory).unwrap();
        let path = root.join(FILE);
        assert!(load(&path).unwrap().is_none());
        assert!(load(&root.join("missing/child")).unwrap().is_none());
        fs::write(&path, b"{}").unwrap();
        assert!(load(&path.join("child")).unwrap_err().contains("无法读取"));
        assert!(load(&path).unwrap_err().contains("无效"));
        fs::write(&path, vec![b' '; MAX_POLICY_BYTES + 1]).unwrap();
        assert!(load(&path).unwrap_err().contains("64 KiB"));
        save_json(&path, &json!({"version":3})).unwrap();
        assert!(load(&path).unwrap_err().contains("版本"));
        save_json(
            &path,
            &json!({"version":1,"coverage":{
                "check_id":"coverage","source_paths":["src"],"exempt_paths":["src/tests"]
            }}),
        )
        .unwrap();
        assert!(load(&path).unwrap_err().contains("路径"));
        save_json(
            &path,
            &json!({"version":1,"required_checks":["tests"],"coverage":{
                "check_id":"coverage","source_paths":["src"]
            }}),
        )
        .unwrap();
        assert!(guard_command(&subdirectory)
            .unwrap_err()
            .contains("上级目录"));
        let mut config: AgentTask = serde_json::from_value(json!({
            "cwd":root,"requirement":"交付代码","worker":{},"reviewer":{}
        }))
        .unwrap();
        let policy = read_policies(&config, &root).unwrap();
        assert!(validate(&config, &policy)
            .unwrap_err()
            .contains("选择新功能"));
        config.development_kind = Some(DevelopmentKind::Feature);
        assert!(validate(&config, &policy)
            .unwrap_err()
            .contains("缺少策略规定的检查"));
        config.checks.insert("tests".into(), "run tests".into());
        assert!(validate(&config, &policy)
            .unwrap_err()
            .contains("受控覆盖率"));
        let mut missing_coverage = policy.clone();
        missing_coverage.get_mut("main").unwrap().coverage = None;
        assert!(validate(&config, &missing_coverage)
            .unwrap_err()
            .contains("缺少代码覆盖范围"));
        let mut missing_checks = policy.clone();
        missing_checks
            .get_mut("main")
            .unwrap()
            .required_checks
            .clear();
        assert!(validate(&config, &missing_checks)
            .unwrap_err()
            .contains("至少一项必验检查"));
        config.task_type = "deployment".into();
        assert!(validate(&config, &policy).unwrap_err().contains("部署产物"));
        config.task_type = "design".into();
        validate(&config, &policy).unwrap();
        config.repositories.insert("other".into(), subdirectory);
        assert!(validate(&config, &policy).unwrap_err().contains("附加仓库"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn test_counts_require_a_report_with_enough_passed_tests_and_bounded_skips() {
        let root = std::env::temp_dir().join(format!(
            "am-pipeline-counts-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let report_path = root.join("report.json");
        let receipt_path = root.join("receipt.json");
        let rule = TestReport {
            minimum_executed: 3,
            maximum_skipped: 1,
        };
        assert!(rule
            .verify(&report_path, &receipt_path)
            .unwrap_err()
            .contains("缺少"));
        fs::create_dir(&report_path).unwrap();
        assert!(rule
            .verify(&report_path, &receipt_path)
            .unwrap_err()
            .contains("普通文件"));
        fs::remove_dir(&report_path).unwrap();
        for invalid in [
            r#"{"passed":3,"failed":0,"skipped":0,"extra":1}"#,
            r#"{"passed":-1,"failed":0,"skipped":0}"#,
            "{}",
            "invalid",
        ] {
            fs::write(&report_path, invalid).unwrap();
            assert!(rule
                .verify(&report_path, &receipt_path)
                .unwrap_err()
                .contains("字段无效"));
            assert!(!receipt_path.exists(), "无效统计不能创建验收回执");
        }
        fs::write(&report_path, vec![b' '; 4097]).unwrap();
        assert!(rule
            .verify(&report_path, &receipt_path)
            .unwrap_err()
            .contains("4 KiB"));
        for (passed, failed, skipped) in [(0, 0, 0), (3, 1, 0), (3, 0, 2)] {
            let report = json!({"passed":passed,"failed":failed,"skipped":skipped});
            save_json(&report_path, &report).unwrap();
            assert!(rule
                .verify(&report_path, &receipt_path)
                .unwrap_err()
                .contains("未达标"));
            assert_eq!(
                serde_json::from_slice::<Value>(&fs::read(&receipt_path).unwrap()).unwrap(),
                report
            );
        }
        let report = json!({"passed":3,"failed":0,"skipped":1});
        save_json(&report_path, &report).unwrap();
        rule.verify(&report_path, &receipt_path).unwrap();
        #[cfg(unix)]
        {
            let alias = root.join("alias.json");
            fs::hard_link(&report_path, alias).unwrap();
            assert!(rule
                .verify(&report_path, &receipt_path)
                .unwrap_err()
                .contains("硬链接"));
        }
        fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
#[path = "project_pipeline_tests.rs"]
pub(super) mod edge_tests;
