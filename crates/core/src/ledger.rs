//! Role-aware cost and token ledger (relato IX / harness Requirement 6).
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RoleTotals {
    pub model: String,
    pub calls: usize,
    pub prompt: u64,
    pub completion: u64,
    pub cached: u64,
    pub preamble_est: u64,
    pub est_cost_usd: f64,
}

/// Approximate USD per 1M tokens `(input, cached_input, output)` for reporting only.
fn model_rates_per_m(model: &str) -> (f64, f64, f64) {
    let m = model.to_ascii_lowercase();
    if m.contains("haiku") {
        (0.80, 0.08, 4.00)
    } else if m.contains("opus") {
        (15.00, 1.50, 75.00)
    } else if m.contains("sonnet") {
        (3.00, 0.30, 15.00)
    } else if m.contains("gemini") && m.contains("flash") {
        (0.15, 0.0375, 0.60)
    } else if m.contains("gemini") {
        (1.25, 0.31, 10.00)
    } else if m.contains("deepseek") {
        (0.27, 0.07, 1.10)
    } else {
        (1.00, 0.25, 4.00)
    }
}

pub fn estimate_cost_usd(model: &str, prompt: u64, cached: u64, completion: u64) -> f64 {
    let (in_rate, cache_rate, out_rate) = model_rates_per_m(model);
    let uncached = prompt.saturating_sub(cached) as f64;
    let cached_f = cached.min(prompt) as f64;
    let comp_f = completion as f64;
    (uncached * in_rate + cached_f * cache_rate + comp_f * out_rate) / 1_000_000.0
}

#[derive(Default)]
pub struct Ledger {
    by_role: Mutex<BTreeMap<String, RoleTotals>>,
}

impl Ledger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(
        &self,
        role: &str,
        model: &str,
        prompt: u64,
        completion: u64,
        cached: u64,
        preamble_est: u64,
    ) {
        let mut map = self.by_role.lock().unwrap();
        let entry = map.entry(role.to_string()).or_insert_with(|| RoleTotals {
            model: model.to_string(),
            ..Default::default()
        });
        entry.model = model.to_string();
        entry.calls += 1;
        entry.prompt += prompt;
        entry.completion += completion;
        entry.cached += cached;
        entry.preamble_est += preamble_est;
        entry.est_cost_usd += estimate_cost_usd(model, prompt, cached, completion);
    }

    /// Records token deltas computed from `Usage::json()` snapshots before and after a role executes.
    pub fn record_delta(&self, role: &str, model: &str, before: &Value, after: &Value) {
        let diff = |k: &str| {
            after[k].as_u64().unwrap_or(0).saturating_sub(before[k].as_u64().unwrap_or(0))
        };
        self.record(
            role,
            model,
            diff("prompt"),
            diff("completion"),
            diff("cached"),
            diff("preamble_est"),
        );
    }

    pub fn summary(&self) -> Value {
        let map = self.by_role.lock().unwrap();
        let mut total_prompt = 0u64;
        let mut total_completion = 0u64;
        let mut total_cached = 0u64;
        let mut total_preamble = 0u64;
        let mut total_cost = 0.0f64;
        for v in map.values() {
            total_prompt += v.prompt;
            total_completion += v.completion;
            total_cached += v.cached;
            total_preamble += v.preamble_est;
            total_cost += v.est_cost_usd;
        }
        let cache_hit_pct = if total_prompt == 0 {
            0.0
        } else {
            ((total_cached as f64 / total_prompt as f64) * 10000.0).round() / 100.0
        };
        json!({
            "by_role": *map,
            "prompt": total_prompt,
            "completion": total_completion,
            "cached": total_cached,
            "cache_hit_pct": cache_hit_pct,
            "preamble_est": total_preamble,
            "total": total_prompt + total_completion,
            "est_cost_usd": (total_cost * 1_000_000.0).round() / 1_000_000.0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregates_by_role_and_estimates_cost() {
        let ledger = Ledger::new();
        ledger.record("worker", "kiro/claude-haiku-4.5", 10_000, 1_000, 8_000, 500);
        ledger.record("worker", "kiro/claude-haiku-4.5", 10_000, 1_000, 9_000, 500);
        ledger.record("verifier", "kiro/gemini-2.5-pro", 5_000, 500, 0, 200);

        let s = ledger.summary();
        assert_eq!(s["prompt"], 25_000);
        assert_eq!(s["completion"], 2_500);
        assert_eq!(s["cached"], 17_000);
        assert_eq!(s["cache_hit_pct"], 68.0);
        assert_eq!(s["by_role"]["worker"]["calls"], 2);
        assert!(s["est_cost_usd"].as_f64().unwrap() > 0.0);
    }
}
