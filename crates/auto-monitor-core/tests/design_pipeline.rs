#![cfg(target_os = "linux")]

use auto_monitor_core::{agent_workflow, console_session::Session};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
fn concept_files() -> Vec<String> {
    [
        "design/信息架构与页面清单.md",
        "design/用户流程.mmd",
        "design/方案对比.md",
        "design/主模块/主页/方案A/线框/主模块-主页-v1.svg",
        "design/主模块/主页/方案B/线框/主模块-主页-v1.svg",
    ]
    .map(str::to_owned)
    .to_vec()
}
fn visual_files() -> Vec<String> {
    [
        "design/设计规范.md",
        "design/组件清单.md",
        "design/主模块/主页/交互说明.md",
        "design/主模块/主页/方案A/视觉/主模块-主页-v1.svg",
    ]
    .map(str::to_owned)
    .to_vec()
}

#[test]
#[ignore = "invoked as an isolated design role"]
fn design_role() {
    let args: Vec<_> = std::env::args_os().collect();
    let context: Value = serde_json::from_slice(&fs::read(&args[args.len() - 2]).unwrap()).unwrap();
    let mut report = context["report_template"].clone();
    let stage = context["stage"].as_str().unwrap();
    match stage {
        "plan" => {
            report["summary"] =
                json!("核对项目现有 README；按原生 HTML/CSS/JS 结构交付静态设计资料");
            report["spec"] = json!([
                {"id":"R1","criterion_id":"concept:1","requirement":"提供两套线框",
                    "acceptance":"每页同时具有方案A和方案B","check_ids":["design:artifacts"]},
                {"id":"R2","criterion_id":"design-delivery:1","requirement":"交付所选视觉稿",
                    "acceptance":"只生成方案A视觉稿和交互规范","check_ids":["design:artifacts"]},
                {"id":"R3","criterion_id":"req:1:1","requirement":"交付完整设计",
                    "acceptance":"图纸、方案和规范均可读取","check_ids":["design:artifacts"]}
            ]);
        }
        "plan_assignments" => {
            let item = |id: &str,
                        module: &str,
                        scope: &str,
                        deps: Vec<&str>,
                        criteria: Vec<&str>,
                        files: Vec<String>| {
                let writable = scope == "function";
                let mut item = json!({"id":id,"module_id":module,"file":"design/设计规范.md","symbol":"design",
                    "objective":"交付并核对静态设计资料","inputs":"冻结设计需求","outputs":"设计图纸与规范",
                    "boundaries":["仅写 design 内声明的静态图纸"],
                    "verification":["Given 静态图纸 | When 内置验收读取 | Then 文件完整且没有动态代码"],
                    "depends_on":deps,"delivery_scope":scope,"criterion_ids":criteria,
                    "check_ids":["design:artifacts"],"test_files":[],"edit_files":files,
                    "dispatch_requirements":if writable {json!({"workspace":"project_worktree","tests":[]})}else{Value::Null},
                    "publication_check_ids":[],"review_test":null});
                if !writable {
                    item["kind"] = json!("verification");
                    item["publication_source_task"] = Value::Null;
                }
                item
            };
            report["plan"] = json!([
                item(
                    "CONCEPT",
                    "concept",
                    "function",
                    vec![],
                    vec!["concept:1"],
                    concept_files()
                ),
                item(
                    "CHECK-CONCEPT",
                    "concept",
                    "module",
                    vec!["CONCEPT"],
                    vec!["concept:1"],
                    vec![]
                ),
                item(
                    "VISUAL",
                    "design-delivery",
                    "function",
                    vec!["CHECK-CONCEPT"],
                    vec!["design-delivery:1"],
                    visual_files()
                ),
                item(
                    "CHECK-VISUAL",
                    "design-delivery",
                    "module",
                    vec!["VISUAL"],
                    vec!["design-delivery:1"],
                    vec![]
                ),
                item(
                    "FINAL",
                    "design-delivery",
                    "requirement",
                    vec!["CHECK-VISUAL"],
                    vec!["concept:1", "design-delivery:1", "req:1:1"],
                    vec![]
                )
            ]);
        }
        "coverage" => {}
        "execute" => {
            let workspace = Path::new(context["workspace"].as_str().unwrap());
            let files = match report["task_id"].as_str().unwrap() {
                "CONCEPT" => concept_files(),
                "VISUAL" => visual_files(),
                _ => vec![],
            };
            for file in files {
                let path = workspace.join(&file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, if file.ends_with(".svg") {
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\"><rect width=\"50\" height=\"50\"/></svg>"
                } else { "静态设计内容\n" }).unwrap();
            }
            report["claims"] = json!(context["workflow_contract"]["requirements"]
                .as_array()
                .unwrap()
                .iter()
                .map(
                    |row| json!({"ref_requirement":row["id"],"implementation":"静态图纸",
                    "verification":"由内置图纸验收核对"})
                )
                .collect::<Vec<_>>());
        }
        "review" => {
            assert!(
                matches!(report["task_id"].as_str(), Some("CHECK-CONCEPT" | "FINAL")),
                "中间设计派单须由客观检查接收"
            );
            assert_eq!(context["workflow_contract"]["verification"]["passed"], true);
            report["acceptance_evidence"] = json!(context["workflow_contract"]["requirements"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| json!({"ref_requirement":row["id"],"check_id":"design:artifacts"}))
                .collect::<Vec<_>>());
        }
        _ => panic!("unexpected design stage {stage}: {context}"),
    }
    fs::write(&args[args.len() - 1], serde_json::to_vec(&report).unwrap()).unwrap();
}

