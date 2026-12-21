//! Deterministic limits for an approved run. Keys survive candidate changes.
use super::*;

const ATTEMPTS: u64 = 3;
const REPLANS: u64 = 1;
const RULINGS: u64 = 2;
const REPLAN_KEY: &str = "/managed/replans";
const PENDING_REPLAN: &str = "/managed/pending-replan";
const ESCALATED: &str = "/managed/escalated";

fn key(checkpoint: &RunCheckpoint) -> String {
    format!(
        "/managed/task/{}",
        checkpoint.next_pending().map_or("", |task| &task.id)
    )
}

pub(super) fn enabled(checkpoint: &RunCheckpoint) -> bool {
    checkpoint.receipts.contains_key(plan_approval::REQUIRED)
        || checkpoint
            .receipts
            .contains_key(crate::workflow_contract::REQUIRED)
        || crate::workflow_contract::enabled(checkpoint)
}

// Include historical revision-scoped counters without rewriting or double counting them.
fn counters(checkpoint: &RunCheckpoint) -> impl Iterator<Item = &Value> {
    let current = key(checkpoint);
    let suffix = format!("/{}", checkpoint.next_pending().map_or("", |task| &task.id));
    checkpoint
        .receipts
        .iter()
        .filter(move |(name, _)| {
            **name == current || (name.starts_with("/managed/attempts/") && name.ends_with(&suffix))
        })
        .map(|(_, row)| row)
}

fn ruling_count(checkpoint: &RunCheckpoint) -> u64 {
    counters(checkpoint).fold(0u64, |sum, row| {
        sum.saturating_add(
            row["rulings"]
                .as_u64()
                .unwrap_or(u64::from(row["ruled"] == true)),
        )
    })
}

pub(super) fn reason(checkpoint: &RunCheckpoint) -> Option<&str> {
    checkpoint.receipts.get(ESCALATED)?["reason"].as_str()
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
    match checkpoint.phase {
        RunPhase::Execute if attempt_count(checkpoint) >= ATTEMPTS && !final_attempt_available(checkpoint) => {
            Some("当前派单的实施尝试已达到上限")
        }
        RunPhase::Recover | RunPhase::Arbitrate if ruled(checkpoint) => {
            Some("当前派单的裁决次数已达到上限")
        }
        _ => None,
    }
}

pub(super) fn request_limit_ruling(checkpoint: &mut RunCheckpoint) -> bool {
    if ruled(checkpoint) {
        return false;
    }
    let attempts = attempt_count(checkpoint);
    let row = checkpoint.receipts.entry(key(checkpoint)).or_insert_with(|| json!({}));
    if row["limit_ruling"] == true {
        return false;
    }
    row["limit_ruling"] = json!(true);
    row["limit_attempts"] = json!(attempts);
    true
}

pub(super) fn allow_final_attempt(checkpoint: &mut RunCheckpoint) {
    let key = key(checkpoint);
    if let Some(row) = checkpoint.receipts.get_mut(&key).filter(|row| row["limit_ruling"] == true) {
        row["final_attempt"] = json!(true);
    }
}

pub(super) fn final_attempt_available(checkpoint: &RunCheckpoint) -> bool {
    checkpoint.receipts.get(&key(checkpoint)).is_some_and(|row| {
        row["final_attempt"] == true && row["limit_attempts"].as_u64() == Some(attempt_count(checkpoint))
    })
}

pub(super) fn limit_ruling_pending(checkpoint: &RunCheckpoint) -> bool {
    !ruled(checkpoint) && checkpoint.receipts.get(&key(checkpoint)).is_some_and(|row| {
        row["limit_ruling"] == true && row["final_attempt"] != true
            && row["limit_attempts"].as_u64() == Some(attempt_count(checkpoint))
    })
}

pub(crate) fn record_ruling(checkpoint: &mut RunCheckpoint, replan: bool) -> Result<(), String> {
    if enabled(checkpoint) {
        if ruled(checkpoint) {
            return Err("当前派单的裁决次数已达到上限".into());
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
        }
        let row = checkpoint
            .receipts
            .entry(key(checkpoint))
            .or_insert_with(|| json!({}));
        row["rulings"] = json!(row["rulings"].as_u64().unwrap_or(0) + 1);
    }
    Ok(())
}

pub(crate) fn accept_replan(checkpoint: &mut RunCheckpoint) {
    // A changed plan never renews attempts, rulings or duplicate-tree history.
    checkpoint.receipts.remove(PENDING_REPLAN);
}

pub(super) fn record_tree(checkpoint: &mut RunCheckpoint, tree: &str, call: u64) -> bool {
    let duplicate = counters(checkpoint)
        .filter(|row| row["call"].as_u64().is_some())
        .max_by_key(|row| row["call"].as_u64())
        .is_some_and(|row| row["tree"] == tree && row["call"] != call);
    let row = checkpoint
        .receipts
        .entry(key(checkpoint))
        .or_insert_with(|| json!({}));
    row["tree"] = json!(tree);
    row["call"] = json!(call);
    duplicate
}

