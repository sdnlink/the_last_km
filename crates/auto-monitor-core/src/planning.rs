// AM-CONTRACT H9: 输入派单序号与JSON；返回合法Assignment或PlanIssue；可选after_accept仅continue或coverage，保持既有编号、权限和计划校验；无状态写入；验收HANDOFF1,HANDOFF3
// AM-CONTRACT P4: Assignment::parse仅scaffold/function_contracts支持200显式文件，其余仍20；保留路径、只读和16KiB门，纯校验不写源码。验收PLAN1
//! Validation of complete reviewer plans before assignment dispatch.

use crate::protocol::ProtocolReport;
use crate::storage::{replace_run_file, StorageError};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const DRAFT_FILE: &str = "plan-draft.json";
static DRAFT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

const MAX_ASSIGNMENTS: usize = 200;
const REQUIRED_FIELDS: &[&str] = &[
    "id",
    "module_id",
    "objective",
    "inputs",
    "outputs",
    "boundaries",
    "verification",
    "depends_on",
    "delivery_scope",
    "criterion_ids",
    "check_ids",
    "test_files",
];
const OPTIONAL_FIELDS: &[&str] = &[
    "repository",
    "edit_files",
    "review_test",
    "publication_check_ids",
    "integration_check_ids",
    "after_accept",
    "dispatch_requirements",
    "publication_source_task",
    "development_stage",
    "development_artifact",
    "requirement_number",
];

/// Criteria are explicit IDs from the accepted task ledger and requirement catalog.
/// Every module criterion and every requirement criterion must be covered.
pub struct PlanContext<'a> {
    pub accepted: &'a BTreeMap<&'a str, &'a [&'a str]>,
    pub modules: &'a BTreeMap<&'a str, &'a [&'a str]>,
    pub requirement_criteria: &'a [&'a str],
    /// When supplied, the first assignment must match this registered contract
    /// after normalizing optional fields and duplicate test ownership entries.
    pub expected_first: Option<&'a Value>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanIssue {
    /// JSON path in the report, such as `plan[0].depends_on`.
    pub path: String,
    pub task_id: Option<String>,
    pub message: String,
}

impl fmt::Display for PlanIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.path)?;
        if let Some(id) = &self.task_id {
            write!(f, " ({id})")?;
        }
        write!(f, ": {}", self.message)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanError {
    pub issues: Vec<PlanIssue>,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, issue) in self.issues.iter().enumerate() {
            if index > 0 {
                write!(f, "; ")?;
            }
            write!(f, "{issue}")?;
        }
        Ok(())
    }
}

impl std::error::Error for PlanError {}

impl From<PlanIssue> for PlanError {
    fn from(issue: PlanIssue) -> Self {
        Self {
            issues: vec![issue],
        }
    }
}

/// Planning context kept apart from the executable task ledger.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnapprovedDraft(Value);

impl UnapprovedDraft {
    pub fn report(&self) -> &Value {
        &self.0
    }

    pub fn is_approved(&self) -> bool {
        false
    }

    /// Expand only ID-only references. Unresolved references remain available
    /// for the planner to repair and for complete-plan validation to diagnose.
    pub fn expand_references(&self, tasks: &mut [Value]) {
        let known: BTreeMap<_, _> = self.0["plan"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|task| {
                let object = task.as_object().filter(|object| object.len() > 1)?;
                Some((object.get("id")?.as_str()?, task))
            })
            .collect();
        for task in tasks {
            if let Some(object) = task.as_object().filter(|object| object.len() == 1) {
                if let Some(contract) = object
                    .get("id")
                    .and_then(Value::as_str)
                    .and_then(|id| known.get(id))
                {
                    *task = (*contract).clone();
                }
            }
        }
    }
}

