use crate::{
    execution_evidence::digest,
    run_checkpoint::RunCheckpoint,
    workflow_contract::{self, ComparisonRule, MetricDirection, Requirement},
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) fn observe(stdout: &[u8]) -> Value {
    let metric = std::str::from_utf8(stdout)
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok());
    json!({"bytes": stdout.len(), "sha256": digest(stdout), "integer": metric})
}

pub(super) fn has_observation(check: &Value, rule: &ComparisonRule) -> bool {
    check["passed"] == true && observed_value(check, rule).is_some()
}

fn observed_value(check: &Value, rule: &ComparisonRule) -> Option<Value> {
    let output = &check["stdout_observation"];
    match rule {
        ComparisonRule::StdoutEqual => output["bytes"]
            .as_u64()
            .filter(|bytes| *bytes > 0)
            .and_then(|_| output["sha256"].as_str())
            .map(|hash| json!(hash)),
        ComparisonRule::MetricImprovement { .. } => output["integer"].as_i64().map(|v| json!(v)),
    }
}

pub(super) fn compare(
    checkpoint: &RunCheckpoint,
    repository: &str,
    requirements: &[Requirement],
    checks: &[Value],
) -> Vec<Value> {
    let baseline = checkpoint
        .receipts
        .get(workflow_contract::SPEC_CHECK)
        .filter(|receipt| {
            receipt["passed"] == true
                && receipt["input_revision"] == checkpoint.binding.input_revision
                && receipt["spec_version"] == *workflow_contract::version(checkpoint)
                && receipt["repository"] == repository
        });
    let by_id: BTreeMap<_, _> = checks
        .iter()
        .filter_map(|check| Some((check["check_id"].as_str()?, check)))
        .collect();
    let mut results = Vec::new();
    for requirement in requirements {
        for comparison in &requirement.baseline_comparisons {
            let id = &comparison.check_id;
            let original = baseline.and_then(|receipt| receipt["checks"].get(id));
            let candidate = by_id.get(id.as_str()).copied();
            let before = original
                .filter(|check| check["passed"] == true)
                .and_then(|result| observed_value(result, &comparison.rule));
            let after = candidate
                .filter(|check| check["passed"] == true)
                .and_then(|result| observed_value(result, &comparison.rule));
            let (passed, detail) = match before.as_ref().zip(after.as_ref()) {
                Some((before, after)) => compare_values(before, after, &comparison.rule),
                None => (false, "缺少可比较的基线或候选输出".into()),
            };
            results.push(json!({
                "check_id": format!("baseline:{}:{id}", requirement.id),
                "ref_requirement": requirement.id,
                "compared_check_id": id,
                "rule": comparison.rule,
                "passed": passed,
                "detail": detail,
                "baseline_tree": baseline.map(|receipt| &receipt["tree"]),
                "before": before,
                "after": after,
                "baseline_stdout": original.map(|row| &row["stdout"]),
                "candidate_stdout": candidate.map(|row| &row["stdout"]),
                "failure_digest": (!passed).then(|| digest(json!([before, after]).to_string().as_bytes())),
            }));
        }
    }
    results
}

fn compare_values(before: &Value, after: &Value, rule: &ComparisonRule) -> (bool, String) {
    match rule {
        ComparisonRule::StdoutEqual => {
            let equal = before == after;
            (
                equal,
                if equal {
                    "候选输出与冻结基线逐字节一致"
                } else {
                    "候选输出与冻结基线不同"
                }
                .into(),
            )
        }
        ComparisonRule::MetricImprovement {
            direction,
            minimum_delta,
        } => {
            let original = i128::from(before.as_i64().expect("validated metric"));
            let candidate = i128::from(after.as_i64().expect("validated metric"));
            let delta = match direction {
                MetricDirection::Increase => candidate - original,
                MetricDirection::Decrease => original - candidate,
            };
            (
                delta >= i128::from(*minimum_delta),
                format!(
                    "基线 {original}，候选 {candidate}，改善量 {delta}，要求至少 {minimum_delta}"
                ),
            )
        }
    }
}