pub(super) fn ruled(checkpoint: &RunCheckpoint) -> bool {
    ruling_count(checkpoint) >= RULINGS
}

pub(super) fn attempt_count(checkpoint: &RunCheckpoint) -> u64 {
    counters(checkpoint).fold(0u64, |sum, row| {
        sum.saturating_add(row["attempts"].as_u64().unwrap_or(0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkpoint() -> RunCheckpoint {
        RunCheckpoint {
            binding: RunBinding {
                run_id: "run".into(),
                candidate_id: "candidate".into(),
                input_revision: "request".into(),
            },
            phase: RunPhase::Execute,
            tasks: serde_json::from_value(json!([{"id":"BUILD", "depends_on":[]}])).unwrap(),
            accepted: Vec::new(),
            budget: RunBudget {
                authorized: Default::default(),
                used: Default::default(),
            },
            receipts: BTreeMap::from([(plan_approval::REQUIRED.into(), json!(true))]),
        }
    }

    #[test]
    fn exhausted_implementation_can_receive_one_referee_directed_attempt() {
        let mut state = checkpoint();
        for _ in 0..ATTEMPTS {
            record_attempt(&mut state);
        }
        assert!(attempt_limit(&state).is_some());
        allow_final_attempt(&mut state);
        assert!(attempt_limit(&state).is_some());
        assert!(request_limit_ruling(&mut state));
        assert!(!request_limit_ruling(&mut state));
        allow_final_attempt(&mut state);
        assert!(attempt_limit(&state).is_none());
        record_attempt(&mut state);
        allow_final_attempt(&mut state);
        assert!(attempt_limit(&state).is_some());
    }

    #[test]
    fn revised_requirements_and_rulings_never_renew_attempts() {
        let mut state = checkpoint();
        assert!(attempt_limit(&state).is_none());
        for _ in 0..ATTEMPTS {
            record_attempt(&mut state);
        }
        assert!(attempt_limit(&state).is_some());
        record_ruling(&mut state, true).unwrap();
        state.binding.input_revision = "revised".into();
        state.tasks[0]
            .contract
            .insert("verification".into(), json!(["重新验证"]));
        accept_replan(&mut state);
        assert_eq!(attempt_count(&state), ATTEMPTS);
        assert!(attempt_limit(&state).is_some());
        assert!(!ruled(&state));
        assert!(record_ruling(&mut state, true).is_err());
        assert_eq!(ruling_count(&state), 1);
        record_ruling(&mut state, false).unwrap();
        assert!(ruled(&state));
        assert!(record_ruling(&mut state, false).is_err());
        for phase in [RunPhase::Recover, RunPhase::Arbitrate] {
            state.phase = phase;
            assert!(attempt_limit(&state).is_some());
        }
        state.phase = RunPhase::Review;
        assert!(attempt_limit(&state).is_none());
        escalate(&mut state, "次数耗尽");
        state.binding.input_revision = "another".into();
        assert_eq!(reason(&state), Some("次数耗尽"));
        clear_escalation(&mut state);
        assert!(reason(&state).is_none());
    }

    #[test]
    fn historical_revision_counters_are_charged_once_and_scope_stays_per_task() {
        let mut state = checkpoint();
        state.receipts.insert(
            "/managed/attempts/old/BUILD".into(),
            json!({"attempts":2,"ruled":true,"tree":"tree","call":1}),
        );
        state.receipts.insert(
            "/managed/attempts/older/BUILD".into(),
            json!({"attempts":0}),
        );
        assert_eq!(attempt_count(&state), 2);
        assert!(!ruled(&state));
        assert!(!record_tree(&mut state, "tree", 1));
        state.binding.input_revision = "new".into();
        assert!(record_tree(&mut state, "tree", 2));
        assert!(!record_tree(&mut state, "changed", 3));
        record_attempt(&mut state);
        assert_eq!(attempt_count(&state), 3);
        let mut recovered: RunCheckpoint = serde_json::from_value(json!(state)).unwrap();
        assert_eq!(attempt_count(&recovered), 3);
        record_ruling(&mut recovered, false).unwrap();
        assert!(ruled(&recovered));
        recovered.tasks[0].id = "OTHER".into();
        assert_eq!(attempt_count(&recovered), 0);
        assert!(!ruled(&recovered));
        assert!(!record_tree(&mut recovered, "changed", 4));
    }

    #[test]
    fn structured_limits_do_not_require_optional_plan_confirmation() {
        let mut state = checkpoint();
        state.receipts.clear();
        record_attempt(&mut state);
        record_ruling(&mut state, true).unwrap();
        assert_eq!(attempt_count(&state), 0);
        assert!(attempt_limit(&state).is_none());
        state
            .receipts
            .insert(crate::workflow_contract::REQUIRED.into(), json!(true));
        record_attempt(&mut state);
        assert_eq!(attempt_count(&state), 1);
        state.phase = RunPhase::Plan;
        record_attempt(&mut state);
        assert_eq!(attempt_count(&state), 1);
        assert!(attempt_limit(&state).is_none());
        record_ruling(&mut state, false).unwrap();
        assert_eq!(ruling_count(&state), 1);
    }
}