/// Reopen the last draft in a run directory when its input revision matches.
pub fn restore_draft(
    directory: impl AsRef<Path>,
    input_revision: &str,
) -> Result<Option<UnapprovedDraft>, StorageError> {
    let file = match File::open(directory.as_ref().join(DRAFT_FILE)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let report: Value = serde_json::from_reader(file)?;
    let revision = draft_revision(&report)?;
    Ok((revision == input_revision).then_some(UnapprovedDraft(report)))
}

/// Remember a planning report before ordering or validating its contracts.
/// The caller owns the run directory and serializes planning updates.
pub fn remember_draft(
    directory: impl AsRef<Path>,
    report: &ProtocolReport,
) -> Result<UnapprovedDraft, StorageError> {
    let directory = directory.as_ref();
    let mut report = report.value().clone();
    let revision = draft_revision(&report)?;
    if let Some(previous) = restore_draft(directory, revision)? {
        previous.expand_references(report["plan"].as_array_mut().expect("validated draft plan"));
    }

    let (temporary, mut file) = loop {
        let sequence = DRAFT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = directory.join(format!(
            ".{DRAFT_FILE}-{}-{sequence}.tmp",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let result = (|| -> Result<(), StorageError> {
        serde_json::to_writer(&mut file, &report)?;
        file.sync_all()?;
        drop(file);
        replace_run_file(&temporary, &directory.join(DRAFT_FILE))?;
        #[cfg(unix)]
        File::open(directory)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result?;
    Ok(UnapprovedDraft(report))
}

fn draft_revision(report: &Value) -> Result<&str, StorageError> {
    report["input_revision"]
        .as_str()
        .filter(|revision| !revision.trim().is_empty() && report["plan"].is_array())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid planning draft").into())
}

/// Order expanded contracts by their explicit `depends_on` lists.
/// At each step, choose the earliest submitted task whose prerequisites are
/// accepted or already ordered. All contract values are preserved.
pub fn order_plan(tasks: &[Value], accepted: &BTreeSet<&str>) -> Result<Vec<Value>, PlanError> {
    let mut declared = BTreeSet::new();
    let mut pending = Vec::with_capacity(tasks.len());
    for (index, task) in tasks.iter().enumerate() {
        let id = task["id"]
            .as_str()
            .filter(|id| identifier(id))
            .ok_or_else(|| assignment_issue(index, None, "id", "invalid assignment ID"))?;
        if !declared.insert(id) {
            return Err(assignment_issue(index, Some(id), "id", "duplicate assignment ID").into());
        }
        let dependencies =
            strings(&task["depends_on"], 0, MAX_ASSIGNMENTS, 64, false).ok_or_else(|| {
                assignment_issue(
                    index,
                    Some(id),
                    "depends_on",
                    "invalid list or list entries",
                )
            })?;
        pending.push((index, id, dependencies));
    }

    for (index, id, dependencies) in &pending {
        let missing: BTreeSet<_> = dependencies
            .iter()
            .copied()
            .filter(|dependency| !accepted.contains(dependency) && !declared.contains(dependency))
            .collect();
        if !missing.is_empty() {
            return Err(assignment_issue(
                *index,
                Some(id),
                "depends_on",
                format!("undeclared prerequisite IDs: {missing:?}"),
            )
            .into());
        }
    }

    let mut ready = accepted.clone();
    let mut ordered = Vec::with_capacity(tasks.len());
    while !pending.is_empty() {
        let Some(next) = pending
            .iter()
            .position(|(_, _, dependencies)| dependencies.iter().all(|id| ready.contains(id)))
        else {
            let (index, id, _) = &pending[0];
            let remaining: Vec<_> = pending.iter().map(|(_, id, _)| *id).collect();
            return Err(assignment_issue(
                *index,
                Some(id),
                "depends_on",
                format!("dependency cycle blocks: {}", remaining.join(", ")),
            )
            .into());
        };
        let (index, id, _) = pending.remove(next);
        ordered.push(&tasks[index]);
        ready.insert(id);
    }
    Ok(ordered.into_iter().cloned().collect())
}

/// Validate the complete `plan` of an already parsed report in its supplied order.
/// On success, return the original contracts, including optional fields.
pub fn validate_plan<'a>(
    report: &'a ProtocolReport,
    context: &PlanContext<'_>,
) -> Result<&'a [Value], PlanError> {
    validate_plan_inner(report, context, None, None)
}

/// Validate a complete plan including test paths owned by accepted assignments.
///
/// Pass the accepted ledger's `test_files` lists keyed by assignment ID.
/// Pending assignments claim paths in plan order. Check IDs can be reused
/// independently of test ownership.
pub fn validate_plan_with_test_ownership<'a>(
    report: &'a ProtocolReport,
    context: &PlanContext<'_>,
    accepted_test_files: &BTreeMap<&str, &[&str]>,
) -> Result<&'a [Value], PlanError> {
    validate_plan_inner(report, context, Some(accepted_test_files), None)
}

/// Repository IDs scope test ownership; omitted IDs retain single-repository behavior.
pub fn validate_plan_with_repository_test_ownership<'a>(
    report: &'a ProtocolReport,
    context: &PlanContext<'_>,
    accepted_test_files: &BTreeMap<&str, &[&str]>,
    owner_repositories: &BTreeMap<&str, &str>,
) -> Result<&'a [Value], PlanError> {
    validate_plan_inner(
        report,
        context,
        Some(accepted_test_files),
        Some(owner_repositories),
    )
}

