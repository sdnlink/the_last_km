use super::*;

#[test]
fn strict_preparation_uses_unprotected_project_coverage_exempt_paths() {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    let policy = state.project_policies.get_mut("main").unwrap();
    policy.version = 2;
    policy.protected_paths.push("docs/protected".into());
    state.config.coverage_collectors.insert("node".into(),
        serde_json::from_value(json!({"node":"/node","test_files":["docs/frozen.json"]})).unwrap());
    for (path, accepted) in [
        ("docs/design.json", true),
        ("planning/design.json", false),
        ("src/design.json", false),
        ("docs/protected/design.json", false),
        ("docs/frozen.json", false),
    ] {
        let plan = json!({"plan":[{"id":"PREP","development_stage":"design_document",
            "development_artifact":path} ]});
        let result = repositories::validate_plan(&state, &plan);
        assert_eq!(result.is_ok(), accepted, "{path}: {result:?}");
        if let Err(error) = result {
            assert!(error.contains("PREP") && error.contains(path), "{error}");
        }
    }
    state.project_policies.get_mut("main").unwrap().version = 1;
    assert!(repositories::validate_plan(&state, &json!({"plan":[{
        "id":"PREP", "development_stage":"design_document", "development_artifact":"planning/design.json"
    }]})).is_ok());
}

#[test]
fn coverage_groups_require_distinct_checks_and_disjoint_paths() {
    let project = Project::new();
    let file = project.0.join(FILE);
    let valid = json!({"version":2,"required_checks":["tests"],
        "publication_checks":{"build":"tests","lint":"tests","tests":"tests",
            "secret_scan":"tests","security_scan":"tests"},
        "coverage":{"check_id":"native","source_paths":["crates"],"exempt_paths":["docs"],
            "additional_checks":{"python":["auto_monitor"],"javascript":["web"]}}});
    for (field, invalid) in [
        ("native", json!(["other"])),
        ("bad id", json!(["other"])),
        ("javascript", json!(["crates/sub"])),
        ("javascript", json!(["docs"])),
        ("javascript", json!([])),
        ("javascript", json!(["../outside"])),
    ] {
        let mut policy = valid.clone();
        policy["coverage"]["additional_checks"][field] = invalid;
        save_json(&file, &policy).unwrap();
        assert!(load(&file).is_err(), "{policy}");
    }
    let mut legacy = valid.clone();
    legacy["version"] = json!(1);
    save_json(&file, &legacy).unwrap();
    assert!(load(&file).is_err());
    save_json(&file, &valid).unwrap();
    let mut state = project.state();
    state.config.task_type = "code".into();
    state.config.development_kind = Some(DevelopmentKind::Feature);
    state.config.checks.insert("tests".into(), "test".into());
    state.project_policies = read_policies(&state.config, &state.config.cwd).unwrap();
    let collector = serde_json::from_value::<crate::coverage_collection::Collector>(
        json!({"profdata":"/profdata","cov":"/cov","binaries":["test"]}),
    ).unwrap();
    for id in ["native", "javascript"] {
        state.config.coverage_collectors.insert(id.into(), collector.clone());
    }
    assert!(validate(&state.config, &state.project_policies)
        .unwrap_err()
        .contains("python"));
    state.config.coverage_collectors.insert("python".into(), collector);
    assert!(validate(&state.config, &state.project_policies).is_ok());
    let rules = coverage_rules(&state);
    assert_eq!(rules.iter().map(|rule| rule.check_id.as_str()).collect::<Vec<_>>(),
        ["native", "javascript", "python"]);
    assert_eq!(rules[2].paths, ["auto_monitor"]);
    assert!(rules.iter().all(|rule| rule.minimum_percent == 100));
}

