// AM-CONTRACT BASE1: 仅对未改变的已冻结需求允许green_checks；新功能与Bug新增检查保留红灯；真实执行并保存回执；runner按批准collector采集。 验收：FIX1、FIX2
// AM-CONTRACT PCG-04: 在开发候选上实际采集每组已变更源码的覆盖率。
// AM-CONTRACT PCG-05: 在合入候选上重新采集每组已变更源码的覆盖率。
//! Coordinator-owned checks against the exact submitted Git tree.
use super::*;
use crate::workflow_contract;
use std::collections::{BTreeMap, BTreeSet};

#[path = "baseline_comparison.rs"]
mod baseline;
#[path = "diff_coverage.rs"]
mod diff_coverage;

const COLLECTORS: &str = "/contract/coverage-collectors";

pub(super) fn freeze_collectors(
    state: &WorkflowState,
    checkpoint: &mut RunCheckpoint,
) -> Result<(), String> {
    if checkpoint.receipts.contains_key(COLLECTORS) {
        return Ok(());
    }
    let frozen: BTreeMap<_, _> = state
        .config
        .coverage_collectors
        .iter()
        .map(|(id, collector)| collector.freeze().map(|frozen| (id.clone(), frozen)))
        .collect::<Result<_, _>>()?;
    checkpoint.receipts.insert(COLLECTORS.into(), json!(frozen));
    Ok(())
}

pub(super) fn validate_draft(
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    report: &Value,
) -> Result<(), String> {
    if state.config.task_type == "design"
        && report["acceptance_tests"].as_array().is_some_and(|items| !items.is_empty())
    {
        return Err("界面设计使用内置图纸验收，不生成或执行验收脚本".into());
    }
    if let Some(spec) = workflow_contract::draft(report)? {
        if state.config.task_type == "code"
            && checkpoint.phase == RunPhase::Plan
            && report["action"] == "dispatch"
        {
            workflow_contract::validate_new_coverage_rules(checkpoint, &spec)?;
        }
        if !state.project_policies.is_empty() && spec.iter().any(|row| row.check_ids.is_empty()) {
            return Err("严格流水线要求每条验收项至少关联一个客观检查".into());
        }
        let mut commands = spec_commands(state, checkpoint)?;
        let mut configured = checkpoint.clone();
        configured.receipts.insert(workflow_contract::CHECKS.into(), json!(commands));
        commands = workflow_contract::configuration::commands(&configured, report)?;
        workflow_contract::configuration::approve(&mut configured, report)?;
        let repetitions = planned_repetitions(&spec);
        if repetitions
            .values()
            .map(|runs| usize::from(*runs))
            .sum::<usize>()
            > 1000
        {
            return Err("同一冻结版本的复现检查合计最多执行 1000 次".into());
        }
        if spec
            .iter()
            .flat_map(|row| row.precheck_ids.iter().chain(&row.green_checks))
            .any(|id| repetitions.contains_key(id.as_str()))
        {
            return Err("预期失败的复现检查须使用独立编号，不能同时作为基线通过项".into());
        }
        let tests = if matches!(
            checkpoint.phase,
            RunPhase::PlanAssignments | RunPhase::Coverage
        ) {
            workflow_contract::acceptance_tests(
                &json!({"acceptance_tests":checkpoint.receipts.get(workflow_contract::TESTS)}),
            )?
        } else {
            workflow_contract::acceptance_tests(report)?
        };
        let frozen_tests = workflow_contract::acceptance_tests(&json!({
            "acceptance_tests":checkpoint.receipts.get(workflow_contract::TESTS)
        }))?;
        validate_test_shells(&tests)?;
        let known: BTreeSet<_> = tests
            .iter()
            .flat_map(|test| [test.id.clone(), format!("{}:syntax", test.id)])
            .collect();
        if state.config.development_kind == Some(DevelopmentKind::Bugfix)
            && checkpoint.phase == RunPhase::Plan
            && [
                "observed",
                "expected",
                "reproduction",
                "environment",
                "evidence",
            ]
            .iter()
            .any(|field| {
                report["bug"][field]
                    .as_str()
                    .is_none_or(|text| text.trim().is_empty() || text.len() > 8000)
            })
        {
            return Err("Bug 修复须提供 bug.observed、expected、reproduction、environment 和 evidence；缺少信息时返回 wait".into());
        }
        for row in &spec {
            let checks = row.check_ids.iter().filter(|id| state.config.task_type != "design" || *id != design::CHECK);
            for id in checks.chain(&row.precheck_ids) {
                if !commands.contains_key(id) && !known.contains(id) {
                    return Err(format!("冻结需求引用了未登记的检查：{id}"));
                }
            }
        }
        for row in &spec {
            if let Some(coverage) = &row.diff_coverage {
                if !commands.contains_key(&coverage.check_id) {
                    return Err(format!(
                        "增量覆盖率须使用已登记的 LCOV 检查：{}",
                        coverage.check_id
                    ));
                }
                if repetitions.contains_key(coverage.check_id.as_str()) {
                    return Err("LCOV 检查须使用独立编号，不能同时用于预期失败的复现".into());
                }
            }
            if !row.baseline_comparisons.is_empty()
                && (state.config.development_kind != Some(DevelopmentKind::Refactor)
                    || !state.config.repositories.is_empty())
            {
                return Err("基线对比适用于单仓库重构任务".into());
            }
            let preserves_existing = if row.red_checks.is_empty() && !row.green_checks.is_empty() {
                let previous = checkpoint.receipts.get("/contract/spec")
                    .and_then(|spec| spec["requirements"].as_array())
                    .and_then(|rows| rows.iter().find(|previous| previous["id"] == row.id))
                    .map(|previous| serde_json::from_value::<workflow_contract::Requirement>(previous.clone()))
                    .transpose().map_err(err)?;
                previous.is_some_and(|mut previous| {
                    previous.red_checks = row.red_checks.clone();
                    previous.green_checks = row.green_checks.clone();
                    json!(previous) == json!(row)
                        && row.check_ids.iter().all(|id| row.green_checks.contains(id))
                        && row.check_ids.iter().all(|id| {
                            let previous = frozen_tests.iter().find(|test| &test.id == id);
                            let proposed = tests.iter().find(|test| &test.id == id);
                            previous == proposed && (previous.is_some()
                                || checkpoint.receipts.get(workflow_contract::CHECKS).and_then(|checks|checks.get(id)) == commands.get(id).map(|command|json!(command)).as_ref())
                        })
                })
            } else { false };
            match state.config.development_kind {
                Some(DevelopmentKind::Feature) if preserves_existing => {},
                Some(DevelopmentKind::Feature | DevelopmentKind::Bugfix)
                    if row.red_checks.is_empty() =>
                {
                    return Err("新增功能和 Bug 修复须提供基线预期失败检查；仅未改变要求、验收及脚本的既有功能可用 green_checks 保留".into())
                }
                Some(DevelopmentKind::Refactor)
                    if row.green_checks.is_empty() || !row.red_checks.is_empty() =>
                {
                    return Err("重构须为每条不变量或结构目标指定基线通过的特征化检查".into())
                }
                _ => {}
            }
            for path in &row.acceptance_paths {
                if path.is_empty()
                    || path.contains(['\0', '\\', ':'])
                    || Path::new(path).is_absolute()
                    || path
                        .split('/')
                        .any(|part| matches!(part, "." | ".." | "" | ".git"))
                    || !state.workspace.join(path).is_file()
                    || !state
                        .workspace
                        .join(path)
                        .canonicalize()
                        .and_then(|file| {
                            state
                                .workspace
                                .canonicalize()
                                .map(|root| file.starts_with(root))
                        })
                        .unwrap_or(false)
                {
                    return Err(format!("验收测试须为基线工作副本中的现有文件：{path}"));
                }
            }
            if !row.red_checks.is_empty() && row.precheck_ids.is_empty() {
                return Err("失败断言之前须安排通过的编译或语法检查".into());
            }
            if state.config.development_kind.is_some()
                && row.acceptance_paths.is_empty()
                && !row.check_ids.iter().any(|id| known.contains(id))
            {
                return Err("每条需求须列出要冻结保护的基线验收文件".into());
            }
        }
    } else if checkpoint.phase == RunPhase::Plan
        && report["action"] == "dispatch"
        && (workflow_contract::enabled(checkpoint)
            || checkpoint
                .receipts
                .contains_key(workflow_contract::REQUIRED))
    {
        return Err("规划须提供待冻结的结构化 spec".into());
    }
    Ok(())
}

