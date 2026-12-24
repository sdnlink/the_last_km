use super::*;
use crate::agent_workflow::project_pipeline::edge_tests::Project;
use base64::Engine;

#[test]
fn native_verification_retains_unmerged_preparation_changes_after_local_commits() {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    state.config.development_kind = Some(DevelopmentKind::Refactor);
    state.project_policies.clear();
    let base = project.git(&["rev-parse", "HEAD"]).trim().to_owned();
    project.git(&["checkout", "-b", "candidate"]);
    for index in 0..30 {
        fs::write(project.0.join(format!("source-{index}.rs")), "pub fn stub() {}\n\n").unwrap();
    }
    project.git(&["add", "."]);
    project.git(&["commit", "-m", "保留尚未合入的框架"]);
    let input = project.git(&["rev-parse", "HEAD^{tree}"]).trim().to_owned();
    fs::write(project.0.join("design.json"), "{}\n").unwrap();
    project.git(&["add", "."]);
    let candidate = project.git(&["write-tree"]).trim().to_owned();
    state.deliveries.push(json!({"kind":"candidate","task_id":"DESIGN","repository":"main","tree":candidate}));
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({"binding":state.binding,"phase":"verify",
        "tasks":[{"id":"DESIGN","depends_on":[],"development_stage":"design_document",
            "file":"design.json","criterion_ids":["main:1"],"edit_files":["design.json"]}],
        "accepted":[],"budget":{"authorized":{},"used":{}},"receipts":{
            "/development/baseline":{"task_id":"DESIGN","input_revision":state.binding.input_revision,
                "repository":"main","spec_version":null,"input_tree":input}}})).unwrap();
    workflow_contract::freeze_requirements(&mut checkpoint, vec![], vec![]).unwrap();
    let version = workflow_contract::version(&checkpoint).clone();
    checkpoint.receipts.get_mut("/development/baseline").unwrap()["spec_version"] = version;
    let directory = project.0.join(".git/native-verification");
    fs::create_dir(&directory).unwrap();
    let result = run(&directory, &mut state, &mut checkpoint, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(result["passed"], true, "{result}");
    assert_eq!(result["cumulative_checks"][1]["files"], 31);
    assert_eq!(result["cumulative_checks"][0]["base"], base);
    assert_eq!(result["cumulative_checks"][0]["passed"], false);
    let persisted: Value = serde_json::from_slice(&fs::read(result["report"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!(persisted, result);
    let patch = fs::read_to_string(result["patch"].as_str().unwrap()).unwrap();
    assert!(patch.contains("source-0.rs") && patch.contains("design.json"));
    checkpoint.tasks[0].contract.insert("development_stage".into(), json!("implementation"));
    let result = run(&directory, &mut state, &mut checkpoint, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(result["passed"], false);
    assert_eq!(result["checks"][1]["files"], 31);
    assert_eq!(result["checks"][1]["scope"], "cumulative");
}

#[test]
fn same_frozen_version_preserves_design_scope_and_prior_worker_detail() {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    state.config.checks.insert("source".into(), "test -f app.rs".into());
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"plan","tasks":[],"accepted":[],
        "budget":{"authorized":{"calls":20},"used":{"calls":5}},"receipts":{}
    })).unwrap();
    let mut draft = json!({"action":"dispatch","spec":[
        {"id":"R1","criterion_id":"main:1","requirement":"交付源码",
         "acceptance":"核对源码","check_ids":["source"]},
        {"id":"R2","criterion_id":"req:1:1","requirement":"验收源码",
         "acceptance":"独立核对源码","check_ids":["source"]}
    ]});
    let mut incomplete = draft.clone();
    incomplete["spec"][0]["criterion_id"] = json!("extra:1");
    let before = checkpoint.clone();
    let reason = freeze_draft(&state, &mut checkpoint, &incomplete).unwrap_err();
    assert!(reason.contains("缺少编号：[main:1]") && reason.contains("未登记编号：[extra:1]"), "{reason}");
    assert_eq!(checkpoint, before);
    freeze_draft(&state, &mut checkpoint, &draft).unwrap();
    let old_version = workflow_contract::version(&checkpoint).clone();
    let detail = json!({"solution":"采用现有入口","verification":"核对源码",
        "files_touched":{"main":["app.rs"]}});
    checkpoint.receipts.get_mut(workflow_contract::WORK_PLAN).unwrap()["worker_details"]["T-1"] = detail.clone();
    checkpoint.receipts.get_mut(workflow_contract::WORK_PLAN).unwrap()["require_file_scope"] = json!(true);
    let budget = checkpoint.budget.clone();
    freeze_draft(&state, &mut checkpoint, &draft).unwrap();
    assert_eq!(*workflow_contract::version(&checkpoint), old_version);
    let plan = workflow_contract::planning_spec(&checkpoint).unwrap();
    assert_eq!(plan["worker_details"]["T-1"], detail);
    assert_eq!(plan["require_file_scope"], true);
    assert_eq!(checkpoint.budget, budget);
    draft["spec"][0]["requirement"] = json!("交付新版源码");
    let before = checkpoint.clone();
    assert!(freeze_draft(&state, &mut checkpoint, &draft)
        .unwrap_err().contains("须经 Referee 批准"));
    assert_eq!(checkpoint, before);
}

#[test]
#[cfg(unix)]
fn existing_feature_baseline_is_green_but_new_behavior_and_bugfix_still_require_red() {
    let project = Project::new();
    fs::write(project.0.join("docs.md"), "已完成的准备文档").unwrap();
    project.git(&["add","docs.md"]);project.git(&["commit","-m","保存已有文档测试数据"]);
    let mut state = project.state();state.config.task_type="code".into();state.config.development_kind=Some(DevelopmentKind::Feature);state.project_policies.clear();
    let directory=project.0.join(".git/run");fs::create_dir(&directory).unwrap();
    let mut checkpoint: RunCheckpoint=serde_json::from_value(json!({"binding":state.binding,"phase":"plan","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}})).unwrap();
    let mut proposal=json!({"action":"dispatch","spec":[
        {"id":"R10","criterion_id":"main:1","requirement":"交付准备文档","acceptance":"文档存在且可读","check_ids":["A-10"],"precheck_ids":["A-10:syntax"],"red_checks":[{"check_id":"A-10","failure_marker":"DOCUMENT_MISSING"}]}],
        "acceptance_tests":[{"id":"A-10","source":"test -s docs.md || { echo DOCUMENT_MISSING; exit 1; }\n"}]});
    workflow_contract::freeze_requirements(&mut checkpoint, workflow_contract::draft(&proposal).unwrap().unwrap(), workflow_contract::acceptance_tests(&proposal).unwrap()).unwrap();
    proposal["spec"][0]["red_checks"]=json!([]);proposal["spec"][0]["green_checks"]=json!(["A-10"]);
    validate_draft(&state,&checkpoint,&proposal).unwrap();
    for field in ["requirement","acceptance","id"] {
        let mut changed=proposal.clone();changed["spec"][0][field]=json!(if field=="id" {"R12"} else {"尚未实施的新业务"});
        assert!(validate_draft(&state,&checkpoint,&changed).is_err(),"{field}");
    }
    let mut changed=proposal.clone();changed["acceptance_tests"][0]["source"]=json!("true\n");
    assert!(validate_draft(&state,&checkpoint,&changed).is_err());
    state.config.development_kind=Some(DevelopmentKind::Bugfix);
    proposal["bug"]=json!({"observed":"实际失败","expected":"应通过","reproduction":"已有步骤","environment":"本机","evidence":"真实日志"});
    assert!(validate_draft(&state,&checkpoint,&proposal).is_err());
    state.config.development_kind=Some(DevelopmentKind::Feature);
    proposal["spec"].as_array_mut().unwrap().push(json!({"id":"R11","criterion_id":"main:1","requirement":"实现App","acceptance":"App入口存在", "check_ids":["A-11"],"precheck_ids":["A-11:syntax"],"red_checks":[{"check_id":"A-11","failure_marker":"APP_MISSING"}]}));
    let saved_script = proposal["acceptance_tests"][0].clone();
    proposal["acceptance_tests"] = json!([{"id":"A-11","source":"test -s app.swift || { echo APP_MISSING; exit 1; }\n"}]);
    state.binding.input_revision = "revised-input".into();
    checkpoint.binding = state.binding.clone();
    validate_draft(&state,&checkpoint,&proposal).unwrap_or_else(|error| panic!("{error}"));
    let mut unknown = proposal.clone();
    unknown["spec"][1]["check_ids"] = json!(["A-99", "A-11"]);
    assert!(validate_draft(&state, &checkpoint, &unknown).unwrap_err().contains("A-99"));
    checkpoint.phase=RunPhase::SpecCheck;checkpoint.receipts.insert(workflow_contract::PROPOSAL.into(),proposal.clone());
    let before=checkpoint.clone();
    let result=spec_check(&directory,&state,&checkpoint,&AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(result["passed"],true,"{result}");
    assert_eq!(result["checks"]["A-10"]["exit_code"],0);
    assert_eq!(result["checks"]["A-11"]["exit_code"],1);
    assert_eq!(checkpoint,before);
    proposal["spec"][1]["criterion_id"] = json!("req:1:1");
    freeze_draft(&state, &mut checkpoint, &proposal).unwrap();
    assert_eq!(checkpoint.receipts[workflow_contract::TESTS], json!([saved_script,proposal["acceptance_tests"][0]]));
}

#[test]
#[cfg(unix)]
fn approved_collectors_enable_profiles_even_when_not_in_original_task_configuration() {
    let project=Project::new();let mut state=project.state();
    state.config.build_environment.insert("LLVM_PROFILE_FILE".into(),String::new());
    state.config.coverage_collectors.insert("legacy".into(),crate::coverage_collection::Collector::Llvm(crate::coverage_collection::LlvmCollector{
        profdata:std::env::current_exe().unwrap(),cov:std::env::current_exe().unwrap(),binaries:vec!["test-binary".into()]}));
    let root=project.0.join(".git/check");fs::create_dir_all(root.join("scratch")).unwrap();
    let checkpoint:RunCheckpoint=serde_json::from_value(json!({"binding":state.binding,"phase":"verify","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{"/contract/coverage-collectors":{"coverage":{}}}})).unwrap();
    let control=AtomicU8::new(0);
    let mut runner=CheckRunner::new(&root,&state,&checkpoint,&control,&project.0,&root,None);
    let result=runner.run("coverage","test -n \"$LLVM_PROFILE_FILE\"",1).unwrap().unwrap();
    assert_eq!(result["passed"],true,"{result}");assert!(result["coverage_profiles"].is_string());
    let result=runner.run("ordinary","test \"$LLVM_PROFILE_FILE\" = \"$TMPDIR/%p-%m.profraw\"",1).unwrap().unwrap();
    assert_eq!(result["passed"],true,"{result}");assert!(result["coverage_profiles"].is_null());
    let result=runner.run("legacy","test -n \"$LLVM_PROFILE_FILE\"",1).unwrap().unwrap();
    assert_eq!(result["passed"],true,"{result}");assert!(result["coverage_profiles"].is_string());
}

#[test]
#[cfg(unix)]
#[ignore = "requires Node's native LCOV reporter and the host isolation runtime"]
fn node_coverage_runs_the_frozen_tests_and_keeps_candidate_evidence() {
    let node = PathBuf::from(std::env::var_os("AUTO_MONITOR_TEST_NODE").expect("set Node path"));
    let project = Project::new();
    let source = project.0.join("app.cjs");
    let test = project.0.join("case with spaces.test.cjs");
    fs::write(&source, "module.exports = (value) => {\n  return value + 1;\n};\n").unwrap();
    fs::write(&test, "const assert = require('node:assert/strict');\nconst test = require('node:test');\nconst add = require('./app.cjs');\ntest('real coverage', () => assert.equal(add(1), 2));\n").unwrap();
    project.git(&["add", "."]);
    project.git(&["commit", "-m", "冻结 Node 测试与候选基线"]);
    let mut state = project.state();
    let collector = crate::coverage_collection::Collector::Node(crate::coverage_collection::NodeCollector {
        node,
        test_files: vec!["case with spaces.test.cjs".into()],
    });
    state.config.coverage_collectors.insert("node-lines".into(), collector.clone());
    let check_area = Project::new();
    let root = check_area.0.join("check");
    fs::create_dir_all(root.join("scratch")).unwrap();
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding, "phase":"verify", "tasks":[], "accepted":[],
        "budget":{"authorized":{},"used":{}}, "receipts":{}
    })).unwrap();
    freeze_collectors(&state, &mut checkpoint).unwrap();
    assert!(protected_paths(&state, &checkpoint).unwrap().contains(&"case with spaces.test.cjs".into()));
    let control = AtomicU8::new(0);
    let mut runner = CheckRunner::new(&root, &state, &checkpoint, &control, &project.0, &root, None);
    let changed = BTreeMap::from([("app.cjs".into(), vec![std::ops::Range { start: 2, end: 3 }])]);
    let rule = workflow_contract::DiffCoverage {
        check_id:"node-lines".into(), paths:vec!["app.cjs".into()], minimum_percent:100
    };
    let mut result = runner.run("node-lines", "test -f app.cjs", 1).unwrap().unwrap();
    attach_coverage(&checkpoint, &mut runner, "node-lines", &mut result);
    assert_eq!(result["coverage_provenance"]["kind"], "coordinator_node", "{result}");
    let lines = diff_coverage::read_report(&result, &project.0, &changed, 1024 * 1024);
    let evidence = diff_coverage::evaluate("node", &rule, &changed, &lines, &result["coverage_provenance"]["report"]);
    assert_eq!(evidence["passed"], true, "{evidence}");
    assert_eq!(evidence["covered_lines"], 1);

    fs::write(&test, "const test=require('node:test');test('failure',()=>{throw Error('observed assertion failure')});\n").unwrap();
    let mut result = runner.run("node-lines", "test -f app.cjs", 1).unwrap().unwrap();
    attach_coverage(&checkpoint, &mut runner, "node-lines", &mut result);
    assert!(result["coverage_error"].as_str().unwrap().contains("node-coverage-export 失败"));
    assert_eq!(result["coverage_provenance"]["collector_checks"][0]["exit_code"], 1);
    let stderr = result["coverage_provenance"]["collector_checks"][0]["stderr"].as_str().unwrap();
    assert!(fs::read_to_string(stderr).unwrap().contains("observed assertion failure"));
    assert!(result["artifact_paths"].as_array().unwrap().len() >= 4);
    assert!(diff_coverage::read_report(&result, &project.0, &changed, 1024 * 1024).is_err());
    let baseline = project.git(&["rev-parse", "HEAD"]);
    project.git(&["add", "."]);
    project.git(&["commit", "-m", "修改冻结测试以核对范围检查"]);
    let changed_test = project.git(&["rev-parse", "HEAD"]);
    let scope = project_pipeline::candidate_scope(&state, baseline.trim(), changed_test.trim()).unwrap().unwrap();
    assert_eq!(scope["passed"], false);
    assert_eq!(scope["paths"], json!(["case with spaces.test.cjs"]));
}

#[cfg(unix)]
fn python_coverage_fixture(subprocess: bool) {
    let python = PathBuf::from(std::env::var_os("AUTO_MONITOR_TEST_PYTHON").expect("set Python path"));
    let wheel = PathBuf::from(std::env::var_os("AUTO_MONITOR_TEST_COVERAGE_WHEEL").expect("set wheel path"));
    let project = Project::new();
    fs::write(project.0.join("app.py"), "def answer():\n    return 42\n").unwrap();
    let test = project.0.join("validate.py");
    let direct = "import unittest\nfrom pathlib import Path\nimport app\nclass Test(unittest.TestCase):\n    def test_answer(self):\n        self.assertEqual(app.answer(), 42)\n        with self.assertRaises(OSError):\n            Path('out-from-test').touch()\n";
    let child = "import subprocess, sys, unittest\nclass Test(unittest.TestCase):\n    def test_child(self):\n        command = 'from app import answer; print(answer())'\n        actual = subprocess.check_output([sys.executable, '-B', '-c', command], text=True)\n        self.assertEqual(int(actual), 42)\n";
    fs::write(&test, if subprocess { child } else { direct }).unwrap();
    fs::write(project.0.join(".coveragerc"), "[run]\nomit = app.py\n").unwrap();
    project.git(&["add", "."]);
    project.git(&["commit", "-m", "固定 Python 测试数据"]);
    let mut state = project.state();
    let collector = crate::coverage_collection::Collector::Python(crate::coverage_collection::PythonCollector {
        python, coverage_wheel: wheel, test_files: vec!["validate.py".into()], subprocess,
    });
    state.config.coverage_collectors.insert("python-lines".into(), collector);
    let check_area = Project::new();
    let root = check_area.0.join("check");
    fs::create_dir_all(root.join("scratch")).unwrap();
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding, "phase":"verify", "tasks":[], "accepted":[],
        "budget":{"authorized":{},"used":{}}, "receipts":{}
    })).unwrap();
    freeze_collectors(&state, &mut checkpoint).unwrap();
    assert!(protected_paths(&state, &checkpoint).unwrap().contains(&"validate.py".into()));
    let control = AtomicU8::new(0);
    let mut runner = CheckRunner::new(&root, &state, &checkpoint, &control, &project.0, &root, None);
    let changed = BTreeMap::from([("app.py".into(), vec![std::ops::Range { start: 2, end: 3 }])]);
    let rule = workflow_contract::DiffCoverage {
        check_id:"python-lines".into(), paths:vec!["app.py".into()], minimum_percent:100
    };
    let mut result = runner.run("python-lines", "test -f app.py", 1).unwrap().unwrap();
    attach_coverage(&checkpoint, &mut runner, "python-lines", &mut result);
    let provenance = &result["coverage_provenance"];
    assert_eq!(provenance["kind"], "coordinator_python", "{result}");
    assert_eq!(provenance["tools"].as_object().unwrap().len(), 2);
    assert_eq!(
        provenance["collector_checks"].as_array().unwrap().len(), 2,
        "{provenance}; {}",
        fs::read_to_string(provenance["collector_checks"][0]["stderr"].as_str().unwrap()).unwrap()
    );
    let lines = diff_coverage::read_report(&result, &project.0, &changed, 1024 * 1024);
    let evidence = diff_coverage::evaluate("python", &rule, &changed, &lines, &provenance["report"]);
    assert_eq!(evidence["passed"], true, "{evidence}");
    assert_eq!(evidence["covered_lines"], 1);
    let profiles = provenance["profiles"].as_object().unwrap();
    assert_eq!(profiles.len(), if subprocess { 2 } else { 1 });
    for (path, digest) in profiles {
        assert_eq!(crate::execution_evidence::file_hash(Path::new(path)).unwrap(), *digest);
        assert!(result["artifact_paths"].as_array().unwrap().contains(&json!(path)));
    }
    assert!(!project.0.join("out-from-test").exists());
    let original = fs::read_to_string(&test).unwrap();
    fs::write(&test, original.replace("42)", "43)")).unwrap();
    let mut result = runner.run("python-lines", "test -f app.py", 1).unwrap().unwrap();
    attach_coverage(&checkpoint, &mut runner, "python-lines", &mut result);
    let failures = result["coverage_provenance"]["collector_checks"].as_array().unwrap();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0]["exit_code"], 1);
    assert!(fs::read_to_string(failures[0]["stderr"].as_str().unwrap()).unwrap().contains("42 != 43"));
    assert!(diff_coverage::read_report(&result, &project.0, &changed, 1024 * 1024).is_err());
    for code in [
        "import unittest\nimport app\n",
        "import unittest\nimport app\nclass Case(unittest.TestCase):\n    @unittest.skip('disabled')\n    def test_case(self): self.assertEqual(app.answer(), 42)\n",
        "import unittest\nimport app\nclass Case(unittest.TestCase):\n    @unittest.expectedFailure\n    def test_case(self): self.assertEqual(app.answer(), 43)\n",
    ] {
        fs::write(&test, code).unwrap();
        let mut result = runner.run("python-lines", "test -f app.py", 1).unwrap().unwrap();
        attach_coverage(&checkpoint, &mut runner, "python-lines", &mut result);
        let checks = result["coverage_provenance"]["collector_checks"].as_array().unwrap();
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0]["exit_code"], 1);
        let error = fs::read_to_string(checks[0]["stderr"].as_str().unwrap()).unwrap();
        assert!(error.contains("requires at least one passing test"), "{error}");
        assert!(diff_coverage::read_report(&result, &project.0, &changed, 1024 * 1024).is_err());
    }
}

