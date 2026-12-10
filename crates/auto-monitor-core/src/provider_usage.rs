//! Account explicit terminal provider records, never role conclusions or estimated prices.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, io::Read, path::Path};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UsageMeter {
    pub tokens: u64,
    pub cost_usd: f64,
    pub reported_turns: u64,
    pub unreported_turns: u64,
    pub unknown_token_turns: u64,
    pub unknown_cost_turns: u64,
    /// Includes inherited calls; missing logs must not make prior usage disappear.
    pub accounted_calls: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identical_physical_requests_are_both_charged_and_recovery_does_not_charge_twice() {
        let directory = std::env::temp_dir().join(format!(
            "provider-two-requests-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        for id in 1..=2 {
            let turn = directory.join("turns").join(format!("{id:06}"));
            fs::create_dir_all(&turn).unwrap();
            fs::write(turn.join("context.json"),json!({"agent":{"provider":"adapter"},"business_operation":"same-operation","physical_request":id}).to_string()).unwrap();
            fs::write(turn.join("stdout.log"),b"{\"type\":\"result\",\"usage\":{\"input_tokens\":10,\"output_tokens\":2},\"total_cost_usd\":0.1}\n").unwrap();
        }
        let mut meter = UsageMeter::default();
        assert_eq!(meter.reconcile(&directory, 2).unwrap().len(), 2);
        assert_eq!(meter.accounted_calls, 2);
        assert_eq!(meter.tokens, 24);
        assert_eq!(meter.cost_usd, 0.2);
        assert!(meter.reconcile(&directory, 2).unwrap().is_empty());
        assert_eq!(meter.tokens, 24);
        assert_eq!(meter.cost_usd, 0.2);
        fs::remove_dir_all(directory).unwrap();
    }
}
#[derive(Debug, Default)]
pub struct TurnUsage {
    pub tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub reports: Vec<Value>,
}
fn add_cost(left: f64, right: f64) -> f64 {
    let sum = left + right;
    if sum < 1e20 {
        (sum * 1e8).round() / 1e8
    } else {
        sum.min(f64::MAX)
    }
}