pub(super) fn protected_paths(
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
) -> Result<Vec<String>, String> {
    let mut paths: BTreeSet<_> = state.config.protected_paths.iter().cloned().collect();
    paths.extend([
        ".github", ".gitlab-ci.yml", ".circleci", "Jenkinsfile", ".buildkite",
        "azure-pipelines.yml", "bitbucket-pipelines.yml", project_pipeline::FILE,
    ].into_iter().map(str::to_owned));
    paths.extend(workflow_contract::acceptance_paths(checkpoint));
    if let Some(policy) = state.project_policies.get(&state.active_repository) {
        paths.insert(project_pipeline::FILE.into());
        paths.extend(policy.protected_paths.iter().cloned());
    }
    if state.config.development_kind.is_some() && workflow_contract::enabled(checkpoint) {
        let tracked = git_output(
            &state.workspace,
            &["ls-tree", "-r", "--name-only", "-z", "HEAD"],
        )?;
        paths.extend(
            tracked
                .split_terminator('\0')
                .filter(|path| {
                    let name = path.rsplit('/').next().unwrap_or(path);
                    path.split('/')
                        .any(|part| ["tests", "test", "spec", "__tests__"].contains(&part))
                        || name.starts_with("test_")
                        || name == "tests.rs"
                        || name.ends_with("_test.go")
                        || name.ends_with("_test.py")
                        || name.contains(".test.")
                        || name.contains(".spec.")
                })
                .map(str::to_owned),
        );
    }
    Ok(paths.into_iter().collect())
}

pub(super) fn freeze_draft(
    state: &WorkflowState,
    checkpoint: &mut RunCheckpoint,
    report: &Value,
) -> Result<(), String> {
    let requirements = workflow_contract::draft(report)?
        .ok_or("缺少结构化需求，请在 spec 逐条填写需求和验收标准")?;
    let tests = workflow_contract::acceptance_tests(report)?;
    let commands = spec_commands(state, checkpoint)?;
    let catalog = acceptance::catalog(&state.config);
    let modules = acceptance::module_criteria(&catalog);
    let required = acceptance::requirement_criteria(&catalog);
    let criteria: BTreeSet<_> = modules
        .values()
        .flatten()
        .chain(&required)
        .map(String::as_str)
        .collect();
    let declared: BTreeSet<_> = report["spec"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["criterion_id"].as_str())
        .collect();
    if declared != criteria {
        return Err("结构化 spec 须覆盖登记的验收标准，每条 criterion_id 必须来自验收目录".into());
    }
    if state.config.task_type == "code" && requirements.iter().any(|item| item.check_ids.is_empty()) {
        return Err("代码任务的每条需求都须关联可执行的验收检查".into());
    }
    let requirement_numbers: BTreeMap<_, _> = requirements
        .iter()
        .map(|row| (row.id.clone(), workflow_contract::requirement_number(&row.id)))
        .collect();
    workflow_contract::freeze_requirements(checkpoint, requirements, tests)?;
    freeze_collectors(state, checkpoint)?;
    let version = workflow_contract::version(checkpoint).clone();
    let prior_plan = workflow_contract::planning_spec(checkpoint)
        .filter(|plan| plan["spec_version"] == version);
    let prior_details = prior_plan.map(|plan| plan["worker_details"].clone());
    let require_file_scope = prior_plan.map_or_else(
        || state.config.task_type == "code" &&
            state.project_policies.values().any(project_pipeline::Policy::requires_design_file_scope),
        |plan| plan["require_file_scope"] == true,
    );
    if let Some(receipt) = checkpoint
        .receipts
        .get_mut(workflow_contract::SPEC_CHECK)
        .filter(|receipt| {
            receipt["passed"] == true && receipt["input_revision"] == state.binding.input_revision
        })
    {
        receipt["spec_version"] = version.clone();
    }
    checkpoint.receipts.insert(
        workflow_contract::WORK_PLAN.into(),
        json!({
            "input_revision":state.binding.input_revision,
            "spec_version":version,
            "require_file_scope":require_file_scope,
            "requirement_numbers":requirement_numbers,
            "spec":report["spec"],
            "bug":report["bug"]
        }),
    );
    if state.config.task_type == "code" {
        checkpoint.receipts.get_mut(workflow_contract::WORK_PLAN).expect("saved worker plan")["worker_details"] =
            prior_details.filter(Value::is_object).unwrap_or_else(|| json!({}));
    }
    checkpoint
        .receipts
        .insert(workflow_contract::CHECKS.into(), json!(commands));
    workflow_contract::configuration::approve(checkpoint, report)?;
    checkpoint.phase = RunPhase::PlanAssignments;
    Ok(())
}

pub(super) fn spec_check(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    control: &AtomicU8,
) -> Result<Option<Value>, String> {
    let proposal = checkpoint
        .receipts
        .get(workflow_contract::PROPOSAL)
        .ok_or("缺少待验证需求")?;
    let mut requirements = workflow_contract::draft(proposal)?.ok_or("缺少结构化需求")?;
    let tests = workflow_contract::acceptance_tests(proposal)?;
    let mut retained_checks = None;
    let affected = match workflow_contract::changed_requirements(checkpoint, &requirements, &tests)?
    {
        Some(affected) => Some(affected),
        None if checkpoint.receipts.get(workflow_contract::CHECKS)
            == Some(&json!(state.config.checks)) =>
        {
            workflow_contract::revised_requirements(checkpoint, &requirements, &tests)?
        }
        None => None,
    };
    if let Some(affected) = affected {
        let version = workflow_contract::version(checkpoint)
            .as_str()
            .ok_or("缺少冻结需求版本")?;
        if let Some(prior) = checkpoint
            .receipts
            .get(&format!("{}/{version}", workflow_contract::SPEC_CHECK))
            .filter(|prior| {
                prior["passed"] == true && prior["repository"] == state.active_repository
            })
        {
            requirements.retain(|row| affected.contains(&row.id));
            retained_checks = prior["checks"].as_object().cloned();
        }
    }
    let call_root = directory
        .join("spec-check")
        .join(format!("{:06}", state.calls));
    let root = new_check_attempt(&call_root)?;
    let mut configured = checkpoint.clone();
    configured.receipts.insert(workflow_contract::CHECKS.into(), json!(spec_commands(state, checkpoint)?));
    let mut commands = workflow_contract::configuration::commands(&configured, proposal)?;
    workflow_contract::configuration::approve(&mut configured, proposal)?;
    add_frozen_tests(&root, &tests, &mut commands)?;
    let base = git(&state.workspace, &["rev-parse", "HEAD"])?;
    let tree = git(&state.workspace, &["rev-parse", "HEAD^{tree}"])?;
    let worktree =
        VerifyWorktree::create(&state.workspace, &call_root.join("worktree"), &tree, &base)?;
    let cache = build_cache(state)?;
    let _lease = cache
        .as_deref()
        .map(crate::native_cache::lease)
        .transpose()?;
    let mut runner = CheckRunner::new(
        directory,
        state,
        checkpoint,
        control,
        &worktree.path,
        &root,
        cache.as_deref(),
    );
    runner.candidate_base = Some(&base);
    let repetitions = planned_repetitions(&requirements);
    let mut results = BTreeMap::new();
    let mut failures = vec![];
    for requirement in &requirements {
        for id in requirement
            .precheck_ids
            .iter()
            .chain(&requirement.green_checks)
        {
            let Some(check) = run_baseline_check(&mut runner, &commands, &mut results, id, 1)?
            else {
                return Ok(None);
            };
            if check["passed"] != true {
                failures.push(format!("{id} 基线编译、语法或特征化检查失败"));
            }
        }
        if !failures.is_empty() {
            break;
        }
        for expected in &requirement.red_checks {
            let id = &expected.check_id;
            let Some(check) = run_baseline_check(
                &mut runner,
                &commands,
                &mut results,
                id,
                repetitions[id.as_str()],
            )?
            else {
                return Ok(None);
            };
            if let Some(reason) = check_reproduction(check, expected) {
                failures.push(reason);
            }
        }
        for comparison in &requirement.baseline_comparisons {
            if !baseline::has_observation(&results[&comparison.check_id], &comparison.rule) {
                failures.push(format!(
                    "{} 的基线输出与冻结对比规则不匹配",
                    comparison.check_id
                ));
            }
        }
    }
    if runner.stopped() {
        return Ok(None);
    }
    if candidate_tree(&worktree.path, &root.join("baseline-index"))? != tree {
        failures.push("需求自检修改了基线源码".into());
    }
    for (id, check) in retained_checks.into_iter().flatten() {
        results.entry(id).or_insert(check);
    }
    let result = json!({"base_commit":base,"tree":tree,"repository":state.active_repository,"passed":failures.is_empty(),"failures":failures,"checks":results});
    save_json(&root.join("result.json"), &result).map_err(err)?;
    Ok(Some(result))
}