// AM-CONTRACT IMC-01: 具备同模块后续只读验收的实现派单可专注前置需求编号。
fn validate_plan_inner<'a>(
    report: &'a ProtocolReport,
    context: &PlanContext<'_>,
    accepted_test_files: Option<&BTreeMap<&str, &[&str]>>,
    owner_repositories: Option<&BTreeMap<&str, &str>>,
) -> Result<&'a [Value], PlanError> {
    let plan = &report.value()["plan"];
    let tasks = plan
        .as_array()
        .filter(|tasks| {
            !tasks.is_empty()
                && tasks.len().saturating_add(context.accepted.len()) <= MAX_ASSIGNMENTS
        })
        .ok_or_else(|| {
            plan_issue(
                "complete plan must contain 1–200 remaining assignments within the run limit",
            )
        })?;
    if reference_json_bytes(plan) > 2 * 1024 * 1024 {
        return Err(plan_issue("complete plan exceeds 2 MiB").into());
    }

    let mut contracts = Vec::with_capacity(tasks.len());
    let mut positions = BTreeMap::new();
    for (index, task) in tasks.iter().enumerate() {
        let contract = Assignment::parse(index, task)?;
        if context.accepted.contains_key(contract.id)
            || positions.insert(contract.id, index).is_some()
        {
            return Err(contract.issue("id", "duplicate assignment ID").into());
        }
        contracts.push(contract);
    }
    if context
        .expected_first
        .is_some_and(|first| normalize_assignment(first) != normalize_assignment(&tasks[0]))
    {
        return Err(contracts[0]
            .issue(
                "",
                "complete plan must start with the exact current/next assignment",
            )
            .into());
    }

    let required: BTreeSet<_> = context
        .requirement_criteria
        .iter()
        .chain(
            context
                .modules
                .values()
                .flat_map(|criteria| criteria.iter()),
        )
        .copied()
        .collect();
    let mut covered: BTreeSet<_> = context
        .accepted
        .values()
        .flat_map(|criteria| criteria.iter().copied())
        .collect();
    let mut issues = Vec::new();
    if let Some(issue) = dependency_cycle(&contracts, &positions) {
        issues.push(issue);
    }
    if let Some(accepted_test_files) = accepted_test_files {
        check_test_ownership(
            &contracts,
            accepted_test_files,
            owner_repositories,
            &mut issues,
        );
    }
    for task in &contracts {
        for dependency in &task.dependencies {
            match positions.get(dependency) {
                Some(&index) if index >= task.index => issues.push(task.issue(
                    "depends_on",
                    format!("forward dependency {dependency:?} must appear earlier"),
                )),
                None if !context.accepted.contains_key(dependency) => issues
                    .push(task.issue("depends_on", format!("missing prerequisite {dependency:?}"))),
                _ => {}
            }
        }
        if task.scope == "requirement" && task.index != tasks.len() - 1 {
            issues.push(task.issue(
                "delivery_scope",
                "requirement delivery must be the final assignment",
            ));
        }
        for criterion in &task.criteria {
            if !required.contains(criterion) {
                issues.push(task.issue(
                    "criterion_ids",
                    format!("unknown acceptance criterion {criterion:?}"),
                ));
            }
        }
        match context.modules.get(task.module) {
            None => {
                issues.push(task.issue("module_id", format!("unknown module {:?}", task.module)))
            }
            Some(own) if !task.criteria.iter().any(|id| own.contains(id)) => {
                let implementation = &tasks[task.index];
                let covered_by_module_verification = implementation["development_stage"] == "implementation"
                    && task.scope == "function"
                    && task.criteria.iter().all(|id| context.requirement_criteria.contains(id))
                    && contracts[task.index + 1..].iter().any(|later| {
                        let contract = &tasks[later.index];
                        later.module == task.module && later.repository == task.repository
                            && later.scope == "module" && contract["kind"] == "verification"
                            && later.dependencies.contains(&task.id)
                            && own.iter().all(|id| later.criteria.contains(id))
                    });
                if !covered_by_module_verification {
                    issues.push(task.issue(
                        "criterion_ids",
                        format!("must reference its own module criteria for {:?}", task.module),
                    ));
                }
            }
            _ => {}
        }
        covered.extend(task.criteria.iter().copied());
    }
    let last = contracts.last().expect("nonempty plan");
    if last.scope != "requirement" {
        issues.push(last.issue(
            "delivery_scope",
            "complete plan must end with requirement verification/delivery",
        ));
    }
    let uncovered: Vec<_> = required.difference(&covered).copied().collect();
    if !uncovered.is_empty() {
        issues.push(plan_issue(format!(
            "unplanned acceptance criteria: {}",
            uncovered.join(", ")
        )));
    }
    if issues.is_empty() {
        Ok(tasks)
    } else {
        Err(PlanError { issues })
    }
}

