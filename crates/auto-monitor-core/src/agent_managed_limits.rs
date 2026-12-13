//! Deterministic limits for an approved run. Keys survive candidate changes.
use super::*;

const ATTEMPTS: u64 = 3;
const REPLANS: u64 = 3;
const REPLAN_KEY: &str = "/managed/replans";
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
    match checkpoint.phase {
        RunPhase::Execute
            if row["attempts"].as_u64().unwrap_or(0) >= ATTEMPTS + u64::from(ruled) =>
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
        let row = checkpoint
            .receipts
            .entry(key(checkpoint))
            .or_insert_with(|| json!({}));
        if row["ruled"] == true {
            return Err("当前派单已作终局裁决".into());
        }
        row["ruled"] = json!(true);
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
        }
    }
    Ok(())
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
