use auto_monitor_core::{
    development_sequence as sequence,
    run_checkpoint::{RunBinding, RunBudget, RunCheckpoint, RunPhase},
};
use serde_json::{json, Value};
#[path = "support/development.rs"]
#[allow(dead_code)]
mod development;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const SKELETON: &str = "pub fn value() -> u8 { todo!() }\n";
const COMMENT: &str =
    "输入无参数；输出整数；前置配置有效；后置返回99；异常上抛；满足main:1和req:1:1";
struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn root() -> Fixture {
    let path = std::env::temp_dir().join(format!(
        "development-stages-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&path).unwrap();
    let path = path.canonicalize().unwrap();
    fs::write(path.join("app.rs"), SKELETON).unwrap();
    Fixture(path)
}
fn stages() -> Vec<Value> {
    let names = [
        "design_document",
        "scaffold",
        "pseudocode",
        "function_contracts",
        "implementation",
        "verification",
    ];
    names.iter().enumerate().map(|(i,stage)|{
        let prep=i<4;
        let file=if prep {format!("docs/development/{stage}.json")} else {"app.rs".into()};
        let mut task=json!({"id":format!("STEP{i}"),"module_id":"main","file":file,"symbol":if prep {*stage} else {"value"},
            "objective":format!("独立完成并审核{stage}"),"inputs":"原始需求","outputs":"阶段产物", "boundaries":["只修改当前阶段范围"],
            "verification":["检查实际产物、函数和需求映射"],"depends_on":if i==0 {json!([])} else if i<4 {json!([format!("STEP{}",i-1)])} else {json!(["STEP3"])},
            "delivery_scope":"function","criterion_ids":["main:1","req:1:1"],"check_ids":["syntax"],"test_files":[],
            "edit_files":if i==1||i==3 {json!(["app.rs"])} else {json!([])},"development_stage":stage,"development_artifact":if prep {file} else {String::new()}});
        if i==5 {task["kind"]=json!("verification");task["delivery_scope"]=json!("requirement");task["depends_on"]=json!(["STEP3","STEP4"]);}
        task
    }).collect()
}
fn document(stage: &str) -> Value {
    let functions = if stage == "design_document" {
        json!([])
    } else {
        json!([{"id":"value","file":"app.rs","symbol":"value","signature":"pub fn value() -> u8",
        "criterion_ids":["main:1","req:1:1"],"steps":if stage=="scaffold"{json!([])}else{json!(["检查配置","合法返回99","错误上抛"])},"comment":if stage=="function_contracts"{COMMENT}else{""}}])
    };
    json!({"version":1,"stage":stage,"criterion_ids":["main:1","req:1:1"],"content":"目标、边界、架构、接口、数据流、兼容性和恢复均已说明","functions":functions})
}
fn state(root: &Path) -> RunCheckpoint {
    RunCheckpoint {
        binding: RunBinding {
            run_id: "run".into(),
            candidate_id: "candidate".into(),
            input_revision: "v1".into(),
        },
        phase: RunPhase::Execute,
        tasks: stages()
            .into_iter()
            .map(|row| serde_json::from_value(row).unwrap())
            .collect(),
        accepted: vec![],
        budget: RunBudget {
            authorized: Default::default(),
            used: Default::default(),
        },
        receipts: BTreeMap::from([
            (sequence::REQUIRED.into(), json!(true)),
            (sequence::ROOT.into(), json!(root)),
        ]),
    }
}
fn write(root: &Path, index: usize) -> String {
    let stage = sequence::PREPARATION[index];
    let name = format!("docs/development/{stage}.json");
    fs::create_dir_all(root.join("docs/development")).unwrap();
    fs::write(root.join(&name), document(stage).to_string()).unwrap();
    name
}
fn review(state: &RunCheckpoint) -> Value {
    json!({"action":"accept","task_id":state.next_pending().unwrap().id,"candidate_id":state.binding.candidate_id,"input_revision":state.binding.input_revision})
}
fn approve(root: &Path, state: &mut RunCheckpoint, index: usize) {
    sequence::prepare(root, state).unwrap();
    let name = write(root, index);
    let mut changed = vec![name];
    if index == 3 {
        fs::write(
            root.join("app.rs"),
            format!("// AM-CONTRACT value: {COMMENT}\n{SKELETON}"),
        )
        .unwrap();
        changed.push("app.rs".into());
    }
    let report = review(state);
    sequence::accept(root, state, &changed, &report).unwrap();
    state
        .accepted
        .push(state.next_pending().unwrap().id.clone());
}
#[test]
fn all_stages_require_independent_review_before_implementation() {
    let root = root();
    let mut state = state(&root.0);
    sequence::validate_plan(&state, &stages()).unwrap();
    for i in 0..4 {
        approve(&root.0, &mut state, i);
        let remaining: Vec<_> = state
            .tasks
            .iter()
            .filter(|t| !state.accepted.contains(&t.id))
            .cloned()
            .collect();
        sequence::validate_plan(&state, &sequence::values(&remaining)).unwrap();
    }
    sequence::prepare(&root.0, &mut state).unwrap();
    assert!(sequence::submission(&root.0, &state, &["app.rs".into()])
        .unwrap()
        .is_none());
}
#[test]
fn missing_reordered_unbound_and_incomplete_plans_are_rejected() {
    let root = root();
    let state = state(&root.0);
    for case in 0..8 {
        let mut plan = stages();
        match case {
            0 => {
                plan.remove(0);
            }
            1 => plan.reverse(),
            2 => plan[2]["depends_on"] = json!([]),
            3 => {
                plan[1]["file"] = plan[0]["file"].clone();
                plan[1]["development_artifact"] = plan[0]["file"].clone();
            }
            4 => {
                plan.pop();
            }
            5 => {
                plan[0].as_object_mut().unwrap().remove("development_stage");
            }
            6 => {
                plan.remove(4);
            }
            _ => plan[0]["criterion_ids"] = json!(["main:1"]),
        }
        let error = sequence::validate_plan(&state, &plan).expect_err(&format!("case {case}"));
        if case == 7 {
            assert!(error.contains("准备派单 STEP0 的 criterion_ids 应为 [main:1、req:1:1]，实际为 [main:1]"), "{error}");
        }
    }
}
#[test]
fn unaccepted_or_wrong_version_predecessors_cannot_start_later_stage() {
    let root = root();
    let mut state = state(&root.0);
    state.accepted.push("STEP0".into());
    assert!(sequence::prepare(&root.0, &mut state).is_err());
    state.accepted.clear();
    approve(&root.0, &mut state, 0);
    state.binding.input_revision = "v2".into();
    assert!(sequence::prepare(&root.0, &mut state).is_err());
}

#[test]
fn changed_frozen_spec_cannot_reuse_same_input_revision_approvals() {
    let root = root();
    let mut state = state(&root.0);
    approve(&root.0, &mut state, 0);
    state.receipts.insert(
        "/contract/spec".into(),
        json!({"version":"revised-frozen-spec"}),
    );
    assert!(sequence::prepare(&root.0, &mut state)
        .unwrap_err()
        .contains("前置阶段"));
}
#[test]
fn artifact_tampering_and_foreign_function_inventory_are_rejected() {
    let root = root();
    let mut state = state(&root.0);
    approve(&root.0, &mut state, 0);
    approve(&root.0, &mut state, 1);
    sequence::prepare(&root.0, &mut state).unwrap();
    let name = write(&root.0, 2);
    let mut value = document("pseudocode");
    value["functions"][0]["id"] = json!("foreign");
    fs::write(root.0.join(&name), value.to_string()).unwrap();
    assert!(sequence::submission(&root.0, &state, &[name])
        .unwrap_err()
        .contains("静默"));
    fs::write(
        root.0.join("docs/development/design_document.json"),
        "tampered",
    )
    .unwrap();
    assert!(sequence::prepare(&root.0, &mut state)
        .unwrap_err()
        .contains("产物发生变化"));
}
#[test]
fn contracts_require_real_comments_and_cannot_change_executable_text() {
    let root = root();
    let mut state = state(&root.0);
    for i in 0..3 {
        approve(&root.0, &mut state, i);
    }
    sequence::prepare(&root.0, &mut state).unwrap();
    let name = write(&root.0, 3);
    assert!(
        sequence::submission(&root.0, &state, std::slice::from_ref(&name))
            .unwrap_err()
            .contains("契约注释")
    );
    fs::write(
        root.0.join("app.rs"),
        format!("// AM-CONTRACT value: {COMMENT}\npub fn value() -> u8 {{ 99 }}\n"),
    )
    .unwrap();
    assert!(
        sequence::submission(&root.0, &state, &[name.clone(), "app.rs".into()])
            .unwrap_err()
            .contains("不能提前实施")
    );
    fs::write(
        root.0.join("app.rs"),
        format!("// AM-CONTRACT value: {COMMENT}\n{SKELETON}"),
    )
    .unwrap();
    sequence::submission(&root.0, &state, &[name.clone(), "app.rs".into()]).unwrap();
    let mut doc = document("function_contracts");
    doc["functions"][0]["steps"] = json!(["改写步骤"]);
    fs::write(root.0.join(&name), doc.to_string()).unwrap();
    assert!(sequence::submission(&root.0, &state, &[name])
        .unwrap_err()
        .contains("不得改写"));
}
#[test]
fn draft_must_be_exact_and_preparation_cannot_modify_business_files() {
    let root = root();
    let mut state = state(&root.0);
    sequence::prepare(&root.0, &mut state).unwrap();
    let name = write(&root.0, 0);
    assert!(
        sequence::submission(&root.0, &state, &[name.clone(), "app.rs".into()])
            .unwrap_err()
            .contains("不允许")
    );
    let mut doc = document("design_document");
    doc["unknown"] = json!("invalid");
    fs::write(root.0.join(&name), doc.to_string()).unwrap();
    assert!(sequence::submission(&root.0, &state, &[name]).is_err());
}
#[test]
fn invalid_function_steps_unknown_requirements_and_duplicate_ids_are_rejected() {
    let root = root();
    let mut state = state(&root.0);
    approve(&root.0, &mut state, 0);
    approve(&root.0, &mut state, 1);
    sequence::prepare(&root.0, &mut state).unwrap();
    let name = write(&root.0, 2);
    for case in 0..6 {
        let mut doc = document("pseudocode");
        match case {
            0 => doc["functions"][0]["steps"] = json!([]),
            1 => doc["functions"][0]["criterion_ids"] = json!(["unknown"]),
            2 => {
                let row = doc["functions"][0].clone();
                doc["functions"].as_array_mut().unwrap().push(row);
            }
            3 => doc["criterion_ids"] = json!(["unknown"]),
            4 => doc["functions"][0]["comment"] = json!("premature"),
            _ => doc["functions"] = json!([]),
        }
        fs::write(root.0.join(&name), doc.to_string()).unwrap();
        assert!(
            sequence::submission(&root.0, &state, std::slice::from_ref(&name)).is_err(),
            "{case}"
        );
    }
}
#[test]
fn implementation_cannot_add_unreviewed_function_or_remove_contract_comment() {
    let root = root();
    let mut state = state(&root.0);
    for i in 0..4 {
        approve(&root.0, &mut state, i);
    }
    state.tasks[4]
        .contract
        .insert("symbol".into(), json!("unreviewed"));
    assert!(sequence::prepare(&root.0, &mut state)
        .unwrap_err()
        .contains("不在已审核"));
    state.tasks[4]
        .contract
        .insert("symbol".into(), json!("value"));
    sequence::prepare(&root.0, &mut state).unwrap();
    fs::write(root.0.join("app.rs"), SKELETON).unwrap();
    assert!(sequence::submission(&root.0, &state, &[])
        .unwrap_err()
        .contains("契约注释"));
}
#[test]
fn only_current_acceptance_can_approve_and_repeat_is_idempotent() {
    let root = root();
    let mut state = state(&root.0);
    sequence::prepare(&root.0, &mut state).unwrap();
    let name = write(&root.0, 0);
    let report = review(&state);
    for (field, value) in [
        ("action", "submit"),
        ("task_id", "foreign"),
        ("input_revision", "old"),
        ("candidate_id", ""),
    ] {
        let mut bad = report.clone();
        bad[field] = json!(value);
        assert!(sequence::accept(&root.0, &mut state, std::slice::from_ref(&name), &bad).is_err());
    }
    sequence::accept(&root.0, &mut state, std::slice::from_ref(&name), &report).unwrap();
    let saved = state.receipts.clone();
    sequence::accept(&root.0, &mut state, &[name], &report).unwrap();
    assert_eq!(state.receipts, saved);
}

#[test]
fn corrected_review_reuses_the_same_artifact_and_candidate_without_replacing_original_approval() {
    let fixture = root();
    let mut state = state(&fixture.0);
    sequence::prepare(&fixture.0, &mut state).unwrap();
    let name = write(&fixture.0, 0);
    let mut original = review(&state);
    original["summary"] = json!("原始接收结论");
    original["issue_closures"] = json!([{"id":"gate:git-diff-check"}]);
    sequence::accept(&fixture.0, &mut state, std::slice::from_ref(&name), &original).unwrap();
    let saved = state.clone();
    let mut corrected = original.clone();
    corrected["summary"] = json!("移除重复关闭记录，产物与候选不变");
    corrected["issue_closures"] = json!([]);
    sequence::accept(&fixture.0, &mut state, std::slice::from_ref(&name), &corrected).unwrap();
    assert_eq!(state, saved, "旧批准及原报告须保留");
    corrected["candidate_id"] = json!("another-candidate");
    assert!(sequence::accept(&fixture.0, &mut state, std::slice::from_ref(&name), &corrected).is_err());
    assert_eq!(state, saved);
    corrected["candidate_id"] = original["candidate_id"].clone();
    let mut artifact = document("design_document");
    artifact["content"] = json!("不同产物不得借用旧批准");
    fs::write(fixture.0.join(&name),artifact.to_string()).unwrap();
    assert!(sequence::accept(&fixture.0, &mut state, &[name], &corrected).is_err());
    assert_eq!(state, saved);
}

#[test]
fn common_acceptance_requires_the_current_stage_review_and_an_intact_artifact() {
    let root = root();
    let mut state = state(&root.0);
    sequence::prepare(&root.0, &mut state).unwrap();
    let name = write(&root.0, 0);
    assert!(sequence::require_acceptance(&state)
        .unwrap_err()
        .contains("Reviewer 批准"));
    let report = review(&state);
    sequence::accept(&root.0, &mut state, std::slice::from_ref(&name), &report).unwrap();
    sequence::require_acceptance(&state).unwrap();
    fs::write(root.0.join(name), "{}").unwrap();
    assert!(sequence::require_acceptance(&state).is_err());
}
#[test]
fn path_escape_symlink_and_large_artifact_cannot_enter_review() {
    let root = root();
    let mut state = state(&root.0);
    for name in [
        "../x.json",
        "/tmp/x.json",
        "a/../x.json",
        ".git/x.json",
        "a\\b.json",
    ] {
        let mut task = stages()[0].clone();
        task["file"] = json!(name);
        task["development_artifact"] = json!(name);
        assert!(sequence::fields(&task).is_err());
    }
    sequence::prepare(&root.0, &mut state).unwrap();
    let name = write(&root.0, 0);
    fs::write(root.0.join(&name), vec![b' '; 2 * 1024 * 1024 + 1]).unwrap();
    assert!(sequence::submission(&root.0, &state, &[name]).is_err());
}
#[test]
fn noncode_checkpoints_do_not_inherit_code_preparation_requirements() {
    let root = root();
    let mut state = state(&root.0);
    state.receipts.remove(sequence::REQUIRED);
    sequence::prepare(&root.0, &mut state).unwrap();
    assert!(sequence::submission(&root.0, &state, &[])
        .unwrap()
        .is_none());
    sequence::accept(&root.0, &mut state, &[], &json!({})).unwrap();
}

#[test]
#[ignore = "helper child; invoked by native lifecycle test"]
fn stage_role_child() {
    let args: Vec<_> = std::env::args().collect();
    let split = args.iter().position(|arg| arg == "--").unwrap();
    let context: Value = serde_json::from_slice(&fs::read(&args[split + 1]).unwrap()).unwrap();
    let output = &args[split + 2];
    let mut report = context["report_template"].clone();
    let root = Path::new(context["workspace"].as_str().unwrap());
    if development::worker_detail(&context, &mut report) {
        fs::write(output, report.to_string()).unwrap();
        return;
    }
    let frozen = context["development_kind"] == "feature";
    let model = context["agent"]["model"].as_str().unwrap();
    let rework = model == "invalid-artifact-first";
    let always_invalid = model == "always-invalid-artifact";
    match context["stage"].as_str().unwrap() {
        "plan" => {
            report["spec"] = json!(["main:1","req:1:1"].iter().enumerate().map(|(i,id)| {
                let mut row = json!({
                    "id":format!("R{}",i+1),"criterion_id":id,"requirement":"函数返回99","acceptance":"执行value得到99",
                    "check_ids":["syntax"],"precheck_ids":["syntax"],"acceptance_paths":["README.md"]
                });
                if frozen {
                    row["check_ids"] = json!(["syntax", "business"]);
                    row["red_checks"] = json!([{"check_id":"business","failure_marker":"EXPECTED_BASELINE_FAILURE"}]);
                }
                row
            }).collect::<Vec<_>>());
        }
        "plan_assignments" => {
            let mut plan = if model == "multiple-repositories" { repository_stages() } else { stages() };
            for task in plan.iter_mut().filter(|task| task["development_stage"] == "implementation") {
                task["requirement_number"] = json!("T-1");
                task["criterion_ids"] = json!(["main:1"]);
            }
            if frozen {
                for row in plan.iter_mut().skip(4) {
                    row["check_ids"] = json!(["syntax", "business"]);
                }
            }
            if model == "invalid-plan" {
                let first = plan[0].as_object_mut().unwrap();
                first.remove("development_stage");
                first.remove("development_artifact");
            }
            if model == "unauthorized-source-first" {
                plan[0]["edit_files"] = json!(["app.rs"]);
            }
            if model == "coverage-revise-once" && !context["feedback"].is_null() {
                plan[0]["verification"] = json!(["核对接口说明、阶段产物、函数清单及逐条需求映射"]);
            }
            report["plan"] = json!(plan);
            report["design"] =
                json!("先独立评审文档、骨架、伪代码和函数契约，全部通过后实现并验证返回99");
            report["action"] = json!("dispatch");
        }
        "coverage" | "review" => {
            if context["stage"] == "review" && context["agent"]["model"] == "review-preflight"
                && context["task"]["development_stage"] == "scaffold" {
                if context["repair_only"] == true {
                    assert!(!context["development_sequence"]["approvals"].as_array().unwrap().iter()
                        .any(|row|row["stage"]=="scaffold"), "无效审查报告不能留下准备批准");
                    report["summary"]=json!("修正报告后接收同一骨架");
                } else {
                    report["issue_closures"]=json!([{"id":"gate:unknown","evidence":"不存在的关闭请求","candidate_tree":context["submitted_tree"]}]);
                }
            }
            if context["stage"] == "coverage"
                && context["agent"]["model"] == "coverage-revise-once"
                && context["feedback"].is_null()
                && report["design_reviews"].get("T-2").is_some()
            {
                report["action"] = json!("revise");
                report["requests"] = json!(["补充阶段接口说明并保留四个准备阶段及其编号"]);
            }
        }
        "execute" => {
            let stage = context["task"]["development_stage"].as_str().unwrap();
            if sequence::PREPARATION.contains(&stage) {
                let source = std::process::Command::new("git")
                    .arg("-C")
                    .arg(root)
                    .args(["show", "main:app.rs"])
                    .output()
                    .unwrap();
                assert!(!source.status.success(), "未完成实现前不得向原分支发布骨架");
            }
            if context["read_only"] != true {
                if let Some(index) = sequence::PREPARATION.iter().position(|name| *name == stage) {
                    write(root, index);
                    if stage == "design_document"
                        && context["agent"]["model"] == "unauthorized-source-first"
                        && context["report_error"] == ""
                    {
                        fs::write(root.join("app.rs"), SKELETON).unwrap();
                    }
                    if stage == "design_document"
                        && (always_invalid || rework && context["report_error"] == "")
                    {
                        fs::write(root.join("docs/development/design_document.json"), "{}")
                            .unwrap();
                    }
                    if rework
                        && context["report_error"]
                            .as_str()
                            .unwrap_or("")
                            .contains("development-rework:")
                    {
                        assert_eq!(
                            context["repair_only"], false,
                            "产物返工必须保持可写实施权限"
                        );
                    }
                }
                if stage == "scaffold" {
                    fs::write(root.join("app.rs"), SKELETON).unwrap();
                }
                if stage == "function_contracts" {
                    fs::write(
                        root.join("app.rs"),
                        format!("// AM-CONTRACT value: {COMMENT}\n{SKELETON}"),
                    )
                    .unwrap();
                }
                if stage == "implementation" {
                    fs::write(
                        root.join("app.rs"),
                        format!("// AM-CONTRACT value: {COMMENT}\npub fn value() -> u8 {{ 99 }}\n"),
                    )
                    .unwrap();
                }
            }
            let output_root = Path::new(context["execution_root"].as_str().unwrap());
            fs::create_dir_all(output_root).unwrap();
            let mut results = vec![];
            for id in context["task"]["check_ids"].as_array().unwrap() {
                let command = context["checks"][id.as_str().unwrap()].as_str().unwrap();
                #[cfg(unix)]
                let result = std::process::Command::new("sh")
                    .current_dir(root)
                    .args(["-c", command])
                    .output()
                    .unwrap();
                #[cfg(windows)]
                let result = {
                    let script = if command == "true" {
                        "exit 0"
                    } else {
                        "if ((Test-Path app.rs) -and ((Get-Content -Raw app.rs).Contains('{ 99 }'))) { exit 0 }; Write-Output EXPECTED_BASELINE_FAILURE; exit 1"
                    };
                    std::process::Command::new("powershell.exe")
                        .current_dir(root)
                        .args(["-NoProfile", "-NonInteractive", "-Command", script])
                        .output()
                        .unwrap()
                };
                assert!(result.status.success(), "{stage}: {command}");
                let stdout = output_root.join(format!("{}.stdout", id.as_str().unwrap()));
                let stderr = stdout.with_extension("stderr");
                fs::write(&stdout, result.stdout).unwrap();
                fs::write(&stderr, result.stderr).unwrap();
                results.push(json!({"check_id":id,"command":command,"status":"passed","exit_code":0,"stdout":stdout,"stderr":stderr,"artifacts":[stdout,stderr]}));
            }
            report["execution_results"] = json!(results);
            report["claims"]=json!(context["workflow_contract"]["requirements"].as_array().unwrap().iter()
                .map(|row|json!({"ref_requirement":row["id"],"implementation":"当前阶段产物已按本派单完成并核对","verification":"已执行当前阶段所声明的独立客观检查"})).collect::<Vec<_>>());
            report["action"] = json!("submit");
        }
        _ => panic!(
            "unexpected stage: {} {}",
            context["stage"], context["report_error"]
        ),
    }
    development::design_details(&context, &mut report);
    development::review_design(&mut report);
    fs::write(output, report.to_string()).unwrap();
}

#[test]
fn native_roles_enforce_four_reviews_before_code_and_complete_real_git_delivery() {
    lifecycle(false, "");
}

#[test]
fn frozen_feature_defers_business_checks_until_implementation_and_keeps_scaffold_off_source_branch()
{
    lifecycle(true, "");
}

#[test]
fn rejected_review_does_not_persist_preparation_approval_and_corrected_review_resumes() {
    lifecycle(true, "review-preflight");
}

#[test]
fn rejected_native_artifact_returns_to_writable_worker_without_report_only_loop() {
    lifecycle(false, "invalid-artifact-first");
}

#[test]
fn legacy_code_checkpoint_requires_operator_replan_without_spending_worker_calls() {
    lifecycle(false, "legacy");
}

#[test]
fn three_invalid_native_artifacts_stop_without_reviewing_or_starting_scaffold() {
    lifecycle(false, "always-invalid-artifact");
}

#[test]
fn native_plan_without_preparation_metadata_never_starts_worker() {
    lifecycle(false, "invalid-plan");
}

#[test]
fn coverage_rejection_does_not_activate_a_preparation_plan_until_reviewer_acceptance() {
    lifecycle(false, "coverage-revise-once");
}

#[test]
fn preparation_rework_retains_the_original_scope_baseline() {
    lifecycle(false, "unauthorized-source-first");
}

fn lifecycle(frozen: bool, mode: &str) {
    use auto_monitor_core::{agent_workflow, console_session::Session};
    use std::process::Command;
    let root = root();
    let project = root.0.join("project");
    fs::create_dir(&project).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.name", "测试"]);
    git(&["config", "user.email", "test@local"]);
    fs::write(project.join("README.md"), "initial").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "准备测试仓库"]);
    let role = json!({"program":std::env::current_exe().unwrap(),"provider":"adapter","model":mode,"args":["--ignored","--exact","stage_role_child","--nocapture","--quiet","--","{context}","{report}"]});
    let session = Session::open(&root.0.join("data"), &[], vec![]).unwrap();
    let mut input = json!({"name":"强制阶段完整闭环","agent":{"requirement":"按阶段实现value返回99","cwd":project,"worker":role,"reviewer":role,"max_agent_calls":30,"auto_merge":false,"checks":{"syntax":"true"}}});
    if frozen {
        input["agent"]["development_kind"] = json!("feature");
        input["agent"]["checks"]["business"]=json!("if test -f app.rs && grep -q '{ 99 }' app.rs; then exit 0; else echo EXPECTED_BASELINE_FAILURE; exit 1; fi");
    }
    if mode == "legacy" {
        input["agent"]["max_agent_calls"] = json!(7);
    }
    let task = session
        .create_task(serde_json::from_value(input).unwrap())
        .unwrap();
    let id = task["id"].as_str().unwrap();
    session.start_task(id, |_| {}).unwrap().join().unwrap();
    let run = root.0.join("data/native-runs").join(id);
    if mode == "legacy" {
        let saved = agent_workflow::read(&run).unwrap();
        let mut checkpoint = auto_monitor_core::run_checkpoint::open_run(
            &saved.checkpoint_directory,
            &saved.binding,
        )
        .unwrap();
        checkpoint.tasks[0].contract.remove("development_stage");
        checkpoint.tasks[0].contract.remove("development_artifact");
        auto_monitor_core::run_checkpoint::save_run(&saved.checkpoint_directory, &checkpoint)
            .unwrap();
        session
            .task_operation(id, "budget", json!({"max_agent_calls":30}))
            .unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        let blocked = agent_workflow::read(&run).unwrap();
        assert_eq!(blocked.calls, 7);
        assert!(blocked.last_error.contains("重新规划"));
        let progress = agent_workflow::progress(&run).unwrap();
        assert!(
            progress["recovery_replan_revision"].is_string(),
            "{progress}"
        );
        session.task_operation(id,"replan-recovery",json!({"revision":progress["recovery_replan_revision"],"request":"为旧派单补齐强制开发阶段，保留候选后重新规划"})).unwrap();
        session.start_task(id, |_| {}).unwrap().join().unwrap();
    }
    let state = agent_workflow::read(&run).unwrap();
    if mode == "invalid-plan" {
        let checkpoint = auto_monitor_core::run_checkpoint::open_run(
            &state.checkpoint_directory,
            &state.binding,
        )
        .unwrap();
        assert_eq!(state.calls, 8);
        assert!(checkpoint.accepted.is_empty());
        assert!(!project.join("app.rs").exists());
        assert!(state.last_error.contains("development_stage"));
        return;
    }
    if mode == "always-invalid-artifact" || mode == "unauthorized-source-first" {
        let checkpoint = auto_monitor_core::run_checkpoint::open_run(
            &state.checkpoint_directory,
            &state.binding,
        )
        .unwrap();
        assert_eq!(state.calls, 10);
        assert!(checkpoint.accepted.is_empty());
        assert_eq!(checkpoint.receipts["/development/rework/STEP0"], 3);
        session.start_task(id, |_| {}).unwrap().join().unwrap();
        assert_eq!(agent_workflow::read(&run).unwrap().calls, 10);
        return;
    }
    if session.list_tasks()[0]["status"] != "Succeeded" {
        for entry in fs::read_dir(run.join("turns")).unwrap().flatten() {
            for name in ["stderr.log", "report.json", "context.json"] {
                if let Ok(text) = fs::read_to_string(entry.path().join(name)) {
                    eprintln!("{} {name}: {text}", entry.path().display());
                }
            }
        }
    }
    assert_eq!(
        session.list_tasks()[0]["status"],
        "Succeeded",
        "{}",
        state.last_error
    );
    let saved =
        auto_monitor_core::run_checkpoint::open_run(&state.checkpoint_directory, &state.binding)
            .unwrap();
    assert_eq!(saved.accepted.len(), 6);
    assert_eq!(
        state.calls,
        if mode == "legacy" {
            22
        } else if mode == "coverage-revise-once" {
            21
        } else if mode == "review-preflight" || mode == "invalid-artifact-first" {
            20
        } else {
            19
        }
    );
    if mode == "invalid-artifact-first" {
        assert_eq!(saved.receipts["/development/rework/STEP0"], 1);
    }
    let object = std::process::Command::new("git")
        .arg("-C")
        .arg(&project)
        .args(["show", &format!("{}:app.rs", state.task_branch)])
        .output()
        .unwrap();
    assert!(
        object.status.success(),
        "{}",
        String::from_utf8_lossy(&object.stderr)
    );
    assert!(String::from_utf8(object.stdout).unwrap().contains("{ 99 }"));
}