fn check_test_ownership(
    contracts: &[Assignment<'_>],
    accepted_test_files: &BTreeMap<&str, &[&str]>,
    owner_repositories: Option<&BTreeMap<&str, &str>>,
    issues: &mut Vec<PlanIssue>,
) {
    let mut test_owners = BTreeMap::new();
    for (&owner, &paths) in accepted_test_files {
        for &path in paths {
        let repository = owner_repositories
                .and_then(|repos| repos.get(owner))
                .copied()
                .unwrap_or("main");
            test_owners.insert((repository, path), owner);
        }
    }
    for task in contracts {
        for &path in &task.test_files {
            let owner = *test_owners
                .entry((task.repository, path))
                .or_insert(task.id);
            if owner != task.id {
                issues.push(task.issue(
                    "test_files",
                    format!(
                        "{path:?} already belongs to {owner}. Reference its regression check in check_ids or choose a distinct path for a new test. Use edit_files only for authorized additions to an existing test; preserve its assertions."
                    ),
                ));
            }
        }
    }
}

fn plan_issue(message: impl Into<String>) -> PlanIssue {
    PlanIssue {
        path: "plan".into(),
        task_id: None,
        message: message.into(),
    }
}

struct Assignment<'a> {
    index: usize,
    id: &'a str,
    module: &'a str,
    scope: &'a str,
    dependencies: Vec<&'a str>,
    criteria: Vec<&'a str>,
    test_files: Vec<&'a str>,
    repository: &'a str,
}

impl<'a> Assignment<'a> {
    fn issue(&self, field: &str, message: impl Into<String>) -> PlanIssue {
        assignment_issue(self.index, Some(self.id), field, message)
    }