#[test]
#[cfg(unix)]
#[ignore = "requires a managed Python interpreter, Coverage.py wheel and the host isolation runtime"]
fn python_coverage_reports_candidate_hits_and_preserves_test_failures() {
    python_coverage_fixture(false);
}

#[test]
#[cfg(unix)]
#[ignore = "requires a managed Python interpreter, Coverage.py wheel and the host isolation runtime"]
fn python_coverage_includes_real_child_processes() {
    python_coverage_fixture(true);
}

#[test]
#[cfg(unix)]
#[ignore = "requires a managed browser, Node, Playwright driver and the host isolation runtime"]
fn browser_coverage_uses_candidate_bytes_and_real_browser_interaction() {
    let path = |key| PathBuf::from(std::env::var_os(key).expect(key));
    let project = Project::new();
    let source = project.0.join("app.js");
    fs::write(&source, "document.querySelector('button').onclick = () => {\n  document.querySelector('output').textContent = '结果😀';\n};\n").unwrap();
    fs::write(
        project.0.join("browser.test.mjs"),
        include_str!("../tests/fixtures/browser-coverage/probe.mjs"),
    ).unwrap();
    project.git(&["add", "."]);
    project.git(&["commit", "-m", "固定浏览器测试候选"]);
    let mut state = project.state();
    let collector = crate::coverage_collection::Collector::Browser(crate::coverage_collection::BrowserCollector {
        node: path("AUTO_MONITOR_TEST_NODE"), browser: path("AUTO_MONITOR_TEST_BROWSER"),
        driver: Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/browser-coverage/driver.mjs"),
        test_files: vec!["browser.test.mjs".into()],
    });
    state.config.coverage_collectors.insert("browser-lines".into(), collector);
    let check_area = Project::new();
    let root = check_area.0.join("check");
    fs::create_dir_all(root.join("scratch")).unwrap();
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"verify","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}
    })).unwrap();
    freeze_collectors(&state, &mut checkpoint).unwrap();
    let control = AtomicU8::new(0);
    let mut runner = CheckRunner::new(&root, &state, &checkpoint, &control, &project.0, &root, None);
    let mut check = runner.run("browser-lines", "test -f app.js", 1).unwrap().unwrap();
    attach_coverage(&checkpoint, &mut runner, "browser-lines", &mut check);
    let provenance = &check["coverage_provenance"];
    let diagnostic = provenance["collector_checks"][0]["stderr"].as_str()
        .and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();
    assert_eq!(provenance["kind"], "coordinator_browser", "{check}; {diagnostic}");
    assert!(provenance["error"].is_null(), "{check}; {diagnostic}");
    assert_eq!(provenance["tools"].as_object().unwrap().len(), 3);
    let changed = BTreeMap::from([("app.js".into(), vec![std::ops::Range { start: 2, end: 3 }])]);
    let hits = diff_coverage::read_report(&check, &project.0, &changed, 1024 * 1024).unwrap();
    assert!(hits["app.js"][&2]);
    let raw = provenance["collector_checks"][0]["stdout"].as_str().unwrap();
    fs::write(&source, "document.title = 'different';\n").unwrap();
    assert!(browser_coverage::convert(&fs::read_to_string(raw).unwrap(), &project.0)
        .unwrap_err().contains("源码与候选不同"));
}