#[test]
fn invalid_stage_metadata_approval_ledger_and_incomplete_plan_are_rejected() {
    let root = root();
    let mut state = state(&root.0);
    for (key, value) in [
        ("development_stage", json!("unknown")),
        ("development_artifact", Value::Null),
        ("delivery_scope", json!("module")),
        ("kind", json!("verification")),
        ("file", json!("wrong.json")),
        ("test_files", json!(["test.rs"])),
    ] {
        let mut task = stages()[0].clone();
        task[key] = value;
        assert!(sequence::fields(&task).is_err(), "{key}");
    }
    let mut implementation = stages()[4].clone();
    implementation["development_artifact"] = json!("extra.json");
    assert!(sequence::fields(&implementation).is_err());
    let mut missing_dependency = stages();
    missing_dependency[4]["depends_on"] = json!([]);
    assert!(sequence::validate_plan(&state, &missing_dependency).is_err());
    assert!(sequence::validate_plan(&state, &stages()[..2]).is_err());
    approve(&root.0, &mut state, 0);
    state.accepted.clear();
    assert!(sequence::validate_plan(&state, &stages()[1..]).is_err());
    state.tasks.remove(0);
    state.tasks[0].depends_on.clear();
    assert!(sequence::prepare(&root.0, &mut state)
        .unwrap_err()
        .contains("登记接收"));
    state.receipts.get_mut("/development/approvals").unwrap()[0]["stage"] = json!("scaffold");
    assert!(sequence::validate_plan(&state, &stages()[1..]).is_err());
}