    fn parse(index: usize, value: &'a Value) -> Result<Self, PlanIssue> {
        let id = value["id"].as_str();
        let issue = |field, message: &str| assignment_issue(index, id, field, message);
        let task = value
            .as_object()
            .ok_or_else(|| issue("", "assignment must be an object"))?;
        let variant = match task.get("kind") {
            None => &["file", "symbol"][..],
            Some(kind) if kind == "integration" => {
                &["kind", "integration_scope", "atomic_reason", "targets"][..]
            }
            Some(kind) if kind == "verification" => &["kind", "file", "symbol"][..],
            _ => return Err(issue("kind", "expected integration or verification")),
        };
        for &key in REQUIRED_FIELDS.iter().chain(variant) {
            if !task.contains_key(key) {
                return Err(issue(key, "required field is missing"));
            }
        }
        for key in task.keys() {
            if !REQUIRED_FIELDS.contains(&key.as_str())
                && !variant.contains(&key.as_str())
                && !OPTIONAL_FIELDS.contains(&key.as_str())
            {
                return Err(assignment_issue(index, id, key, "unknown field"));
            }
        }
        let id = id
            .filter(|id| identifier(id))
            .ok_or_else(|| issue("id", "invalid assignment ID"))?;
        if let Some(repository) = task.get("repository") {
            if !repository.as_str().is_some_and(|name| {
                !name.is_empty()
                    && name.len() <= 64
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            }) {
                return Err(issue("repository", "invalid repository name"));
            }
        }
        let module = task["module_id"]
            .as_str()
            .filter(|id| identifier(id))
            .ok_or_else(|| issue("module_id", "invalid module ID"))?;
        let scope = task["delivery_scope"]
            .as_str()
            .filter(|scope| matches!(*scope, "function" | "module" | "requirement"))
            .ok_or_else(|| issue("delivery_scope", "invalid delivery scope"))?;
        for field in ["objective", "inputs", "outputs"] {
            if !precise_text(&task[field], 2000) {
                return Err(issue(
                    field,
                    "expected nonblank text up to 2000 characters without NUL",
                ));
            }
        }
        let list = |key, min, max, chars, distinct| {
            strings(&task[key], min, max, chars, distinct)
                .ok_or_else(|| issue(key, "invalid list or list entries"))
        };
        list("boundaries", 1, 20, 1500, false)?;
        let verification = list("verification", 1, 20, 1500, false)?;
        validate_assertions(&verification).map_err(|message| issue("verification", message))?;
        let dependencies = list("depends_on", 0, MAX_ASSIGNMENTS, 64, true)?;
        if let Some(dependency) = dependencies.iter().find(|id| !identifier(id)) {
            return Err(assignment_issue(
                index,
                Some(id),
                "depends_on",
                format!("invalid prerequisite ID {dependency:?}"),
            ));
        }
        let criteria = list("criterion_ids", 1, 512, 512, true)?;
        let checks = list("check_ids", 1, 200, 512, true)?;
        let tests = list("test_files", 0, 30, 512, true)?;

        if value["kind"] == "integration" {
            if !value["integration_scope"].as_str().is_some_and(identifier) {
                return Err(issue("integration_scope", "invalid integration scope ID"));
            }
            if !precise_text(&value["atomic_reason"], 1500) {
                return Err(issue(
                    "atomic_reason",
                    "explain why targets must change together",
                ));
            }
            let targets = value["targets"]
                .as_array()
                .filter(|entries| (2..=4).contains(&entries.len()))
                .ok_or_else(|| issue("targets", "integration requires 2–4 targets"))?;
            let mut files = BTreeSet::new();
            for (position, target) in targets.iter().enumerate() {
                let invalid = |field, message| {
                    assignment_issue(
                        index,
                        Some(id),
                        &format!("targets[{position}]{field}"),
                        message,
                    )
                };
                if !exact_keys(target, &["file", "symbol"]) {
                    return Err(invalid("", "target requires file and symbol"));
                }
                let file = target["file"]
                    .as_str()
                    .filter(|file| target_path(file))
                    .ok_or_else(|| invalid(".file", "expected a project-relative file"))?;
                if !valid_symbol(&target["symbol"]) {
                    return Err(invalid(".symbol", "expected one qualified function symbol"));
                }
                if !files.insert(file) {
                    return Err(invalid(
                        ".file",
                        "integration targets must use distinct files",
                    ));
                }
            }
        } else {
            if !value["file"].as_str().is_some_and(target_path) {
                return Err(issue("file", "expected a project-relative file"));
            }
            if !valid_symbol(&value["symbol"]) {
                return Err(issue("symbol", "expected one qualified function symbol"));
            }
        }

        let read_only = value["kind"] == "verification";
        if let Some(number) = task.get("requirement_number") {
            if value["development_stage"] != "implementation"
                || !number.as_str().is_some_and(|id| crate::workflow_contract::is_numbered(id, "T-"))
            {
                return Err(issue("requirement_number", "expected a single implementation requirement ID (T-number)"));
            }
        }
        if task.get("development_stage").is_some_and(|value|!value.is_null()) || task.get("development_artifact").is_some_and(|value|!value.is_null()) {
            crate::development_sequence::fields(value).map_err(|error| issue("development_stage", &error))?;
        }
        if read_only && !tests.is_empty() {
            return Err(issue(
                "test_files",
                "verification assignments cannot write test files",
            ));
        }
        if task.contains_key("edit_files") {
            let limit = if matches!(value["development_stage"].as_str(), Some("scaffold" | "function_contracts")) { 200 } else { 20 };
            let edits = list("edit_files", 0, limit, 512, true)?;
            if !edits.is_empty()
                && (task.contains_key("kind") || edits.iter().any(|file| !exact_path(file)))
            {
                return Err(issue(
                    "edit_files",
                    "expected exact project-relative paths for an implementation assignment",
                ));
            }
        }
        let publication = if task.contains_key("publication_check_ids") {
            list("publication_check_ids", 0, 200, 512, true)?
        } else {
            Vec::new()
        };
        if task.contains_key("integration_check_ids") {
            let selected=list("integration_check_ids",1,200,512,true)?;
            if selected.iter().any(|id|!checks.contains(id)) || publication.iter().any(|id|!selected.contains(id)) {
                return Err(issue("integration_check_ids","expected a nonempty subset of check_ids including publication checks"));
            }
        }
        if task.get("after_accept").is_some_and(|value|!matches!(value.as_str(),Some("continue"|"coverage"))) {
            return Err(issue("after_accept","expected continue or coverage"));
        }
        if publication.iter().any(|check| !checks.contains(check)) {
            return Err(issue(
                "publication_check_ids",
                "expected checks selected from check_ids",
            ));
        }
        if let Some(source) = task
            .get("publication_source_task")
            .filter(|source| !source.is_null())
        {
            if !source.as_str().is_some_and(|id| dependencies.contains(&id))
                || !read_only
                || scope != "function"
                || publication.is_empty()
            {
                return Err(issue("publication_source_task", "historical publication verification requires a direct prerequisite and publication checks"));
            }
        }
        if let Some(dispatch) = task
            .get("dispatch_requirements")
            .filter(|dispatch| !dispatch.is_null())
        {
            if read_only {
                return Err(issue(
                    "dispatch_requirements",
                    "verification assignments cannot request write dispatch",
                ));
            }
            validate_dispatch(dispatch, &publication)
                .map_err(|(field, message)| assignment_issue(index, Some(id), field, message))?;
        }
        if let Some(test) = task.get("review_test").filter(|test| !test.is_null()) {
            if !exact_keys(test, &["path", "source"])
                || !test["path"]
                    .as_str()
                    .is_some_and(|path| tests.contains(&path))
                || !test["source"].as_str().is_some_and(|source| {
                    !source.trim().is_empty() && !source.contains('\0') && source.len() <= 8192
                })
            {
                return Err(issue(
                    "review_test",
                    "expected a declared test path and 1–8192 bytes of source",
                ));
            }
        }
        if normalized_assignment_bytes(task, &tests) > 16_000 {
            return Err(issue("", "assignment exceeds 16 KiB"));
        }
        Ok(Self {
            index,
            id,
            module,
            scope,
            dependencies,
            criteria,
            test_files: tests,
            repository: task
                .get("repository")
                .and_then(Value::as_str)
                .unwrap_or("main"),
        })
    }
}