#[test]
fn publication_policy_requires_complete_declared_commands_and_captured_results() {
    let project = Project::new();
    let file = project.0.join(FILE);
    let mut raw = json!({"version":2,"required_checks":["tests"],
        "coverage":{"check_id":"cov","source_paths":["src"]},
        "publication_checks":{"build":"build","lint":"lint","tests":"tests",
            "secret_scan":"secrets","security_scan":"security"}});
    let correct = raw.clone();
    raw["publication_checks"].as_object_mut().unwrap().remove("build");
    save_json(&file, &raw).unwrap();
    assert!(load(&file).unwrap_err().contains("build"));
    raw = correct.clone();
    raw["publication_checks"]["build"] = json!("bad id");
    save_json(&file, &raw).unwrap();
    assert!(load(&file).unwrap_err().contains("检查编号"));
    save_json(&file, &correct).unwrap();
    let policy = load(&file).unwrap().unwrap();
    let mut state = project.state();
    state.config.task_type = "code".into();
    state.config.development_kind = Some(DevelopmentKind::Feature);
    state.config.checks.insert("tests".into(), "run-tests".into());
    state.project_policies.insert("main".into(), policy);
    assert!(validate(&state.config, &state.project_policies).unwrap_err().contains("发布检查 build"));
    let mut incomplete = state.project_policies.clone();
    incomplete.get_mut("main").unwrap().publication_checks = None;
    assert!(validate(&state.config, &incomplete).unwrap_err().contains("须配置 publication_checks"));
    let checks = state.project_policies["main"].publication_checks.as_ref().unwrap();
    let ids = checks.check_ids();
    let mut gate = json!({"checks":ids.map(|(_, id)|json!({
        "check_id":id,"passed":true,"exit_code":0,"command":"run check",
        "stdout":"stdout.log","stderr":"stderr.log","artifact_paths":["stdout.log","stderr.log"]
    })),"artifact_hashes":{"stdout.log":"sample","stderr.log":"sample"}});
    assert_eq!(publication_check_evidence(checks, &gate).unwrap().len(), 5);
    gate["checks"][3]["passed"] = json!(false);
    assert!(publication_check_evidence(checks, &gate).unwrap_err().contains("secret_scan"));
    gate["checks"][3]["passed"] = json!(true);
    gate["artifact_hashes"].as_object_mut().unwrap().remove("stderr.log");
    assert!(publication_check_evidence(checks, &gate).unwrap_err().contains("build"));
}

pub(in crate::agent_workflow) struct Project(pub(in crate::agent_workflow) PathBuf);

impl Project {
    pub(in crate::agent_workflow) fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "am-policy-boundary-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let project = Self(root);
        for args in [
            vec!["init", "-b", "main"],
            vec!["config", "user.name", "流水线边界测试"],
            vec!["config", "user.email", "test@example.com"],
            vec!["commit", "--allow-empty", "-m", "记录空基线"],
        ] {
            project.git(&args);
        }
        project
    }

    pub(in crate::agent_workflow) fn git(&self, args: &[&str]) -> String {
        git_output(&self.0, args).unwrap()
    }

    pub(in crate::agent_workflow) fn state(&self) -> WorkflowState {
        serde_json::from_value(json!({
            "config":{"cwd":self.0,"requirement":"验证严格流水线边界","worker":{},"reviewer":{},
                "task_type":"documentation"},
            "project_policies":{"main":{"version":1,"required_checks":["tests"],
                "protected_paths":["protected"],
                "coverage":{"check_id":"coverage","source_paths":["src"],"exempt_paths":["docs"]}}},
            "binding":{"run_id":"run","candidate_id":"candidate","input_revision":"input"},
            "workspace":self.0,"checkpoint_directory":self.0.join("run"),
            "source_branch":"main","task_branch":"task","creation_fingerprint":"test",
            "calls":0,"elapsed_seconds":0,"created_at":0,"updated_at":0,"last_error":"",
            "pending":null,"failed_stage":null,"deliveries":[]
        }))
        .unwrap()
    }
}

#[test]
fn policy_growth_after_metadata_is_bounded_and_cannot_be_accepted() {
    let project = Project::new();
    let path = project.0.join(FILE);
    fs::write(&path, r#"{"version":1}"#).unwrap();
    let error = load_with(&path, |path| {
        fs::write(path, vec![b' '; MAX_POLICY_BYTES + 1])?;
        fs::File::open(path)
    })
    .unwrap_err();
    assert!(error.contains("策略超过 64 KiB"), "{error}");
    fs::write(&path, r#"{"version":1}"#).unwrap();
    assert!(load(&path).unwrap().is_some(), "恢复有效策略后可以重读");
}

#[test]
#[cfg(unix)]
fn test_report_replacement_with_directory_refuses_receipt_and_recovers() {
    let project = Project::new();
    let path = project.0.join("counts.json");
    let receipt = project.0.join("receipt.json");
    let bytes = r#"{"passed":1,"failed":0,"skipped":0}"#;
    fs::write(&path, bytes).unwrap();
    let rule = TestReport {
        minimum_executed: 1,
        maximum_skipped: 0,
    };
    let error = rule
        .verify_with(&path, &receipt, |options, path| {
            fs::remove_file(path)?;
            fs::create_dir(path)?;
            options.open(path)
        })
        .unwrap_err();
    assert!(error.contains("读取前被替换"), "{error}");
    assert!(!receipt.exists());
    fs::remove_dir(&path).unwrap();
    fs::write(&path, bytes).unwrap();
    rule.verify(&path, &receipt).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(receipt).unwrap()).unwrap(),
        json!({"passed":1,"failed":0,"skipped":0})
    );
}