#[test]
fn stage_field_errors_name_the_assignment_and_exact_contract_field() {
    let original = stages()[0].clone();
    for (field, value, expected) in [
        ("development_artifact", Value::Null, "字符串"),
        ("development_artifact", json!("design.md"), ".json"),
        ("file", json!("wrong.json"), "docs/development/design_document.json"),
        ("delivery_scope", json!("module"), "function"),
        ("test_files", json!(["tests/app.rs"]), "[]"),
    ] {
        let mut task = original.clone();
        task[field] = value;
        if field == "development_artifact" && task[field].is_string() { task["file"] = task[field].clone(); }
        let error = sequence::fields(&task).unwrap_err();
        for part in ["STEP0", field, expected, "实际为"] { assert!(error.contains(part), "{error}"); }
    }
    let fixture = root();
    let checkpoint = state(&fixture.0);
    let mut plan = stages();
    plan[5]["depends_on"] = json!(["STEP4"]);
    let error = sequence::validate_plan(&checkpoint, &plan).unwrap_err();
    for part in ["STEP5", "depends_on", "STEP3", "STEP4", "实际为"] { assert!(error.contains(part), "{error}"); }
    let instructions: Value = serde_json::from_str(sequence::CONTRACT).unwrap();
    let text = instructions["instructions"].as_str().unwrap();
    for part in ["delivery_scope=\"function\"", "development_artifact=\"\"", "test_files=[]", "直接列入", "content必须是1–16000字符的字符串", "module_ids=[]"] {
        assert!(text.contains(part), "missing shared instruction: {part}");
    }
}