fn assignment_issue(
    index: usize,
    task_id: Option<&str>,
    field: &str,
    message: impl Into<String>,
) -> PlanIssue {
    let mut path = format!("plan[{index}]");
    if !field.is_empty() {
        path.push('.');
        path.push_str(field);
    }
    PlanIssue {
        path,
        task_id: task_id.map(str::to_owned),
        message: message.into(),
    }
}

fn identifier(text: &str) -> bool {
    text.len() <= 64
        && text
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

fn precise_text(value: &Value, max: usize) -> bool {
    value.as_str().is_some_and(|text| {
        !text.trim().is_empty() && !text.contains('\0') && text.chars().count() <= max
    })
}

fn strings(
    value: &Value,
    min: usize,
    max: usize,
    chars: usize,
    distinct: bool,
) -> Option<Vec<&str>> {
    let items = value
        .as_array()
        .filter(|items| (min..=max).contains(&items.len()))?;
    let mut seen = BTreeSet::new();
    items
        .iter()
        .map(|item| {
            let text = item.as_str()?;
            (!text.trim().is_empty()
                && !text.contains('\0')
                && text.chars().count() <= chars
                && (!distinct || seen.insert(text)))
            .then_some(text)
        })
        .collect()
}

fn target_path(path: &str) -> bool {
    // Check both native path syntaxes so a contract means the same on every host.
    let mut components = path.split(['/', '\\']);
    let head = components.next().unwrap_or_default();
    !head.is_empty()
        && !head.contains(':')
        && !path.trim().is_empty()
        && path.chars().count() <= 2000
        && !path.contains(['*', '?', '[', ']', '\r', '\n', '\0'])
        && !path.split(['/', '\\']).any(|part| part == "..")
        && path
            .split(['/', '\\'])
            .any(|part| !part.is_empty() && part != ".")
}

fn exact_path(path: &str) -> bool {
    target_path(path)
        && path
            .split(['/', '\\'])
            .all(|part| !part.is_empty() && part != ".")
        && !path.chars().any(|character| character < ' ')
}

fn valid_symbol(value: &Value) -> bool {
    precise_text(value, 2000)
        && !value
            .as_str()
            .unwrap()
            .contains(|c: char| c.is_whitespace() || ",;，；*?".contains(c))
}

fn exact_keys(value: &Value, keys: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
    })
}

