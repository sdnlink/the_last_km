//! Offline replay of retained role reports and audit of delivered evidence.
//! Never runs archived commands, invokes a model, or changes a checkpoint.
use crate::{
    agent_workflow,
    execution_evidence::{digest, file_hash},
    protocol::{extract_native_output, parse_report, ExpectedBindings, ProtocolStage},
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

fn error_text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

pub fn evaluate(run: &Path) -> Result<Value, String> {
    let workflow_hash = file_hash(&run.join("workflow.json"))?;
    let state = agent_workflow::read(run)?;
    let archives = crate::artifact_archive::read(run)?;
    let mut turns = fs::read_dir(run.join("turns"))
        .map_err(error_text)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error_text)?;
    turns.sort_by_key(|entry| entry.file_name());
    let mut rows = Vec::new();
    let mut actions: BTreeMap<String, usize> = BTreeMap::new();
    for turn in turns {
        if !turn.file_type().map_err(error_text)?.is_dir() {
            continue;
        }
        let directory = turn.path();
        let context_path = directory.join("context.json");
        let report_path = directory.join("report.json");
        if !context_path.is_file() || !report_path.is_file() {
            rows.push(
                json!({"turn":turn.file_name().to_string_lossy(),"status":"missing_capture"}),
            );
            continue;
        }
        let context_bytes = fs::read(&context_path).map_err(error_text)?;
        let context: Value = serde_json::from_slice(&context_bytes).map_err(error_text)?;
        let raw = fs::read_to_string(&report_path).map_err(error_text)?;
        let stage = match context["stage"].as_str() {
            Some("plan" | "plan_assignments") => ProtocolStage::Plan,
            Some("coverage") => ProtocolStage::Coverage,
            Some("execute" | "merge_execute") => ProtocolStage::Execute,
            Some("review" | "merge_review") => ProtocolStage::Review,
            Some("recover") => ProtocolStage::Recover,
            Some("rebuttal") => ProtocolStage::Rebuttal,
            Some("arbitrate") => ProtocolStage::Arbitrate,
            _ => {
                rows.push(
                    json!({"turn":turn.file_name().to_string_lossy(),"status":"unsupported_stage"}),
                );
                continue;
            }
        };
        let template = &context["report_template"];
        let expected = ExpectedBindings {
            task_id: template["task_id"].as_str().unwrap_or(""),
            candidate_id: template["candidate_id"].as_str().unwrap_or(""),
            input_revision: template["input_revision"].as_str().unwrap_or(""),
        };
        let parsed = parse_report(&extract_native_output(&raw), stage, expected);
        let (status, action, error) = match parsed {
            Ok(report) => {
                let action = report.value()["action"].as_str().unwrap_or("").to_owned();
                *actions.entry(action.clone()).or_default() += 1;
                ("valid", Some(action), None)
            }
            Err(error) => ("invalid", None, Some(error.to_string())),
        };
        rows.push(json!({"turn":turn.file_name().to_string_lossy(),"stage":context["stage"],"status":status,"action":action,"protocol_error":error,"report_sha256":digest(raw.as_bytes()),"context_sha256":digest(&context_bytes),"repair_only":context["repair_only"]}));
    }
    let mut deliveries = Vec::new();
    for delivery in state
        .deliveries
        .iter()
        .filter(|row| row["kind"] == "accepted")
    {
        let repository = delivery["repository"].as_str().unwrap_or("main");
        let workspace = state.repository(repository).ok();
        let root = workspace
            .as_ref()
            .map(|workspace| workspace.source_root.as_path());
        let commit = delivery["commit"].as_str().unwrap_or("");
        let tree = delivery["tree"].as_str().unwrap_or("");
        let commit_tree = root.and_then(|root| {
            agent_workflow::git(root, &["rev-parse", &format!("{commit}^{{tree}}")]).ok()
        });
        let in_source_branch = root.is_some_and(|root| {
            agent_workflow::git(
                root,
                &[
                    "merge-base",
                    "--is-ancestor",
                    commit,
                    &format!(
                        "refs/heads/{}",
                        workspace
                            .as_ref()
                            .map_or("", |workspace| workspace.source_branch.as_str())
                    ),
                ],
            )
            .is_ok()
        });
        let mut evidence = Vec::new();
        for result in delivery["checks"].as_array().into_iter().flatten() {
            let receipt = state.execution_receipts.iter().find(|receipt| {
                receipt.repository_id == repository
                    && receipt.source_tree == tree
                    && receipt.original == *result
            });
            let original_intact = receipt.is_some_and(|receipt| {
                receipt.has_all_artifact_references()
                    && !receipt.artifacts.is_empty()
                    && receipt.artifacts.iter().all(|(path, expected)| {
                        file_hash(Path::new(path)).is_ok_and(|actual| &actual == expected)
                    })
            });
            let evidence_intact = original_intact
                || receipt.is_some_and(|receipt| {
                    receipt.has_all_artifact_references()
                        && !receipt.artifacts.is_empty()
                        && receipt.artifacts.iter().all(|(path, expected)| {
                            file_hash(Path::new(path)).is_ok_and(|actual| &actual == expected)
                                || crate::artifact_archive::resolve(
                                    run,
                                    &archives,
                                    Path::new(path),
                                    expected,
                                )
                                .is_some()
                        })
                });
            evidence.push(json!({"check_id":result["check_id"],"reported_passed":result["status"] == "passed" && result["exit_code"] == 0,"candidate_receipt":receipt.is_some(),"original_intact":original_intact,"evidence_intact":evidence_intact}));
        }
        deliveries.push(json!({"task_id":delivery["task_id"],"repository":repository,"commit":commit,"tree":tree,"commit_tree_matches":commit_tree.as_deref() == Some(tree),"recorded_merged":delivery["merged"],"in_source_branch":in_source_branch,"recorded_available":delivery["available"],"checks":evidence}));
    }
    let valid = rows.iter().filter(|row| row["status"] == "valid").count();
    let invalid = rows.iter().filter(|row| row["status"] == "invalid").count();
    if file_hash(&run.join("workflow.json"))? != workflow_hash {
        return Err("工作流在历史评测期间发生变化，请等待保存稳定后重试".into());
    }
    Ok(
        json!({"version":1,"mode":"offline_history_evaluation","run_id":state.binding.run_id,"input_revision":state.binding.input_revision,"workflow_sha256":workflow_hash,"measured_turns":rows.len(),"valid_reports":valid,"invalid_reports":invalid,"unmeasured_turns":rows.len()-valid-invalid,"actions":actions,"turns":rows,"deliveries":deliveries,"fresh_execution":false}),
    )
}
