// AM-CONTRACT ER1: 输入沿既有任务和候选绑定，Execute且原额度耗尽时先查同binding/task的operator grant，attempt_count小于through_attempt允许；其余原规则。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE、ENVCHOICE、ENVRESUME、ENVAUDIT
// AM-CONTRACT ER2: 输入沿既有任务和候选绑定，严格id/reason/revision校验，当前Execute确有耗尽和升级记录；重放相同id返回旧记录且不同内容拒绝。；保存binding/task/from_attempts/through_attempt=attempts+1/audit；保留历史次数/裁决和预算；相同范围已有未用grant拒绝。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVROUTE、ENVCHOICE、ENVRESUME、ENVAUDIT
// AM-CONTRACT ER14: 输入沿既有任务和候选绑定，摘要以binding/phase/task/attempts/rulings/escalated及grant记录计算revision；输出can_grant/attempts/rulings和待用授权。失败保留原记录并返回明确错误。旧诊断可重新生成，Referee独立建议路由，单次授权只放行Worker，裁决次数和累计预算保持。验收ENVRESUME、ENVAUDIT
//! Deterministic limits for an approved run. Keys survive candidate changes.
use super::*;

const ATTEMPTS: u64 = 3;
const REPLANS: u64 = 1;
const RULINGS: u64 = 2;
const REPLAN_KEY: &str = "/managed/replans";
const PENDING_REPLAN: &str = "/managed/pending-replan";
const ESCALATED: &str = "/managed/escalated";

pub(super) fn recovery_status(checkpoint: &RunCheckpoint) -> Value {
    let attempts = attempt_count(checkpoint);
    let task = checkpoint.next_pending().map(|task| task.id.as_str());
    let grants: Vec<_> = checkpoint.receipts.iter().filter(|(name, _)| name.starts_with("/managed/operator-attempt/")).map(|(_, row)| row).collect();
    let pending = grants.iter().find(|row| row["binding"] == json!(checkpoint.binding) && row["task_id"] == json!(task) && row["through_attempt"].as_u64().is_some_and(|limit| attempts < limit));
    let escalated = checkpoint.receipts.get(ESCALATED);
    let wait: BTreeMap<_, _> = checkpoint.receipts.iter().filter(|(name, _)| name.starts_with("/recovery/")).collect();
    let mut status = json!({"binding":checkpoint.binding,"phase":checkpoint.phase,"task_id":task,"attempts":attempts,"rulings":ruling_count(checkpoint),"escalation":escalated,"wait":wait,"grants":grants,"pending_grant":pending,
        "can_grant":enabled(checkpoint) && checkpoint.phase == RunPhase::Execute && task.is_some() && attempts >= ATTEMPTS && !final_attempt_available(checkpoint) && escalated.is_some_and(|row| row["task_id"] == json!(task) && row["phase"] == json!(RunPhase::Execute) && row["input_revision"] == checkpoint.binding.input_revision) && pending.is_none()});
    status["revision"] = json!(crate::execution_evidence::digest(status.to_string().as_bytes()));
    status
}

pub(super) fn grant_attempt(checkpoint: &mut RunCheckpoint, payload: &Value) -> Result<Value, String> {
    let id = payload["id"].as_str().filter(|id| !id.is_empty() && id.len() <= 128 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')).ok_or("授权编号无效")?;
    let reason = payload["reason"].as_str().filter(|value| !value.trim().is_empty()).ok_or("请填写环境变化和本次续接原因")?;
    let key = format!("/managed/operator-attempt/{id}");
    if let Some(saved) = checkpoint.receipts.get(&key) {
        return if saved["request"] == *payload { Ok(saved.clone()) } else { Err("授权编号已使用且内容不同".into()) };
    }
    let status = recovery_status(checkpoint);
    if payload["revision"] != status["revision"] { return Err("恢复状态已变化，请刷新后重新选择".into()); }
    if status["can_grant"] != true { return Err("当前派单不满足单次续接条件，或已有待用授权".into()); }
    let attempts = attempt_count(checkpoint);
    let through = attempts.checked_add(1).ok_or("实施次数溢出")?;
    let receipt = json!({"id":id,"reason":reason,"request":payload,"at":now(),"binding":checkpoint.binding,"task_id":status["task_id"],"from_attempts":attempts,"through_attempt":through,"original_escalation":status["escalation"]});
    checkpoint.receipts.insert(key, receipt.clone());
    clear_escalation(checkpoint);
    Ok(receipt)
}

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
        RunPhase::Execute if attempt_count(checkpoint) >= ATTEMPTS && !final_attempt_available(checkpoint) && recovery_status(checkpoint)["pending_grant"].is_null() => {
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
    #[test]
    fn operator_grant_is_bound_idempotent_and_keeps_all_original_limits() {
        let mut state = checkpoint();
        for _ in 0..4 { record_attempt(&mut state); }
        record_ruling(&mut state, false).unwrap();
        record_ruling(&mut state, false).unwrap();
        escalate(&mut state, "实施次数耗尽");
        let before = state.clone();
        let status = recovery_status(&state);
        assert_eq!(status["can_grant"], true);
        let request = json!({"id":"operator-one","revision":status["revision"],"reason":"环境已准备，继续验证"});
        for bad in [json!({}), json!({"id":"../invalid"}), json!({"id":"valid","reason":""}), json!({"id":"valid","reason":"准备完成","revision":"stale"})] {
            assert!(grant_attempt(&mut state, &bad).is_err());
        }
        let receipt = grant_attempt(&mut state, &request).unwrap();
        assert_eq!(receipt["original_escalation"], before.receipts[ESCALATED]);
        assert_eq!(grant_attempt(&mut state, &request).unwrap(), receipt);
        let mut changed = request.clone();
        changed["reason"] = json!("changed");
        assert!(grant_attempt(&mut state, &changed).is_err());
        assert_eq!(state.budget, before.budget);
        assert_eq!(attempt_count(&state), 4);
        assert_eq!(ruling_count(&state), 2);
        assert!(reason(&state).is_none());
        assert!(attempt_limit(&state).is_none());
        let mut restored: RunCheckpoint = serde_json::from_value(json!(state)).unwrap();
        assert!(attempt_limit(&restored).is_none());
        restored.binding.candidate_id = "other".into();
        assert!(attempt_limit(&restored).is_some());
        restored = state.clone();
        restored.phase = RunPhase::Arbitrate;
        assert!(attempt_limit(&restored).is_some());
        restored = state.clone();
        record_attempt(&mut restored);
        assert_eq!(attempt_count(&restored), 5);
        assert!(attempt_limit(&restored).is_some());
        assert_eq!(recovery_status(&restored)["can_grant"], false);
    }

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