fn validate_dispatch(
    value: &Value,
    publication: &[&str],
) -> Result<(), (&'static str, &'static str)> {
    if !exact_keys(value, &["workspace", "tests"]) {
        return Err(("dispatch_requirements", "expected workspace and tests"));
    }
    if !matches!(
        value["workspace"].as_str(),
        Some("task_workspace" | "project_worktree")
    ) {
        return Err(("dispatch_requirements.workspace", "invalid workspace type"));
    }
    let tests = value["tests"]
        .as_array()
        .filter(|items| items.len() <= 20)
        .ok_or((
            "dispatch_requirements.tests",
            "expected at most 20 test bindings",
        ))?;
    let mut seen = BTreeSet::new();
    for test in tests {
        let valid = exact_keys(test, &["check_id", "path", "blob"])
            && test["check_id"].as_str().is_some_and(|id| {
                id.strip_prefix("check:").is_some_and(|digits| {
                    (1..=4).contains(&digits.len())
                        && !digits.starts_with('0')
                        && digits.bytes().all(|byte| byte.is_ascii_digit())
                }) && publication.contains(&id)
                    && seen.insert(id)
            })
            && test["path"]
                .as_str()
                .is_some_and(|path| path.chars().count() <= 512 && exact_path(path))
            && test["blob"].as_str().is_some_and(|blob| {
                matches!(blob.len(), 40 | 64)
                    && blob
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            });
        if !valid {
            return Err(("dispatch_requirements.tests", "expected distinct selected publication checks with exact test paths and Git blob IDs"));
        }
    }
    Ok(())
}

// Python's json.dumps with ensure_ascii=False uses UTF-8 and one space after
// each comma and colon. Count the bytes without allocating a second plan.
fn reference_json_bytes(value: &Value) -> usize {
    match value {
        Value::Null => 4,
        Value::Bool(true) => 4,
        Value::Bool(false) => 5,
        Value::Number(number) => number.to_string().len(),
        Value::String(text) => json_string_bytes(text),
        Value::Array(items) => json_container_bytes(items.iter().map(reference_json_bytes)),
        Value::Object(fields) => json_container_bytes(
            fields
                .iter()
                .map(|(key, value)| json_string_bytes(key) + 2 + reference_json_bytes(value)),
        ),
    }
}

fn json_string_bytes(text: &str) -> usize {
    2 + text
        .bytes()
        .map(|byte| match byte {
            b'"' | b'\\' | b'\x08' | b'\x0c' | b'\n' | b'\r' | b'\t' => 2,
            0..=31 => 6,
            _ => 1,
        })
        .sum::<usize>()
}

fn json_container_bytes(entries: impl Iterator<Item = usize>) -> usize {
    // Brackets plus entries separated by comma-space.
    (entries.map(|bytes| bytes + 2).sum::<usize>()).max(2)
}

fn omit_assignment_field(key: &str, value: &Value) -> bool {
    match key {
        "publication_check_ids" => value.as_array().is_some_and(Vec::is_empty),
        "publication_source_task" | "dispatch_requirements" | "review_test" => value.is_null(),
        "repository" => value.as_str() == Some("main"),
        _ => false,
    }
}

fn normalize_assignment(value: &Value) -> Value {
    let mut normalized = value.clone();
    if let Some(task) = normalized.as_object_mut() {
        task.retain(|key, value| !omit_assignment_field(key, value));
        let tests = task.get("test_files").and_then(Value::as_array).cloned();
        if let (Some(tests), Some(edits)) = (
            tests,
            task.get_mut("edit_files").and_then(Value::as_array_mut),
        ) {
            edits.retain(|file| !tests.contains(file));
        }
    }
    normalized
}

fn normalized_assignment_bytes(task: &serde_json::Map<String, Value>, tests: &[&str]) -> usize {
    json_container_bytes(task.iter().filter_map(|(key, value)| {
        if omit_assignment_field(key, value) {
            return None;
        }
        let bytes = match key.as_str() {
            "edit_files" => json_container_bytes(
                value
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|file| !tests.contains(&file.as_str().unwrap()))
                    .map(reference_json_bytes),
            ),
            _ => reference_json_bytes(value),
        };
        Some(json_string_bytes(key) + 2 + bytes)
    }))
}