#[test]
fn strict_design_automatically_accepts_interim_artifacts_and_preserves_manual_milestones() {
    for plain_directory in [false, true] {
        run_design_milestones(plain_directory);
    }
}

fn run_design_milestones(plain_directory: bool) {
    let root = Project(std::env::temp_dir().join(format!(
            "am-design-pipeline-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
    let project = root.0.join("project");
    fs::create_dir_all(&project).unwrap();
    if !plain_directory {
        for args in [
            vec!["init", "-b", "main"],
            vec!["config", "user.name", "设计验收"],
            vec!["config", "user.email", "test@example.com"],
        ] {
            git(&project, &args);
        }
    }
    fs::write(project.join("README.md"), "原始业务说明").unwrap();
    fs::write(
        project.join(".auto-monitor-pipeline.json"),
        r#"{"version":1}"#,
    )
    .unwrap();
    if !plain_directory {
        git(&project, &["add", "."]);
        git(&project, &["commit", "-m", "记录设计验收基线"]);
    }
    let role = json!({"program":std::env::current_exe().unwrap(),"provider":"adapter",
        "args":["--ignored","--exact","design_role","--nocapture","--quiet","--","{context}","{report}"]});
    let data = root.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(
            serde_json::from_value(json!({"name":"严格设计验收",
        "agent":{"cwd":project,"requirement":"交付主页的两套线框与选定视觉稿","task_type":"design",
            "worker":role,"reviewer":role,"max_agent_calls":20}}))
            .unwrap(),
        )
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let launch = || {
        session.start_task(id, |_| {}).unwrap().join().unwrap();
    };
    let approval = || {
        session
            .task_operation(id, "plan-approval", json!({}))
            .unwrap()
    };
    launch();
    let plan = approval();
    assert_eq!(
        plan["status"],
        "plan_pending",
        "{}",
        session.list_tasks()[0]
    );
    session
        .task_operation(id, "approve-plan", json!({"revision":plan["revision"]}))
        .unwrap();
    let run = data.join("native-runs").join(id);
    let audit = run.join("git-audit.json");
    fs::write(&audit, "{invalid audit").unwrap();
    launch();
    let interrupted = agent_workflow::read(&run).unwrap();
    assert!(interrupted
        .deliveries
        .iter()
        .all(|row| row["kind"] != "accepted"));
    assert_eq!(
        interrupted
            .deliveries
            .iter()
            .filter(|row| row["kind"] == "candidate")
            .count(),
        1
    );
    fs::remove_file(audit).unwrap();
    let mut missing_evidence = auto_monitor_core::run_checkpoint::open_run(
        &interrupted.checkpoint_directory,
        &interrupted.binding,
    )
    .unwrap();
    let original_tasks = missing_evidence.tasks.clone();
    missing_evidence.tasks[0].contract.insert(
        "publication_check_ids".into(),
        json!(["missing-original-check"]),
    );
    auto_monitor_core::run_checkpoint::save_run(
        &interrupted.checkpoint_directory,
        &missing_evidence,
    )
    .unwrap();
    launch();
    let deferred = agent_workflow::read(&run).unwrap();
    let mut checkpoint = auto_monitor_core::run_checkpoint::open_run(
        &deferred.checkpoint_directory,
        &deferred.binding,
    )
    .unwrap();
    assert_eq!(
        checkpoint.receipts.get("/publication/check-gate").map(|gate| gate["repairing"].clone()),
        Some(json!(true)),
        "phase={:?}, error={}, receipts={:?}", checkpoint.phase, deferred.last_error, checkpoint.receipts.keys().collect::<Vec<_>>()
    );
    assert!(
        checkpoint.accepted.is_empty(),
        "缺少原始证据时自动接收必须延后"
    );
    assert_eq!(
        deferred.calls, interrupted.calls,
        "不能用新角色调用替代缺失证据"
    );
    checkpoint.tasks = original_tasks;
    checkpoint.phase = auto_monitor_core::run_checkpoint::RunPhase::Review;
    auto_monitor_core::run_checkpoint::save_run(&deferred.checkpoint_directory, &checkpoint)
        .unwrap();
    let manual_index = run.join("manual-acceptance-index");
    fs::create_dir(&manual_index).unwrap();
    launch();
    let index_failure = agent_workflow::read(&run).unwrap();
    assert!(
        index_failure.pending.is_some(),
        "保留已捕获的独立 Reviewer 报告"
    );
    assert_eq!(
        index_failure.pending.as_ref().unwrap()["task_id"],
        "CHECK-CONCEPT"
    );
    assert_ne!(
        approval()["status"],
        "module_pending",
        "索引失败不能生成签收回执"
    );
    fs::remove_dir(manual_index).unwrap();
    launch();
    assert_eq!(
        agent_workflow::read(&run).unwrap().calls,
        index_failure.calls,
        "修复索引后接收原报告，不能重复调用 Reviewer"
    );
    let concept = approval();
    assert_eq!(
        concept["status"],
        "module_pending",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(concept["signoff"]["module_id"], "concept");
    assert!(!project.join("design").exists(), "签收前不向原项目写入图纸");
    session
        .task_operation(
            id,
            "approve-module",
            json!({"revision":concept["revision"],"design_option":"方案A"}),
        )
        .unwrap();
    launch();
    let visual = approval();
    assert_eq!(
        visual["status"],
        "module_pending",
        "{}",
        session.list_tasks()[0]
    );
    assert_eq!(visual["signoff"]["task_id"], "FINAL");
    assert_eq!(visual["signoff"]["module_id"], "design-delivery");
    assert!(project.join("design/信息架构与页面清单.md").is_file(), "概念签收后才写入原项目");
    assert!(!project.join("design/主模块/主页/方案A/视觉/主模块-主页-v1.svg").exists(), "最终签收前不写入视觉稿");
    session
        .task_operation(id, "approve-module", json!({"revision":visual["revision"]}))
        .unwrap();
    launch();
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        session.list_tasks()[0]
    );
    let state = agent_workflow::read(&data.join("native-runs").join(id)).unwrap();
    for task in ["CONCEPT", "VISUAL", "CHECK-VISUAL"] {
        let delivery = state
            .deliveries
            .iter()
            .find(|row| row["kind"] == "accepted" && row["task_id"] == task)
            .unwrap();
        assert_eq!(delivery["conclusion"]["reviewed_by"], "automatic_check");
        assert_eq!(delivery["merged"], false, "中间派单只保留任务分支提交");
        if plain_directory {
            assert_eq!(delivery["written_to_directory"], false);
        }
    }
    assert!(project
        .join("design/主模块/主页/方案A/视觉/主模块-主页-v1.svg")
        .is_file());
    assert!(!project.join("design/主模块/主页/方案B/视觉").exists());
    assert_eq!(
        fs::read_to_string(project.join("README.md")).unwrap(),
        "原始业务说明"
    );
    if plain_directory {
        assert!(!project.join(".git").exists());
    }
}

#[test]
fn design_isolation_failure_from_a_dangling_protected_path_does_not_start_the_role() {
    let root = Project(std::env::temp_dir().join(format!(
            "am-design-isolation-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
    let project = root.0.join("project");
    fs::create_dir_all(&project).unwrap();
    for args in [
        vec!["init", "-b", "main"],
        vec!["config", "user.name", "隔离失败测试"],
        vec!["config", "user.email", "test@example.com"],
    ] {
        git(&project, &args);
    }
    fs::write(project.join("README.md"), "原始业务说明").unwrap();
    std::os::unix::fs::symlink("missing-assets", project.join("assets")).unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "记录保护路径失效现场"]);
    let role = json!({"program":std::env::current_exe().unwrap(),"provider":"adapter",
        "args":["--ignored","--exact","design_role","--nocapture","--quiet","--","{context}","{report}"]});
    let data = root.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session
        .create_task(
            serde_json::from_value(json!({"name":"设计隔离失败",
        "agent":{"cwd":project,"requirement":"设计主页","task_type":"design",
            "protected_paths":["assets"],"worker":role,"reviewer":role,"max_agent_calls":1}}))
            .unwrap(),
        )
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = data.join("native-runs").join(id);
    let state = agent_workflow::read(&run).unwrap();
    assert!(
        state.last_error.contains("无法准备角色隔离路径"),
        "{}",
        state.last_error
    );
    assert!(state.deliveries.is_empty());
    assert!(!run.join("turns/000001/report.json").exists());
    assert_eq!(
        fs::read_to_string(project.join("README.md")).unwrap(),
        "原始业务说明"
    );
}
