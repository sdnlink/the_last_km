#![cfg(target_os = "linux")]

#[path = "support/development.rs"]
mod development;

use auto_monitor_core::{
    agent_workflow,
    console_session::{CreateTask, ModuleEvent, Session},
    run_checkpoint::{open_run, RunPhase},
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        if std::env::var_os("STRUCTURED_TEST_KEEP").is_none() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn git(root: &Path, args: &[&str]) {
    let result = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
#[ignore = "invoked as a real isolated role process"]
fn role_artifact() {
    let args: Vec<_> = std::env::args_os().collect();
    let context: Value = serde_json::from_slice(&fs::read(&args[args.len() - 2]).unwrap()).unwrap();
    let output = &args[args.len() - 1];
    let stage = context["stage"].as_str().unwrap();
    let expected_role = match stage {
        "execute" | "merge_execute" | "plan_assignments" | "rebuttal" => "Worker",
        "recover" | "arbitrate" => "Referee",
        _ => "Reviewer",
    };
    assert_eq!(context["handoff"]["recipient"]["role"], expected_role);
    assert_eq!(context["agent"]["role"], expected_role);
    assert_eq!(context["handoff"]["read_only"], context["read_only"]);
    assert_eq!(context["handoff"]["binding"]["candidate_id"], context["report_template"]["candidate_id"]);
    let workspace = Path::new(context["workspace"].as_str().unwrap());
    let mut report = context["report_template"].clone();
    if development::worker_detail(&context, &mut report) {
        if context["agent"]["model"] == "worker-design-resume" && context["worker_design_target"]["number"] == "T-1" {
            if context["repair_only"] == true {
                assert!(context["report_error"].as_str().unwrap().contains("本轮只接收 T-1"));
            } else {
                report["design_details"]["T-2"] = report["design_details"]["T-1"].clone();
            }
        }
        if context["agent"]["model"] == "design-review-revise" && !context["feedback"].is_null() {
            assert_eq!(context["worker_design_target"]["number"], "T-2");
            assert_eq!(context["feedback"]["design_reviews"]["T-2"]["verdict"], "revise");
            report["design_details"]["T-2"]["verification"] = json!("使用 BUILD 已通过的 app.txt 作为最终检查输入");
        }
        fs::write(output, report.to_string()).unwrap();
        return;
    }
    if development::turn(&context, &mut report) {
        if stage == "review" && context["agent"]["model"] == "managed-coverage" {
            report["acceptance_evidence"] = json!(context["workflow_contract"]["requirements"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| json!({"ref_requirement":row["id"],"check_id":"syntax"}))
                .collect::<Vec<_>>());
        }
        if context["agent"]["model"] == "design-followup" && stage == "review"
            && context["task"]["development_stage"] == "function_contracts"
        {
            report["after_accept"] = json!("coverage");
        }
        fs::write(output, report.to_string()).unwrap();
        return;
    }
    let workflow = &context["workflow_contract"];
    let typed = context["development_kind"] == "bugfix";
    let generated = context["development_kind"] == "feature";
    let refactor = context["development_kind"] == "refactor";
    let flaky = context["agent"]["model"] == "flaky-fixture";
    let coverage = matches!(
        context["agent"]["model"].as_str(),
        Some("coverage-fixture" | "coverage-forged" | "coverage-native")
    );
    let model = context["agent"]["model"].as_str().unwrap();
    if model.starts_with("managed-") {
        managed_role(&context, &mut report, model == "managed-stalled");
        development::review_design(&mut report);
        if stage=="plan_assignments" && context["development_sequence"]["required"]==true { development::plan(&context, &mut report); }
        if model == "managed-coverage" && stage == "plan_assignments"
            && context["worker_details"]["T-1"]["files_touched"].is_object()
        {
            if context["repair_only"] == true {
                assert!(context["report_error"].as_str().unwrap().contains("main/b.c 超出 T-1"));
            } else if let Some(build) = report["plan"].as_array_mut().unwrap().iter_mut()
                .find(|task| task["id"] == "BUILD-A")
            {
                build["edit_files"].as_array_mut().unwrap().push(json!("b.c"));
            }
        }
        development::design_details(&context, &mut report);
        if stage=="execute" && context["development_sequence"]["required"]==true && context["task"]["kind"]!="verification" {
            let file=if model=="managed-coverage" {if report["task_id"]=="BUILD-A" {"a.c"} else {"b.c"}} else if report["task_id"]=="BUILD-A" {"a.txt"} else {"b.txt"};
            development::implement(workspace,file);
        }
        fs::write(output, report.to_string()).unwrap();
        if stage=="execute" && report["task_id"]=="BUILD-A" {
            println!("managed-candidate-captured");
        }
        return;
    }
    let recheck = matches!(model, "arbitration-check" | "arbitration-check-fails");
    let change = matches!(model, "change-approved" | "change-rejected");
    let integration = model.starts_with("integration-");
    let acceptance_id = if generated { "A-1" } else { "acceptance" };
    let syntax_id = if generated { "A-1:syntax" } else { "syntax" };
    match stage {
        "plan" | "plan_assignments" => {
            let mut build = json!({"id":"BUILD","module_id":"main","file":"app.txt","symbol":"app.txt",
                "objective":"交付文件","inputs":"初始需求","outputs":"交付文本","boundaries":["仅修改 app.txt"],
                "verification":["Given 仓库 | When 读取 app.txt | Then 内容等于 delivered"],
                "depends_on":[],"delivery_scope":"function","criterion_ids":["main:1"],"check_ids":[acceptance_id],
                "test_files":[],"edit_files":["app.txt"],"dispatch_requirements":{"workspace":"project_worktree","tests":[]},
                "publication_check_ids":[],"review_test":null});
            if refactor {
                build["edit_files"] = json!(["app.txt", "public.txt", "complexity.txt"]);
            }
            if matches!(model, "explicit-closure" | "arbitration-check-fails") {
                build["edit_files"] = json!(["app.txt", "repair.txt"]);
            }
            if coverage {
                build["edit_files"] = json!(["app.txt", "src with spaces/extra.txt"]);
                if model == "coverage-native" {
                    build["edit_files"] = json!([
                        "app.txt",
                        "src with spaces/extra.txt",
                        "src with spaces/main.c"
                    ]);
                }
            }
            if integration {
                build["edit_files"] = json!(["app.txt", "integration.txt"]);
            }
            let mut verify = build.clone();
            verify["id"] = json!("VERIFY");
            verify["kind"] = json!("verification");
            verify["depends_on"] = json!(["BUILD"]);
            verify["delivery_scope"] = json!("requirement");
            verify["criterion_ids"] = json!(["main:1", "req:1:1"]);
            verify["edit_files"] = json!([]);
            verify["dispatch_requirements"] = Value::Null;
            verify["publication_source_task"] = Value::Null;
            report["plan"] = json!([build, verify]);
            report["spec"] = json!([
                {"id":"R1","criterion_id":"main:1","requirement":"生成 app.txt",
                 "acceptance":"app.txt 内容精确等于 delivered","check_ids":["acceptance"],
                 "precheck_ids":["syntax"],"red_checks":[{"check_id":"acceptance","failure_marker":"EXPECTED_BASELINE_FAILURE"}],
                 "acceptance_paths":["acceptance.sh"]},
                {"id":"R2","criterion_id":"req:1:1","requirement":"验证公开交付内容",
                 "acceptance":"重复运行接受断言","check_ids":["acceptance"],
                 "precheck_ids":["syntax"],"red_checks":[{"check_id":"acceptance","failure_marker":"EXPECTED_BASELINE_FAILURE"}],
                 "acceptance_paths":["acceptance.sh"]}
            ]);
            if context["development_sequence"]["required"] == true && stage == "plan" {
                report["plan"] = json!([]);
                if model == "requirement-dependency" {
                    report["spec"][1]["depends_on"] = json!(["T-1"]);
                    report["shared_interfaces"] = json!([{"id":"delivery","contract":"读取 app.txt，内容必须等于 delivered；缺文件时验收失败","requirements":["T-1","T-2"]}]);
                }
                if generated {
                    report["acceptance_tests"] = json!([{"id":"A-1","source":"test -f app.txt && test \"$(cat app.txt)\" = delivered || { echo EXPECTED_BASELINE_FAILURE; exit 7; }"}]);
                    for requirement in report["spec"].as_array_mut().unwrap() {
                        requirement["check_ids"] = json!([acceptance_id]);
                        requirement["precheck_ids"] = json!([syntax_id]);
                        requirement["red_checks"][0]["check_id"] = json!(acceptance_id);
                        requirement["acceptance_paths"] = json!([]);
                    }
                    if model == "precheck-collision" {
                        assert!(!workspace.join("app.txt").exists(), "规划格式修正不得实施业务代码");
                        let error = context["report_error"].as_str().unwrap_or("");
                        if error.is_empty() {
                            for requirement in report["spec"].as_array_mut().unwrap() {
                                requirement["precheck_ids"] = json!([acceptance_id]);
                            }
                        } else if error.contains("不能同时作为基线通过项") {
                            assert_eq!(context["repair_only"], true);
                            for requirement in report["spec"].as_array_mut().unwrap() {
                                requirement["precheck_ids"] = json!([]);
                            }
                        } else {
                            assert!(error.contains("通过的编译或语法检查"), "{error}");
                            assert_eq!(context["repair_only"], true);
                        }
                    }
                    if coverage {
                        report["spec"][0]["check_ids"] = json!([acceptance_id, "coverage"]);
                        report["spec"][0]["diff_coverage"] = json!({
                            "check_id":"coverage","paths":["app.txt","src with spaces"]
                        });
                        if model == "coverage-native" {
                            report["spec"][0]["diff_coverage"]["paths"] =
                                json!(["src with spaces/main.c"]);
                        }
                    }
                    if change {
                        report["acceptance_tests"].as_array_mut().unwrap().push(json!({
                            "id":"A-2","source":"test -f app.txt || { echo EXPECTED_BASELINE_FAILURE; exit 7; }"
                        }));
                        report["spec"][1]["check_ids"] = json!(["A-2"]);
                        report["spec"][1]["precheck_ids"] = json!(["A-2:syntax"]);
                        report["spec"][1]["red_checks"][0]["check_id"] = json!("A-2");
                        if workflow["change"]["ruling"]["approved"] == true {
                            report["spec"][0]["requirement"] =
                                json!("生成 app.txt 交付文件并明确内容");
                            if context["repair_only"] != true {
                                report["spec"][1]["requirement"] =
                                    json!("试图扩大已批准的变更范围");
                            } else {
                                assert!(context["report_error"]
                                    .as_str()
                                    .unwrap()
                                    .contains("R2 超出"));
                            }
                        }
                    }
                } else if refactor {
                    for row in report["spec"].as_array_mut().unwrap() {
                        row["check_ids"] = json!(["acceptance", "behavior", "complexity"]);
                        row["green_checks"] = json!(["acceptance", "behavior", "complexity"]);
                        row["red_checks"] = json!([]);
                    }
                    report["spec"][0]["baseline_comparisons"] = json!([
                        {"check_id":"behavior","rule":{"kind":"stdout_equal"}},
                        {"check_id":"complexity","rule":{"kind":"metric_improvement","direction":"decrease","minimum_delta":2}}
                    ]);
                } else {
                    report["bug"] = json!({"observed":"缺少交付文件","expected":"内容等于 delivered","reproduction":"运行 sh acceptance.sh","environment":"Linux","evidence":"基线测试以 7 退出"});
                    if flaky {
                        for row in report["spec"].as_array_mut().unwrap() {
                            row["red_checks"][0]["runs"] = json!(3);
                            row["red_checks"][0]["min_failures"] = json!(2);
                        }
                    }
                }
            }
            if stage == "plan_assignments" {
                assert_eq!(context["read_only"], true);
                assert_eq!(workflow["baseline_check"]["passed"], true);
                assert_eq!(workflow["frozen_spec"]["version"], report["spec_version"]);
                report.as_object_mut().unwrap().remove("spec");
                if model == "design-followup" {
                    report["design"] = json!("总体接口、数据流及分阶段检查矩阵。".repeat(300));
                    report["plan"][0]["check_ids"] = json!(["acceptance", "discovered"]);
                } else if !typed {
                    report["design"] = json!("生成 app.txt，保留其他对外接口");
                    if model == "attempt-limit" {
                        report["plan"][0]["check_ids"] = json!(["acceptance", "discovered"]);
                        report["execution_configuration"] = json!({"version":1,"checks":{
                            "discovered":"test -f delivery.sh", "unrelated":"true"
                        }});
                    }
                } else {
                    report["diagnosis"] = json!({"location":"app.txt","cause":"交付文件尚缺失","test_gap":"无既有测试覆盖","repair":"写入符合期望的交付内容"});
                }
                if model == "requirement-dependency" {
                    let planning = &workflow["worker_planning_binding"];
                    assert_eq!(planning["requirement_numbers"], json!({"R1":"T-1","R2":"T-2"}));
                    assert_eq!(planning["spec_version"], report["spec_version"]);
                    assert_eq!(workflow["worker_planning_spec"][1]["depends_on"], json!(["T-1"]));
                    assert_eq!(workflow["frozen_spec"]["shared_interfaces"][0]["id"], "delivery");
                    if context["repair_only"] == true {
                        assert!(context["report_error"].as_str().unwrap().contains("前置需求 T-1"));
                    } else {
                        report["plan"][1]["depends_on"] = json!([]);
                    }
                }
            }
        }
        "coverage" => {
            if model == "design-detail-arbitration" && context["pending_worker_detail"]["number"] == "T-2"
                && context["receipts"]["/recovery/referee"].is_null()
            {
                report["action"] = json!("revise");
                report["requests"] = json!(["补充 T-2 的最终验证输入"]);
            }
            if model == "design-followup" && report["action"] == "accept"
                && context["accepted"].as_array().unwrap().len() == 4
            {
                assert_eq!(context["proposal"]["design"].as_str().unwrap().len(), 15_300);
                assert_eq!(context["proposal"]["plan"][0]["id"], "BUILD");
                report["execution_configuration"] = json!({"version":1,"checks":{
                    "discovered":"test -f delivery.sh", "unrelated":"true"
                }});
            }
            if typed && context["pending_worker_detail"].is_null() {
                assert_eq!(context["proposal"]["diagnosis"]["location"], "app.txt");
            }
            assert_eq!(workflow["baseline_check"]["passed"], true);
            assert_eq!(
                workflow["baseline_check"]["checks"][acceptance_id]["exit_code"],
                if refactor { 0 } else { 7 }
            );
            assert_eq!(
                workflow["baseline_check"]["checks"][syntax_id]["exit_code"],
                0
            );
            if flaky {
                let runs = &workflow["baseline_check"]["checks"][acceptance_id]["runs"];
                assert_eq!(runs[0]["passed"], false);
                assert_eq!(runs[1]["passed"], false);
                assert_eq!(runs[2]["passed"], true);
            }
        }
        "execute" => {
            if change
                && report["task_id"] == "BUILD"
                && workflow["change"].is_null()
                && workflow["requirements"][0]["requirement"] == "生成 app.txt"
            {
                report["action"] = json!("request_change");
                report["change_request"] = json!({
                    "ref_requirements":["R1"], "change":"明确 app.txt 的交付要求",
                    "reason":"写入前确认交付边界"
                });
                fs::write(output, serde_json::to_vec(&report).unwrap()).unwrap();
                return;
            }
            if report["task_id"] == "BUILD" {
                if model == "design-followup" {
                    let configuration = &workflow["pipeline"]["approved_configuration"];
                    assert_eq!(workflow["pipeline"]["current_task"], "BUILD");
                    assert_eq!(configuration["spec_version"], report["spec_version"]);
                    assert_eq!(configuration["binding"]["input_revision"], report["input_revision"]);
                    assert_eq!(configuration["configuration"]["version"], 1);
                    assert_eq!(configuration["configuration"]["checks"], json!({"discovered":"test -f delivery.sh"}));
                    assert_eq!(configuration["checks"]["discovered"], "test -f delivery.sh");
                    assert!(configuration["checks"].get("unrelated").is_none());
                    let command = configuration["checks"]["discovered"].as_str().unwrap();
                    assert!(std::process::Command::new("sh").args(["-c", command])
                        .current_dir(workspace).status().unwrap().success());
                }
                if workflow["verification"]["arbitration_checks"][0]["passed"] == false
                    || model == "explicit-closure" && workflow["issues"]["I-1"]["status"] == "fix_planned"
                {
                    fs::write(workspace.join("repair.txt"), "修复后的候选，重新执行冻结检查并明确关闭问题\n").unwrap();
                }
                if integration && workflow["verification"]["commit"].is_string() {
                    assert_eq!(workflow["verification"]["passed"], false);
                    let checks = workflow["verification"]["checks"].as_array().unwrap();
                    let failure = checks
                        .iter()
                        .find(|row| row["check_id"] == "integrated")
                        .unwrap();
                    assert_eq!(failure["exit_code"], 19);
                    assert_eq!(workflow["issues"]["gate:integrated"]["status"], "open");
                    let original = workspace.ancestors().nth(4).unwrap().join("project");
                    assert!(!original.join("app.txt").exists());
                    fs::write(workspace.join("integration.txt"), "integrated\n").unwrap();
                }
                if typed || generated || refactor {
                    assert!(fs::write(workspace.join("tests/behavior.txt"), "changed").is_err());
                }
                if !generated {
                    assert!(fs::write(workspace.join("acceptance.sh"), "exit 0\n").is_err());
                }
                fs::write(
                    workspace.join("app.txt"),
                    if refactor {
                        let previous = &workflow["verification"];
                        let (behavior, complexity) = if previous["passed"] == false {
                            assert!(previous["checks"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|check| check["check_id"] == "unlisted-regression"
                                    && check["passed"] == false));
                            for id in ["baseline:R1:behavior", "baseline:R1:complexity"] {
                                let failed = previous["checks"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .find(|check| check["check_id"] == id)
                                    .unwrap();
                                assert_eq!(failed["passed"], false);
                                assert_eq!(failed["ref_requirement"], "R1");
                                assert_eq!(
                                    workflow["issues"][format!("gate:{id}")]["severity"],
                                    "blocker"
                                );
                            }
                            ("same public output\n", "8\n")
                        } else {
                            ("different public output\n", "9\n")
                        };
                        fs::write(workspace.join("public.txt"), behavior).unwrap();
                        fs::write(workspace.join("complexity.txt"), complexity).unwrap();
                        "delivered\n"
                    } else if model=="coverage-native" {
                        let repaired=workflow["verification"]["passed"]==false;
                        if repaired {
                            let gate = workflow["verification"]["checks"].as_array().unwrap().iter()
                                .find(|check| check["check_id"] == "diff-coverage:R1").unwrap();
                            assert_eq!(gate["minimum_percent"], 100);
                            assert_eq!(gate["changed_executable_lines"], 5);
                            assert_eq!(gate["covered_lines"], 4);
                        }
                        fs::create_dir_all(workspace.join("src with spaces")).unwrap();
                        fs::write(workspace.join("src with spaces/extra.txt"),"covered\n").unwrap();
                        let extra_call = if repaired { " + extra()" } else { "" };
                        fs::write(workspace.join("src with spaces/main.c"),format!(
                            "int extra(void) {{ return 0; }}\nint one(void) {{ return 0; }}\nint two(void) {{ return 0; }}\nint three(void) {{ return 0; }}\nint main(void) {{ return one() + two() + three(){extra_call}; }}\n"
                        )).unwrap();
                        "delivered\n"
                    } else if coverage && model=="coverage-forged" {
                        fs::create_dir_all(workspace.join("src with spaces")).unwrap();
                        fs::write(workspace.join("src with spaces/extra.txt"),"covered\n").unwrap();
                        "delivered\n"
                    } else if coverage {
                        let previous = &workflow["verification"];
                        let extra = if previous["passed"] == false {
                            let gate = previous["checks"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .find(|row| row["check_id"] == "diff-coverage:R1")
                                .unwrap();
                            assert_eq!(gate["passed"], false);
                            assert_eq!(gate["minimum_percent"], 100);
                            assert_eq!(
                                workflow["issues"]["gate:diff-coverage:R1"]["severity"],
                                "blocker"
                            );
                            if gate["unreported_file_count"] == 1 {
                                assert_eq!(
                                    gate["unreported_files"],
                                    json!(["src with spaces/extra.txt"])
                                );
                                "low coverage\n"
                            } else {
                                assert_eq!(
                                    gate["uncovered_lines"],
                                    json!([{"path":"src with spaces/extra.txt","line":1}])
                                );
                                assert_eq!(gate["covered_lines"], 1);
                                assert_eq!(gate["changed_executable_lines"], 2);
                                "covered\n"
                            }
                        } else {
                            "omitted file\n"
                        };
                        fs::create_dir_all(workspace.join("src with spaces")).unwrap();
                        fs::write(workspace.join("src with spaces/extra.txt"), extra).unwrap();
                        "delivered\n"
                    } else if integration && workflow["verification"]["commit"].is_string() {
                        "delivered\n"
                    } else if workflow["verification"]["arbitration_checks"][0]["passed"] == false {
                        assert_eq!(
                            workflow["verification"]["arbitration_checks"][0]["check"]["exit_code"],
                            8
                        );
                        "delivered\n"
                    } else if model=="explicit-closure" && workflow["issues"]["I-1"]["status"]=="fix_planned" {
                        "delivered\n"
                    } else if model == "attempt-limit" {
                        let ordered = context["receipts"]["/recovery/referee"]["action"] == "retry_worker";
                        if ordered {
                            "delivered\n"
                        } else {
                            fs::read_to_string(workspace.join("app.txt")).as_deref()
                                .map_or("first failed candidate\n", |previous| {
                                    if previous.starts_with("first") { "second failed candidate\n" }
                                    else { "third failed candidate\n" }
                                })
                        }
                    } else if workflow["verification"]["passed"] != false {
                        "bad\n"
                    } else {
                        let check = workflow["verification"]["checks"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .find(|row| row["check_id"] == acceptance_id)
                            .unwrap();
                        assert_eq!(check["exit_code"], 7);
                        if flaky {
                            assert_eq!(check["runs"][0]["passed"], true);
                            assert_eq!(check["runs"][1]["passed"], true);
                            assert_eq!(check["runs"][2]["passed"], false);
                        }
                        "delivered\n"
                    },
                )
                .unwrap();
            }
            report["claims"]=json!(workflow["requirements"].as_array().unwrap().iter().map(|req| json!({
                 "ref_requirement":req["id"],"implementation":"app.txt:1","verification":"acceptance.sh"
            })).collect::<Vec<_>>());
        }
        "review" => {
            assert_eq!(workflow["verification"]["passed"], true);
            if typed || refactor {
                assert!(workflow["verification"]["checks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|row| row["check_id"] == "unlisted-regression" && row["passed"] == true));
            }
            if coverage && report["task_id"] == "BUILD" {
                let gate = workflow["verification"]["checks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|row| row["check_id"] == "diff-coverage:R1")
                    .unwrap();
                let expected_lines = if model == "coverage-native" { 5 } else { 2 };
                assert_eq!(gate["covered_lines"], expected_lines);
                assert_eq!(gate["changed_executable_lines"], expected_lines);
                assert!(Path::new(gate["lcov_stdout"].as_str().unwrap()).is_file());
            }
            if flaky {
                let result = workflow["verification"]["checks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|check| check["check_id"] == "acceptance")
                    .unwrap();
                assert_eq!(result["runs"].as_array().unwrap().len(), 3);
                assert!(result["runs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|row| row["passed"] == true));
            }
            if refactor {
                let checks = workflow["verification"]["checks"].as_array().unwrap();
                let metric = checks
                    .iter()
                    .find(|check| check["check_id"] == "baseline:R1:complexity")
                    .unwrap();
                assert_eq!(metric["before"], 10);
                assert_eq!(metric["after"], 8);
                assert_eq!(metric["passed"], true);
            }
            assert!(context.get("remaining_assignments").is_none());
            assert_eq!(
                fs::read_to_string(workspace.join("app.txt")).unwrap(),
                "delivered\n"
            );
            if model == "explicit-closure"
                && report["task_id"] == "BUILD"
                && workflow["issues"]["I-1"]["status"] == "fix_submitted"
            {
                assert!(workspace.join("repair.txt").is_file());
                report["issue_closures"] = json!([{"id":"I-1","evidence":"核对重新提交后的真实结果及修复说明","candidate_tree":workflow["verification"]["tree"]}]);
            } else if model != "attempt-limit" && report["task_id"] == "BUILD" && workflow["rulings"]["I-1"].is_null() {
                report["action"] = json!("revise");
                report["issues"] = json!([{"id":"I-1","ref_requirement":"R1","severity":"blocker",
                    "evidence":"app.txt:1 需要对照断言说明","status":"open"}]);
            }
        }
        "rebuttal" => {
            assert_eq!(context["read_only"], true);
            assert_eq!(workflow["issues"]["I-1"]["status"], "open");
            report["responses"] =
                json!([{"id":"I-1","decision":"dispute","evidence":"acceptance.sh 的退出码为 0"}]);
            if model == "explicit-closure" {
                report["responses"] = json!([{"id":"I-1","decision":"fix","execution_status":"planned","evidence":"返回可写实施并提交真实候选"}]);
            }
        }
        "arbitrate" => {
            assert_eq!(context["read_only"], true);
            assert!(context.get("requirement").is_none());
            assert!(context.get("receipts").is_none());
            if workflow["change"]["from"] == "worker" {
                assert_eq!(
                    workflow["change"]["request"]["ref_requirements"],
                    json!(["R1"])
                );
                assert!(!workspace.join("app.txt").exists());
                report["change_ruling"] =
                    json!({"approved":model == "change-approved","reason":"裁决本次 R1 的表述"});
                fs::write(output, serde_json::to_vec(&report).unwrap()).unwrap();
                return;
            }
            assert_eq!(workflow["disputes"].as_array().unwrap().len(), 1);
            assert_eq!(
                workflow["disputes"][0]["worker_response"]["decision"],
                "dispute"
            );
            assert!(Path::new(context["candidate_patch"].as_str().unwrap()).is_file());
            if recheck
                && workflow["arbitration_checks"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            {
                report["action"] = json!("request_check");
                let check_id = if model == "arbitration-check" && context["repair_only"] != true {
                    "unregistered"
                } else {
                    acceptance_id
                };
                report["check_request"] = json!({"issue_id":"I-1","check_id":check_id});
                fs::write(output, serde_json::to_vec(&report).unwrap()).unwrap();
                return;
            }
            if recheck {
                let result = &workflow["arbitration_checks"][0];
                assert_eq!(result["issue_id"], "I-1");
                assert_eq!(result["check_id"], acceptance_id);
                assert_eq!(result["spec_version"], report["spec_version"]);
                assert_eq!(result["tree"], context["submitted_tree"]);
                assert_eq!(result["passed"], model == "arbitration-check");
                assert!(Path::new(result["check"]["stdout"].as_str().unwrap()).is_file());
            }
            report["rulings"] =
                json!([{"id":"I-1","decision":"wontfix","reason":"冻结断言核对通过"}]);
        }
        "recover" if model == "attempt-limit" => {
            assert_eq!(context["agent"]["role"], "Referee");
            assert_eq!(context["read_only"], true);
            assert_eq!(fs::read_to_string(workspace.join("app.txt")).unwrap(), "third failed candidate\n");
            let receipt = &context["receipts"]["/recovery/observation"];
            if receipt["observation"]["manual"] == true {
                assert_eq!(context["implementation_attempt_limit"], json!({
                    "used":3,"final_attempt_allowed_by_ruling":true
                }));
                let configuration = &workflow["pipeline"]["approved_configuration"];
                assert_eq!(workflow["pipeline"]["current_task"], "BUILD");
                assert_eq!(configuration["checks"]["discovered"], "test -f delivery.sh");
                assert!(configuration["checks"].get("unrelated").is_none());
                report["action"] = json!("retry_worker");
                report["requests"] = json!(["修复 app.txt 的内容为 delivered，并重新运行冻结验收"]);
            } else {
                report["action"] = json!("wait");
                report["wait_condition"] = json!("等待恢复操作员继续本次裁决");
            }
        }
        "recover" if model == "design-detail-arbitration" => {
            assert_eq!(context["detail_arbitration"]["stage"], "design_detail");
            assert_eq!(context["detail_arbitration"]["task_id"], "T-2");
            assert_eq!(context["detail_arbitration"]["count"]["total"], 3);
            report["action"] = json!("replan");
            report["requests"] = json!(["只给 T-2 补充 app.txt 生命周期和最终只读核验"]);
        }
        _ => panic!("unexpected stage {stage}: {context}"),
    }
    if ["plan","plan_assignments"].contains(&stage) { development::plan(&context, &mut report); }
    development::design_details(&context, &mut report);
    development::review_design(&mut report);
    if model == "design-review-revise" && stage == "coverage" {
        if report["design_reviews"].get("T-2").is_some() && context["feedback"].is_null() && context["repair_only"] != true {
            report["action"] = json!("accept");
            report["design_reviews"].as_object_mut().unwrap().remove("T-2");
        } else if context["repair_only"] == true {
            assert!(context["report_error"].as_str().unwrap().contains("T-2"));
            report["action"] = json!("revise");
            report["requests"] = json!(["补充 T-2 的最终验证输入"]);
            report["design_reviews"]["T-2"]["verdict"] = json!("revise");
            report["design_reviews"]["T-2"]["evidence"] = json!("VERIFY 未说明最终验证输入");
        } else if !context["feedback"].is_null() {
            assert!(report["design_reviews"].get("T-1").is_none());
        }
    }
    if stage=="execute" && report["task_id"]=="BUILD" { development::implement(workspace,"app.txt"); }
    fs::write(output, serde_json::to_vec(&report).unwrap()).unwrap();
}

fn managed_role(context: &Value, report: &mut Value, stalled: bool) {
    let workspace = Path::new(context["workspace"].as_str().unwrap());
    let workflow = &context["workflow_contract"];
    let milestone = context["agent"]["model"] == "managed-milestone";
    let project_coverage = context["agent"]["model"] == "managed-coverage";
    let (file_a, file_b) = if project_coverage {
        ("a.c", "b.c")
    } else {
        ("a.txt", "b.txt")
    };
    match context["stage"].as_str().unwrap() {
        "plan" => {
            assert_eq!(context["read_only"], true);
            report["spec"] = json!([
                {"id":"R1","criterion_id":"a:1","requirement":"交付 A","acceptance":"读取 a.txt 得到 ready","check_ids":["a"]},
                {"id":"R2","criterion_id":"b:1","requirement":"交付 B","acceptance":"读取 b.txt 得到 ready","check_ids":["b"]},
                {"id":"R3","criterion_id":"req:feature:1","requirement":"组合交付","acceptance":"两个文件均为 ready","check_ids":["a","b"]}
            ]);
            if project_coverage {
                for (row, check) in report["spec"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .zip(["a", "b", "a"])
                {
                    row["precheck_ids"] = json!(["syntax"]);
                    row["check_ids"].as_array_mut().unwrap().push(json!("syntax"));
                    row["red_checks"] =
                        json!([{"check_id":check,"failure_marker":"MISSING_FEATURE"}]);
                    row["acceptance_paths"] = json!(["driver.c"]);
                }
            }
        }
        "plan_assignments" => {
            let item = |id, module, file, scope, deps, criteria, checks| {
                let mut task = json!({
                    "id":id,"module_id":module,"file":file,"symbol":"deliver",
                    "objective":"实现并验收交付文件","inputs":"已确认需求","outputs":"ready",
                    "boundaries":["仅处理本模块目标文件"],
                    "verification":["Given 工作副本 | When 读取目标文件 | Then 内容为 ready"],
                    "depends_on":deps,"delivery_scope":scope,"criterion_ids":criteria,
                    "check_ids":checks,"test_files":[],"edit_files":[file],
                    "dispatch_requirements":{"workspace":"project_worktree","tests":[]},
                    "publication_check_ids":[],"review_test":null
                });
                if scope!="function" {
                    task["kind"]=json!("verification");
                    task["dispatch_requirements"]=Value::Null;
                    task["edit_files"]=json!([]);
                    task["publication_source_task"]=Value::Null;
                }
                task
            };
            report["plan"]=json!([
                item("BUILD-A","a",
                    file_a,"function",json!([]),json!(["a:1"]),json!(["a"])),
                item("ACCEPT-A","a",
                    file_a,"module",json!(["BUILD-A"]),json!(["a:1"]),json!(["a"])),
                item("BUILD-B","b",
                    file_b,"function",json!(["ACCEPT-A"]),json!(["b:1"]),json!(["b"])),
                item("ACCEPT-B","b",
                    file_b,"module",json!(["BUILD-B","ACCEPT-A"]),json!(["b:1"]),json!(["b"])),
                item("FINAL","b",
                    file_b,"requirement",json!(["ACCEPT-A","ACCEPT-B"]),json!(["b:1","req:feature:1"]),json!(["a","b"]))
            ]);
            if project_coverage {
                report["design"] = json!("按 A、B 模块顺序提供 C 函数，使用独立驱动运行插桩验收");
                report["plan"][0]["edit_files"] = json!([file_a, "unclassified.c", "binary.c"]);
            } else if milestone {
                report["plan"][1]["check_ids"]=json!(["a", "a-composite"]);
            } else if !stalled && context["repair_only"] != true {
                report["plan"][1]["check_ids"]=json!(["a", "a-typo"]);
            } else if !stalled {
                assert!(context["report_error"].as_str().unwrap().contains("a-typo"));
            }
        }
        "coverage" => {}
        "execute" => {
            match report["task_id"].as_str().unwrap() {
                "BUILD-A" if project_coverage => {
                    let path = workspace.join(file_a);
                    let extra = workspace.join("unclassified.c");
                    let binary = workspace.join("binary.c");
                    let source = if path.exists() {
                        fs::remove_file(extra).unwrap();
                        fs::remove_file(binary).unwrap();
                        "int a(void) { return 1; }\n"
                    } else {
                        fs::write(extra, "int unrelated;\n").unwrap();
                        fs::write(binary, b"\0\x01").unwrap();
                        "/* PUBLICATION_FIXTURE_HIGH */\nint a(void) { return 1; }\nint unused(void) { return 2; }\n"
                    };
                    fs::write(path, source).unwrap();
                }
                "BUILD-B" if project_coverage => {
                    fs::write(workspace.join(file_b), "int b(void) { return 1; }\n").unwrap();
                }
                "BUILD-A" => {
                    let first = !workspace.join("a.txt").is_file();
                    fs::write(workspace.join("a.txt"), if first || stalled { "wrong" } else { "ready" },
                    ).unwrap();
                }
                "BUILD-B" => {
                    assert_eq!(fs::read_to_string(workspace.join("a.txt")).unwrap(),"ready");
                    fs::write(workspace.join("b.txt"), "ready").unwrap();
                }
                _ => assert_eq!(context["read_only"], true),
            }
            report["claims"]=json!(workflow["requirements"].as_array().unwrap().iter()
                .map(|row|json!({"ref_requirement":row["id"],"implementation":"核对交付文件",
                    "verification":"等待控制器读取实际输出"})).collect::<Vec<_>>());
        }
        "review" => {
            assert_eq!(workflow["verification"]["passed"],true);
            if context["project_pipeline"].is_object() {
                let malformed = report["task_id"] == "BUILD-A" && context["repair_only"] != true;
                if !malformed {
                    if context["repair_only"] == true {
                        let error = context["report_error"].as_str().unwrap();
                        assert!(error.contains("验收证据") || error.contains("关联到该需求"));
                    }
                    report["acceptance_evidence"] = json!(workflow["requirements"].as_array().unwrap()
                        .iter().map(|row| json!({"ref_requirement":row["id"],"check_id":row["check_ids"][0]}))
                        .collect::<Vec<_>>());
                    if context["agent"]["model"] == "managed-strict"
                        && report["task_id"] == "BUILD-B"
                        && context["repair_only"] != true
                    {
                        report["acceptance_evidence"][0]["check_id"] = json!("a");
                    }
                }
            }
        }
        "recover" if stalled => {
            report["action"]=json!("retry_worker");
            report["requests"]=json!(["核对 A 的文件内容与检查日志，再提交修改"]);
        }
        "recover" if milestone => {
            assert_eq!(context["failed_stage"], "verify");
            assert_eq!(context["task"]["id"], "ACCEPT-A");
            assert!(context["failed_verification"]["checks"].as_array().unwrap().iter().any(|row|
                row["check_id"] == "a-composite" && row["passed"] == false
            ));
            report["action"]=json!("escalate");
            report["requests"]=json!(["确认由哪个可写派单修复模块 A 的组合验收失败"]);
        }
        stage => panic!("unexpected managed stage {stage}"),
    }
}

#[test]
fn managed_plan_lock_module_gate_and_terminal_retry_survive_restart() {
    for model in ["managed-plan", "managed-stalled", "managed-milestone",
        "managed-strict",
    ] {
        let stalled = model == "managed-stalled";
        let milestone = model == "managed-milestone";
        let strict = model == "managed-strict";
        let fixture = Fixture(std::env::temp_dir().join(format!(
            "managed-plan-{}-{}-{model}",std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        )));
        let project=fixture.0.join("project");
        fs::create_dir_all(&project).unwrap();
        git(&project,&["init","-b","main"]);
        git(&project,&["config","user.name","方案测试"]);
        git(&project,&["config","user.email","test@example.com"]);
        for file in ["a","b"] {
            fs::write(project.join(format!("{file}.sh")),format!("test \"$(cat {file}.txt)\" = ready\n"),
            )
            .unwrap();
        }
        let policy_path = project.join(".auto-monitor-pipeline.json");
        let policy = json!({"version":1,"required_checks":["a","b"],
            "test_reports":{"a":{"minimum_executed":1,"maximum_skipped":0}}});
        if strict {
            fs::write(&policy_path, policy.to_string()).unwrap();
        }
        git(&project,&["add","."]);
        git(&project,&["commit","-m","记录模块检查基线"]);
        let role=json!({"program":std::env::current_exe().unwrap(),"provider":"adapter","model":model,
            "args":["--ignored","--exact","role_artifact","--nocapture","--quiet","--","{context}","{report}"]});
        let data=fixture.0.join("data");
        let session=Session::open(&data,&[],vec![]).unwrap();
        if strict {
            let command = json!({"name":"严格项目里的裸命令","modules":[
                {"name":"执行检查","program":"/bin/true","cwd":project}
            ]});
            assert!(session
                .create_task(serde_json::from_value(command).unwrap())
                .unwrap_err()
                .contains("严格流水线"));
        }
        let damaged_task = if model == "managed-plan" {
            let damaged = session.create_task(serde_json::from_value(json!({
                "name":"带损坏续跑记录的无关任务","modules":[{"name":"无关命令","program":"/bin/true","cwd":project}]
            })).unwrap()).unwrap();
            Some(damaged["id"].as_str().unwrap().to_owned())
        } else {
            None
        };
        let mut input = json!({
            "name":"受控模块交付","agent":{"task_type":"documentation","requirement":"先交付 A 再交付 B","cwd":project,"managed_plan":true,
            "manual_module_acceptance":["a"],"worker":role,"reviewer":role,"referee":role,"auto_merge":true,
            "modules":[{"id":"a","title":"模块 A","acceptance":["内容为 ready"],"checks":["a"]},
                {"id":"b","title":"模块 B","acceptance":["内容为 ready"],"checks":["b"],"depends_on":["a"]}],
            "requirements":[{"id":"feature","text":"两个模块均可用","module_ids":["a","b"],"checks":["a","b"]}],
            "checks":{"a":"sh a.sh","b":"sh b.sh"}}
        });
        if milestone {
            input["agent"]["checks"]["a-composite"] = json!("exit 9");
        }
        if strict {
            input["agent"]["task_type"] = json!("documentation");
            input["agent"]["managed_plan"] = json!(false);
            input["agent"]["checks"]["a"] = json!(
                r#"if sh a.sh; then count=1; else count=0; fi; printf '{"passed":%s,"failed":0,"skipped":0}\n' "$count" > "$AUTO_MONITOR_TEST_REPORT""#
            );
        }
        let task=session.create_task(serde_json::from_value::<CreateTask>(input).unwrap()).unwrap();
        let id=task["id"].as_str().unwrap();
        let run=data.join("native-runs").join(id);
        let task_view=|session:&Session| {
            session.list_tasks().into_iter().find(|row|row["id"]==id).unwrap()
        };
        let launch=|session:&Session| session.start_task(id, |_| {}).unwrap().join().unwrap();
        let approval=|session:&Session| {
            session.task_operation(id,"plan-approval",json!({})).unwrap()
        };
        launch(&session);
        let draft=approval(&session);
        assert_eq!(draft["status"],"plan_pending","{}",task_view(&session));
        let before=agent_workflow::read(&run).unwrap();
        assert!(!before.workspace.join("a.txt").exists());
        if strict {
            assert_eq!(
                task_view(&session)["workflow"]["intervention"]["kind"],
                "plan_confirmation"
            );
            fs::write(
                &policy_path,
                json!({"version":1,"required_checks":["a"]}).to_string(),
            )
            .unwrap();
            launch(&session);
            let blocked = agent_workflow::read(&run).unwrap();
            assert!(blocked.last_error.contains("策略已新增、移除或变更"));
            assert_eq!(blocked.calls, before.calls);
            fs::write(&policy_path, policy.to_string()).unwrap();
        }
        launch(&session);
        assert_eq!(agent_workflow::read(&run).unwrap().calls,before.calls);

        if !stalled {
            session.task_operation(id,"directions",json!({"text":"补充要求：保留验收脚本"})).unwrap();
            launch(&session);
            assert!(session.task_operation(id,"approve-plan",json!({"revision":draft["revision"]})).is_err());
        }
        session.task_operation(id,"approve-plan",json!({"revision":approval(&session)["revision"]}),
            ).unwrap();
        let session = if model == "managed-plan" {
            let observer = session.clone();
            let (sender,receiver)=std::sync::mpsc::sync_channel(1);
            let handle=session.start_task(id,move |update| {
                if let ModuleEvent::Output{bytes,..}=update.event {
                    if String::from_utf8_lossy(&bytes).contains("managed-candidate-captured") {
                        let _ = sender.send(());
                        while !observer.is_shutting_down() {
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                    }
                }
            }).unwrap();
            receiver.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
            session.prepare_restart().unwrap();
            handle.join().unwrap();
            assert_eq!(task_view(&session)["status"],"Interrupted");
            let interruption=agent_workflow::read(&run).unwrap();
            assert!(interruption.pending.is_some());
            drop(session);
            let restored=Session::open(&data,&[],vec![]).unwrap();
            assert_eq!(restored.resume_managed_interrupted(|_| {}).unwrap(),1);
            let deadline=std::time::Instant::now()+std::time::Duration::from_secs(45);
            loop{
                let task=task_view(&restored);
                if task["status"]=="Failed"{
                    assert_eq!(task["workflow"]["plan_approval"]["status"],"module_pending","{task}");
                    break;
                }
                assert!(std::time::Instant::now()<deadline,"中断任务未恢复：{task}");
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            // The first failed candidate was processed once, then one new repair ran.
            let after=agent_workflow::read(&run).unwrap();
            assert_eq!(after.deliveries.iter().filter(|row|row["task_id"]=="BUILD-A"&&row["kind"]=="candidate").count(),2);
            restored
        } else {
            launch(&session);
            session
        };
        if stalled {
            assert_eq!(approval(&session)["status"],"escalated","{}",task_view(&session));
            let blocked=agent_workflow::read(&run).unwrap();
            assert_eq!(blocked.calls,10);
            let checkpoint=open_run(&blocked.checkpoint_directory,&blocked.binding).unwrap();
            assert_eq!(checkpoint.receipts["/managed/task/BUILD-A"]["attempts"],3);
            assert_eq!(checkpoint.receipts["/managed/task/BUILD-A"]["rulings"],1,
                "一次裁决只记一次；相同候选的重复恢复请求不新增裁决");
            assert_eq!(blocked.report_repairs,2,"重复恢复报告只能修正两次");
            assert!(checkpoint.accepted.is_empty());
            assert!(!project.join("a.txt").exists());
            launch(&session);
            assert_eq!(agent_workflow::read(&run).unwrap().calls,blocked.calls);
            continue;
        }
        if milestone {
            let blocked=approval(&session);
            assert_eq!(blocked["status"],"escalated","{}",task_view(&session));
            assert!(blocked["reason"].as_str().unwrap().contains("组合验收失败"));
            let state=agent_workflow::read(&run).unwrap();
            let checkpoint=open_run(&state.checkpoint_directory,&state.binding).unwrap();
            assert_eq!(checkpoint.accepted,["BUILD-A"]);
            assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "ready");
            assert!(!state.workspace.join("b.txt").exists());
            let submissions=state.deliveries.iter().filter(|row|
                row["kind"]=="candidate" && row["task_id"]=="ACCEPT-A").count();
            assert_eq!(submissions,1,"客观验收失败后不再调用同一个只读派单");
            continue;
        }
        let module=approval(&session);
        assert_eq!(module["status"],"module_pending","{}",task_view(&session));
        assert_eq!(module["signoff"]["module_id"],"a");
        assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "ready", "已独立验收的 BUILD-A 应立即合入 main");
        assert!(!agent_workflow::read(&run).unwrap().workspace.join("b.txt").exists(),"A 未签收时 B 不得开始");
        drop(session);

        let session=Session::open(&data,&[],vec![]).unwrap();
        let calls=agent_workflow::read(&run).unwrap().calls;
        launch(&session);
        assert_eq!(agent_workflow::read(&run).unwrap().calls,calls);
        assert_eq!(approval(&session)["revision"],module["revision"]);
        session.task_operation(id,"approve-module",json!({"revision":module["revision"], "resume":true}),
            ).unwrap();
        drop(session);
        let session=Session::open(&data,&[],vec![]).unwrap();
        if let Some(damaged) = damaged_task {
            let control = data.join("native-control");
            fs::create_dir_all(&control).unwrap();
            fs::write(control.join(format!("{damaged}.json")), "{invalid").unwrap();
        }
        let note = project.join("local-note.txt");
        // This file belongs to the operator. Leave it in place until the
        // scheduler identifies the exact publication blocker.
        fs::write(&note,"我的改动").unwrap();
        let _listener=session.control_listener(|_| {});
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(45);
        loop {
            let task=task_view(&session);
            if task["workflow"]["recovery_wait"]["probe"]["kind"]=="source_checkout_ready" {
                break;
            }
            assert!(std::time::Instant::now()<deadline,"未进入原工作区等待：{task}");
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        assert_eq!(fs::read_to_string(&note).unwrap(),"我的改动");
        assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "ready");
        assert_eq!(agent_workflow::read(&run).unwrap().calls,calls);
        fs::remove_file(note).unwrap();
        let wait=run.join("recovery-wait.json");
        let mut record: Value=serde_json::from_slice(&fs::read(&wait).unwrap()).unwrap();
        record["next_probe_at"]=json!(0);
        let now=wait.with_extension("test-clock");
        fs::write(&now,record.to_string()).unwrap();
        fs::rename(now,wait).unwrap();
        loop {
            let task = task_view(&session);
            if task["status"]=="Succeeded" {
                break;
            }
            assert!(std::time::Instant::now()<deadline,"确认后的续跑没有完成：{task}");
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let task=task_view(&session);
        assert_eq!(task["status"],"Succeeded","{task}");
        assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(),"ready");
        assert_eq!(fs::read_to_string(project.join("b.txt")).unwrap(),"ready");
        assert_eq!(task["workflow"]["accepted"],json!(["BUILD-A","ACCEPT-A","BUILD-B","ACCEPT-B","FINAL"]));
        let deliveries = task["workflow"]["deliveries"].as_array().unwrap();
        let module_a = deliveries.iter().find(|row| row["kind"] == "accepted" && row["task_id"] == "ACCEPT-A").unwrap();
        assert_eq!(module_a["conclusion"]["verdict"], "passed");
        assert!(module_a["approval"]["manual_approved_at"].is_u64());
        if strict {
            let strict_reviews = fs::read_dir(run.join("turns"))
                .unwrap()
                .filter_map(|entry| {
                    let context = fs::read(entry.unwrap().path().join("context.json")).ok()?;
                    serde_json::from_slice::<Value>(&context).ok()
                })
                .filter(|context| {
                    context["stage"] == "review" && context["task"]["id"] == "BUILD-A"
                })
                .collect::<Vec<_>>();
            assert_eq!(strict_reviews.len(), 2);
            assert!(strict_reviews
                .iter()
                .any(|context| context["repair_only"] == true));
        }
    }
}

#[test]
#[ignore = "requires LLVM 13 compiler and profile runtime; run explicitly on the native acceptance host"]
fn project_policy_measures_changed_code_without_a_reviewer_coverage_rule() {
    run_strict_policy_publication(false);
}

#[test]
#[ignore = "requires LLVM 13 compiler and profile runtime; run explicitly on the native acceptance host"]
fn submitted_directions_do_not_replace_a_delivery_waiting_for_evidence() {
    run_strict_policy_publication(true);
}

#[test]
fn restoring_the_frozen_project_policy_resumes_through_the_supervisor() {
    let fixture = Fixture(std::env::temp_dir().join(format!(
        "policy-resume-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    )));
    let project = fixture.0.join("project");
    fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-b", "main"]);
    git(&project, &["config", "user.name", "策略恢复验收"]);
    git(&project, &["config", "user.email", "review@localhost"]);
    let policy = project.join(".auto-monitor-pipeline.json");
    let original = json!({"version":1,"required_checks":["docs"]}).to_string();
    fs::write(&policy, &original).unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "冻结文档任务的项目策略"]);
    let role = json!({"program":std::env::current_exe().unwrap(),"provider":"adapter","model":"unused",
        "args":["--ignored","--exact","role_artifact","--nocapture","--","{context}","{report}"]});
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(json!({
        "name":"核对冻结策略恢复","agent":{"task_type":"documentation","cwd":project,
            "requirement":"核对文档","worker":role,"reviewer":role,"checks":{"docs":"git diff --check"}}
    })).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let mut state = agent_workflow::read(&run).unwrap();
    let mut checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    checkpoint.phase = RunPhase::Done;
    checkpoint.tasks = vec![serde_json::from_value(json!({"id":"DOC","depends_on":[],
        "delivery_scope":"requirement","criterion_ids":["main:1","req:1:1"]})).unwrap()];
    checkpoint.accepted = vec!["DOC".into()];
    let commit = Command::new("git").args(["rev-parse","HEAD"]).current_dir(&project).output().unwrap();
    let commit = std::str::from_utf8(&commit.stdout).unwrap().trim();
    state.deliveries.push(json!({"kind":"accepted","task_id":"DOC","repository":"main","commit":commit,"available":true,
        "input_revision":state.binding.input_revision}));
    state.calls = 1;
    state.config.max_agent_calls = 1;
    auto_monitor_core::run_checkpoint::save_run(&state.checkpoint_directory,&checkpoint).unwrap();
    fs::write(run.join("workflow.json"), serde_json::to_vec(&state).unwrap()).unwrap();

    fs::write(&policy, json!({"version":1,"required_checks":["different"]}).to_string()).unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let wait_path = run.join("recovery-wait.json");
    let mut wait: Value = serde_json::from_slice(&fs::read(&wait_path).unwrap()).unwrap();
    assert_eq!(wait["probe"]["kind"], "project_policy_ready");
    assert_eq!(wait["resume_phase"], "done");
    assert_eq!(session.list_tasks()[0]["status"], "Failed");
    assert!(!run.join("delivery-manifest.json").exists());
    fs::copy(&wait_path, run.join("original-policy-wait.json")).unwrap();
    wait["next_probe_at"] = json!(0);
    fs::write(&wait_path, wait.to_string()).unwrap();
    let listener = session.control_listener(|_| {});
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let observed: Value = serde_json::from_slice(&fs::read(&wait_path).unwrap()).unwrap();
        if observed["last_observation"]["reason"].is_string() {
            assert_eq!(observed["attempts"], 0);
            fs::copy(&wait_path, run.join("blocked-policy-observation.json")).unwrap();
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{observed}");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    drop(listener);
    fs::write(policy, original).unwrap();
    let mut wait: Value = serde_json::from_slice(&fs::read(&wait_path).unwrap()).unwrap();
    wait["next_probe_at"] = json!(0);
    fs::write(&wait_path, wait.to_string()).unwrap();
    let listener = session.control_listener(|_| {});
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while session.list_tasks()[0]["status"] != "Succeeded" {
        assert!(std::time::Instant::now() < deadline, "{}", session.list_tasks()[0]);
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    drop(listener);
    assert_eq!(agent_workflow::read(&run).unwrap().calls, state.calls);
    let manifest: Value = serde_json::from_slice(&fs::read(run.join("delivery-manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["binding"], json!(state.binding));
    assert_eq!(manifest["repositories"][0]["source_head"], commit);
}

fn run_strict_policy_publication(append_while_waiting: bool) {
    let fixture = Fixture(std::env::temp_dir().join(format!(
        "strict-coverage-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
    )));
    let project = fixture.0.join("project");
    fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-b", "main"]);
    git(&project, &["config", "user.name", "覆盖率验收"]);
    git(&project, &["config", "user.email", "test@example.com"]);
    fs::write(
        project.join("driver.c"),
        r#"
#if __has_include("a.c")
#include "a.c"
#else
int a(void) { return 0; }
#endif
#if __has_include("b.c")
#include "b.c"
#else
int b(void) { return 0; }
#endif
int main(void) { return a() + b() == 1 || a() + b() == 2 ? 0 : 1; }
"#,
    )
    .unwrap();
    fs::write(
        project.join(".auto-monitor-pipeline.json"),
        json!({
            "version":2,"required_checks":["a","b"],"protected_paths":["driver.c"],
            "publication_checks":{"build":"build","lint":"lint","tests":"test-suite",
                "secret_scan":"scan-secrets","security_scan":"scan-security"},
            "test_reports":{"test-suite":{"minimum_executed":1}},
            "coverage":{"check_id":"coverage","source_paths":["a.c","b.c","binary.c"],
                "exempt_paths":["docs/development","delivery.sh"]}
        })
        .to_string(),
    )
    .unwrap();
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "记录真实插桩验收基线"]);
    let role = json!({"program":std::env::current_exe().unwrap(),"provider":"adapter","model":"managed-coverage",
        "args":["--ignored","--exact","role_artifact","--nocapture","--quiet","--","{context}","{report}"]});
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let task = session.create_task(serde_json::from_value(json!({
        "name":"受控实测代码覆盖率","agent":{
            "requirement":"实现 A 和 B 的 C 函数并实测","cwd":project,
            "development_kind":"feature","worker":role,"reviewer":role,"auto_merge":true,
            "modules":[{"id":"a","title":"模块 A","acceptance":["a 得到 1"],"checks":["a"]},
                {"id":"b","title":"模块 B","acceptance":["b 得到 1"],"checks":["b"],"depends_on":["a"]}],
            "requirements":[{"id":"feature","text":"两个模块均可用","module_ids":["a","b"],"checks":["a","b"]}],
            "checks":{"syntax":"clang-13 -fsyntax-only driver.c",
                "a":"grep -Fq 'int a(void) { return 1; }' a.c 2>/dev/null || { echo MISSING_FEATURE; exit 7; }",
                "b":"grep -Fq 'int b(void) { return 1; }' b.c 2>/dev/null || { echo MISSING_FEATURE; exit 7; }",
                "build":"clang-13 driver.c -o \"$AUTO_MONITOR_EXECUTION_ROOT/built-driver\"",
                "lint":"clang-13 -Wall -Wextra -Werror -fsyntax-only driver.c",
                "test-suite":"clang-13 driver.c -o \"$AUTO_MONITOR_EXECUTION_ROOT/test-driver\" && \"$AUTO_MONITOR_EXECUTION_ROOT/test-driver\" && printf '{\"passed\":1,\"failed\":0,\"skipped\":0}\\n' > \"$AUTO_MONITOR_TEST_REPORT\"",
                "scan-secrets":"! grep -qs -- SYNTHETIC_SECRET_FIXTURE a.c b.c",
                "scan-security":"! grep -qs -- PUBLICATION_FIXTURE_HIGH a.c b.c",
                "coverage":"clang-13 -fprofile-instr-generate -fcoverage-mapping driver.c -o \"$AUTO_MONITOR_EXECUTION_ROOT/app\" && \"$AUTO_MONITOR_EXECUTION_ROOT/app\""},
            "coverage_collectors":{"coverage":{"profdata":"/usr/bin/llvm-profdata-13","cov":"/usr/bin/llvm-cov-13","binaries":["app"]}}
        }
    })).unwrap()).unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let evidence = run.join("final-evidence-fixture-backup.json");
    let running = run.clone();
    let backup = evidence.clone();
    session.start_task(id, move |event| {
        let ModuleEvent::Output { stream, bytes } = event.event else { return };
        if stream == "stdout" && String::from_utf8_lossy(&bytes).lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|event| event["task_id"] == "FINAL" && event["action"] == "accept")
        {
            let accepted = agent_workflow::read(&running).unwrap();
            let final_delivery = accepted.deliveries.iter().rev()
                .find(|row| row["kind"] == "accepted" && row["task_id"] == "FINAL").unwrap();
            let report = Path::new(final_delivery["controller_check"]["report"].as_str().unwrap());
            fs::copy(report, &backup).unwrap();
            fs::write(report, "受控故障注入：最终验收前的原报告发生变化").unwrap();
        }
    }).unwrap().join().unwrap();
    assert_eq!(session.list_tasks()[0]["status"], "Failed");
    let accepted = agent_workflow::read(&run).unwrap();
    assert!(accepted.last_error.contains("FINAL") && accepted.last_error.contains("客观检查原报告"),
        "{}", accepted.last_error);
    let wait_path = run.join("recovery-wait.json");
    let mut wait: Value = serde_json::from_slice(&fs::read(&wait_path).unwrap()).unwrap();
    assert_eq!(wait["probe"]["kind"], "final_evidence_ready");
    assert_eq!(wait["resume_phase"], "done");
    assert_eq!(wait["expected_calls"], accepted.calls);
    fs::copy(&wait_path, run.join("final-delivery-original-wait.json")).unwrap();
    assert!(!run.join("delivery-manifest.json").exists());
    if append_while_waiting {
        session.task_operation(id, "budget", json!({"max_agent_calls":accepted.calls})).unwrap();
        let result = session.task_operation(id, "directions", json!({
            "text":"追加一条待原清单完成后才分析的需求"
        })).unwrap();
        assert!(result["application_error"].is_null(), "{result}");
        assert_eq!(result["status"], "pending", "{result}");
        fs::write(run.join("final-delivery-deferred-input.json"), result.to_string()).unwrap();
        session.task_operation(id, "queue", json!({"text":"另一个后续需求"})).unwrap();
        assert_eq!(session.list_tasks()[0]["status"], "Failed");
        assert_eq!(agent_workflow::read(&run).unwrap().binding, accepted.binding);
        assert_eq!(agent_workflow::pending_inputs(&run).unwrap().as_array().unwrap().len(), 2);
    }
    let final_delivery = accepted.deliveries.iter().rev()
        .find(|row| row["kind"] == "accepted" && row["task_id"] == "FINAL").unwrap();
    let report = Path::new(final_delivery["controller_check"]["report"].as_str().unwrap());
    wait["next_probe_at"] = json!(0);
    fs::write(&wait_path, wait.to_string()).unwrap();
    let listener = session.control_listener(|_| {});
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let observed: Value = serde_json::from_slice(&fs::read(&wait_path).unwrap()).unwrap();
        if let Some(reason) = observed["last_observation"]["reason"].as_str() {
            assert!(reason.contains("FINAL"), "{reason}");
            assert_eq!(observed["attempts"], 0);
            fs::copy(&wait_path, run.join("final-delivery-blocked-observation.json")).unwrap();
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{observed}");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(agent_workflow::read(&run).unwrap().calls, accepted.calls);
    assert!(!run.join("delivery-manifest.json").exists());
    drop(listener);
    fs::copy(evidence, report).unwrap();
    let mut wait: Value = serde_json::from_slice(&fs::read(&wait_path).unwrap()).unwrap();
    wait["next_probe_at"] = json!(0);
    fs::write(&wait_path, wait.to_string()).unwrap();
    let listener = session.control_listener(|_| {});
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    if append_while_waiting {
        loop {
            let saved = agent_workflow::read(&run).unwrap();
            if saved.binding != accepted.binding {
                assert_eq!(saved.calls, accepted.calls);
                assert!(saved.config.requirement.contains("追加一条待原清单完成后才分析的需求"));
                assert_eq!(saved.requirement_queue[0]["text"], "另一个后续需求");
                let path = run.join("delivery-manifests").join(format!("{}.json", accepted.binding.input_revision));
                let manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                assert_eq!(manifest["binding"], json!(accepted.binding));
                assert_eq!(manifest["repositories"][0]["present_in_source"], true);
                assert_eq!(manifest["repositories"][0]["source_head"],
                    manifest["repositories"][0]["commit"]);
                assert_eq!(agent_workflow::pending_inputs(&run).unwrap(), json!([]));
                fs::write(run.join("final-delivery-input-order.json"), json!({
                    "previous_binding":accepted.binding,"current_binding":saved.binding,
                    "calls":saved.calls,"manifest":path,"queued":saved.requirement_queue
                }).to_string()).unwrap();
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{}", session.list_tasks()[0]);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        drop(listener);
        return;
    }
    while session.list_tasks()[0]["status"] != "Succeeded" {
        assert!(std::time::Instant::now() < deadline, "{}", session.list_tasks()[0]);
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    drop(listener);
    let task = &session.list_tasks()[0];
    assert_eq!(task["status"], "Succeeded", "{task}");
    let state = agent_workflow::read(&run).unwrap();
    assert_eq!(state.calls, accepted.calls);
    assert!(fs::read_dir(run.join("turns")).unwrap().flatten().any(|turn| {
        fs::read(turn.path().join("context.json")).ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .is_some_and(|context| context["stage"] == "plan_assignments"
                && context["repair_only"] == true
                && context["report_error"].as_str().is_some_and(|error| error.contains("main/b.c 超出 T-1")))
    }), "汇总派单超出 T-1 的文件应在 Reviewer 审核前被退回");
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    assert_eq!(checkpoint.receipts["/approval/plan"]["source"], "reviewer");
    assert!(session.task_operation(id, "approve-plan", json!({})).is_err());
    assert!(run.join("delivery-manifest.json").is_file());
    let calls = state.calls;
    let committed = fs::read(project.join(".git/refs/heads/main")).unwrap();
    drop(session);
    let reopened = Session::open(&data, &[], vec![]).unwrap();
    assert_eq!(reopened.list_tasks()[0]["status"], "Succeeded");
    assert_eq!(agent_workflow::read(&run).unwrap().calls, calls);
    assert_eq!(fs::read(project.join(".git/refs/heads/main")).unwrap(), committed);
    let verify = |directory: &str| {
        fs::read_dir(run.join(directory))
            .unwrap()
            .flat_map(|call| fs::read_dir(call.unwrap().path()).unwrap())
            .filter_map(|attempt| fs::read(attempt.ok()?.path().join("result.json")).ok())
            .filter_map(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .collect::<Vec<_>>()
    };
    let gates = verify("verification");
    assert!(gates
        .iter()
        .flat_map(|gate| gate["checks"].as_array().unwrap())
        .any(|row| row["check_id"] == "diff-coverage:project-policy" && row["passed"] == false));
    assert!(gates
        .iter()
        .flat_map(|gate| gate["checks"].as_array().unwrap())
        .any(|row| row["check_id"] == "project-pipeline:scope"
            && row["paths"] == json!(["unclassified.c", "binary.c"])));
    assert!(gates.iter().filter(|gate| gate["task_id"]=="BUILD-A").flat_map(|gate| gate["checks"].as_array().unwrap())
        .any(|row| row["check_id"]=="scan-security" && row["passed"]==false && row["exit_code"]==1));
    assert!(gates.iter().filter(|gate| gate["task_id"].as_str().is_some_and(|id| id.starts_with("PREP-")))
        .all(|gate| gate["checks"].as_array().unwrap().iter().all(|row| row["check_id"]!="scan-security")));
    let manifest: Value = serde_json::from_slice(&fs::read(run.join("delivery-manifest.json")).unwrap()).unwrap();
    let build = manifest["traceability"].as_array().unwrap().iter().find(|row| row["assignment"]=="BUILD-A").unwrap();
    assert_eq!(build["acceptance_evidence"], json!([{"ref_requirement":"R1","check_id":"a"}]));
    assert!(build["controller_check"]["artifact_hashes"].as_object().unwrap().keys()
        .any(|path| path.ends_with("-test-report.json")));
    for (category, id) in [("build","build"),("lint","lint"),("tests","test-suite"),
        ("secret_scan","scan-secrets"),("security_scan","scan-security")] {
        assert_eq!(build["publication_checks"][category]["check_id"], id);
        assert_eq!(build["publication_checks"][category]["exit_code"], 0);
        assert!(Path::new(build["publication_checks"][category]["stdout"].as_str().unwrap()).is_file());
        assert!(verify("integration").iter().filter(|gate| gate["task_id"]=="BUILD-A")
            .flat_map(|gate| gate["checks"].as_array().unwrap()).any(|row| row["check_id"]==id && row["passed"]==true));
    }
    assert!(verify("integration")
        .iter()
        .flat_map(|gate| gate["checks"].as_array().unwrap())
        .any(|row| row["check_id"] == "diff-coverage:project-policy" && row["passed"] == true));
    assert_eq!(
        fs::read_to_string(project.join("a.c")).unwrap(),
        "int a(void) { return 1; }\n"
    );
}

fn run_workflow(kind: Option<&str>, bad_baseline: bool, model: &str) {
    let flaky = model == "flaky-fixture";
    let coverage = matches!(
        model,
        "coverage-fixture" | "coverage-forged" | "coverage-native"
    );
    let failed_recheck = model == "arbitration-check-fails";
    let integration = model.starts_with("integration-");
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let fixture = Fixture(std::env::temp_dir().join(format!(
        "structured-workflow-{}-{unique}",
        std::process::id()
    )));
    let project = fixture.0.join("project");
    fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-b", "main"]);
    git(&project, &["config", "user.name", "Test"]);
    git(&project, &["config", "user.email", "test@localhost"]);
    let script = if flaky {
        r#"set -e
count_file="$AUTO_MONITOR_EXECUTION_ROOT/count"
attempt=$(cat "$count_file" 2>/dev/null || echo 0)
attempt=$((attempt + 1))
echo "$attempt" > "$count_file"
if [ -f app.txt ]; then
    if [ "$(cat app.txt)" = delivered ] || [ "$attempt" -lt 3 ]; then exit 0; fi
elif [ "$attempt" -ge 3 ]; then
    exit 0
fi
echo EXPECTED_BASELINE_FAILURE
exit 7
"#
    } else if failed_recheck {
        r#"case "$AUTO_MONITOR_EXECUTION_ROOT" in
  */arbitration-check/*) echo "arbitration fixture failed"; exit 8 ;;
esac
[ -f app.txt ] && [ "$(cat app.txt)" = delivered ] || { echo EXPECTED_BASELINE_FAILURE; exit 7; }
"#
    } else {
        "[ -f app.txt ] && [ \"$(cat app.txt)\" = delivered ] || { echo EXPECTED_BASELINE_FAILURE; exit 7; }\n"
    };
    fs::write(project.join("acceptance.sh"), script).unwrap();
    if coverage {
        fs::write(project.join("coverage.sh"),r#"set -e
printf 'instrumented binary\n' > "$AUTO_MONITOR_EXECUTION_ROOT/coverage-app"
case "${LLVM_PROFILE_FILE:-}" in
  "$AUTO_MONITOR_EXECUTION_ROOT"/profiles-*/*.profraw)
    printf 'instrumented profile\n' > "$LLVM_PROFILE_FILE" ;;
esac
printf 'TN:\nSF:app.txt\nDA:1,100\nend_of_record\nSF:src with spaces/extra.txt\nDA:1,100\nend_of_record\n'
"#).unwrap();
    }
    if kind.is_some() {
        fs::create_dir(project.join("tests")).unwrap();
        fs::write(project.join("tests/behavior.txt"), "frozen\n").unwrap();
    }
    if kind == Some("refactor") {
        fs::write(project.join("app.txt"), "delivered\n").unwrap();
        fs::write(project.join("public.txt"), "same public output\n").unwrap();
        fs::write(project.join("complexity.txt"), "10\n").unwrap();
    }
    git(&project, &["add", "."]);
    git(&project, &["commit", "-m", "记录验收测试基线"]);
    let mut role = json!({"program":std::env::current_exe().unwrap(),"provider":"adapter",
        "args":["--ignored","--exact","role_artifact","--nocapture","--quiet","--","{context}","{report}"]});
    if !model.is_empty() {
        role["model"] = json!(model);
    }
    let data = fixture.0.join("data");
    let session = Session::open(&data, &[], vec![]).unwrap();
    let mut input = json!({"name":"结构化编排","agent":{"requirement":"生成交付文件","cwd":project,
        "reviewer":role,"worker":role,"referee":role,"auto_merge":true,
        "checks":{"syntax":"sh -n acceptance.sh","acceptance":"sh acceptance.sh"}}});
    if let Some(kind) = kind {
        input["agent"]["development_kind"] = json!(kind);
        if matches!(kind, "refactor" | "bugfix") {
            input["agent"]["checks"]["unlisted-regression"] = json!(if kind == "refactor" {
                "test x\"$(cat tests/behavior.txt)\" = xfrozen && test \"$(cat public.txt)\" = 'same public output'"
            } else {
                "test x\"$(cat tests/behavior.txt)\" = xfrozen"
            });
        }
    }
    if kind == Some("feature") {
        input["agent"]["checks"] = json!({});
        if coverage {
            input["agent"]["checks"]["coverage"] = json!("sh coverage.sh");
            if model != "coverage-forged" {
                use std::os::unix::fs::PermissionsExt;
                let tools = fixture.0.join("approved-tools");
                fs::create_dir(&tools).unwrap();
                let profdata = tools.join("llvm-profdata");
                let cov = tools.join("llvm-cov");
                fs::write(
                    &profdata,
                    r#"#!/bin/sh
set -e
test "$(cat "$3")" = 'instrumented profile'
while [ "$#" -gt 0 ]; do
    if [ "$1" = -o ]; then printf 'merged profile\n' > "$2"; exit 0; fi
    shift
done
exit 9
"#,
                )
                .unwrap();
                fs::write(
                    &cov,
                    r#"#!/bin/sh
set -e
printf 'TN:\nSF:app.txt\nDA:1,1\nDA:9,0\nend_of_record\n'
case "$(cat 'src with spaces/extra.txt')" in
  "omitted file") ;;
  "low coverage") printf 'SF:%s/src with spaces/extra.txt\nDA:1,0\nend_of_record\n' "$PWD" ;;
  covered) printf 'SF:%s/src with spaces/extra.txt\nDA:1,1\nend_of_record\n' "$PWD" ;;
esac
"#,
                )
                .unwrap();
                fs::set_permissions(&profdata, fs::Permissions::from_mode(0o755)).unwrap();
                fs::set_permissions(&cov, fs::Permissions::from_mode(0o755)).unwrap();
                input["agent"]["coverage_collectors"] =
                    json!({"coverage":{"profdata":profdata,"cov":cov,"binaries":["coverage-app"]}});
                if model == "coverage-native" {
                    input["agent"]["coverage_collectors"]["coverage"]["profdata"] =
                        json!("/usr/lib/llvm-13/bin/llvm-profdata");
                    input["agent"]["coverage_collectors"]["coverage"]["cov"] =
                        json!("/usr/lib/llvm-13/bin/llvm-cov");
                    // The real tool test compiles the actual candidate source,
                    // including its path containing spaces.
                    let native = r#"set -e
/usr/lib/llvm-13/bin/clang -fprofile-instr-generate -fcoverage-mapping 'src with spaces/main.c' -o "$AUTO_MONITOR_EXECUTION_ROOT/coverage-app"
"$AUTO_MONITOR_EXECUTION_ROOT/coverage-app"
"#;
                    fs::write(project.join("coverage.sh"), native).unwrap();
                    git(&project, &["add", "coverage.sh"]);
                    git(&project, &["commit", "-m", "准备真实插桩覆盖率检查"]);
                }
            }
        }
    }
    if integration {
        input["agent"]["checks"]["integrated"] =
            json!("test -f integration.txt || { echo 'missing integrated output' >&2; exit 19; }");
    }
    let sentinel = fixture.0.join("outside-sentinel.txt");
    if model == "log-boundary" {
        fs::write(&sentinel, "unchanged synthetic sentinel\n").unwrap();
        let target = shlex::try_quote(sentinel.to_str().unwrap()).unwrap();
        input["agent"]["checks"]["log-boundary"]=json!(format!(
            "test ! -w \"$AUTO_MONITOR_EXECUTION_ROOT/..\" && ln -s {target} \"$AUTO_MONITOR_EXECUTION_ROOT/0-stdout.log\" && printf 'captured check output\\n'"));
    }
    if kind == Some("refactor") {
        input["agent"]["checks"]["behavior"] = json!("cat public.txt");
        input["agent"]["checks"]["complexity"] = if bad_baseline {
            json!("printf 'no metric\\n'")
        } else {
            json!("cat complexity.txt")
        };
    } else if bad_baseline {
        input["agent"]["checks"]["acceptance"] = json!("true");
    }
    let task = session
        .create_task(serde_json::from_value::<CreateTask>(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    let run = data.join("native-runs").join(id);
    let interrupted = run.join("spec-check/000001/attempt-0001");
    if flaky {
        fs::create_dir_all(&interrupted).unwrap();
        fs::write(interrupted.join("count"), "2\n").unwrap();
    }
    let controller = session.clone();
    let target = id.to_owned();
    let freeze_resume = matches!(model, "freeze-resume" | "freeze-legacy");
    let requirements_resume = model == "requirements-resume";
    let design_review_resume = model == "design-review-resume";
    let worker_design_resume = model == "worker-design-resume";
    let legacy_freeze = model == "freeze-legacy";
    let tamper = matches!(model, "delivery-freeze-file" | "delivery-freeze-tag" | "delivery-freeze-requirement");
    let tamper_objective = matches!(model, "delivery-objective-report" | "delivery-objective-log");
    let tamper_objective_log = model == "delivery-objective-log";
    let tamper_tag = model == "delivery-freeze-tag";
    let tamper_document = if model == "delivery-freeze-requirement" {
        "docs/requirements/T-1.md"
    } else {
        "docs/design/design.md"
    };
    let test_run = run.clone();
    let test_project = project.clone();
    session
        .start_task(id, move |event| {
            if let ModuleEvent::Output { bytes, .. } = event.event {
                let text = String::from_utf8_lossy(&bytes);
                if integration && text.contains("合入候选全量回归通过")
                    || requirements_resume && text.contains("需求基线检查通过")
                    || design_review_resume && text.lines().filter_map(|line|serde_json::from_str::<Value>(line).ok())
                        .any(|event|event["phase"]=="coverage" && event["action"]=="accept_detail" && event["call"]==3)
                    || worker_design_resume && text.lines().filter_map(|line|serde_json::from_str::<Value>(line).ok())
                        .any(|event|event["phase"]=="plan_assignments" && event["action"]=="submit_detail" && event["call"]==3)
                    || freeze_resume && text.lines().filter_map(|line|serde_json::from_str::<Value>(line).ok())
                        .any(|event|event["phase"]=="coverage" && event["action"]=="accept")
                {
                    controller.control_task(&target, "pause").unwrap();
                }
                if tamper && text.lines().filter_map(|line|serde_json::from_str::<Value>(line).ok())
                    .any(|event|event["phase"]=="arbitrate" && event["task_id"]=="BUILD" && event["action"]=="rule")
                {
                    let saved = agent_workflow::read(&test_run).unwrap();
                    let checkpoint = open_run(&saved.checkpoint_directory, &saved.binding).unwrap();
                    let freeze = &checkpoint.receipts["/planning/design-freeze"];
                    if tamper_tag {
                        let reference = freeze["tag"].as_str().unwrap();
                        let object = Command::new("git").arg("-C").arg(&test_project)
                            .args(["rev-parse", reference]).output().unwrap();
                        assert!(object.status.success());
                        fs::write(test_run.join("tag-copy"), object.stdout).unwrap();
                        git(&test_project, &["update-ref", reference, "HEAD"]);
                    } else {
                        let file = test_run.join(freeze["directory"].as_str().unwrap()).join(tamper_document);
                        fs::copy(&file, test_run.join("design-copy")).unwrap();
                        fs::write(file, "被改变的详设").unwrap();
                    }
                }
                if tamper_objective && text.lines().filter_map(|line|serde_json::from_str::<Value>(line).ok())
                    .any(|event|event["phase"]=="arbitrate" && event["task_id"]=="BUILD" && event["action"]=="rule")
                {
                    let saved = agent_workflow::read(&test_run).unwrap();
                    let checkpoint = open_run(&saved.checkpoint_directory, &saved.binding).unwrap();
                    let gate = &checkpoint.receipts["/contract/verification"];
                    let path = if tamper_objective_log {
                        gate["checks"].as_array().unwrap().iter().find_map(|row| row["stdout"].as_str()).unwrap()
                    } else {
                        gate["report"].as_str().unwrap()
                    };
                    assert!(!test_project.join("app.txt").exists());
                    fs::write(test_run.join("original-objective-gate.json"), serde_json::to_vec(gate).unwrap()).unwrap();
                    if tamper_objective_log {
                        fs::write(path, "故障注入：检查日志内容变化").unwrap();
                    } else {
                        fs::remove_file(path).unwrap();
                    }
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
    if worker_design_resume {
        assert_eq!(session.list_tasks()[0]["status"], "Paused");
        let mut saved = agent_workflow::read(&run).unwrap();
        assert_eq!(saved.calls, 3);
        let checkpoint = open_run(&saved.checkpoint_directory, &saved.binding).unwrap();
        let details = &checkpoint.receipts["/contract/work-plan"]["worker_details"];
        assert!(details["T-1"].is_object());
        assert!(details["T-2"].is_null());
        assert_eq!(checkpoint.phase, RunPhase::Coverage);
        saved.pending = Some(serde_json::from_slice(&fs::read(run.join("turns/000003/report.json")).unwrap()).unwrap());
        saved.pending_phase = Some(RunPhase::PlanAssignments);
        fs::write(run.join("workflow.json"), serde_json::to_vec(&saved).unwrap()).unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let context: Value = serde_json::from_slice(&fs::read(run.join("turns/000004/context.json")).unwrap()).unwrap();
        assert_eq!(context["pending_worker_detail"]["number"], "T-1");
        assert_eq!(context["repair_only"], false);
    }
    if design_review_resume {
        assert_eq!(session.list_tasks()[0]["status"], "Paused");
        let mut saved = agent_workflow::read(&run).unwrap();
        assert_eq!(saved.calls, 3);
        let checkpoint = open_run(&saved.checkpoint_directory, &saved.binding).unwrap();
        assert_eq!(checkpoint.receipts["/contract/work-plan"]["approved_details"]["T-1"]["verdict"], "accept");
        assert!(checkpoint.receipts["/contract/work-plan"]["approved_details"]["T-2"].is_null());
        assert!(!checkpoint.receipts.contains_key("/planning/design-freeze"));
        saved.pending = Some(serde_json::from_slice(&fs::read(run.join("turns/000003/report.json")).unwrap()).unwrap());
        saved.pending_phase = Some(RunPhase::Coverage);
        fs::write(run.join("workflow.json"), serde_json::to_vec(&saved).unwrap()).unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let context: Value = serde_json::from_slice(&fs::read(run.join("turns/000004/context.json")).unwrap()).unwrap();
        assert_eq!(context["worker_design_target"]["number"], "T-2");
    }
    if requirements_resume {
        assert_eq!(session.list_tasks()[0]["status"], "Paused");
        let before = agent_workflow::read(&run).unwrap();
        assert_eq!(before.calls, 1);
        let checkpoint = open_run(&before.checkpoint_directory, &before.binding).unwrap();
        let spec = &checkpoint.receipts["/contract/spec"];
        let document = run.join(format!("planning/requirements/{}/docs/requirements/T-1.md", spec["version"].as_str().unwrap()));
        fs::create_dir_all(document.parent().unwrap()).unwrap();
        fs::write(&document, "不同的需求内容").unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let blocked = agent_workflow::read(&run).unwrap();
        assert_eq!(blocked.calls, before.calls);
        assert!(blocked.last_error.contains("Reviewer 需求落盘未完成"));
        assert_eq!(fs::read_to_string(&document).unwrap(), "不同的需求内容");
        fs::remove_file(document).unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
    }
    if tamper {
        let before = agent_workflow::read(&run).unwrap();
        let checkpoint = open_run(&before.checkpoint_directory, &before.binding).unwrap();
        let freeze = &checkpoint.receipts["/planning/design-freeze"];
        assert!(before.last_error.contains("无法核对已审核详设"));
        assert_eq!(before.pending.as_ref().unwrap()["task_id"], "BUILD");
        assert_eq!(before.pending.as_ref().unwrap()["action"], "accept");
        assert!(!project.join("app.txt").exists());
        assert!(!checkpoint.accepted.contains(&"BUILD".to_owned()));
        if tamper_tag {
            let object = fs::read_to_string(run.join("tag-copy")).unwrap();
            git(&project, &["update-ref", freeze["tag"].as_str().unwrap(), object.trim()]);
        } else {
            fs::copy(run.join("design-copy"), run.join(freeze["directory"].as_str().unwrap()).join(tamper_document)).unwrap();
        }
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let resumed: Value = serde_json::from_slice(
            &fs::read(run.join(format!("turns/{:06}/context.json", before.calls + 1))).unwrap(),
        ).unwrap();
        assert_eq!(resumed["task"]["id"], "VERIFY");
    }
    if freeze_resume {
        assert_eq!(session.list_tasks()[0]["status"], "Paused");
        let before = agent_workflow::read(&run).unwrap();
        let mut checkpoint = open_run(&before.checkpoint_directory, &before.binding).unwrap();
        assert!(checkpoint.receipts.contains_key("/planning/freeze-pending"));
        if legacy_freeze {
            let pending = checkpoint.receipts.get_mut("/planning/freeze-pending").unwrap();
            pending.as_object_mut().unwrap().remove("numbered_requirements");
            for (index, row) in pending["assignments"].as_array_mut().unwrap().iter_mut().enumerate() {
                row["number"] = json!(format!("T-{}", index + 1));
            }
            auto_monitor_core::run_checkpoint::save_run(&before.checkpoint_directory, &checkpoint).unwrap();
        }
        let pending = &checkpoint.receipts["/planning/freeze-pending"];
        let identifier = auto_monitor_core::execution_evidence::digest(&serde_json::to_vec(pending).unwrap());
        let snapshot = run.join("planning").join(identifier);
        fs::write(&snapshot, "故障模拟：无法创建冻结目录").unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        assert_eq!(session.list_tasks()[0]["status"], "Failed");
        let failed = agent_workflow::read(&run).unwrap();
        assert_eq!(failed.calls, before.calls);
        assert!(failed.last_error.contains("详设冻结未完成"));
        assert!(!project.join("app.txt").exists());
        fs::remove_file(&snapshot).unwrap();
        let design = snapshot.join("docs/design/design.md");
        fs::create_dir_all(design.parent().unwrap()).unwrap();
        fs::write(&design, "已有不同的设计内容").unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let failed = agent_workflow::read(&run).unwrap();
        assert_eq!(failed.calls, before.calls);
        assert!(failed.last_error.contains("冻结文件内容不匹配"));
        assert_eq!(fs::read_to_string(&design).unwrap(), "已有不同的设计内容");
        let tags = Command::new("git").arg("-C").arg(&project)
            .args(["tag", "--list", "auto-monitor/design/*"]).output().unwrap();
        assert!(tags.status.success() && tags.stdout.is_empty());
        fs::remove_file(design).unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let resumed: Value = serde_json::from_slice(
            &fs::read(run.join(format!("turns/{:06}/context.json", before.calls + 1))).unwrap(),
        ).unwrap();
        assert_eq!(resumed["agent"]["role"],"Worker");
    }
    if integration {
        assert_eq!(session.list_tasks()[0]["status"], "Paused");
        assert!(!project.join("app.txt").exists());
        let saved = agent_workflow::read(&run).unwrap();
        let checkpoint = open_run(&saved.checkpoint_directory, &saved.binding).unwrap();
        let regression = &checkpoint.receipts["/publication/integration"]["result"];
        assert_eq!(regression["passed"], true);
        assert!(saved.deliveries.iter().filter(|row| row["task_id"]=="BUILD" || row["task_id"]=="VERIFY").all(|row| row["kind"] != "accepted"));
        let report = Path::new(regression["report"].as_str().unwrap());
        match model {
            "integration-report-missing" => fs::remove_file(report).unwrap(),
            "integration-report-changed" => {
                let mut changed = regression.clone();
                changed["commit"] = json!("different candidate");
                fs::write(report, serde_json::to_vec(&changed).unwrap()).unwrap();
            }
            _ => {}
        }
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let resumed = agent_workflow::read(&run).unwrap();
        let published = resumed
            .deliveries
            .iter()
            .find(|row| row["kind"] == "accepted" && row["task_id"]=="BUILD")
            .unwrap();
        let receipt = &published["integration"];
        if model == "integration-fails" {
            assert_eq!(receipt, regression);
        } else {
            assert_ne!(receipt["report"], regression["report"]);
            assert_eq!(receipt["commit"], regression["commit"]);
            assert_eq!(receipt["tree"], regression["tree"]);
            assert_eq!(receipt["passed"], true);
        }
    }
    if model == "attempt-limit" {
        let saved = agent_workflow::read(&run).unwrap();
        let checkpoint = open_run(&saved.checkpoint_directory, &saved.binding).unwrap();
        assert_eq!(checkpoint.phase, RunPhase::Waiting);
        assert_eq!(checkpoint.receipts["/managed/task/BUILD"]["attempts"], 3);
        let report_path = run.join(format!("turns/{:06}/report.json", saved.calls));
        let original_report = fs::read(&report_path).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&original_report).unwrap()["action"], "wait");
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        assert_eq!(fs::read(report_path).unwrap(), original_report);
    }
    let status = &session.list_tasks()[0];
    if model == "coverage-forged" {
        assert_ne!(status["status"], "Succeeded");
        assert!(!project.join("app.txt").exists());
        let saved = agent_workflow::read(&run).unwrap();
        let checkpoint = open_run(&saved.checkpoint_directory, &saved.binding).unwrap();
        assert_eq!(
            checkpoint.receipts["/contract/verification"]["passed"],
            false
        );
        assert!(checkpoint.receipts["/contract/verification"]["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["check_id"] == "diff-coverage:R1"
                && row["detail"]
                    .as_str()
                    .is_some_and(|text| text.contains("受控"))));
        return;
    }
    if model == "log-boundary" {
        assert_eq!(
            fs::read_to_string(&sentinel).unwrap(),
            "unchanged synthetic sentinel\n"
        );
    }
    if bad_baseline {
        assert_eq!(status["workflow"]["phase"], "spec_check");
        assert_eq!(status["workflow"]["calls"], 3);
        assert!(status["workflow"]["accepted"]
            .as_array()
            .unwrap()
            .is_empty());
        assert!(status["workflow"]["recovery_wait"]["condition"]
            .as_str()
            .unwrap()
            .contains("两次重写"));
        if kind == Some("refactor") {
            let state = agent_workflow::read(&run).unwrap();
            let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
            assert!(checkpoint.receipts["/contract/spec-check"]["failures"]
                .as_array()
                .unwrap()
                .iter()
                .any(|reason| reason.as_str().unwrap().contains("complexity")));
        } else {
            assert!(!project.join("app.txt").exists());
        }
        return;
    }
    assert_eq!(status["status"], "Succeeded", "{status}");
    let manifest: Value = serde_json::from_slice(&fs::read(run.join("delivery-manifest.json")).unwrap()).unwrap();
    let freezes = manifest["design_freezes"].as_array().unwrap();
    assert!(!freezes.is_empty());
    let trace = manifest["traceability"].as_array().unwrap();
    if kind == Some("feature") && model.is_empty() && !legacy_freeze {
        let preparations: Vec<_> = manifest["repositories"][0]["deliveries"]
            .as_array().unwrap().iter()
            .filter(|row| row["task_id"].as_str().is_some_and(|id| id.starts_with("PREP-")))
            .collect();
        assert_eq!(preparations.len(), 4);
        for row in preparations {
            let result = Command::new("git").arg("-C").arg(&project)
                .args(["merge-base", "--is-ancestor", row["commit"].as_str().unwrap(), "main"])
                .status().unwrap();
            assert!(result.success(), "准备提交应已进入 main：{}", row["task_id"]);
            assert_eq!(row["merged"], true, "{}", row["task_id"]);
            assert_eq!(row["available"], true, "{}", row["task_id"]);
            let item = trace.iter().find(|item| item["assignment"] == row["task_id"]).unwrap();
            assert_eq!(item["available"], true, "{}", row["task_id"]);
        }
        assert_eq!(manifest["merged"], true);
        assert_eq!(manifest["available"], true);
    }
    let delivered = trace.iter().find(|row| row["assignment"] == "BUILD").unwrap();
    assert!(delivered["commit"].is_string());
    assert!(delivered["design_freeze"]["number"].as_str().unwrap().starts_with("T-"));
    if legacy_freeze {
        assert!(delivered["design_freeze"]["requirement_numbers"].is_null());
    } else {
        assert_eq!(delivered["design_freeze"]["requirement_numbers"], json!(["T-1"]));
        let verification = trace.iter().find(|row| row["assignment"] == "VERIFY").unwrap();
        assert_eq!(verification["design_freeze"]["requirement_numbers"], json!(["T-1", "T-2"]));
        let commit = Command::new("git").arg("-C").arg(&project)
            .args(["show", "-s", "--format=%s", delivered["commit"].as_str().unwrap()])
            .output().unwrap();
        assert!(commit.status.success());
        assert!(String::from_utf8(commit.stdout).unwrap().contains("交付 T-1（BUILD）"));
    }
    assert!(delivered["checks"].as_array().unwrap().iter().any(|check| {
        check["artifacts"].as_object().is_some_and(|artifacts| !artifacts.is_empty())
    }));
    assert_eq!(delivered["controller_check"]["tree"], delivered["tree"]);
    if model == "design-followup" {
        assert!(delivered["controller_check"]["checks"].as_array().unwrap().iter().any(|check| {
            check["id"] == "discovered" && check["exit_code"] == 0 && check["passed"] == true
        }));
    }
    if tamper_objective {
        let original:Value = serde_json::from_slice(&fs::read(run.join("original-objective-gate.json")).unwrap()).unwrap();
        let renewed = &delivered["controller_check"];
        assert_eq!(renewed["tree"], original["tree"]);
        assert_ne!(renewed["report"], original["report"]);
        assert!(Path::new(renewed["report"].as_str().unwrap()).is_file());
        let state = agent_workflow::read(&run).unwrap();
        let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
        assert!(checkpoint.receipts.iter().any(|(key, value)| {
            key.starts_with("/publication/objective-refresh/") && value["gate"] == original
        }));
        assert!(!checkpoint.receipts.contains_key("/publication/objective-refresh"));
    }
    assert!(delivered["controller_check"]["checks"].as_array().unwrap().iter().any(|check| {
        check["id"].is_string() && check["passed"] == true
    }));
    let tags = Command::new("git").arg("-C").arg(&project)
        .args(["tag", "--list", "auto-monitor/design/*"]).output().unwrap();
    assert!(tags.status.success());
    assert_eq!(String::from_utf8(tags.stdout).unwrap().lines().count(), freezes.len());
    for freeze in freezes {
        let saved = run.join(freeze["directory"].as_str().unwrap());
        let reference = freeze["tag"].as_str().unwrap();
        let tag = |suffix: &str| {
            let result = Command::new("git").arg("-C").arg(&project)
                .args(["rev-parse", &format!("{reference}{suffix}")]).output().unwrap();
            assert!(result.status.success());
            String::from_utf8(result.stdout).unwrap().trim().to_owned()
        };
        assert_ne!(tag(""), tag("^{}"));
        assert_eq!(tag("^{}"), freeze["baselines"]["main"]);
        assert_eq!(auto_monitor_core::execution_evidence::file_hash(&saved.join("freeze.json")).unwrap(), freeze["sha256"]);
        let design = fs::read_to_string(saved.join("docs/design/design.md")).unwrap();
        assert!(fs::read_to_string(saved.join(freeze["requirements"].as_str().unwrap())).unwrap().contains("生成交付文件"));
        for row in freeze["assignments"].as_object().unwrap().values() {
            let number = row["number"].as_str().unwrap();
            assert_eq!(design.matches(&format!("## {number} 详设")).count(), 1);
            assert!(saved.join(row["requirements"].as_str().unwrap()).is_file());
        }
    }
    let worker = fs::read_dir(run.join("turns")).unwrap()
        .map(|entry| entry.unwrap().path().join("context.json"))
        .filter_map(|path| serde_json::from_slice::<Value>(&fs::read(path).ok()?).ok())
        .find(|context| context["stage"] == "plan_assignments").unwrap();
    let documents = &worker["workflow_contract"]["worker_planning_binding"]["documents"];
    for number in ["T-1", "T-2"] {
        let row = &documents[number];
        let path = run.join(row["path"].as_str().unwrap());
        assert_eq!(auto_monitor_core::execution_evidence::file_hash(&path).unwrap(), row["sha256"]);
        assert!(fs::read_to_string(path).unwrap().starts_with(&format!("# {number} 需求")));
    }
    if model == "attempt-limit" {
        let state = agent_workflow::read(&run).unwrap();
        let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
        assert_eq!(checkpoint.receipts["/managed/task/BUILD"]["attempts"], 4);
        assert_eq!(checkpoint.receipts["/managed/task/BUILD"]["rulings"], 1);
        assert_eq!(fs::read_to_string(project.join("app.txt")).unwrap(), "delivered\n");
        return;
    }
    if !legacy_freeze {
        let build_turn = fs::read_dir(run.join("turns")).unwrap()
            .filter_map(|entry| serde_json::from_slice::<Value>(&fs::read(entry.ok()?.path().join("context.json")).ok()?).ok())
            .find(|context| context["stage"] == "execute" && context["task"]["id"] == "BUILD"
                && context["binding"]["input_revision"] == delivered["input_revision"]
                && context["report_template"]["spec_version"] == delivered["controller_check"]["spec_version"]).unwrap();
        assert_eq!(build_turn["frozen_design"]["requirement_numbers"], json!(["T-1"]));
        assert_eq!(build_turn["frozen_design"]["tag"], delivered["design_freeze"]["tag"]);
        assert_eq!(build_turn["requirement_documents_root"], json!(run));
    }
    if model == "coverage-native" {
        for phase in ["plan", "plan_assignments", "coverage", "execute", "review"] {
            assert!(fs::read_dir(run.join("turns")).unwrap().any(|turn| {
                let turn = turn.unwrap().path();
                let context: Value = serde_json::from_slice(&fs::read(turn.join("context.json")).unwrap()).unwrap();
                context["stage"] == phase
                    && fs::read_to_string(turn.join("prompt.md")).unwrap().contains("# 开发任务工程规范")
            }), "{phase} 未收到工程规范");
        }
        let mut actual_coverage = false;
        for call in fs::read_dir(run.join("verification")).unwrap() {
            for attempt in fs::read_dir(call.unwrap().path()).unwrap() {
                let path = attempt.unwrap().path().join("result.json");
                if !path.is_file() {
                    continue;
                }
                let result: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
                let checks = result["checks"].as_array().unwrap();
                if checks.iter().any(|check| {
                    check["check_id"] == "diff-coverage:R1"
                        && check["passed"] == true
                        && check["covered_lines"] == 5
                }) {
                    let source = checks
                        .iter()
                        .find(|check| check["check_id"] == "coverage")
                        .unwrap();
                    assert_eq!(source["coverage_provenance"]["kind"], "coordinator_llvm");
                    assert!(!source["coverage_provenance"]["profiles"]
                        .as_object()
                        .unwrap()
                        .is_empty());
                    assert!(!source["coverage_provenance"]["binaries"]
                        .as_object()
                        .unwrap()
                        .is_empty());
                    actual_coverage = true;
                }
            }
        }
        assert!(actual_coverage, "真实 LLVM 插桩须报告候选五行代码均已覆盖");
        let state = agent_workflow::read(&run).unwrap();
        let published = state.deliveries.iter().find(|row| row["kind"] == "accepted" && row["task_id"] == "BUILD").unwrap();
        let integrated = &published["integration"];
        assert_eq!(integrated["passed"], true, "{integrated}");
        assert_eq!(integrated["tree"], published["tree"]);
        assert_eq!(integrated["commit"], published["commit"]);
        let checks = integrated["checks"].as_array().unwrap();
        let gate = checks.iter().find(|row| row["check_id"] == "diff-coverage:R1").expect("合入报告须包含冻结需求覆盖");
        assert_eq!(gate["covered_lines"], 5);
        assert_eq!(gate["changed_executable_lines"], 5);
        let source = checks.iter().find(|row| row["check_id"] == "coverage").unwrap();
        assert_eq!(source["coverage_provenance"]["kind"], "coordinator_llvm");
        assert_eq!(gate["lcov_stdout"], source["coverage_provenance"]["report"]);
        return;
    }
    if flaky {
        assert_eq!(
            fs::read_to_string(interrupted.join("count")).unwrap(),
            "2\n"
        );
        assert!(run
            .join("spec-check/000001/attempt-0002/result.json")
            .is_file());
    }
    let state = agent_workflow::read(&run).unwrap();
    let checkpoint = open_run(&state.checkpoint_directory, &state.binding).unwrap();
    let mut expected_accepted=vec!["PREP-design_document".to_owned(),"PREP-scaffold".into(),"PREP-pseudocode".into(),"PREP-function_contracts".into()];
    if model=="change-approved" {
        let suffix=&checkpoint.receipts["/contract/spec"]["version"].as_str().unwrap()[..8];
        expected_accepted.extend(["design_document","scaffold","pseudocode","function_contracts"].map(|stage|format!("PREP-{stage}-{suffix}")));
    }
    expected_accepted.extend(["BUILD".into(),"VERIFY".into()]);
    assert_eq!(checkpoint.accepted, expected_accepted);
    assert_eq!(
        fs::read_to_string(project.join("app.txt")).unwrap(),
        "delivered\n"
    );
    let ledger = checkpoint
        .receipts
        .iter()
        .find(|(key, _)| key.starts_with("/contract/issues/") && key.ends_with("/BUILD"))
        .unwrap()
        .1;
    assert_eq!(
        ledger["rounds"],
        if integration {
            4
        } else if coverage || failed_recheck || model == "explicit-closure" {
            3
        } else {
            2
        }
    );
    if coverage {
        assert_eq!(
            ledger["issues"]["gate:diff-coverage:R1"]["status"],
            "resolved"
        );
        assert_eq!(
            fs::read_to_string(project.join("src with spaces/extra.txt")).unwrap(),
            "covered\n"
        );
    }
    if kind == Some("refactor") {
        assert_eq!(
            fs::read_to_string(project.join("complexity.txt")).unwrap(),
            "8\n"
        );
        assert_eq!(
            fs::read_to_string(project.join("public.txt")).unwrap(),
            "same public output\n"
        );
        assert_eq!(
            ledger["issues"]["gate:baseline:R1:behavior"]["status"],
            "resolved"
        );
        assert_eq!(
            ledger["issues"]["gate:baseline:R1:complexity"]["status"],
            "resolved"
        );
    }
    if model == "explicit-closure" {
        assert_eq!(ledger["issues"]["I-1"]["status"], "resolved");
        assert!(ledger["rulings"]["I-1"].is_null());
    } else {
        assert_eq!(ledger["issues"]["I-1"]["status"], "wontfix");
        assert_eq!(ledger["rulings"]["I-1"]["decision"], "wontfix");
    }
    if integration {
        let delivered: Vec<_> = state
            .deliveries
            .iter()
            .filter(|row| row["kind"] == "accepted" && (row["task_id"]=="BUILD" || row["task_id"]=="VERIFY"))
            .collect();
        assert_eq!(delivered.len(), 2);
        for delivery in delivered {
            let gate = &delivery["integration"];
            assert_eq!(gate["passed"], true);
            assert_eq!(gate["tree"], delivery["tree"]);
            assert_eq!(gate["commit"], delivery["commit"]);
            assert!(Path::new(gate["report"].as_str().unwrap()).is_file());
            assert!(gate["checks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["check_id"] == "integrated" && row["passed"] == true));
        }
        assert_eq!(
            fs::read_to_string(project.join("integration.txt")).unwrap(),
            "integrated\n"
        );
        assert_eq!(ledger["issues"]["gate:integrated"]["status"], "resolved");
    }
    let contexts = (1..=state.calls)
        .map(|call| {
            let doc: Value = serde_json::from_slice(
                &fs::read(run.join(format!("turns/{call:06}/context.json"))).unwrap(),
            )
            .unwrap();
            doc
        })
        .collect::<Vec<_>>();
    let stages: Vec<_> = contexts
        .iter()
        .filter(|doc| !doc["task"]["id"].as_str().unwrap_or("").starts_with("PREP-"))
        .filter(|doc| doc["report_template"]["action"] != "submit_detail")
        .map(|doc| doc["stage"].as_str().unwrap())
        .collect();
    let mut expected = vec!["plan"];
    if model == "precheck-collision" {
        expected.extend(["plan", "plan"]);
    }
    if model == "design-detail-arbitration" {
        expected.extend(["coverage", "coverage", "coverage", "coverage", "recover", "plan", "coverage"]);
    } else if model == "design-review-revise" {
        expected.extend(["coverage", "coverage", "coverage", "coverage"]);
    } else {
        expected.extend(["coverage", "coverage"]);
    }
    expected.push("plan_assignments");
    if model == "requirement-dependency" {
        expected.push("plan_assignments");
    }
    expected.push("coverage");
    if model == "design-followup" {
        expected.push("coverage");
    }
    expected.push("execute");
    if model == "change-approved" {
        expected.extend([
            "arbitrate",
            "plan",
            "plan",
            "coverage",
            "coverage",
            "plan_assignments",
            "coverage",
            "execute",
        ]);
        let plans: Vec<_> = contexts
            .iter()
            .filter(|doc| doc["stage"] == "plan_assignments" && doc["report_template"]["action"] == "dispatch")
            .collect();
        assert_ne!(
            plans[0]["report_template"]["spec_version"],
            plans[1]["report_template"]["spec_version"]
        );
        let original = &plans[0]["workflow_contract"]["baseline_check"]["checks"];
        let updated = &plans[1]["workflow_contract"]["baseline_check"]["checks"];
        assert_ne!(original["A-1"]["stdout"], updated["A-1"]["stdout"]);
        assert_eq!(original["A-2"]["stdout"], updated["A-2"]["stdout"]);
    } else if model == "change-rejected" {
        expected.extend(["arbitrate", "execute"]);
        let resumed = contexts
            .iter()
            .find(|doc| {
                doc["stage"] == "execute"
                    && doc["workflow_contract"]["change"]["ruling"]["approved"] == false
            })
            .unwrap();
        assert_eq!(
            resumed["report_template"]["spec_version"],
            contexts[1]["report_template"]["spec_version"]
        );
    }
    expected.push("execute");
    if coverage {
        expected.push("execute");
    }
    expected.extend(["review", "rebuttal"]);
    expected.push(if model == "explicit-closure" {
        "execute"
    } else {
        "arbitrate"
    });
    if failed_recheck {
        expected.extend(["arbitrate", "execute"]);
    } else if model == "arbitration-check" {
        expected.extend(["arbitrate", "arbitrate"]);
    }
    expected.push("review");
    if integration {
        expected.extend(["execute", "review"]);
    }
    expected.extend(["execute", "review"]);
    assert_eq!(stages, expected);
}

#[test]
fn runs_baseline_checks_and_only_reviews_verified_candidates_then_routes_disputes() {
    run_workflow(None, false, "");
}

#[test]
fn accepts_long_design_and_resumes_coverage_after_preparation() {
    run_workflow(None, false, "design-followup");
}

#[test]
fn reviewer_requirement_dependency_blocks_incomplete_worker_plan_until_repaired() {
    run_workflow(None, false, "requirement-dependency");
}

#[test]
fn per_requirement_design_review_blocks_partial_acceptance_and_retains_unchanged_approval() {
    run_workflow(None, false, "design-review-revise");
}

#[test]
fn repeated_detail_rejection_arbitrates_only_that_requirement() {
    run_workflow(None, false, "design-detail-arbitration");
}

#[test]
fn sequential_design_review_resumes_after_an_already_routed_detail_report() {
    run_workflow(None, false, "design-review-resume");
}

#[test]
fn worker_design_rejects_cross_requirement_submission_then_resumes_from_saved_detail() {
    run_workflow(None, false, "worker-design-resume");
}

#[test]
fn checks_cannot_redirect_coordinator_logs_through_writable_scratch() {
    run_workflow(None, false, "log-boundary");
}

#[test]
fn readonly_fix_response_requires_implementation_reverification_and_explicit_closure() {
    run_workflow(None, false, "explicit-closure");
}

#[test]
fn referee_can_request_only_frozen_checks_and_receives_candidate_bound_results() {
    run_workflow(Some("bugfix"), false, "arbitration-check");
}

#[test]
fn failed_arbitration_check_requires_worker_and_objective_gate_before_review() {
    run_workflow(Some("bugfix"), false, "arbitration-check-fails");
}

#[test]
fn exhausted_code_attempts_use_referee_before_one_final_verified_retry() {
    run_workflow(None, false, "attempt-limit");
}

#[test]
fn design_freeze_recovers_saved_review_before_first_worker_dispatch() {
    run_workflow(None, false, "freeze-resume");
}

#[test]
fn historical_pending_design_freeze_keeps_its_recorded_assignment_numbers() {
    run_workflow(None, false, "freeze-legacy");
}

#[test]
fn reviewer_requirement_document_conflict_blocks_worker_until_recovered() {
    run_workflow(None, false, "requirements-resume");
}

#[test]
fn changed_design_or_tag_blocks_git_and_resumes_with_saved_review() {
    for model in ["delivery-freeze-file", "delivery-freeze-tag", "delivery-freeze-requirement"] {
        run_workflow(None, false, model);
    }
}

#[test]
fn approved_worker_change_refreezes_only_authorized_requirements_and_checks() {
    run_workflow(Some("feature"), false, "change-approved");
}

#[test]
fn rejected_worker_change_resumes_implementation_under_same_spec() {
    run_workflow(Some("feature"), false, "change-rejected");
}

#[test]
fn integration_regression_keeps_target_unchanged_until_repaired_candidate_passes() {
    run_workflow(Some("feature"), false, "integration-fails");
}

#[test]
fn publication_rechecks_missing_or_changed_integration_reports() {
    for model in ["integration-report-missing", "integration-report-changed"] {
        run_workflow(Some("feature"), false, model);
    }
}

#[test]
fn publication_rechecks_missing_objective_report_and_changed_objective_log() {
    for model in ["delivery-objective-report", "delivery-objective-log"] {
        run_workflow(None, false, model);
    }
}

#[test]
fn bugfix_freezes_reproduction_before_worker_diagnoses_and_plans() {
    run_workflow(Some("bugfix"), false, "");
}

#[test]
fn bugfix_does_not_invoke_worker_when_reproduction_already_passes() {
    run_workflow(Some("bugfix"), true, "");
}

#[test]
fn planning_repairs_red_precheck_collision_without_implementing_or_dropping_the_precheck() {
    run_workflow(Some("feature"), false, "precheck-collision");
}

#[test]
fn feature_uses_frozen_reviewer_test_without_preconfigured_commands() {
    run_workflow(Some("feature"), false, "");
}

#[test]
fn refactor_checks_green_baseline_and_protects_existing_test_files() {
    run_workflow(Some("refactor"), false, "");
}

#[test]
fn refactor_stops_when_baseline_metric_cannot_be_measured() {
    run_workflow(Some("refactor"), true, "");
}

#[test]
fn bugfix_requires_a_failing_baseline_threshold_and_all_candidate_repetitions_to_pass() {
    run_workflow(Some("bugfix"), false, "flaky-fixture");
}

#[test]
fn feature_requires_reported_and_covered_changed_lines_before_reviewer() {
    run_workflow(Some("feature"), false, "coverage-fixture");
}

#[test]
fn candidate_printed_lcov_cannot_replace_controller_collected_coverage() {
    run_workflow(Some("feature"), false, "coverage-forged");
}

#[test]
#[ignore = "requires LLVM 13 compiler and profile runtime; run explicitly on the native acceptance host"]
fn native_llvm_profiles_produce_candidate_bound_incremental_coverage() {
    run_workflow(Some("feature"), false, "coverage-native");
}