fn spec_commands(
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
) -> Result<BTreeMap<String, String>, String> {
    let mut commands = state.config.checks.clone();
    if let Some(frozen) = checkpoint
        .receipts
        .get(workflow_contract::CHECKS)
    {
        let frozen: BTreeMap<String, String> =
            serde_json::from_value(frozen.clone()).map_err(err)?;
        commands.extend(frozen);
    }
    Ok(commands)
}

fn attach_coverage(
    checkpoint: &RunCheckpoint,
    runner: &mut CheckRunner<'_>,
    id: &str,
    result: &mut Value,
) {
    let collector = checkpoint
        .receipts
        .get(COLLECTORS)
        .and_then(|collectors| collectors.get(id))
        .cloned()
        .ok_or_else(|| "缺少受控覆盖率采集配置；不能信任检查 stdout 自报的 LCOV".to_owned())
        .and_then(|value| {
            serde_json::from_value::<crate::coverage_collection::FrozenCollector>(value)
                .map_err(err)
        });
    let captured = collector.and_then(|collector| runner.collect_coverage(&collector, result));
    match captured {
        Ok(provenance) => {
            let artifacts = result["artifact_paths"].as_array_mut().unwrap();
            for category in ["binaries", "profiles"] {
                artifacts.extend(
                    provenance[category]
                        .as_object()
                        .into_iter()
                        .flat_map(|paths| paths.keys())
                        .map(|path| json!(path)),
                );
            }
            for execution in provenance["collector_checks"]
                .as_array()
                .into_iter()
                .flatten()
            {
                artifacts.extend(
                    execution["artifact_paths"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .cloned(),
                );
            }
            result["coverage_provenance"] = provenance;
        }
        Err(reason) => result["coverage_error"] = json!(reason),
    }
}

pub(super) fn run(
    directory: &Path,
    state: &mut WorkflowState,
    checkpoint: &mut RunCheckpoint,
    control: &AtomicU8,
) -> Result<Option<Value>, String> {
    let task = checkpoint.next_pending().ok_or("缺少待检查派单")?;
    let captured = state
        .deliveries
        .iter()
        .rev()
        .find(|row| {
            row["kind"] == "candidate"
                && row["task_id"] == task.id
                && row["repository"] == state.active_repository
        })
        .and_then(|row| row["tree"].as_str())
        .ok_or("缺少 Worker 已提交的候选源码树")?
        .to_owned();
    let call_root = directory
        .join("verification")
        .join(format!("{:06}", state.calls));
    let root = new_check_attempt(&call_root)?;
    if candidate_tree(&state.workspace, &root.join("current-index"))? != captured {
        return Err("候选已变化，不能复验其他源码树".into());
    }
    let base_args = ["rev-parse", "HEAD"];
    let base = git(&state.workspace, &base_args)?;
    let patch = root.join("candidate.patch");
    let output = crate::execution::background_command("git")
        .current_dir(&state.workspace)
        .args(["diff", "--no-ext-diff", "--binary", &base, &captured, "--"])
        .stdout(std::process::Stdio::from(
            fs::File::create(&patch).map_err(err)?,
        ))
        .output()
        .map_err(err)?;
    if !output.status.success() {
        return Err(format!(
            "无法生成候选补丁：{}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let mut configured: BTreeMap<String, String> = checkpoint
        .receipts
        .get(workflow_contract::CHECKS)
        .map(|commands| serde_json::from_value(commands.clone()).map_err(err))
        .transpose()?
        .unwrap_or_else(|| state.config.checks.clone());
    let tests = workflow_contract::acceptance_tests(
        &json!({"acceptance_tests":checkpoint.receipts.get(workflow_contract::TESTS)}),
    )?;
    add_frozen_tests(&root, &tests, &mut configured)?;
    let checks = workflow_contract::verification_requirements(checkpoint, task)?;
    let coverage = if crate::development_sequence::preparing(task) {
        Vec::new()
    } else {
        project_pipeline::coverage_rules(state)
    };
    let project_paths: Vec<_> = coverage.iter().flat_map(|rule| rule.paths.clone()).collect();
    let changed = diff_coverage::changed_lines(&state.workspace, &base, &captured, &checks, &project_paths)?;
    let project_coverage = applicable_project_coverage(&coverage, &changed);
    let mut coverage_commands: BTreeSet<_> = checks
        .iter()
        .filter_map(|requirement| {
            requirement
                .diff_coverage
                .as_ref()
                .map(|rule| rule.check_id.as_str())
        })
        .collect();
    let mut ids: BTreeSet<_> = checks
        .iter()
        .flat_map(|row| row.check_ids.iter().cloned())
        .collect();
    for key in ["check_ids", "publication_check_ids"] {
        ids.extend(
            task.contract
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|id| configured.contains_key(*id))
                .map(str::to_owned),
        );
    }
    if task.contract.get("delivery_scope").and_then(Value::as_str) == Some("requirement")
        || (!crate::development_sequence::preparing(task) && !state.config.managed_plan && matches!(
            state.config.development_kind,
            Some(DevelopmentKind::Bugfix | DevelopmentKind::Refactor)
        ))
    {
        ids.extend(configured.keys().cloned());
    }
    // A milestone cannot omit a frozen coverage check for production lines it changes.
    for rule in checks.iter().filter_map(|row| row.diff_coverage.as_ref()) {
        if changed.keys().any(|file| rule.paths.iter().any(|path| project_pipeline::includes(file, path))) {
            ids.insert(rule.check_id.clone());
        }
    }
    let mut results = vec![];
    if let Some(scope) = project_pipeline::candidate_scope(state, &base, &captured)? {
        results.push(scope);
    }
    ids.extend(project_coverage.keys().map(|id| (*id).to_owned()));
    coverage_commands.extend(project_coverage.keys().copied());
    if state.config.task_type == "design" {
        ids.remove(design::CHECK);
    } else if let Some(policy) = state.project_policies.get(&state.active_repository) {
        if task.contract.get("delivery_scope").and_then(Value::as_str) == Some("requirement") {
            ids.extend(policy.required_checks.iter().cloned());
        }
    }
    if let Some(publication) = project_pipeline::publication_checks(state, task) {
        ids.extend(publication.check_ids().map(|(_, id)| id.to_owned()));
    }
    let diff = crate::execution::background_command("git")
        .current_dir(&state.workspace)
        .args(["diff", "--no-ext-diff", "--check", &base, &captured, "--"])
        .output()
        .map_err(err)?;
    results.push(json!({"check_id":"git-diff-check","exit_code":diff.status.code(),"passed":diff.status.success(),
        "detail": String::from_utf8_lossy(if diff.stdout.is_empty() {&diff.stderr} else {&diff.stdout}).chars().take(4000).collect::<String>()}));
    if matches!(
        state.config.development_kind,
        Some(DevelopmentKind::Bugfix | DevelopmentKind::Refactor)
    ) {
        let output = git(
            &state.workspace,
            &["diff", "--no-ext-diff", "--numstat", &base, &captured, "--"],
        )?;
        let (mut lines, mut files) = (0u64, 0);
        for row in output.lines() {
            let mut fields = row.splitn(3, '\t');
            files += 1;
            lines = lines.saturating_add(
                fields
                    .next()
                    .and_then(|count| count.parse::<u64>().ok())
                    .unwrap_or(u64::MAX),
            );
            lines = lines.saturating_add(
                fields
                    .next()
                    .and_then(|count| count.parse::<u64>().ok())
                    .unwrap_or(u64::MAX),
            );
        }
        let (max_files, max_lines) =
            if state.config.development_kind == Some(DevelopmentKind::Bugfix) {
                (12, 400)
            } else {
                (24, 800)
            };
        results.push(json!({"check_id":"change-size","passed":files<=max_files&&lines<=max_lines,
            "detail":format!("候选修改 {files} 个文件、{lines} 行，当前上限为 {max_files} 个文件、{max_lines} 行")}));
    }
    if !ids.is_empty() {
        let worktree = VerifyWorktree::create(
            &state.workspace,
            &call_root.join("worktree"),
            &captured,
            &base,
        )?;
        let cache = build_cache(state)?;
        let _lease = cache
            .as_deref()
            .map(crate::native_cache::lease)
            .transpose()?;
        let mut runner = CheckRunner::new(
            directory,
            state,
            checkpoint,
            control,
            &worktree.path,
            &root,
            cache.as_deref(),
        );
        runner.candidate_base = Some(&base);
        let repetitions = planned_repetitions(&checks);
        for id in &ids {
            let command = configured
                .get(id)
                .ok_or_else(|| format!("冻结的检查 {id} 已从配置移除"))?;
            let Some(mut result) = runner.run(
                id,
                command,
                repetitions.get(id.as_str()).copied().unwrap_or(1),
            )?
            else {
                return Ok(None);
            };
            if coverage_commands.contains(id.as_str()) {
                attach_coverage(checkpoint, &mut runner, id, &mut result);
                let report = diff_coverage::read_report(
                    &result,
                    &worktree.path,
                    &changed,
                    state.config.max_output_bytes,
                );
                for requirement in &checks {
                    if let Some(rule) = requirement
                        .diff_coverage
                        .as_ref()
                        .filter(|rule| rule.check_id == *id)
                    {
                        results.push(diff_coverage::evaluate(
                            &requirement.id,
                            rule,
                            &changed,
                            &report,
                            result["coverage_provenance"]
                                .get("report")
                                .unwrap_or(&result["stdout"]),
                        ));
                    }
                }
                if let Some((name, rule)) = project_coverage.get(id.as_str()) {
                    results.push(diff_coverage::evaluate(
                        name,
                        rule,
                        &changed,
                        &report,
                        &result["coverage_provenance"]["report"],
                    ));
                }
            }
            results.push(result);
        }
        if candidate_tree(&worktree.path, &root.join("verification-index"))? != captured {
            results.push(
                json!({"check_id":"source-tree","passed":false,"detail":"检查修改了候选源码"}),
            );
        }
    }
    if control_signal(directory, control) != 0 {
        return Ok(None);
    }
    let comparisons = baseline::compare(checkpoint, &state.active_repository, &checks, &results);
    results.extend(comparisons);
    if state.config.task_type == "design" {
        let module = if task.contract.get("delivery_scope").is_some_and(|scope| scope == "requirement") {
            design::DELIVERY
        } else {
            task.contract.get("module_id").and_then(Value::as_str).ok_or("缺少设计模块编号")?
        };
        let selected = checkpoint.receipts.get(design::SELECTION).and_then(|item| item["option"].as_str());
        let checked = if task.contract.get("kind").is_some_and(|kind| kind == "verification") {
            design::evidence(&state.workspace, &captured, module, selected)
        } else {
            validate_scope(&state.workspace, &base, &captured, task).and_then(|paths| {
                design::validate_changes(&state.workspace, &paths)?;
                Ok(json!({"changed_artifacts":paths}))
            })
        };
        results.push(match checked {
            Ok(evidence) => {
                let artifact = root.join("design-artifacts.json");
                save_json(&artifact, &json!({
                    "binding":state.binding,"tree":captured,"task_id":task.id,"module":module,
                    "selected":selected,"design":evidence
                }),
                ).map_err(err)?;
                json!({"check_id":design::CHECK,"passed":true,"design":evidence,
                    "command":"Auto Monitor design:artifacts","exit_code":0,
                    "stdout":"","stderr":"","artifact_paths":[artifact]})
            }
            Err(reason) => json!({"check_id":design::CHECK,"passed":false,"detail":reason}),
        });
    }
    let passed = results.iter().all(|result| result["passed"] == true);
    let hashes = delivery::check_artifact_hashes(&results)?;
    let result = json!({"binding":state.binding,"spec_version":workflow_contract::version(checkpoint),"repository":state.active_repository,"task_id":task.id,
        "tree":captured,"patch":patch,"passed":passed,"checks":results,"artifact_hashes":hashes,
        "report":root.join("result.json")});
    save_json(&root.join("result.json"), &result).map_err(err)?;
    Ok(Some(result))
}

fn applicable_project_coverage<'a>(
    rules: &'a [workflow_contract::DiffCoverage],
    changed: &diff_coverage::ChangedLines,
) -> BTreeMap<&'a str, (String, &'a workflow_contract::DiffCoverage)> {
    rules
        .iter()
        .enumerate()
        .filter(|(_, rule)| {
            changed.keys().any(|file| {
                rule.paths.iter().any(|path| project_pipeline::includes(file, path))
            })
        })
        .map(|(index, rule)| {
            let name = if index == 0 {
                "project-policy".into()
            } else {
                format!("project-policy:{}", rule.check_id)
            };
            (rule.check_id.as_str(), (name, rule))
        })
        .collect()
}

pub(super) fn integration_check(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    staged: &delivery::Integration,
    control: &AtomicU8,
) -> Result<Option<Value>, String> {
    let call_root = directory
        .join("integration")
        .join(format!("{:06}", state.calls));
    let root = new_check_attempt(&call_root)?;
    if !workflow_contract::verified(checkpoint)
        || checkpoint.receipts[workflow_contract::GATE]["tree"] != staged.tree
        || git(&state.workspace, &["rev-parse", "HEAD"])? != staged.commit
        || candidate_tree(&state.workspace, &root.join("current-index"))? != staged.tree
    {
        return Err("待合入版本与已审核候选不同，保留工作副本等待核对".into());
    }
    let mut commands = checkpoint
        .receipts
        .get(workflow_contract::CHECKS)
        .map(|commands| serde_json::from_value(commands.clone()).map_err(err))
        .transpose()?
        .unwrap_or_else(|| state.config.checks.clone());
    let project_commands = commands.clone();
    let coverage = project_pipeline::coverage_rules(state);
    let project_paths: Vec<_> = coverage.iter().flat_map(|rule| rule.paths.clone()).collect();
    let changed = diff_coverage::changed_lines(
        &state.workspace,
        &staged.source,
        &staged.tree,
        &[],
        &project_paths,
    )?;
    let project_coverage = applicable_project_coverage(&coverage, &changed);
    let mut tests = workflow_contract::acceptance_tests(
        &json!({"acceptance_tests":checkpoint.receipts.get(workflow_contract::TESTS)}),
    )?;
    let requirements = workflow_contract::frozen_requirements(checkpoint)?;
    let task = checkpoint.next_pending().ok_or("缺少待合入派单")?;
    let applicable_tests = workflow_contract::pipeline::integration_checks(checkpoint, task)?;
    if task.contract.get("delivery_scope").and_then(Value::as_str) != Some("requirement")
        && (state.config.managed_plan
            || task.contract.get("delivery_scope").and_then(Value::as_str) == Some("module")
            || crate::development_sequence::preparing(task))
    {
        commands.retain(|id, _| applicable_tests.contains(id));
    }
    if let Some(policy) = state
        .project_policies
        .get(&state.active_repository)
        .filter(|_| state.config.task_type != "design")
    {
        let mut required: BTreeSet<_> = policy
            .required_checks
            .iter()
            .filter(|id| {
                task.contract.get("delivery_scope").and_then(Value::as_str) == Some("requirement")
                    || applicable_tests.contains(id.as_str())
            })
            .map(String::as_str)
            .collect();
        if let Some(publication) = project_pipeline::publication_checks(state, task) {
            required.extend(publication.check_ids().map(|(_, id)| id));
        }
        required.extend(project_coverage.keys().copied());
        for id in required {
            let command = project_commands
                .get(id)
                .ok_or_else(|| format!("合入缺少冻结的项目检查 {id}"))?;
            commands.insert(id.to_owned(), command.clone());
        }
    }
    tests.retain(|test| applicable_tests.contains(&test.id));
    add_frozen_tests(&root, &tests, &mut commands)?;
    let repetitions = planned_repetitions(&requirements);
    let worktree = VerifyWorktree::checkout(
        &state.workspace,
        &call_root.join("worktree"),
        &staged.commit,
    )?;
    let cache = build_cache(state)?;
    let _lease = cache
        .as_deref()
        .map(crate::native_cache::lease)
        .transpose()?;
    let mut runner = CheckRunner::new(
        directory,
        state,
        checkpoint,
        control,
        &worktree.path,
        &root,
        cache.as_deref(),
    );
    runner.candidate_base = Some(&staged.source);
    let mut results = vec![];
    if let Some(scope) = project_pipeline::candidate_scope(state, &staged.source, &staged.tree)? {
        results.push(scope);
    }
    for (id, command) in commands {
        let count = repetitions.get(id.as_str()).copied().unwrap_or(1);
        let Some(mut result) = runner.run(&id, &command, count)? else {
            return Ok(None);
        };
        if let Some((name, rule)) = project_coverage.get(id.as_str()) {
            attach_coverage(checkpoint, &mut runner, &id, &mut result);
            let report = diff_coverage::read_report(
                &result,
                &worktree.path,
                &changed,
                state.config.max_output_bytes,
            );
            results.push(diff_coverage::evaluate(
                name,
                rule,
                &changed,
                &report,
                &result["coverage_provenance"]["report"],
            ));
        }
        results.push(result);
    }
    if candidate_tree(&worktree.path, &root.join("integration-index"))? != staged.tree {
        results.push(
            json!({"check_id":"source-tree","passed":false,"detail":"合入回归修改了受检源码"}),
        );
    }
    if runner.stopped() {
        return Ok(None);
    }
    let passed = results.iter().all(|result| result["passed"] == true);
    let hashes = delivery::check_artifact_hashes(&results)?;
    let result = json!({"binding":staged.binding,"spec_version":staged.spec_version,
        "repository":staged.repository,"task_id":staged.task_id,"source":staged.source,
        "commit":staged.commit,"tree":staged.tree,"passed":passed,"checks":results,
        "artifact_hashes":hashes,"report":root.join("result.json")});
    save_json(&root.join("result.json"), &result).map_err(err)?;
    Ok(Some(result))
}

pub(super) fn arbitration_check(
    directory: &Path,
    state: &WorkflowState,
    checkpoint: &RunCheckpoint,
    control: &AtomicU8,
) -> Result<Option<Value>, String> {
    let request = workflow_contract::pending_check(checkpoint)?;
    let gate = &checkpoint.receipts[workflow_contract::GATE];
    let tree = gate["tree"].as_str().ok_or("缺少通过门禁的候选")?;
    let call_root = directory
        .join("arbitration-check")
        .join(format!("{:06}", state.calls));
    let root = new_check_attempt(&call_root)?;
    if !workflow_contract::verified(checkpoint)
        || gate["repository"] != state.active_repository
        || candidate_tree(&state.workspace, &root.join("current-index"))? != tree
    {
        return Err("当前源码与已通过门禁的候选不同，无法复验".into());
    }
    let mut commands = serde_json::from_value(
        checkpoint
            .receipts
            .get(workflow_contract::CHECKS)
            .cloned()
            .unwrap_or_else(|| json!(state.config.checks)),
    )
    .map_err(err)?;
    let tests = workflow_contract::acceptance_tests(
        &json!({"acceptance_tests":checkpoint.receipts.get(workflow_contract::TESTS)}),
    )?;
    add_frozen_tests(&root, &tests, &mut commands)?;
    let command = commands
        .get(&request.check_id)
        .ok_or("缺少争议检查对应的冻结命令")?;
    let task = checkpoint.next_pending().ok_or("缺少争议检查对应的派单")?;
    let requirements = workflow_contract::requirements_for(checkpoint, task)?;
    let repetitions = planned_repetitions(&requirements);
    let base = git(&state.workspace, &["rev-parse", "HEAD"])?;
    let worktree =
        VerifyWorktree::create(&state.workspace, &call_root.join("worktree"), tree, &base)?;
    let cache = build_cache(state)?;
    let _lease = cache
        .as_deref()
        .map(crate::native_cache::lease)
        .transpose()?;
    let mut runner = CheckRunner::new(
        directory,
        state,
        checkpoint,
        control,
        &worktree.path,
        &root,
        cache.as_deref(),
    );
    runner.candidate_base = Some(&base);
    let Some(check) = runner.run(
        &request.check_id,
        command,
        repetitions
            .get(request.check_id.as_str())
            .copied()
            .unwrap_or(1),
    )?
    else {
        return Ok(None);
    };
    let source_intact = candidate_tree(&worktree.path, &root.join("verification-index"))? == tree;
    if control_signal(directory, control) != 0 {
        return Ok(None);
    }
    let result = json!({"binding":state.binding,"spec_version":workflow_contract::version(checkpoint),
        "issue_id":request.issue_id,"check_id":request.check_id,"repository":state.active_repository,
        "task_id":task.id,"tree":tree,"passed":check["passed"] == true && source_intact,
        "source_intact":source_intact,"check":check});
    save_json(&root.join("result.json"), &result).map_err(err)?;
    Ok(Some(result))
}

fn add_frozen_tests(
    root: &Path,
    tests: &[workflow_contract::AcceptanceTest],
    commands: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    validate_test_shells(tests)?;
    for test in tests {
        let (run, syntax) = materialize_test(root, test)?;
        for (id, command) in [
            (test.id.clone(), run),
            (format!("{}:syntax", test.id), syntax),
        ] {
            if commands.insert(id.clone(), command).is_some() {
                return Err(format!("验收程序编号与登记检查冲突：{id}"));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_test_shells(tests: &[workflow_contract::AcceptanceTest],
) -> Result<(), String> {
    use workflow_contract::AcceptanceShell;
    if let Some(test) = tests.iter().find(|test| test.shell != AcceptanceShell::native()) {
        let expected = if cfg!(windows) { "powershell" } else { "posix" };
        return Err(format!("验收脚本 {} 与当前系统不匹配，请用 shell={expected} 重写，或引用已登记检查", test.id));
    }
    Ok(())
}

fn materialize_test(
    root: &Path,
    test: &workflow_contract::AcceptanceTest,
) -> Result<(String, String), String> {
    use workflow_contract::AcceptanceShell;
    match test.shell {
        AcceptanceShell::Posix => {
            let path = root.join(format!("{}.sh", test.id));
            fs::write(&path, &test.source).map_err(err)?;
            let path = shlex::try_quote(path.to_str().ok_or("验收脚本路径无效")?).map_err(err)?;
            Ok((format!("/bin/sh {path}"), format!("/bin/sh -n {path}")))
        }
        AcceptanceShell::PowerShell => {
            use base64::Engine;
            let path = root.join(format!("{}.ps1", test.id));
            // Windows PowerShell 5.1 requires a BOM to read Unicode scripts reliably.
            let source = format!("\u{feff}{}", test.source.trim_start_matches('\u{feff}'));
            fs::write(&path, source).map_err(err)?;
            // The path is data, including any quotes or PowerShell metacharacters.
            let encoded = base64::engine::general_purpose::STANDARD.encode(
                crate::paths::external_path(&path).to_str().ok_or("验收脚本路径无效")?,
            );
            let target = format!("$ErrorActionPreference = 'Stop'; $scriptPath = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{encoded}'));");
            let utf8 = "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); $OutputEncoding = [Console]::OutputEncoding;";
            let run = format!("{target} {utf8} & $scriptPath; $succeeded = $?; if ($null -ne $LASTEXITCODE) {{ exit $LASTEXITCODE }}; if ($succeeded) {{ exit 0 }} else {{ exit 1 }}");
            let encoded_command = base64::engine::general_purpose::STANDARD.encode(
                run.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>(),
            );
            Ok((
                format!("& powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand '{encoded_command}'; exit $LASTEXITCODE"),
                format!("{target} {utf8} $tokens = $null; $errors = $null; [void][System.Management.Automation.Language.Parser]::ParseFile($scriptPath, [ref]$tokens, [ref]$errors); if ($errors.Count -gt 0) {{ $errors | ForEach-Object {{ [Console]::Error.WriteLine($_.Message) }}; exit 1 }}; exit 0"),
            ))
        }
    }
}

#[cfg(all(test, windows))]
#[test]
fn generated_powershell_checks_preserve_unicode_and_exit_codes() {
    let root = std::env::temp_dir().join(format!("验收脚本 ' [测试] $ {}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _scratch = Scratch(root.clone());
    let check = |command: &str| {
        crate::execution::background_command("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", command])
            .current_dir(&root)
            .output()
            .unwrap()
    };
    let mut test = workflow_contract::AcceptanceTest {
        id: "A-1".into(),
        source: "if ([int][char]('验收'[0]) -ne 39564) { exit 8 }; exit 0".into(),
        shell: workflow_contract::AcceptanceShell::PowerShell,
    };
    let (run, syntax) = materialize_test(&root, &test).unwrap();
    assert!(check(&syntax).status.success());
    assert!(check(&run).status.success());
    test.source = "[Console]::Error.WriteLine('预期失败'); exit 7".into();
    let (run, _) = materialize_test(&root, &test).unwrap();
    let failed = check(&run);
    assert_eq!(failed.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&failed.stderr).contains("预期失败"));
    test.source = "if (".into();
    let (_, syntax) = materialize_test(&root, &test).unwrap();
    assert_eq!(check(&syntax).status.code(), Some(1));
}

fn new_check_attempt(call_root: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(call_root).map_err(err)?;
    let mut number = 1u64;
    loop {
        let path = call_root.join(format!("attempt-{number:04}"));
        match fs::create_dir(&path) {
            Ok(()) => {
                fs::create_dir(path.join("scratch")).map_err(err)?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                number = number.checked_add(1).ok_or("检查尝试编号超出范围")?;
            }
            Err(error) => return Err(err(error)),
        }
    }
}

pub(super) fn record_publication_evidence(
    state: &mut WorkflowState,
    checkpoint: &mut RunCheckpoint,
    gate: &Value,
) -> Result<(), String> {
    if gate["passed"] != true {
        return Ok(());
    }
    let id = gate["task_id"].as_str().ok_or("检查未绑定到派单")?;
    let tree = gate["tree"].as_str().ok_or("检查未绑定到源码树")?;
    let results = checkpoint
        .receipts
        .get_mut(id)
        .and_then(|report| report["execution_results"].as_array_mut())
        .ok_or("缺少受检 Worker 报告")?;
    for check in gate["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["command"].is_string())
    {
        let check_id = check["check_id"].as_str().ok_or("客观检查编号无效")?;
        let command = check["command"].as_str().unwrap();
        let mut artifacts = check["artifact_paths"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for path in results
            .iter()
            .filter(|row| row["check_id"] == check_id && row["command"] == command)
            .flat_map(|row| row["artifacts"].as_array().into_iter().flatten())
        {
            if !artifacts.contains(path) {
                artifacts.push(path.clone());
            }
        }
        let evidence = json!({"check_id":check_id,"command":command,"status":"passed","exit_code":0,
            "stdout":check["stdout"],"stderr":check["stderr"],"artifacts":artifacts});
        let observed = execution_observation(state, check_id, command, tree)?;
        if !state.execution_receipts.iter().any(|receipt| {
            receipt.repository_id == state.active_repository
                && receipt.source_tree == tree
                && receipt.original == evidence
        }) {
            let mut receipt = crate::execution_evidence::capture(&evidence, tree, observed)?;
            receipt.repository_id = state.active_repository.clone();
            state.execution_receipts.push(receipt);
        }
        results.retain(|row| row["check_id"] != check_id);
        results.push(evidence);
    }
    Ok(())
}

fn planned_repetitions(requirements: &[workflow_contract::Requirement]) -> BTreeMap<&str, u16> {
    let mut counts = BTreeMap::new();
    for check in requirements
        .iter()
        .flat_map(|requirement| &requirement.red_checks)
    {
        let count = counts.entry(check.check_id.as_str()).or_insert(1);
        *count = (*count).max(check.runs);
    }
    counts
}

fn run_baseline_check<'a>(
    runner: &mut CheckRunner<'_>,
    commands: &BTreeMap<String, String>,
    results: &'a mut BTreeMap<String, Value>,
    id: &str,
    runs: u16,
) -> Result<Option<&'a Value>, String> {
    let check = match results.entry(id.to_owned()) {
        std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::btree_map::Entry::Vacant(entry) => {
            let command = commands
                .get(id)
                .ok_or_else(|| format!("缺少基线检查 {id}"))?;
            let Some(check) = runner.run(id, command, runs)? else {
                return Ok(None);
            };
            entry.insert(check)
        }
    };
    Ok(Some(check))
}

fn check_reproduction(check: &Value, expected: &workflow_contract::RedCheck) -> Option<String> {
    let mut failures = 0;
    let runs = check["runs"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(check));
    for row in runs.iter().take(usize::from(expected.runs)) {
        if row["passed"] == true {
            continue;
        }
        let marker_seen = ["stdout", "stderr"].into_iter().any(|key| {
            row[key]
                .as_str()
                .and_then(|path| fs::read_to_string(path).ok())
                .is_some_and(|output| output.contains(&expected.failure_marker))
        });
        if row["exit_code"].as_i64().is_none_or(|code| code == 0)
            || !row["interruption"].is_null()
            || !marker_seen
        {
            return Some(format!("{} 出现了预期断言之外的失败", expected.check_id));
        }
        failures += 1;
    }
    (failures < expected.min_failures).then(|| {
        format!(
            "{} 在 {} 次基线检查中有 {failures} 次按预期失败，要求至少 {} 次",
            expected.check_id, expected.runs, expected.min_failures
        )
    })
}

struct CheckRunner<'a> {
    directory: &'a Path,
    state: &'a WorkflowState,
    checkpoint: &'a RunCheckpoint,
    control: &'a AtomicU8,
    cwd: &'a Path,
    root: &'a Path,
    cache: Option<&'a Path>,
    candidate_base: Option<&'a str>,
    started: Instant,
    next_log: usize,
}

impl<'a> CheckRunner<'a> {
    fn new(
        directory: &'a Path,
        state: &'a WorkflowState,
        checkpoint: &'a RunCheckpoint,
        control: &'a AtomicU8,
        cwd: &'a Path,
        root: &'a Path,
        cache: Option<&'a Path>,
    ) -> Self {
        Self {
            directory,
            state,
            checkpoint,
            control,
            cwd,
            root,
            cache,
            candidate_base: None,
            started: Instant::now(),
            next_log: 0,
        }
    }

    fn remaining(&self) -> f64 {
        self.state.config.max_runtime_seconds as f64
            - self.state.elapsed_seconds
            - self.started.elapsed().as_secs_f64()
    }

    fn stopped(&self) -> bool {
        control_signal(self.directory, self.control) != 0 || self.remaining() <= 0.0
    }

    fn run(&mut self, id: &str, command: &str, count: u16) -> Result<Option<Value>, String> {
        let mut attempts = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            if self.stopped() {
                return Ok(None);
            }
            let run = self.execute(id, command)?;
            self.next_log += 1;
            attempts.push(run);
        }
        if self.stopped() {
            return Ok(None);
        }
        if count == 1 {
            return Ok(attempts.pop());
        }
        let mut summary = attempts
            .iter()
            .find(|attempt| attempt["passed"] != true)
            .unwrap_or(&attempts[0])
            .clone();
        let failure_digests: Vec<_> = attempts
            .iter()
            .filter(|attempt| attempt["passed"] != true)
            .map(|attempt| {
                [
                    &attempt["exit_code"],
                    &attempt["interruption"],
                    &attempt["failure_digest"],
                ]
            })
            .collect();
        if !failure_digests.is_empty() {
            summary["failure_digest"] = json!(crate::execution_evidence::digest(
                json!(failure_digests).to_string().as_bytes()
            ));
        }
        summary["artifact_paths"] = json!(attempts
            .iter()
            .flat_map(|attempt| attempt["artifact_paths"].as_array().into_iter().flatten())
            .collect::<Vec<_>>());
        summary["runs"] = json!(attempts);
        Ok(Some(summary))
    }

    fn execute(&self, id: &str, command: &str) -> Result<Value, String> {
        let Self {
            directory,
            state,
            control,
            cwd,
            root,
            cache,
            next_log: index,
            ..
        } = *self;
        use std::io::Write;
        let stdout = root.join(format!("{index}-stdout.log"));
        let stderr = root.join(format!("{index}-stderr.log"));
        // Open exclusively before launching untrusted code, then retain the
        // handles. Never follow a candidate-created path after it returns.
        let mut stdout_file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&stdout)
            .map_err(err)?;
        let mut stderr_file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&stderr)
            .map_err(err)?;
        let (shell, args): (&str, &[&str]) = if cfg!(windows) {
            (
                "powershell.exe",
                &["-NoProfile", "-NonInteractive", "-Command", command],
            )
        } else {
            ("/bin/sh", &["-c", command])
        };
        let mut environment: BTreeMap<_, _> = state.config.build_environment.clone();
        if let Some(base) = self.candidate_base {
            environment.insert("AUTO_MONITOR_PUBLICATION_BASE".into(), base.to_owned());
        }
        let test_report = state
            .project_policies
            .get(&state.active_repository)
            .and_then(|policy| policy.test_reports.get(id));
        let report_directory = root.join("scratch").join(format!("test-report-{index}"));
        let report_path = report_directory.join("result.json");
        if test_report.is_some() {
            // Each invocation must produce its own report. The runner can read
            // and write scratch, but cannot replace verified receipts in root.
            fs::create_dir(&report_directory).map_err(err)?;
            environment.insert(
                "AUTO_MONITOR_TEST_REPORT".into(),
                report_path.to_string_lossy().into_owned(),
            );
        }
        let profiles = root.join("scratch").join(format!("profiles-{index}"));
        let collect = state.config.coverage_collectors.contains_key(id) || self.checkpoint.receipts.get(COLLECTORS).is_some_and(|collectors| collectors.get(id).is_some());
        if collect {
            fs::create_dir(&profiles).map_err(err)?;
            environment.insert(
                "LLVM_PROFILE_FILE".into(),
                profiles
                    .join("%p-%m.profraw")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        environment.insert(
            "AUTO_MONITOR_EXECUTION_ROOT".into(),
            root.join("scratch").to_string_lossy().into_owned(),
        );
        if let Some(cache) = cache {
            environment
                .entry("CARGO_TARGET_DIR".into())
                .or_insert_with(|| cache.to_string_lossy().into_owned());
        }
        let mut request = ExecutionRequest {
            program: shell.into(),
            args: args.iter().map(|arg| (*arg).into()).collect(),
            cwd: cwd.into(),
            environment: environment
                .into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
        };
        let _guard = crate::native_isolation::isolate_check(
            &mut request,
            root,
            cache,
            &state.config.protected_paths,
        )?;
        let remaining = self.remaining().max(0.01);
        let should_stop = || control_signal(directory, control) != 0;
        let result = run_with_limits(
            &request,
            ExecutionTimeouts {
                turn_timeout: Duration::from_secs_f64(state.config.turn_seconds(remaining)),
                idle_timeout: Duration::from_secs(state.config.idle_timeout_seconds),
            }
            .with_stop_request(&should_stop)
            .with_output_limit(state.config.max_output_bytes)
            .with_process_limits(state.config.process_limits()),
            |_| {},
        )
        .map_err(err)?;
        stdout_file.write_all(&result.stdout).map_err(err)?;
        stderr_file.write_all(&result.stderr).map_err(err)?;
        stdout_file.sync_all().map_err(err)?;
        stderr_file.sync_all().map_err(err)?;
        for (path, file, bytes) in [
            (&stdout, &stdout_file, &result.stdout),
            (&stderr, &stderr_file, &result.stderr),
        ] {
            let metadata = fs::symlink_metadata(path).map_err(err)?;
            if !metadata.file_type().is_file() {
                return Err("检查替换了控制器日志路径，拒绝回执".into());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let original = file.metadata().map_err(err)?;
                if metadata.dev() != original.dev()
                    || metadata.ino() != original.ino()
                    || metadata.nlink() != 1
                {
                    return Err("检查替换或链接了控制器日志文件，拒绝回执".into());
                }
            }
            if crate::execution_evidence::file_hash(path).map_err(err)?
                != crate::execution_evidence::digest(bytes)
            {
                return Err("检查日志与实际捕获输出不一致，拒绝回执".into());
            }
        }
        let mut passed = result.status.success() && result.interruption.is_none();
        let mut artifacts = vec![stdout.clone(), stderr.clone()];
        let mut report_error = None;
        if let Some(rule) = test_report.filter(|_| passed) {
            let receipt = root.join(format!("{index}-test-report.json"));
            if let Err(reason) = rule.verify(&report_path, &receipt) {
                report_error = Some(reason);
                passed = false;
            }
            if receipt.is_file() {
                artifacts.push(receipt);
            }
        }
        let observation = baseline::observe(&result.stdout);
        let failure_digest = (!passed).then(|| {
            crate::execution_evidence::digest(if let Some(reason) = &report_error {
                reason.as_bytes()
            } else if result.stderr.is_empty() {
                &result.stdout
            } else {
                &result.stderr
            })
        });
        Ok(
            json!({"check_id":id,"command":command,"exit_code":result.status.code(),"passed":passed,
        "stdout":stdout,"stderr":stderr,"artifact_paths":artifacts,"interruption":result.interruption,
        "failure_digest":failure_digest,"stdout_observation":observation,"detail":report_error,
        "coverage_profiles":collect.then_some(profiles)}),
        )
    }

    fn collect_coverage(
        &mut self,
        collector: &crate::coverage_collection::FrozenCollector,
        check: &Value,
    ) -> Result<Value, String> {
        if check["passed"] != true {
            return Err("覆盖率测试未通过，未执行可信采集".into());
        }
        collector.verify()?;
        let scratch = self.root.join("scratch");
        let profiles = Path::new(
            check["coverage_profiles"]
                .as_str()
                .ok_or("缺少插桩数据目录")?,
        );
        let checked_file = |path: &Path| -> Result<String, String> {
            let relative = path.strip_prefix(&scratch).map_err(err)?;
            let mut cursor = scratch.clone();
            for part in relative.components() {
                if !matches!(part, std::path::Component::Normal(_)) {
                    return Err("覆盖率产物路径超出执行目录".into());
                }
                cursor.push(part);
                if fs::symlink_metadata(&cursor)
                    .map_err(err)?
                    .file_type()
                    .is_symlink()
                {
                    return Err("覆盖率产物不得使用符号链接".into());
                }
            }
            let metadata = fs::symlink_metadata(path).map_err(err)?;
            if !metadata.is_file() || metadata.len() > 256 * 1024 * 1024 {
                return Err("覆盖率产物不是有效的普通文件或超过上限".into());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if metadata.nlink() != 1 {
                    return Err("覆盖率产物不得使用硬链接".into());
                }
            }
            crate::execution_evidence::file_hash(path)
        };
        let mut raw = BTreeMap::new();
        for entry in fs::read_dir(profiles).map_err(err)? {
            let path = entry.map_err(err)?.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "profraw")
            {
                raw.insert(path.clone(), checked_file(&path)?);
            }
            if raw.len() > 256 {
                return Err("插桩原始数据超过 256 个文件".into());
            }
        }
        if raw.is_empty() {
            return Err("没有实际插桩数据；stdout 中的 LCOV 不能作为覆盖率证据".into());
        }
        let mut binaries = BTreeMap::new();
        for file in &collector.configuration.binaries {
            let path = scratch.join(file);
            binaries.insert(path.clone(), checked_file(&path)?);
        }
        let output = scratch.join(format!("collection-{}", self.next_log));
        fs::create_dir(&output).map_err(err)?;
        let merged = output.join("merged.profdata");
        let quoted = |arguments: Vec<String>| -> Result<String, String> {
            arguments
                .iter()
                .map(|arg| {
                    shlex::try_quote(arg)
                        .map(|arg| arg.into_owned())
                        .map_err(err)
                })
                .collect::<Result<Vec<_>, _>>()
                .map(|args| args.join(" "))
        };
        let mut merge = vec![
            collector
                .configuration
                .profdata
                .to_string_lossy()
                .into_owned(),
            "merge".into(),
            "-sparse".into(),
        ];
        merge.extend(raw.keys().map(|path| path.to_string_lossy().into_owned()));
        merge.extend(["-o".into(), merged.to_string_lossy().into_owned()]);
        let merge_result = self
            .run("llvm-profile-merge", &quoted(merge)?, 1)?
            .ok_or("覆盖率采集被中止")?;
        if merge_result["passed"] != true {
            return Err("LLVM 原始插桩数据无法合并".into());
        }
        let mut export = vec![
            collector.configuration.cov.to_string_lossy().into_owned(),
            "export".into(),
            "--format=lcov".into(),
            format!("--instr-profile={}", merged.display()),
        ];
        for (index, path) in binaries.keys().enumerate() {
            if index > 0 {
                export.push("--object".into());
            }
            export.push(path.to_string_lossy().into_owned());
        }
        let result = self
            .run("llvm-coverage-export", &quoted(export)?, 1)?
            .ok_or("覆盖率采集被中止")?;
        if result["passed"] != true {
            return Err("LLVM 无法导出二进制覆盖率".into());
        }
        collector.verify()?;
        for (path, expected) in raw.iter().chain(&binaries) {
            if checked_file(path)? != *expected {
                return Err("采集期间二进制或插桩数据发生变化".into());
            }
        }
        Ok(
            json!({"kind":"coordinator_llvm","report":result["stdout"],"report_sha256":crate::execution_evidence::file_hash(Path::new(result["stdout"].as_str().unwrap()))?,
            "tools":collector.tools,"binaries":binaries,"profiles":raw,"collector_checks":[merge_result,result]}),
        )
    }
}

struct VerifyWorktree {
    repository: PathBuf,
    path: PathBuf,
}

#[cfg(test)]
#[path = "verification_script_tests.rs"]
mod script_tests;

impl VerifyWorktree {
    fn create(repository: &Path, path: &Path, tree: &str, base: &str) -> Result<Self, String> {
        let output = crate::execution::background_command("git")
            .current_dir(repository)
            .args([
                "-c",
                "user.name=Auto Monitor",
                "-c",
                "user.email=auto-monitor@localhost",
                "-c",
                "commit.gpgsign=false",
                "commit-tree",
                tree,
                "-p",
                base,
                "-m",
                "Auto Monitor verification snapshot",
            ])
            .output()
            .map_err(err)?;
        if !output.status.success() {
            return Err(format!(
                "无法保存候选快照：{}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        let commit = String::from_utf8_lossy(&output.stdout);
        Self::checkout(repository, path, commit.trim())
    }

    fn checkout(repository: &Path, path: &Path, commit: &str) -> Result<Self, String> {
        let path_text = path.to_str().ok_or("验证工作副本路径无效")?;
        if path.exists() {
            git(repository, &["worktree", "remove", "--force", path_text])?;
        }
        git(
            repository,
            &[
                "-c",
                "core.hooksPath=/dev/null",
                "worktree",
                "add",
                "--detach",
                path_text,
                commit,
            ],
        )?;
        Ok(Self {
            repository: repository.into(),
            path: path.into(),
        })
    }
}

impl Drop for VerifyWorktree {
    fn drop(&mut self) {
        if let Some(path) = self.path.to_str() {
            let _ = git(&self.repository, &["worktree", "remove", "--force", path]);
        }
    }
}