#[test]
fn malformed_function_inventory_missing_real_scaffold_and_stale_baseline_are_rejected() {
    let root = root();
    let mut state = state(&root.0);
    approve(&root.0, &mut state, 0);
    sequence::prepare(&root.0, &mut state).unwrap();
    let name = write(&root.0, 1);
    fs::write(root.0.join("app.rs"), "wrong function").unwrap();
    assert!(
        sequence::submission(&root.0, &state, std::slice::from_ref(&name))
            .unwrap_err()
            .contains("函数签名")
    );
    fs::write(root.0.join("app.rs"), SKELETON).unwrap();
    for case in 0..4 {
        let mut doc = document("scaffold");
        match case {
            0 => {
                doc["functions"][0]
                    .as_object_mut()
                    .unwrap()
                    .remove("comment");
            }
            1 => doc["functions"][0]["steps"] = Value::Null,
            2 => doc["functions"][0]["criterion_ids"] = json!(["main:1"]),
            _ => doc["functions"][0]["steps"] = json!(["提前写伪代码"]),
        }
        fs::write(root.0.join(&name), doc.to_string()).unwrap();
        assert!(sequence::submission(&root.0, &state, std::slice::from_ref(&name)).is_err());
    }
    write(&root.0, 1);
    state.receipts.get_mut("/development/baseline").unwrap()["task_id"] = json!("foreign");
    assert!(sequence::submission(&root.0, &state, &[name])
        .unwrap_err()
        .contains("轮前基线"));
}