#[test]
#[cfg(unix)]
fn controller_supplies_the_exact_publication_base_to_isolated_checks() {
    let project = Project::new();
    let mut state = project.state();
    state.config.build_environment.insert(
        "AUTO_MONITOR_PUBLICATION_BASE".into(),
        "unused-configured-base".into(),
    );
    let root = project.0.join(".git/check-base");
    fs::create_dir_all(root.join("scratch")).unwrap();
    let checkpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"verify","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}
    })).unwrap();
    let control = AtomicU8::new(0);
    let head = project.git(&["rev-parse", "HEAD"]);
    let mut runner = CheckRunner::new(&root, &state, &checkpoint, &control, &project.0, &root, None);
    runner.candidate_base = Some(head.trim());
    let result = runner
        .run("scan-secrets", "test \"$AUTO_MONITOR_PUBLICATION_BASE\" = \"$(git rev-parse HEAD)\"", 1)
        .unwrap()
        .unwrap();
    assert_eq!(result["passed"], true, "{result}");
}

#[test]
fn integration_refuses_a_missing_source_ref_before_running_checks_or_saving_a_pass() {
    let project = Project::new();
    let mut state = project.state();
    state.config.task_type = "code".into();
    let directory = project.0.join(".git/run");
    fs::create_dir(&directory).unwrap();
    state.checkpoint_directory = directory.clone();
    let tree = project.git(&["rev-parse", "HEAD^{tree}"]).trim().to_owned();
    let commit = project.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"review","tasks":[{"id":"BUILD","depends_on":[]}],"accepted":[],
        "budget":{"authorized":{"calls":10},"used":{"calls":0}},
        "receipts":{ "/contract/verification":{"passed":true,"task_id":"BUILD","binding":state.binding,
            "spec_version":null,"tree":tree,"repository":"main"}}
    })).unwrap();
    let staged: delivery::Integration = serde_json::from_value(json!({
        "binding":state.binding,"repository":"main","task_id":"BUILD","spec_version":null,
        "source":"missing-source-ref","commit":commit,"tree":tree,"review":{},"result":null
    }))
    .unwrap();
    let error =
        integration_check(&directory, &state, &checkpoint, &staged, &AtomicU8::new(0)).unwrap_err();
    assert!(error.contains("missing-source-ref"), "{error}");
    assert_eq!(project.git(&["rev-parse", "HEAD"]).trim(), commit);
    assert!(state.deliveries.is_empty());
    let attempts = fs::read_dir(directory.join("integration/000000")).unwrap();
    for attempt in attempts {
        assert!(!attempt.unwrap().path().join("result.json").exists());
    }
}