/// One CLI invocation may stream duplicate terminal records. Never recurse into text/tool data.
pub fn parse(output: &[u8]) -> TurnUsage {
    let text = String::from_utf8_lossy(output);
    let events = if let Ok(value) = serde_json::from_str::<Value>(&text) {
        vec![value]
    } else {
        text.lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect()
    };
    let mut result = TurnUsage::default();
    let mut seen = BTreeSet::new();
    for event in events {
        let kind = event["type"].as_str().unwrap_or("");
        if !["turn.completed", "result", "end"].contains(&kind) || !seen.insert(event.to_string()) {
            continue;
        }
        let usage = &event["usage"];
        let tokens = [
            ("input_tokens", "output_tokens"),
            ("inputTokens", "outputTokens"),
        ]
        .iter()
        .find_map(|(left, right)| {
            let mut total = usage[*left]
                .as_u64()?
                .checked_add(usage[*right].as_u64()?)?;
            if kind != "turn.completed" {
                for key in ["cache_read_input_tokens", "cache_creation_input_tokens"] {
                    if let Some(value) = usage.get(key) {
                        total = total.checked_add(value.as_u64()?)?;
                    }
                }
            }
            Some(total)
        });
        if let Some(tokens) = tokens {
            result.tokens = Some(result.tokens.unwrap_or(0).saturating_add(tokens));
        }
        let cost = event["total_cost_usd"]
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0);
        if let Some(cost) = cost {
            result.cost_usd = Some(add_cost(result.cost_usd.unwrap_or(0.0), cost));
        }
        if tokens.is_some() || cost.is_some() {
            result
                .reports
                .push(json!({"type":kind,"usage":usage,"cost_usd":cost}));
        }
    }
    result
}
impl UsageMeter {
    pub fn validate(&self) -> Result<(), String> {
        if !self.cost_usd.is_finite() || self.cost_usd < 0.0 {
            return Err("已保存的模型费用无效".into());
        }
        Ok(())
    }
    pub fn record(&mut self, usage: &TurnUsage) {
        self.tokens = self.tokens.saturating_add(usage.tokens.unwrap_or(0));
        self.cost_usd = add_cost(self.cost_usd, usage.cost_usd.unwrap_or(0.0));
        if usage.tokens.is_some() || usage.cost_usd.is_some() {
            self.reported_turns = self.reported_turns.saturating_add(1);
        } else {
            self.unreported_turns = self.unreported_turns.saturating_add(1);
        }
        self.unknown_token_turns = self
            .unknown_token_turns
            .saturating_add(u64::from(usage.tokens.is_none()));
        self.unknown_cost_turns = self
            .unknown_cost_turns
            .saturating_add(u64::from(usage.cost_usd.is_none()));
        self.accounted_calls = self.accounted_calls.saturating_add(1);
    }
    fn missing(&mut self, count: u64) {
        self.unreported_turns = self.unreported_turns.saturating_add(count);
        self.unknown_token_turns = self.unknown_token_turns.saturating_add(count);
        self.unknown_cost_turns = self.unknown_cost_turns.saturating_add(count);
        self.accounted_calls = self.accounted_calls.saturating_add(count);
    }
    pub fn block_reason(&self, max_tokens: u64, max_cost_usd: f64) -> Option<String> {
        if max_tokens > 0 && self.unknown_token_turns > 0 {
            return Some(format!("有 {} 次调用未报告 Token，无法核对 Token 上限；可在运行上限中关闭该限额后继续，未知用量仍保留",self.unknown_token_turns));
        }
        if max_cost_usd > 0.0 && self.unknown_cost_turns > 0 {
            return Some(format!("有 {} 次调用未报告费用，无法核对费用上限；可在运行上限中关闭该限额后继续，未知用量仍保留",self.unknown_cost_turns));
        }
        if max_tokens > 0 && self.tokens >= max_tokens {
            return Some("累计 Token 已到上限，请追加 Token 预算后继续".into());
        }
        if max_cost_usd > 0.0 && self.cost_usd >= max_cost_usd {
            return Some("累计费用已到上限，请追加费用预算后继续".into());
        }
        None
    }
    pub fn from_legacy(value: &Value, calls: u64) -> Result<Self, String> {
        if value.is_null() {
            let mut meter = Self::default();
            meter.missing(calls);
            return Ok(meter);
        }
        let mut value = value.clone();
        let object = value.as_object_mut().ok_or("旧任务模型用量无效")?;
        let unreported = object.get("unreported_turns").cloned().unwrap_or(json!(0));
        for key in ["unknown_token_turns", "unknown_cost_turns"] {
            object.entry(key).or_insert_with(|| unreported.clone());
        }
        let mut meter: Self =
            serde_json::from_value(value).map_err(|e| format!("旧任务模型用量无效：{e}"))?;
        meter.validate()?;
        meter.accounted_calls = calls;
        let missing =
            calls.saturating_sub(meter.reported_turns.saturating_add(meter.unreported_turns));
        meter.unreported_turns = meter.unreported_turns.saturating_add(missing);
        meter.unknown_token_turns = meter.unknown_token_turns.saturating_add(missing);
        meter.unknown_cost_turns = meter.unknown_cost_turns.saturating_add(missing);
        Ok(meter)
    }
    /// Recover only unaccounted completed calls. Workflows persist totals with their report.
    pub(crate) fn reconcile(
        &mut self,
        directory: &Path,
        completed_calls: u64,
    ) -> Result<Vec<Value>, String> {
        self.validate()?;
        if self.accounted_calls >= completed_calls {
            return Ok(vec![]);
        }
        let mut calls = Vec::new();
        let turns = directory.join("turns");
        if completed_calls == self.accounted_calls.saturating_add(1) {
            calls.push((completed_calls, turns.join(format!("{completed_calls:06}"))));
        } else if turns.is_dir() {
            for entry in fs::read_dir(turns).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                if let Some(call) = entry
                    .file_name()
                    .to_str()
                    .and_then(|v| v.parse::<u64>().ok())
                {
                    if call > self.accounted_calls && call <= completed_calls {
                        calls.push((call, entry.path()));
                    }
                }
            }
        }
        calls.sort_by_key(|(call, _)| *call);
        let mut reports = Vec::new();
        for (call, path) in calls {
            self.missing(call.saturating_sub(self.accounted_calls).saturating_sub(1));
            let context = fs::read(path.join("context.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
            let provider = context
                .as_ref()
                .and_then(|v| v["agent"]["provider"].as_str())
                .unwrap_or("");
            // Paseo's current transcript is assistant text, not native provider accounting.
            let mut bytes = Vec::new();
            if !provider.is_empty() && provider != "paseo" {
                if let Ok(file) = fs::File::open(path.join("stdout.log")) {
                    let _ = file.take(8 * 1024 * 1024).read_to_end(&mut bytes);
                }
            }
            let usage = parse(&bytes);
            let recorded_at = fs::read(path.join("execution.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .and_then(|v| v["recorded_at"].as_u64());
            reports.extend(usage.reports.iter().map(|row|json!({"call":call,"provider":provider,"type":row["type"],"usage":row["usage"],"cost_usd":row["cost_usd"],"recorded_at":recorded_at})));
            self.record(&usage);
        }
        self.missing(completed_calls.saturating_sub(self.accounted_calls));
        Ok(reports)
    }
}
