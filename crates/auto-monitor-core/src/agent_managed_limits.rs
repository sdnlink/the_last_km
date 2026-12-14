//! Deterministic limits for an approved run. Keys survive candidate changes.
use super::*;

const ATTEMPTS: u64 = 3;
const REPLANS: u64 = 3;
const REPLAN_KEY: &str = "/managed/replans";
const PENDING_REPLAN: &str = "/managed/pending-replan";
const ESCALATED: &str = "/managed/escalated";

fn key(checkpoint: &RunCheckpoint) -> String {
    format!(
        "/managed/attempts/{}/{}",
        checkpoint.binding.input_revision,
        checkpoint.next_pending().map_or("", |task| &task.id)
    )
}

pub(super) fn enabled(checkpoint: &RunCheckpoint) -> bool {
    checkpoint.receipts.contains_key(plan_approval::REQUIRED)
}

pub(super) fn reason(checkpoint: &RunCheckpoint) -> Option<&str> {
    checkpoint
        .receipts
        .get(ESCALATED)
        .filter(|row| row["input_revision"] == checkpoint.binding.input_revision)?["reason"]
        .as_str()
}

pub(crate) fn escalate(checkpoint: &mut RunCheckpoint, reason: &str) {
    checkpoint.receipts.insert(
        ESCALATED.into(),
        json!({
            "input_revision":checkpoint.binding.input_revision,"phase":checkpoint.phase,
            "task_id":checkpoint.next_pending().map(|task| &task.id),"reason":reason,"at":now()
        }),
    );
}

pub(super) fn clear_escalation(checkpoint: &mut RunCheckpoint) {
    checkpoint.receipts.remove(ESCALATED);
}

pub(super) fn record_attempt(checkpoint: &mut RunCheckpoint) {
    if enabled(checkpoint) && checkpoint.phase == RunPhase::Execute {
        let row = checkpoint
            .receipts
            .entry(key(checkpoint))
            .or_insert_with(|| json!({}));
        row["attempts"] = json!(row["attempts"].as_u64().unwrap_or(0) + 1);
    }
}

pub(super) fn attempt_limit(checkpoint: &RunCheckpoint) -> Option<&'static str> {
    if !enabled(checkpoint) {
        return None;
    }
    let row = checkpoint
        .receipts
        .get(&key(checkpoint))
        .unwrap_or(&Value::Null);
    let ruled = row["ruled"] == true;
    let allowance = row["replan_attempts"].as_u64().unwrap_or(0).min(REPLANS);
    match checkpoint.phase {
        RunPhase::Execute
            if row["attempts"].as_u64().unwrap_or(0) >= ATTEMPTS + allowance + u64::from(ruled) =>
        {
            Some("当前派单的实施尝试已达到上限")
        }
        RunPhase::Recover | RunPhase::Arbitrate if ruled => {
            Some("当前派单已作终局裁决，裁决后的执行仍未通过")
        }
        _ => None,
    }
}

pub(crate) fn record_ruling(checkpoint: &mut RunCheckpoint, replan: bool) -> Result<(), String> {
    if enabled(checkpoint) {
        if ruled(checkpoint) {
            return Err("当前派单已作终局裁决".into());
        }
        if replan {
            let count = checkpoint
                .receipts
                .get(REPLAN_KEY)
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if count >= REPLANS {
                return Err("本项目已达到自动提出重规划的上限".into());
            }
            checkpoint
                .receipts
                .insert(REPLAN_KEY.into(), json!(count + 1));
            checkpoint.receipts.insert(
                PENDING_REPLAN.into(),
                json!({
                    "key":key(checkpoint), "task":checkpoint.next_pending(),
                    "spec_version":crate::workflow_contract::version(checkpoint)
                }),
            );
        } else {
            let key = key(checkpoint);
            checkpoint.receipts.entry(key).or_insert_with(|| json!({}))["ruled"] = json!(true);
        }
    }
    Ok(())
}

pub(crate) fn accept_replan(checkpoint: &mut RunCheckpoint) {
    let Some(previous) = checkpoint.receipts.remove(PENDING_REPLAN) else {
        return;
    };
    let key = key(checkpoint);
    if previous["key"] != key
        || (previous["task"] == json!(checkpoint.next_pending())
            && previous["spec_version"] == *crate::workflow_contract::version(checkpoint))
    {
        return;
    }
    if let Some(fields) = checkpoint
        .receipts
        .get_mut(&key)
        .and_then(Value::as_object_mut)
    {
        let allowance = fields
            .get("replan_attempts")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        fields.insert("replan_attempts".into(), json!(allowance + 1));
        fields.remove("tree");
        fields.remove("call");
    }
}

pub(super) fn record_tree(checkpoint: &mut RunCheckpoint, tree: &str, call: u64) -> bool {
    let row = checkpoint
        .receipts
        .entry(key(checkpoint))
        .or_insert_with(|| json!({}));
    let duplicate = row["tree"] == tree && row["call"] != call;
    row["tree"] = json!(tree);
    row["call"] = json!(call);
    duplicate
}

pub(super) fn ruled(checkpoint: &RunCheckpoint) -> bool {
    checkpoint
        .receipts
        .get(&key(checkpoint))
        .is_some_and(|row| row["ruled"] == true)
}

pub(super) fn attempt_count(checkpoint: &RunCheckpoint) -> u64 {
    checkpoint
        .receipts
        .get(&key(checkpoint))
        .and_then(|row| row["attempts"].as_u64())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_managed_plan_can_run_without_resetting_attempts() {
        let mut checkpoint = RunCheckpoint {
            binding: RunBinding {
                run_id: "run".into(),
                candidate_id: "candidate".into(),
                input_revision: "request".into(),
            },
            phase: RunPhase::Execute,
            tasks: serde_json::from_value(json!([{
                "id":"BUILD", "depends_on":[], "verification":["原检查"]
            }]))
            .unwrap(),
            accepted: Vec::new(),
            budget: RunBudget {
                authorized: Default::default(),
                used: Default::default(),
            },
            receipts: BTreeMap::from([(plan_approval::REQUIRED.into(), json!(true))]),
        };
        for _ in 0..ATTEMPTS {
            record_attempt(&mut checkpoint);
        }
        assert!(attempt_limit(&checkpoint).is_some());

        record_ruling(&mut checkpoint, true).unwrap();
        accept_replan(&mut checkpoint);
        assert!(attempt_limit(&checkpoint).is_some());

        record_ruling(&mut checkpoint, true).unwrap();
        checkpoint.tasks[0].contract["verification"] = json!(["重跑独立检查并保存退出码"]);
        accept_replan(&mut checkpoint);
        assert!(!ruled(&checkpoint));
        assert!(attempt_limit(&checkpoint).is_none());
        assert_eq!(attempt_count(&checkpoint), ATTEMPTS);
        record_attempt(&mut checkpoint);
        assert!(attempt_limit(&checkpoint).is_some());

        record_ruling(&mut checkpoint, true).unwrap();
        assert!(record_ruling(&mut checkpoint, true).is_err());
        assert_eq!(checkpoint.receipts[REPLAN_KEY], REPLANS);
    }
}