#[test]
fn an_already_approved_stage_cannot_be_accepted_for_another_candidate() {
    let root = root();
    let mut state = state(&root.0);
    sequence::prepare(&root.0, &mut state).unwrap();
    sequence::prepare(&root.0, &mut state).unwrap();
    let name = write(&root.0, 0);
    let mut report = review(&state);
    sequence::accept(&root.0, &mut state, std::slice::from_ref(&name), &report).unwrap();
    report["candidate_id"] = json!("different");
    assert!(sequence::accept(&root.0, &mut state, &[name], &report)
        .unwrap_err()
        .contains("不同任务、产物或候选"));
}

#[test]
fn python_source_contracts_and_grouped_implementation_keep_the_same_function_inventory() {
    let root = root();
    let mut state = state(&root.0);
    fs::write(
        root.0.join("app.py"),
        "def value():\n    raise NotImplementedError\n",
    )
    .unwrap();
    for index in 0..4 {
        sequence::prepare(&root.0, &mut state).unwrap();
        let stage = sequence::PREPARATION[index];
        let mut doc = document(stage);
        if index > 0 {
            doc["functions"][0]["file"] = json!("app.py");
            doc["functions"][0]["signature"] = json!("def value():");
        }
        let name = write(&root.0, index);
        fs::write(root.0.join(&name), doc.to_string()).unwrap();
        if index == 3 {
            fs::write(
                root.0.join("app.py"),
                format!(
                    "# AM-CONTRACT value: {COMMENT}\ndef value():\n    raise NotImplementedError\n"
                ),
            )
            .unwrap();
        }
        let report = review(&state);
        sequence::accept(&root.0, &mut state, &[name], &report).unwrap();
        state.accepted.push(format!("STEP{index}"));
    }
    state.tasks[4].contract.insert(
        "targets".into(),
        json!([{"file":"app.py","symbol":"value"}]),
    );
    sequence::prepare(&root.0, &mut state).unwrap();
    sequence::prepare(&root.0, &mut state).unwrap();
    assert!(sequence::submission(&root.0, &state, &[])
        .unwrap()
        .is_none());
}