fn normalize_assertion(text: &str) -> String {
    let normalizer = icu_normalizer::ComposingNormalizerBorrowed::new_nfkc();
    let normalized = normalizer.normalize(text);
    let folded = icu_casemap::CaseMapper::new().fold_string(&normalized);
    folded
        .split(|character: char| {
            character.is_whitespace() || matches!(character, '\u{1c}'..='\u{1f}')
        })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches([' ', '.', '。', '!', '！'])
        .to_owned()
}

fn validate_assertions(verification: &[&str]) -> Result<(), &'static str> {
    let assertions: Vec<_> = verification
        .iter()
        .map(|text| normalize_assertion(text))
        .collect();
    if assertions.iter().all(|text| generic_assertion(text)) {
        return Err("describe an operation and its observable expected result");
    }
    for text in &assertions {
        if text.contains('|')
            && (text.starts_with("given ")
                || text.starts_with("given|")
                || text.starts_with("给定"))
            && structured_assertion(text)
                .is_none_or(|parts| parts.iter().any(|part| generic_assertion(part.trim())))
        {
            return Err("fill in the setup, operation and observable expected result");
        }
    }
    Ok(())
}

fn structured_assertion(text: &str) -> Option<[&str; 3]> {
    let (setup, when, then) = if let Some(setup) = text.strip_prefix("given ") {
        (setup, "when ", Some("then "))
    } else {
        (text.strip_prefix("给定")?, "当", None)
    };
    for (separator, _) in setup.match_indices('|') {
        let given = setup[..separator].trim();
        if given.is_empty() {
            continue;
        }
        let Some(operation) = setup[separator + 1..].trim_start().strip_prefix(when) else {
            continue;
        };
        for (separator, _) in operation.match_indices('|') {
            let action = operation[..separator].trim();
            if action.is_empty() {
                continue;
            }
            let expected = operation[separator + 1..].trim();
            let expected = if let Some(then) = then {
                let Some(result) = expected.strip_prefix(then) else {
                    continue;
                };
                result
            } else {
                ["应当", "应该", "应", "则"]
                    .iter()
                    .find_map(|marker| expected.strip_prefix(marker))
                    .unwrap_or(expected)
                    .trim_start()
            };
            if !expected.is_empty() {
                return Some([given, action, expected]);
            }
        }
    }
    None
}

fn generic_assertion(text: &str) -> bool {
    matches!(
        text,
        "" | "all tests pass"
            | "tests pass"
            | "run tests"
            | "verify functionality"
            | "verify the changes"
            | "works correctly"
            | "works as expected"
            | "expected behavior"
            | "passes"
            | "正常工作"
            | "功能正常"
            | "验证功能"
            | "运行测试"
            | "测试通过"
            | "全部测试通过"
            | "符合预期"
            | "按预期工作"
    )
}

fn dependency_cycle(
    tasks: &[Assignment<'_>],
    positions: &BTreeMap<&str, usize>,
) -> Option<PlanIssue> {
    #[derive(Clone, Copy, PartialEq)]
    enum Visit {
        New,
        Active,
        Done,
    }

    fn visit(
        index: usize,
        tasks: &[Assignment<'_>],
        positions: &BTreeMap<&str, usize>,
        visits: &mut [Visit],
    ) -> Option<PlanIssue> {
        visits[index] = Visit::Active;
        let task = &tasks[index];
        for dependency in &task.dependencies {
            if let Some(&next) = positions.get(dependency) {
                match visits[next] {
                    Visit::Active => {
                        return Some(task.issue(
                            "depends_on",
                            format!("dependency cycle through {dependency:?}"),
                        ))
                    }
                    Visit::New => {
                        if let Some(issue) = visit(next, tasks, positions, visits) {
                            return Some(issue);
                        }
                    }
                    Visit::Done => {}
                }
            }
        }
        visits[index] = Visit::Done;
        None
    }

    let mut visits = vec![Visit::New; tasks.len()];
    for index in 0..tasks.len() {
        if visits[index] == Visit::New {
            if let Some(issue) = visit(index, tasks, positions, &mut visits) {
                return Some(issue);
            }
        }
    }
    None
}