#[test]
fn numstat_failure_after_successful_path_check_propagates_without_a_scope_receipt() {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    let head = project.git(&["rev-parse", "HEAD"]);
    let mut calls = 0;
    let result = candidate_scope_with(&state, head.trim(), head.trim(), |cwd, args| {
        calls += 1;
        if args.contains(&"--numstat") {
            return Err("测试注入：读取 Git 数字统计失败".into());
        }
        git_output(cwd, args)
    });
    assert_eq!(calls, 2);
    assert_eq!(result.unwrap_err(), "测试注入：读取 Git 数字统计失败");
    assert_eq!(
        candidate_scope(&state, head.trim(), head.trim())
            .unwrap()
            .unwrap()["passed"],
        true
    );
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn strict_scope_rejects_protected_and_production_documents_and_bad_git_refs() {
    let project = Project::new();
    let state = project.state();
    let base = project.git(&["rev-parse", "HEAD"]);
    for path in ["docs/help.md", "src/algorithm.md", "protected/guide.md"] {
        let path = project.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "可读说明\n").unwrap();
    }
    fs::write(project.0.join(FILE), "{}").unwrap();
    project.git(&["add", "."]);
    project.git(&["commit", "-m", "记录待核对路径"]);
    let candidate = project.git(&["rev-parse", "HEAD"]);
    let result = candidate_scope(&state, base.trim(), candidate.trim())
        .unwrap()
        .unwrap();
    assert_eq!(result["passed"], false);
    assert_eq!(
        result["paths"],
        json!([FILE, "protected/guide.md", "src/algorithm.md"])
    );
    assert!(candidate_scope(&state, "missing-ref", candidate.trim()).is_err());

    let mut code = state.clone();
    code.config.task_type = "code".into();
    assert!(candidate_scope(&code, base.trim(), "missing-ref").is_err());
    assert_eq!(
        candidate_scope(&code, base.trim(), base.trim())
            .unwrap()
            .unwrap()["passed"],
        true
    );
}

#[test]
fn strict_acceptance_checks_gate_binding_even_for_automatic_design_acceptance() {
    let project = Project::new();
    let state = project.state();
    let task = json!({"id":"BUILD","depends_on":[],"criterion_ids":["main:1"]});
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"review","tasks":[task],"accepted":[],
        "budget":{"authorized":{"calls":10},"used":{"calls":0}},"receipts":{}
    }))
    .unwrap();
    assert!(
        verify_acceptance(&state, &checkpoint, &Value::Null, "tree", true)
            .unwrap_err()
            .contains("客观检查")
    );
    checkpoint.receipts.insert(
        crate::workflow_contract::GATE.into(),
        json!({
            "passed":true,"task_id":"BUILD","binding":state.binding,"spec_version":null,
            "tree":"tree","repository":"main","checks":[{"check_id":"tests","passed":true}]
        }),
    );
    verify_acceptance(&state, &checkpoint, &Value::Null, "tree", true).unwrap();
    for (field, value) in [
        ("tree", json!("other-tree")),
        ("repository", json!("other")),
        ("binding", json!({})),
        ("passed", json!(false)),
    ] {
        let mut invalid = checkpoint.clone();
        invalid
            .receipts
            .get_mut(crate::workflow_contract::GATE)
            .unwrap()[field] = value;
        assert!(
            verify_acceptance(&state, &invalid, &Value::Null, "tree", true)
                .unwrap_err()
                .contains("客观检查"),
            "{field}"
        );
    }
}

#[test]
fn strict_draft_rejects_requirements_without_objective_checks() {
    let project = Project::new();
    let state = project.state();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"plan","tasks":[],"accepted":[],
        "budget":{"authorized":{"calls":10},"used":{"calls":0}},"receipts":{}
    }))
    .unwrap();
    let report = json!({"spec":[{"id":"R1","criterion_id":"main:1",
        "requirement":"交付说明","acceptance":"能读取说明","check_ids":[]}]});
    assert!(
        super::super::verification::validate_draft(&state, &checkpoint, &report)
            .unwrap_err()
            .contains("至少关联一个客观检查")
    );
}