#[test]
fn final_readonly_must_follow_the_last_implementation() {
    let root=root(); let state=state(&root.0); let mut plan=stages();
    plan[5]["delivery_scope"]=json!("module"); let mut late=plan[4].clone();
    late["id"]=json!("LATE"); late["delivery_scope"]=json!("requirement");late["depends_on"]=json!(["STEP3","STEP5"]);plan.push(late);
    assert!(sequence::validate_plan(&state,&plan).unwrap_err().contains("最后一项"));
}

#[test]
fn old_acceptance_cannot_replace_version_bound_implementation() {
    let root=root();let mut state=state(&root.0);
    for i in 0..4 {approve(&root.0,&mut state,i);}
    state.accepted.push("OLD".into());
    let mut final_task=stages().pop().unwrap();final_task["depends_on"]=json!(["STEP3","OLD"]);
    assert!(sequence::validate_plan(&state,&[final_task.clone()]).is_err());
    sequence::prepare(&root.0,&mut state).unwrap();let report=review(&state);
    sequence::accept(&root.0,&mut state,&[],&report).unwrap();
    sequence::accept(&root.0,&mut state,&[],&report).unwrap();
    assert_eq!(state.receipts["/development/implementations"].as_array().unwrap().len(),1);
    state.accepted.push("STEP4".into());final_task["depends_on"]=json!(["STEP3","STEP4"]);
    sequence::validate_plan(&state,&[final_task.clone()]).unwrap();
    sequence::prepare(&root.0,&mut state).unwrap();
    sequence::require_acceptance(&state).unwrap();
    let mut missing=state.clone();missing.receipts.remove("/development/implementations");
    assert!(sequence::require_acceptance(&missing).is_err());
    for (field,value) in [("input_revision",json!("old")),("spec_version",json!("old")),("repository",json!("other")),("task_id",json!("missing")),("candidate_id",json!("")),("review",json!({}))] {
        let mut invalid=state.clone();invalid.receipts.get_mut("/development/implementations").unwrap()[0][field]=value;
        assert!(sequence::validate_plan(&invalid,&[final_task.clone()]).is_err(),"{field}");
    }
}