#[test]
#[cfg(unix)]
fn integration_requires_frozen_requirement_coverage_on_the_merged_tree() {
    let project = Project::new();
    let mut state = project.state();
    state.project_policies.clear();
    state.config.task_type = "code".into();
    state.config.checks.insert("coverage".into(), "test -f app.cjs".into());
    let source = project.git(&["rev-parse", "HEAD"]).trim().to_owned();
    fs::write(project.0.join("app.cjs"), "console.log(1);\n").unwrap();
    project.git(&["add", "."]);
    project.git(&["commit", "-m", "准备需复验覆盖的合入候选"]);
    let commit = project.git(&["rev-parse", "HEAD"]).trim().to_owned();
    let tree = project.git(&["rev-parse", "HEAD^{tree}"]).trim().to_owned();
    let directory = project.0.join(".git/run");
    fs::create_dir(&directory).unwrap();
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding, "phase":"review", "tasks":[{"id":"BUILD","depends_on":[],
            "delivery_scope":"function","criterion_ids":["main:1"],"integration_check_ids":[]}],
        "accepted":[], "budget":{"authorized":{"calls":10},"used":{"calls":0}}, "receipts":{}
    })).unwrap();
    let requirements = workflow_contract::draft(&json!({"spec":[{
        "id":"R1","criterion_id":"main:1","requirement":"写入运行源码",
        "acceptance":"覆盖已执行的改动","check_ids":["coverage"],
        "diff_coverage":{"check_id":"coverage","paths":["app.cjs"],"minimum_percent":100}
    }]})).unwrap().unwrap();
    workflow_contract::freeze_requirements(&mut checkpoint, requirements, vec![]).unwrap();
    let version = workflow_contract::version(&checkpoint).clone();
    checkpoint.receipts.insert(workflow_contract::GATE.into(), json!({
        "passed":true,"task_id":"BUILD","binding":state.binding,
        "spec_version":version,"tree":tree,"repository":"main"
    }));
    let staged: delivery::Integration = serde_json::from_value(json!({
        "binding":state.binding,"repository":"main","task_id":"BUILD","spec_version":version,
        "source":source,"commit":commit,"tree":tree,"review":{},"result":null
    })).unwrap();
    let result = integration_check(&directory, &state, &checkpoint, &staged, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(result["passed"], false, "{result}");
    let checks = result["checks"].as_array().unwrap();
    assert!(checks.iter().any(|row| row["check_id"] == "coverage" && row["exit_code"] == 0));
    assert!(checks.iter().any(|row| row["check_id"] == "diff-coverage:R1"
        && row["passed"] == false && row["detail"].as_str().unwrap().contains("缺少受控覆盖率")));

    state.config.managed_plan = true;
    let managed = integration_check(&directory, &state, &checkpoint, &staged, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(managed["passed"], false, "{managed}");
    let checks = managed["checks"].as_array().unwrap();
    assert!(checks.iter().any(|row| row["check_id"] == "coverage" && row["exit_code"] == 0), "{managed}");
    assert!(checks.iter().any(|row| row["check_id"] == "diff-coverage:R1" && row["passed"] == false));

    state.config.checks.clear();
    assert_eq!(integration_check(&directory, &state, &checkpoint, &staged, &AtomicU8::new(0)).unwrap_err(),
        "合入缺少冻结的需求覆盖检查 coverage");

    state.config.checks.insert("coverage".into(), "test -f app.cjs".into());
    state.project_policies.insert("main".into(), serde_json::from_value(json!({
        "version":1,"coverage":{"check_id":"coverage","source_paths":["app.cjs"]}
    })).unwrap());
    let shared = integration_check(&directory, &state, &checkpoint, &staged, &AtomicU8::new(0)).unwrap().unwrap();
    let checks = shared["checks"].as_array().unwrap();
    assert_eq!(checks.iter().filter(|row| row["check_id"] == "coverage").count(), 1, "{shared}");
    for id in ["diff-coverage:R1", "diff-coverage:project-policy"] {
        assert!(checks.iter().any(|row| row["check_id"] == id && row["passed"] == false), "{shared}");
    }
}

#[test]
fn powershell_materialization_preserves_unicode_and_encodes_the_script_path_as_data() {
    let root = std::env::temp_dir().join(format!(
        "am-script-中文 '$literal-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&root).unwrap();
    let test: workflow_contract::AcceptanceTest = serde_json::from_value(json!({
        "id":"unicode","shell":"powershell","source":"\u{feff}Write-Output '实际验收'"
    }))
    .unwrap();
    let (run, syntax) = materialize_test(&root, &test).unwrap();
    assert_eq!(
        fs::read(root.join("unicode.ps1")).unwrap(),
        "\u{feff}Write-Output '实际验收'".as_bytes()
    );
    let encoded = run
        .split("-EncodedCommand '")
        .nth(1)
        .unwrap()
        .split('\'')
        .next()
        .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
    let utf16: Vec<_> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let command = String::from_utf16(&utf16).unwrap();
    let path = base64::engine::general_purpose::STANDARD
        .encode(root.join("unicode.ps1").to_str().unwrap());
    assert!(command.contains(&format!("FromBase64String('{path}')")));
    assert!(!command.contains("$literal"));
    assert!(command.contains("exit $LASTEXITCODE"));
    assert!(syntax.contains(&format!("FromBase64String('{path}')")));
    assert!(syntax.contains("Parser]::ParseFile"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[cfg(unix)]
fn preparation_milestone_skips_future_app_gates_but_final_delivery_runs_them() {
    let project = Project::new();let mut state = project.state();state.project_policies.clear();
    state.config.task_type = "code".into();state.task_branch="main".into();
    state.config.checks.clear();
    let directory = project.0.join(".git/run");fs::create_dir(&directory).unwrap();
    state.checkpoint_directory = directory.clone();
    fs::write(project.0.join("docs.md"), "真实准备文档").unwrap();
    project.git(&["add", "docs.md"]);project.git(&["commit", "-m", "保存准备文档测试数据"]);
    let tree = project.git(&["rev-parse", "HEAD^{tree}"]).trim().to_owned();
    state.binding.candidate_id=tree.clone();
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"execute","tasks":[
            {"id":"PREP","depends_on":[],"delivery_scope":"module","criterion_ids":["main:1"],"check_ids":["A-1"]},
            {"id":"FINAL","depends_on":["PREP"],"delivery_scope":"requirement","criterion_ids":["main:1"],"check_ids":["A-2"]}],
        "accepted":[],"budget":{"authorized":{"calls":10},"used":{"calls":0}},"receipts":{}
    })).unwrap();
    let requirements = workflow_contract::draft(&json!({"spec":[
        {"id":"R1","criterion_id":"main:1","requirement":"准备文档","acceptance":"文档存在","check_ids":["A-1"]},
        {"id":"R2","criterion_id":"main:1","requirement":"实施 App","acceptance":"源码存在","check_ids":["A-2"]}]})).unwrap().unwrap();
    let tests = workflow_contract::acceptance_tests(&json!({"acceptance_tests":[
        {"id":"A-1","shell":"posix","source":"test -s docs.md\n"},
        {"id":"A-2","shell":"posix","source":"test -s app.swift\n"}]})).unwrap();
    workflow_contract::freeze_requirements(&mut checkpoint, requirements, tests).unwrap();
    state.deliveries.push(json!({"kind":"candidate","task_id":"PREP","repository":"main","tree":tree}));
    let result = run(&directory, &mut state, &mut checkpoint, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(result["passed"], true, "{result}");
    assert!(!result["checks"].as_array().unwrap().iter().any(|row| row["check_id"] == "A-2"));
    // Restore an old saved failure through the real coordinator, with no role call.
    let mut previous_binding=state.binding.clone();previous_binding.candidate_id="older-input-tree".into();
    let obsolete=json!({"binding":previous_binding,"task_id":"PREP","spec_version":workflow_contract::version(&checkpoint),
        "tree":tree,"passed":false,"checks":[{"check_id":"A-2","passed":false,"detail":"尚未进入 App 实施阶段"}]});
    workflow_contract::finish_verification(&mut checkpoint, obsolete).unwrap();
    let issue_key=format!("/contract/issues/{}/PREP",state.binding.input_revision);
    let issues=checkpoint.receipts.get_mut(&issue_key).unwrap()["issues"].as_object_mut().unwrap();
    let mut repeated=issues["gate:A-2"].clone();repeated["id"]=json!("gate:A-2:3");issues.insert("gate:A-2:3".into(),repeated);
    checkpoint.receipts.insert("PREP".into(),json!({"summary":"已保存的准备文档提交","execution_results":[]}));
    crate::run_checkpoint::create_run(&directory,&checkpoint).unwrap();
    persist(&directory,&mut state).unwrap();
    let control=AtomicU8::new(0);let mut migrated=false;
    let outcome=super::super::run(&directory,&control,|_,bytes|{
        let text=String::from_utf8_lossy(bytes);if text.contains("按当前里程碑范围复验") {migrated=true;}
        if text.contains("客观检查通过，候选交给 Reviewer") {control.store(1,std::sync::atomic::Ordering::Release);}
    }).unwrap();
    let reason=match &outcome {super::super::WorkflowOutcome::Waiting(reason)=>reason.as_str(),_=>"非等待状态"};
    assert!(matches!(outcome,super::super::WorkflowOutcome::Paused),"{reason}; {}",read(&directory).unwrap().last_error);assert!(migrated);
    checkpoint=crate::run_checkpoint::open_run(&directory,&state.binding).unwrap();
    assert_eq!(checkpoint.phase,RunPhase::Review);assert_eq!(read(&directory).unwrap().calls,0);
    assert_eq!(checkpoint.receipts[workflow_contract::GATE]["passed"],true);
    assert_eq!(checkpoint.receipts[&issue_key]["issues"]["gate:A-2:3"]["status"],"superseded");
    let staged: delivery::Integration = serde_json::from_value(json!({
        "binding":state.binding,"repository":"main","task_id":"PREP","spec_version":workflow_contract::version(&checkpoint),
        "source":"main","commit":project.git(&["rev-parse","HEAD"]).trim(),"tree":tree,"review":{},"result":null
    })).unwrap();
    let integrated = integration_check(&directory, &state, &checkpoint, &staged, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(integrated["passed"], true, "{integrated}");
    assert!(!integrated["checks"].as_array().unwrap().iter().any(|row| row["check_id"] == "A-2"));
    checkpoint.accepted.push("PREP".into());checkpoint.phase=RunPhase::Verify;
    state.deliveries.push(json!({"kind":"candidate","task_id":"FINAL","repository":"main","tree":tree}));
    let failed = run(&directory, &mut state, &mut checkpoint, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(failed["passed"], false);assert!(failed["checks"].as_array().unwrap().iter().any(|row| row["check_id"] == "A-2" && row["passed"] == false));
    fs::write(project.0.join("app.swift"), "struct App {}\n").unwrap();
    let final_tree = candidate_tree(&project.0, &directory.join("final-index")).unwrap();
    state.deliveries.push(json!({"kind":"candidate","task_id":"FINAL","repository":"main","tree":final_tree}));
    let passed = run(&directory, &mut state, &mut checkpoint, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(passed["passed"], true, "{passed}");
    assert!(passed["checks"].as_array().unwrap().iter().any(|row| row["check_id"] == "A-2" && row["passed"] == true));
    // A module may defer a future business gate, but cannot hide coverage for source it changes.
    let mut frozen = workflow_contract::frozen_requirements(&checkpoint).unwrap();
    frozen[1].check_ids.push("coverage".into());
    frozen[1].diff_coverage = Some(workflow_contract::DiffCoverage { check_id:"coverage".into(),paths:vec!["app.swift".into()],minimum_percent:100 });
    checkpoint.receipts.remove("/contract/spec"); // Independent coverage-policy scenario.
    workflow_contract::freeze_requirements(&mut checkpoint, frozen, vec![]).unwrap();
    checkpoint.accepted.clear();checkpoint.phase=RunPhase::Verify;
    state.config.checks.insert("coverage".into(), "/bin/sh -c true".into());
    state.config.checks.insert("A-1".into(), "/bin/sh -c 'test -s docs.md'".into());
    state.deliveries.push(json!({"kind":"candidate","task_id":"PREP","repository":"main","tree":final_tree}));
    let uncovered = run(&directory, &mut state, &mut checkpoint, &AtomicU8::new(0)).unwrap().unwrap();
    assert_eq!(uncovered["passed"],false);
    assert!(uncovered["checks"].as_array().unwrap().iter().any(|row| row["check_id"] == "coverage" && row["coverage_error"].as_str().is_some_and(|error|error.contains("缺少受控覆盖率"))));
}

#[test]
#[cfg(target_os = "linux")]
fn native_checks_use_per_invocation_temp_and_preserve_toolchain_inputs() {
    let project = Project::new();
    let tools = Project::new();
    fs::write(tools.0.join("available"), "tool cache input").unwrap();
    let mut state = project.state();
    state.config.build_environment.insert("CARGO_HOME".into(), tools.0.to_string_lossy().into_owned());
    state.config.build_environment.insert("RUSTUP_HOME".into(), tools.0.to_string_lossy().into_owned());
    let runs = Project::new();
    let root = runs.0.join("check");
    fs::create_dir_all(root.join("scratch")).unwrap();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"verify","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}
    })).unwrap();
    let control = AtomicU8::new(0);
    let mut runner = CheckRunner::new(&root, &state, &checkpoint, &control, &project.0, &root, None);
    let command = r#"test "$TMPDIR" = "$TEMP" && test "$TMP" = "$TMPDIR" &&
        test "$LLVM_PROFILE_FILE" = "$TMPDIR/%p-%m.profraw" &&
        test -f "$CARGO_HOME/available" && test -f "$RUSTUP_HOME/available" &&
        ! (printf 'must fail' > "$CARGO_HOME/forbidden") &&
        test ! -e "$TMPDIR/value" && printf 'result' > "$TMPDIR/value" &&
        printf '%s\n' "$TMPDIR""#;
    let result = runner.run("temp-and-tools", command, 2).unwrap().unwrap();
    assert_eq!(result["passed"], true, "{result}");
    for (index, check) in result["runs"].as_array().unwrap().iter().enumerate() {
        let temporary = root.join("scratch").join(format!("tmp-{index}"));
        let stdout = fs::read_to_string(check["stdout"].as_str().unwrap()).unwrap();
        assert_eq!(stdout.trim(), temporary.to_str().unwrap());
        assert_eq!(fs::read_to_string(temporary.join("value")).unwrap(), "result");
    }
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires a Git candidate and locally prepared offline Cargo dependencies"]
fn native_check_runner_builds_the_readonly_project_candidate() {
    let path = |name| PathBuf::from(std::env::var_os(name).expect(name)).canonicalize().unwrap();
    let candidate = path("AUTO_MONITOR_TEST_RUST_CANDIDATE");
    let cache = path("AUTO_MONITOR_TEST_RUST_CACHE");
    let test_area = Project::new();
    let mut state = test_area.state();
    state.config.build_environment.insert(
        "CARGO_HOME".into(), path("AUTO_MONITOR_TEST_CARGO_HOME").to_string_lossy().into_owned()
    );
    let root = test_area.0.join("check");
    fs::create_dir_all(root.join("scratch")).unwrap();
    let checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"verify","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}
    })).unwrap();
    let control = AtomicU8::new(0);
    let mut runner = CheckRunner::new(&root, &state, &checkpoint, &control, &candidate, &root, Some(&cache));
    let cargo = path("AUTO_MONITOR_TEST_CARGO");
    let arguments = ["check", "--offline", "--locked", "-p", "auto-monitor-core"].map(std::ffi::OsString::from);
    let result = runner.run_collector("check-readonly-rust", &cargo, &arguments).unwrap();
    let stderr = fs::read_to_string(result["stderr"].as_str().unwrap()).unwrap();
    if let Some(path) = std::env::var_os("AUTO_MONITOR_TEST_RUST_RESULT") {
        fs::write(path, &stderr).unwrap();
    }
    assert_eq!(result["passed"], true, "{result}; {stderr}");
    assert!(stderr.contains("Finished"), "{stderr}");
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires the first-party Git snapshot, offline Cargo dependencies, and Chrome"]
fn first_party_browser_coverage_verifies_candidate_application() {
    let path = |name| PathBuf::from(std::env::var_os(name).expect(name)).canonicalize().unwrap();
    let candidate = path("AUTO_MONITOR_TEST_BROWSER_CANDIDATE");
    let cache = path("AUTO_MONITOR_TEST_BROWSER_CACHE");
    let test_area = Project::new();
    let mut state = test_area.state();
    state.config.build_environment.insert(
        "CARGO_HOME".into(), path("AUTO_MONITOR_TEST_CARGO_HOME").to_string_lossy().into_owned()
    );
    let driver = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/collect-browser-coverage.mjs");
    state.config.coverage_collectors.insert("browser-lines".into(),
        crate::coverage_collection::Collector::Browser(crate::coverage_collection::BrowserCollector {
            node:path("AUTO_MONITOR_TEST_NODE"), browser:path("AUTO_MONITOR_TEST_BROWSER"), driver,
            test_files:vec!["web/tests/task-menu-refresh.spec.mjs".into(),
                            "web/tests/execution-workspace.spec.mjs".into()],
        }));
    let root = path("AUTO_MONITOR_TEST_BROWSER_EVIDENCE").join("check");
    fs::create_dir_all(root.join("scratch")).unwrap();
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"verify","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}
    })).unwrap();
    freeze_collectors(&state, &mut checkpoint).unwrap();
    let control = AtomicU8::new(0);
    let mut runner = CheckRunner::new(&root, &state, &checkpoint, &control, &candidate, &root, Some(&cache));
    let build = "cargo build --offline --locked -p auto-monitor-web";
    let mut check = runner.run("browser-lines", build, 1).unwrap().unwrap();
    attach_coverage(&checkpoint, &mut runner, "browser-lines", &mut check);
    save_json(&root.join("receipt.json"), &check).unwrap();
    assert_eq!(check["passed"], true, "{check}");
    let provenance = &check["coverage_provenance"];
    assert_eq!(provenance["kind"], "coordinator_browser", "{check}");
    assert!(provenance["error"].is_null(), "{check}");
    let report = fs::read_to_string(provenance["report"].as_str().unwrap()).unwrap();
    assert!(report.contains("SF:web/agent-ui.js"));
    assert!(report.contains("SF:web/acceptance-ui.js"));
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires the first-party Git snapshot, offline Cargo dependencies, and Rust LLVM tools"]
fn first_party_rust_coverage_uses_candidate_test_binaries() {
    let path = |name| PathBuf::from(std::env::var_os(name).expect(name)).canonicalize().unwrap();
    let candidate = path("AUTO_MONITOR_TEST_RUST_CANDIDATE");
    let cache = path("AUTO_MONITOR_TEST_RUST_CACHE");
    let test_area = Project::new();
    let mut state = test_area.state();
    state.config.build_environment.insert(
        "CARGO_HOME".into(), path("AUTO_MONITOR_TEST_CARGO_HOME").to_string_lossy().into_owned()
    );
    let command = path("AUTO_MONITOR_TEST_RUST_DRIVER");
    let command = shlex::try_quote(command.to_str().unwrap()).unwrap();
    let id = "rust-lines";
    state.config.coverage_collectors.insert(id.into(),
        crate::coverage_collection::Collector::Llvm(crate::coverage_collection::LlvmCollector {
            profdata: path("AUTO_MONITOR_TEST_RUST_PROFDATA"),
            cov: path("AUTO_MONITOR_TEST_RUST_COV"),
            binaries: [
                "coverage-core", "coverage-protocol_reports", "coverage-cli-main", "coverage-web-main",
                "coverage-conveyor", "coverage-native_tasks", "coverage-run_command",
                "coverage-module_stream_http", "coverage-task_list_http",
            ].map(str::to_owned).to_vec(),
        }));
    let root = path("AUTO_MONITOR_TEST_RUST_EVIDENCE").join("check");
    fs::create_dir_all(root.join("scratch")).unwrap();
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"verify","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}},"receipts":{}
    })).unwrap();
    freeze_collectors(&state, &mut checkpoint).unwrap();
    let control = AtomicU8::new(0);
    let mut runner = CheckRunner::new(&root, &state, &checkpoint, &control, &candidate, &root, Some(&cache));
    let mut check = runner.run(id, &command, 1).unwrap().unwrap();
    attach_coverage(&checkpoint, &mut runner, id, &mut check);
    save_json(&root.join("receipt.json"), &check).unwrap();
    assert_eq!(check["passed"], true, "{check}");
    let provenance = &check["coverage_provenance"];
    assert_eq!(provenance["kind"], "coordinator_llvm", "{check}");
    assert!(provenance["error"].is_null(), "{check}");
    let report = fs::read_to_string(provenance["report"].as_str().unwrap()).unwrap();
    assert!(report.contains("crates/auto-monitor-core/src/project_pipeline.rs"));
    for source in ["crates/auto-monitor-cli/src/main.rs", "crates/auto-monitor-web/src/main.rs"] {
        let covered = report.split("end_of_record").any(|record| {
            record.lines().any(|line| line.starts_with("SF:") && line.ends_with(source))
                && record.lines().any(|line| {
                    line.strip_prefix("DA:").and_then(|pair| pair.split_once(','))
                        .is_some_and(|(_, count)| count.parse::<u64>().is_ok_and(|count| count > 0))
                })
        });
        assert!(covered, "候选实际执行未覆盖 {source}");
    }
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires the first-party Git snapshot, candidate Cargo binaries, and Coverage.py"]
fn first_party_python_coverage_checks_candidate_native_entrypoints() {
    let path = |name| PathBuf::from(std::env::var_os(name).expect(name)).canonicalize().unwrap();
    let candidate = path("AUTO_MONITOR_TEST_PYTHON_CANDIDATE");
    let cache = path("AUTO_MONITOR_TEST_PYTHON_CACHE");
    let test_area = Project::new();
    let mut state = test_area.state();
    let id = "python-lines";
    let python = path("AUTO_MONITOR_TEST_PYTHON");
    state.config.coverage_collectors.insert(id.into(),
        crate::coverage_collection::Collector::Python(crate::coverage_collection::PythonCollector {
            python: python.clone(), coverage_wheel: path("AUTO_MONITOR_TEST_COVERAGE_WHEEL"),
            test_files: ["tests/test_native_entrypoints.py", "tests/test_native_handoff.py"]
                .map(str::to_owned).to_vec(),
            subprocess: true,
        }));
    let command = format!("{} -B -m unittest -v tests.test_native_entrypoints tests.test_native_handoff",
        shlex::try_quote(python.to_str().unwrap()).unwrap());
    let root = path("AUTO_MONITOR_TEST_PYTHON_EVIDENCE").join("check");
    fs::create_dir_all(root.join("scratch")).unwrap();
    let mut checkpoint: RunCheckpoint = serde_json::from_value(json!({
        "binding":state.binding,"phase":"verify","tasks":[],"accepted":[],
        "budget":{"authorized":{},"used":{}}, "receipts":{}
    })).unwrap();
    freeze_collectors(&state, &mut checkpoint).unwrap();
    let control = AtomicU8::new(0);
    let mut runner = CheckRunner::new(&root, &state, &checkpoint, &control, &candidate, &root, Some(&cache));
    let mut check = runner.run(id, &command, 1).unwrap().unwrap();
    attach_coverage(&checkpoint, &mut runner, id, &mut check);
    save_json(&root.join("receipt.json"), &check).unwrap();
    assert_eq!(check["passed"], true, "{check}");
    let provenance = &check["coverage_provenance"];
    assert_eq!(provenance["kind"], "coordinator_python", "{check}");
    assert!(provenance["error"].is_null(), "{check}");
    let collection = &provenance["collector_checks"][0];
    let log = fs::read_to_string(collection["stderr"].as_str().unwrap()).unwrap();
    assert!(log.contains("Ran 6 tests") && !log.contains("skipped"), "{log}");
    assert!(provenance["profiles"].as_object().unwrap().len() > 1);
    let report = fs::read_to_string(provenance["report"].as_str().unwrap()).unwrap();
    assert!(report.contains("SF:auto_monitor/native_handoff.py"));
    assert!(report.contains("SF:console/__main__.py"));
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires the first-party task created through the native CLI and all registered tools"]
fn first_party_registered_checks_use_one_candidate() {
    let path = |name| PathBuf::from(std::env::var_os(name).expect(name)).canonicalize().unwrap();
    let directory = path("AUTO_MONITOR_TEST_REGISTERED_TASK");
    let cache = path("AUTO_MONITOR_TEST_REGISTERED_CACHE");
    let root = path("AUTO_MONITOR_TEST_REGISTERED_EVIDENCE").join("check");
    fs::create_dir_all(root.join("scratch")).unwrap();
    let state = read(&directory).unwrap();
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(state.calls, 0);
    assert!(state.config.managed_plan);
    assert_eq!(state.config.coverage_collectors.len(), 4);
    freeze_collectors(&state, &mut checkpoint).unwrap();
    let candidate = state.source_root();
    let tree = git(candidate, &["rev-parse", "HEAD^{tree}"]).unwrap();
    let control = AtomicU8::new(0);
    let mut runner = CheckRunner::new(&root, &state, &checkpoint, &control, candidate, &root, Some(&cache));
    let base = std::env::var("AUTO_MONITOR_TEST_REGISTERED_BASE").unwrap();
    runner.candidate_base = Some(&base);
    let selected = std::env::var("AUTO_MONITOR_TEST_REGISTERED_CHECKS").unwrap_or_default();
    let mut results = Vec::new();
    for id in ["native-build", "native-lint", "project-tests", "scan-secrets", "scan-deps",
        "rust-lines", "python-lines", "node-lines", "browser-lines"] {
        if !selected.is_empty() && !selected.split(',').any(|name| name == id) {
            continue;
        }
        let mut result = runner.run(id, &state.config.checks[id], 1).unwrap().unwrap();
        if state.config.coverage_collectors.contains_key(id) {
            attach_coverage(&checkpoint, &mut runner, id, &mut result);
        }
        results.push(result);
        save_json(&root.join("receipt.json"), &json!({"tree":tree, "checks":results})).unwrap();
    }
    assert!(!results.is_empty());
    assert_eq!(git(candidate, &["status", "--porcelain"]).unwrap(), "");
    for result in results {
        assert_eq!(result["passed"], true, "{result}");
        assert!(result["coverage_error"].is_null(), "{result}");
    }
}

#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires the same candidate's completed registered-check receipts"]
fn first_party_registered_coverage_reports_remaining_changed_lines() {
    let path = |name| PathBuf::from(std::env::var_os(name).expect(name)).canonicalize().unwrap();
    let state = read(&path("AUTO_MONITOR_TEST_REGISTERED_TASK")).unwrap();
    let directory = path("AUTO_MONITOR_TEST_REGISTERED_EVIDENCE").join("check");
    let raw: Value = serde_json::from_slice(&fs::read(directory.join("receipt.json")).unwrap()).unwrap();
    let candidate = state.source_root();
    let base = std::env::var("AUTO_MONITOR_TEST_REGISTERED_BASE").unwrap();
    let tree = git(candidate, &["rev-parse", "HEAD^{tree}"]).unwrap();
    assert_eq!(raw["tree"], tree);
    let rules = project_pipeline::coverage_rules(&state);
    let paths = rules.iter().flat_map(|rule| rule.paths.iter().cloned()).collect::<Vec<_>>();
    let changed = diff_coverage::changed_lines(candidate, &base, &tree, &[], &paths).unwrap();
    let mut checks = raw["checks"].as_array().unwrap().clone();
    if let Some(other) = std::env::var_os("AUTO_MONITOR_TEST_REGISTERED_ADDITIONAL_EVIDENCE") {
        let other: Value = serde_json::from_slice(&fs::read(other).unwrap()).unwrap();
        assert_eq!(other["tree"], tree);
        for check in other["checks"].as_array().unwrap() {
            checks.retain(|previous| previous["check_id"] != check["check_id"]);
            checks.push(check.clone());
        }
    }
    let mut results = Vec::new();
    for (id, (name, rule)) in applicable_project_coverage(&rules, &changed) {
        let check = checks.iter().find(|result| result["check_id"] == id).unwrap();
        let report = diff_coverage::read_report(check, candidate, &changed, state.config.max_output_bytes);
        let result = diff_coverage::evaluate(&name, rule, &changed, &report, &check["coverage_provenance"]["report"]);
        results.push(result);
    }
    save_json(&directory.join("incremental-coverage.json"),
        &json!({"base":base, "tree":tree, "checks":results})).unwrap();
    assert!(!results.is_empty());
    assert!(results.iter().all(|result| result["minimum_percent"] == 100));
}
