//! Bound phase reentries between independent acceptances.
use super::*;

pub(super) const RECEIPT: &str = "/recovery/phase-progress";
const MAX_ENTRIES: u8 = 6;
const TRACE_LIMIT: usize = 16;

#[derive(Default, Serialize, Deserialize)]
struct Progress {
    input_revision: String,
    accepted: usize,
    entries: Vec<(RunPhase, u8)>,
    trace: Vec<RunPhase>,
    /// At most one automatic replan for the same requirements and acceptance progress.
    arbitrated: bool,
    arbitration_trace: Option<Vec<RunPhase>>,
    #[serde(default)]
    awaiting_revised_plan: bool,
    #[serde(default)]
    blocked: Option<String>,
}

pub(super) enum Decision {
    Continue,
    Arbitrate(String),
    Block(String),
}

pub(super) fn observe(
    checkpoint: &mut RunCheckpoint,
    has_referee: bool,
) -> Result<Decision, String> {
    let phase = checkpoint.phase;
    let mut progress: Progress = checkpoint
        .receipts
        .get(RECEIPT)
        .map(|row| serde_json::from_value(row.clone()).map_err(err))
        .transpose()?
        .unwrap_or_default();
    if progress.input_revision != checkpoint.binding.input_revision
        || progress.accepted != checkpoint.accepted.len()
    {
        progress = Progress {
            input_revision: checkpoint.binding.input_revision.clone(),
            accepted: checkpoint.accepted.len(),
            ..Progress::default()
        };
    }
    if let Some(reason) = &progress.blocked {
        return Ok(Decision::Block(reason.clone()));
    }
    if progress.trace.last() != Some(&phase) {
        progress.trace.push(phase);
        if progress.trace.len() > TRACE_LIMIT {
            progress.trace.remove(0);
        }
        if phase != RunPhase::Recover {
            if let Some((_, count)) = progress.entries.iter_mut().find(|(at, _)| *at == phase) {
                *count = count.saturating_add(1);
            } else {
                progress.entries.push((phase, 1));
            }
        }
    }
    let decision = if progress
        .entries
        .iter()
        .any(|(at, count)| *at == phase && *count >= MAX_ENTRIES)
    {
        let trace = progress
            .trace
            .iter()
            .copied()
            .map(phase_label)
            .collect::<Vec<_>>()
            .join(" → ");
        let reason = format!(
            "未新增独立验收，已进入{} {MAX_ENTRIES} 次。最近流转：{trace}。",
            phase_label(phase)
        );
        if has_referee && !progress.arbitrated {
            progress.arbitrated = true;
            progress.arbitration_trace = Some(std::mem::take(&mut progress.trace));
            progress.entries.clear();
            Decision::Arbitrate(reason)
        } else {
            let action = if progress.arbitrated {
                "裁判已介入，仍未取得进展。请在原任务补充明确的修正要求并继续开发。"
            } else {
                "请配置裁判处理循环，或在原任务补充明确的修正要求并继续开发。"
            };
            Decision::Block(format!("{reason}{action}"))
        }
    } else {
        Decision::Continue
    };
    checkpoint.receipts.insert(RECEIPT.into(), json!(progress));
    Ok(decision)
}

pub(super) fn arbitration_trace(checkpoint: &RunCheckpoint) -> Option<&Value> {
    checkpoint
        .receipts
        .get(RECEIPT)?
        .get("arbitration_trace")
        .filter(|trace| trace.is_array())
}

// AM-CONTRACT DET-PROGRESS: A newly accepted detail advances planning without clearing any rejection or budget record.
pub(super) fn accept_detail(checkpoint: &mut RunCheckpoint) {
    if let Some(progress) = checkpoint.receipts.get_mut(RECEIPT) {
        progress["entries"] = json!([]);
        progress["trace"] = json!([]);
    }
}

pub(crate) fn begin_replan(checkpoint: &mut RunCheckpoint) {
    if arbitration_trace(checkpoint).is_some() {
        let progress = checkpoint.receipts.get_mut(RECEIPT).unwrap();
        progress["arbitration_trace"] = Value::Null;
        progress["awaiting_revised_plan"] = json!(true);
    }
}

pub(super) fn begin_operator_replan(checkpoint: &mut RunCheckpoint) {
    let progress = Progress {
        input_revision: checkpoint.binding.input_revision.clone(),
        accepted: checkpoint.accepted.len(),
        arbitrated: true,
        awaiting_revised_plan: true,
        ..Progress::default()
    };
    checkpoint.receipts.insert(RECEIPT.into(), json!(progress));
}

pub(crate) fn awaiting_revised_plan(checkpoint: &RunCheckpoint) -> bool {
    checkpoint.receipts.get(RECEIPT).is_some_and(|progress| {
        progress["input_revision"] == checkpoint.binding.input_revision
            && progress["awaiting_revised_plan"] == true
    })
}

pub(crate) fn accept_replan(checkpoint: &mut RunCheckpoint) {
    if awaiting_revised_plan(checkpoint) {
        let progress = checkpoint.receipts.get_mut(RECEIPT).unwrap();
        progress["awaiting_revised_plan"] = json!(false);
        progress["blocked"] = Value::Null;
    }
}

pub(super) fn block_replan(checkpoint: &mut RunCheckpoint, error: &str) -> String {
    let reason = format!("裁判已要求重排，规划角色多次修正后仍无法给出可执行的新派单。{error}。请补充具体修正要求并继续开发。");
    checkpoint.receipts.get_mut(RECEIPT).unwrap()["blocked"] = json!(&reason);
    reason
}

fn phase_label(phase: RunPhase) -> &'static str {
    match phase {
        RunPhase::Plan => "需求规划",
        RunPhase::SpecCheck => "需求基线检查",
        RunPhase::PlanAssignments => "派单拆解",
        RunPhase::Coverage => "覆盖审核",
        RunPhase::Execute | RunPhase::MergeExecute => "实施",
        RunPhase::Verify => "客观检查",
        RunPhase::Review | RunPhase::MergeReview => "独立审查",
        RunPhase::Rebuttal => "问题回应",
        RunPhase::Arbitrate => "争议裁决",
        RunPhase::ArbitrationCheck => "争议复验",
        RunPhase::Integrate => "合入回归",
        RunPhase::Recover => "异常仲裁",
        _ => "任务状态变更",
    }
}