#[test]
fn contracts_reject_literal_changes_and_old_pending_baselines() {
    let root=root();let mut state=state(&root.0);
    let before="pub fn value() -> u8 { let text = r#\"\n// before\n\"#; text.len() as u8 }\n";
    fs::write(root.0.join("app.rs"),before).unwrap();
    for i in 0..3 {approve(&root.0,&mut state,i);}
    sequence::prepare(&root.0,&mut state).unwrap();let name=write(&root.0,3);
    fs::write(root.0.join("app.rs"),format!("// AM-CONTRACT value: {COMMENT}\n{}",before.replace("// before","// changed"))).unwrap();
    assert!(sequence::submission(&root.0,&state,&[name,"app.rs".into()]).is_err());
    state.receipts.get_mut("/development/baseline").unwrap().as_object_mut().unwrap().remove("source_policy");
    let saved=state.clone();assert!(sequence::prepare(&root.0,&mut state).unwrap_err().contains("不能自动重采"));assert_eq!(state,saved);
}

fn repository_stages() -> Vec<Value> {
    let mut main=stages();let mut api=stages();
    for (repo,rows) in [("main",&mut main),("api",&mut api)] {
        for row in rows {
            row["repository"]=json!(repo);
            row["id"]=json!(format!("{repo}_{}",row["id"].as_str().unwrap()));
            row["depends_on"]=json!(row["depends_on"].as_array().unwrap().iter().map(|id|format!("{repo}_{}",id.as_str().unwrap())).collect::<Vec<_>>());
        }
    }
    for row in [&mut main[4],&mut api[4]] {row["depends_on"]=json!(["main_STEP3","api_STEP3"]);}
    api[4]["depends_on"].as_array_mut().unwrap().push(json!("main_STEP4"));
    api[5]["depends_on"]=json!(["main_STEP3","api_STEP3","main_STEP4","api_STEP4"]);
    main[..4].iter().chain(&api[..4]).chain(std::iter::once(&main[4])).chain(&api[4..]).cloned().collect()
}

#[test]
fn cross_repository_plans_require_preparation_before_any_implementation() {
    let main=root();let api=root();let mut state=state(&main.0);let plan=repository_stages();
    sequence::validate_plan(&state,&plan).unwrap();
    let mut invalid=plan.clone();let implementation=invalid.remove(8);invalid.insert(4,implementation);
    assert!(sequence::validate_plan(&state,&invalid).is_err());
    let mut cross=stages();for row in cross.iter_mut().skip(1) {row["repository"]=json!("api");}
    assert!(sequence::validate_plan(&state,&cross).is_err());
    state.tasks=plan.into_iter().map(|v|serde_json::from_value(v).unwrap()).collect();
    state.receipts.insert(sequence::ROOTS.into(),json!({"main":main.0,"api":api.0}));
    for i in 0..4 {approve(&main.0,&mut state,i);}
    let mut bypass=state.clone();
    bypass.accepted.extend((0..4).map(|i|format!("api_STEP{i}")));
    assert!(sequence::prepare(&main.0,&mut bypass).is_err());
    // A saved Review candidate may skip prepare, so submission/acceptance must
    // independently recheck the other repository as well.
    let local=state.receipts["/development/approvals"][3]["document"]["functions"][0].clone();
    let path=main.0.join("app.rs");
    fs::write(&path,format!("// AM-CONTRACT value: {}\n{}",local["comment"].as_str().unwrap(),SKELETON)).unwrap();
    bypass.receipts.get_mut("/development/baseline").unwrap()["task_id"]=json!("main_STEP4");
    assert!(sequence::submission(&main.0,&bypass,&[]).unwrap_err().contains("前置阶段"));
    assert!(sequence::require_acceptance(&bypass).unwrap_err().contains("前置阶段"));
    for i in 0..4 {approve(&api.0,&mut state,i);}
    sequence::prepare(&main.0,&mut state).unwrap();
    let approved=state.receipts["/development/approvals"].as_array().unwrap();
    assert_eq!(approved.len(),8);assert_eq!(approved.iter().filter(|v|v["repository"]=="main").count(),4);
    let mut unbound=state.clone();unbound.receipts.remove(sequence::ROOTS);
    assert!(sequence::prepare(&main.0,&mut unbound).is_err());
    fs::write(api.0.join("docs/development/design_document.json"),"{}").unwrap();
    assert!(sequence::prepare(&main.0,&mut state).is_err());
}

#[test]
fn already_reviewed_legacy_comments_remain_usable_for_implementation() {
    let root=root();let mut state=state(&root.0);
    for i in 0..4 {approve(&root.0,&mut state,i);}
    state.receipts.get_mut("/development/approvals").unwrap()[3].as_object_mut().unwrap().remove("source_policy");
    sequence::prepare(&root.0,&mut state).unwrap();
    assert!(sequence::submission(&root.0,&state,&[]).unwrap().is_none());
}

#[test]
fn two_repositories_resume_after_preparation_and_deliver_with_the_real_stage_gate() {
    use auto_monitor_core::{agent_workflow,console_session::Session};
    use std::process::Command;
    let fixture=root();
    let main=fixture.0.join("main");let api=fixture.0.join("api");
    for path in [&main,&api] {
        fs::create_dir(path).unwrap();
        for args in [vec!["init","-b","main"],vec!["config","user.name","测试"],vec!["config","user.email","test@local"]] {
            assert!(Command::new("git").arg("-C").arg(path).args(args).output().unwrap().status.success());
        }
        fs::write(path.join("README.md"),"initial\n").unwrap();
        for args in [vec!["add","."],vec!["commit","-m","准备仓库"]] {
            assert!(Command::new("git").arg("-C").arg(path).args(args).output().unwrap().status.success());
        }
    }
    let role=json!({"program":std::env::current_exe().unwrap(),"provider":"adapter","model":"multiple-repositories","args":["--ignored","--exact","stage_role_child","--nocapture","--quiet","--","{context}","{report}"]});
    let session=Session::open(&fixture.0.join("data"),&[],vec![]).unwrap();
    let input=json!({"name":"跨仓库准备与恢复","agent":{"requirement":"main和api两仓value均返回99","cwd":main,"repositories":{"api":api},"worker":role,"reviewer":role,"max_agent_calls":10,"auto_merge":false,"checks":{"syntax":"true"}}});
    let task=session.create_task(serde_json::from_value(input).unwrap()).unwrap();let id=task["id"].as_str().unwrap();
    session.start_task(id, |_|{}).unwrap().join().unwrap();
    let run=fixture.0.join("data/native-runs").join(id);let paused=agent_workflow::read(&run).unwrap();
    assert_eq!(paused.calls,10,"{}",paused.last_error);assert!(!main.join("app.rs").exists());assert!(!api.join("app.rs").exists());
    session.task_operation(id,"budget",json!({"max_agent_calls":50})).unwrap();
    session.start_task(id, |_|{}).unwrap().join().unwrap();
    let saved=agent_workflow::read(&run).unwrap();
    assert_eq!(session.list_tasks()[0]["status"],"Succeeded","{}",saved.last_error);
    assert_eq!(saved.calls,29);
    let checkpoint=auto_monitor_core::run_checkpoint::open_run(&saved.checkpoint_directory,&saved.binding).unwrap();
    assert_eq!(checkpoint.accepted.len(),11);
    assert_eq!(checkpoint.receipts["/development/approvals"].as_array().unwrap().len(),8);
    assert_eq!(checkpoint.receipts["/development/implementations"].as_array().unwrap().len(),2);
    for path in [&main,&api] {
        let output=Command::new("git").arg("-C").arg(path).args(["show","main:app.rs"]).output().unwrap();
        assert!(output.status.success());
        let source=String::from_utf8(output.stdout).unwrap();
        let library=fixture.0.join(if path==&main {"main-final.rlib"} else {"api-final.rlib"});
        assert!(Command::new("rustc").args(["--crate-type","lib","--crate-name","accepted","-"]).arg("-o").arg(library).stdin(std::process::Stdio::piped()).spawn().and_then(|mut child| {
            use std::io::Write;child.stdin.take().unwrap().write_all(source.as_bytes())?;child.wait()
        }).unwrap().success());
        let harness=fixture.0.join(if path==&main {"main-check"} else {"api-check"});
        let library=fixture.0.join(if path==&main {"main-final.rlib"} else {"api-final.rlib"});
        let renamed=library.with_file_name(if path==&main {"libmain_final.rlib"} else {"libapi_final.rlib"});
        fs::rename(library,&renamed).unwrap();
        let mut child=Command::new("rustc").args(["--crate-name","acceptance_check","-"]).arg("--extern").arg(format!("accepted={}",renamed.display())).arg("-o").arg(&harness).stdin(std::process::Stdio::piped()).spawn().unwrap();
        use std::io::Write;
        child.stdin.take().unwrap().write_all(b"extern crate accepted; fn main() { assert_eq!(accepted::value(), 99); }").unwrap();
        assert!(child.wait().unwrap().success());assert!(Command::new(&harness).status().unwrap().success());
    }
}

#[test]
fn legacy_python_source_comments_are_checked_by_native_controller() {
    let root=root();let mut state=state(&root.0);
    for task in state.tasks.iter_mut().skip(4) {task.contract.insert("file".into(),json!("app.py"));}
    for task in state.tasks.iter_mut().take(4) {if ["scaffold","function_contracts"].contains(&task.contract["development_stage"].as_str().unwrap()) {task.contract.insert("edit_files".into(),json!(["app.py"]));}}
    fs::write(root.0.join("app.py"),"def value(): pass\n").unwrap();
    for i in 0..4 {
        sequence::prepare(&root.0,&mut state).unwrap();
        let name=write(&root.0,i);let mut doc=document(sequence::PREPARATION[i]);
        if i>0 {doc["functions"][0]["file"]=json!("app.py");doc["functions"][0]["signature"]=json!("def value():");}
        fs::write(root.0.join(&name),doc.to_string()).unwrap();
        if i==3 {fs::write(root.0.join("app.py"),format!("# AM-CONTRACT value: {COMMENT}\ndef value(): pass\n")).unwrap();}
        let report=review(&state);sequence::accept(&root.0,&mut state,&[name],&report).unwrap();
        state.accepted.push(state.next_pending().unwrap().id.clone());
    }
    state.receipts.get_mut("/development/approvals").unwrap()[3].as_object_mut().unwrap().remove("source_policy");
    sequence::prepare(&root.0,&mut state).unwrap();assert!(sequence::submission(&root.0,&state,&[]).unwrap().is_none());
}
