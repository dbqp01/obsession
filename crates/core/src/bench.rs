//! Three-arm forge benchmark (`bare`, `neutral`, `oficio`) with pass^k, bootstrap CI,
//! deterministic code checks, blind alternating pairwise judge, and SHA-256 task fingerprinting.
use crate::guards;
use crate::item::{Check, Item};
use crate::llm::{ChatBackend, ToolChoice, Usage, extract_json};
use crate::oficio::LoadedOficio;
use crate::run::{RunOptions, run_code_checks, run_oficio_with_options};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchTask {
    pub id: String,
    pub prompt: String,
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub checks: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arm {
    Bare,
    Neutral,
    Oficio,
}

impl Arm {
    pub fn as_str(&self) -> &'static str {
        match self {
            Arm::Bare => "bare",
            Arm::Neutral => "neutral",
            Arm::Oficio => "oficio",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArmMetrics {
    pub pass_rate: f64,
    pub pass_pow_k: f64,
    pub avg_tokens: f64,
    pub cost_per_solved: f64,
    pub verified_items: usize,
    pub unverified_items: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairwiseWins {
    pub oficio: usize,
    pub neutral: usize,
    pub tie: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchReport {
    pub oficio_id: String,
    pub set: String,
    pub tasks_sha256: String,
    pub runs_per_task: usize,
    pub arms: BTreeMap<String, ArmMetrics>,
    pub paired_diff: f64,
    pub bootstrap_ci_95: (f64, f64),
    pub pairwise_wins: PairwiseWins,
}

/// Pure-Rust SHA-256 hex digest for pinning benchmark task sets without extra dependencies.
pub fn tasks_fingerprint(tasks_json: &str) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bytes = tasks_json.as_bytes();
    let bit_len = (bytes.len() as u64) * 8;
    let mut msg = bytes.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

pub fn pass_pow_k(passes: usize, total: usize, k: usize) -> f64 {
    if total == 0 {
        return 0.0;
    }
    (passes as f64 / total as f64).powi(k.max(1) as i32)
}

/// Deterministic paired bootstrap 95% CI using an LCG PRNG.
pub fn paired_bootstrap_ci(diffs: &[f64], iters: usize, seed: u64) -> (f64, f64) {
    if diffs.is_empty() || iters == 0 {
        return (0.0, 0.0);
    }
    let mut state = seed | 1;
    let mut means = Vec::with_capacity(iters);
    let n = diffs.len();
    for _ in 0..iters {
        let mut sum = 0.0;
        for _ in 0..n {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let idx = ((state >> 33) as usize) % n;
            sum += diffs[idx];
        }
        means.push(sum / n as f64);
    }
    means.sort_by(|a, b| a.total_cmp(b));
    let lo_idx = ((iters as f64) * 0.025).floor() as usize;
    let hi_idx = (((iters as f64) * 0.975).ceil() as usize).min(iters - 1);
    (means[lo_idx], means[hi_idx])
}

fn run_single_prompt(
    backend: &dyn ChatBackend,
    model: &str,
    system: &str,
    prompt: &str,
    usage: &Usage,
) -> Result<(Value, u64), String> {
    if usage.spent() {
        return Err("se alcanzó el tope explícito de tokens (OBSESSION_MAX_TOKENS)".into());
    }
    let before = usage.total();
    let clean_sys = guards::strip_html_comments(system);
    let mut msgs = Vec::new();
    if !clean_sys.is_empty() {
        msgs.push(json!({"role": "system", "content": clean_sys}));
    }
    msgs.push(json!({"role": "user", "content": prompt}));
    let msg = backend.chat_tools(model, &msgs, &[], ToolChoice::Auto, usage)?;
    let content = msg["content"].as_str().unwrap_or("");
    let val = extract_json(content).unwrap_or_else(|| json!({"answer": content}));
    Ok((val, usage.total().saturating_sub(before)))
}

fn code_pass_for_plain_arm(output: &Value) -> bool {
    let answer = output["answer"].as_str().unwrap_or("");
    let has_text = !answer.trim().is_empty();
    let has_cites = output
        .get("claims")
        .and_then(Value::as_array)
        .is_some_and(|arr| !arr.is_empty());
    has_text && has_cites
}

/// Runs the three-arm benchmark (`bare`, `neutral`, `oficio`) over `set_name` (`"search"` or `"held_out"`).
pub fn run_bench(
    backend: &dyn ChatBackend,
    oficio: &LoadedOficio,
    set_name: &str,
    runs_per_task: usize,
    reopen: &(dyn Fn(&Item) -> Check + Sync),
) -> Result<BenchReport, String> {
    let tasks_spec = oficio
        .spec
        .tasks
        .as_ref()
        .ok_or("el oficio no declara `tasks` para benchmark")?;
    let tasks_rel = match set_name {
        "search" => &tasks_spec.search,
        "held_out" => &tasks_spec.held_out,
        other => return Err(format!("conjunto desconocido `{other}`; usa `search` o `held_out`")),
    };
    let tasks_raw = oficio.read_rel(tasks_rel)?;
    let tasks_sha256 = tasks_fingerprint(&tasks_raw);
    let tasks: Vec<BenchTask> =
        serde_json::from_str(&tasks_raw).map_err(|e| format!("tareas inválidas en `{tasks_rel}`: {e}"))?;
    if tasks.is_empty() {
        return Err("el conjunto de tareas está vacío".into());
    }

    let neutral_prompt = match &oficio.spec.arms {
        Some(a) => oficio.read_rel(&a.neutral)?,
        None => String::new(),
    };
    let judge_prompt = match &oficio.spec.prompts.judge {
        Some(j) => oficio.read_rel(j)?,
        None => "Compara las respuestas A y B. Responde JSON {\"winner\":\"A\"|\"B\"|\"tie\",\"reason\":\"...\"}.".into(),
    };

    let k = runs_per_task.max(1);
    let mut bare_task_passes = vec![0usize; tasks.len()];
    let mut bare_tokens = 0u64;
    let mut neutral_task_passes = vec![0usize; tasks.len()];
    let mut neutral_tokens = 0u64;
    let mut oficio_task_passes = vec![0usize; tasks.len()];
    let mut oficio_tokens = 0u64;
    let mut oficio_verified = 0usize;
    let mut oficio_unverified = 0usize;

    let mut diffs = Vec::new();
    let mut wins = PairwiseWins { oficio: 0, neutral: 0, tie: 0 };
    let total_runs = tasks.len() * k;
    let oficio_opts = RunOptions {
        enable_mcp_workers: !oficio.manifest.mcp_servers.is_empty(),
        ..Default::default()
    };
    let judge_model = if !oficio.spec.roles.judge.eq_ignore_ascii_case(oficio.worker_model()) {
        oficio.spec.roles.judge.as_str()
    } else {
        oficio.verifier_model()
    };

    let usage = Usage::from_env();

    for (t_idx, task) in tasks.iter().enumerate() {
        for r_idx in 0..k {
            // Arm 1: Bare
            let (bare_out, b_tok) = run_single_prompt(backend, oficio.worker_model(), "", &task.prompt, &usage)?;
            bare_tokens += b_tok;
            if code_pass_for_plain_arm(&bare_out) {
                bare_task_passes[t_idx] += 1;
            }

            // Arm 2: Neutral placebo
            let (neutral_out, n_tok) =
                run_single_prompt(backend, oficio.worker_model(), &neutral_prompt, &task.prompt, &usage)?;
            neutral_tokens += n_tok;
            let neutral_ok = code_pass_for_plain_arm(&neutral_out);
            if neutral_ok {
                neutral_task_passes[t_idx] += 1;
            }

            // Arm 3: Full Oficio (with its declared MCP tools enabled)
            let report = run_oficio_with_options(backend, oficio, &task.prompt, None, reopen, &oficio_opts, |_| {})?;
            oficio_tokens += report.usage["total"].as_u64().unwrap_or(0);
            oficio_verified += report.verified.len();
            oficio_unverified += report.unverified.len();
            let oficio_ok = run_code_checks(oficio, &report).is_empty() && !report.verified.is_empty();
            if oficio_ok {
                oficio_task_passes[t_idx] += 1;
            }

            // Blind pairwise judge with deterministic alternating A/B order
            let oficio_is_a = (t_idx + r_idx).is_multiple_of(2);
            let (a_payload, b_payload) = if oficio_is_a {
                (&report.draft, &neutral_out)
            } else {
                (&neutral_out, &report.draft)
            };
            let judge_in = json!({
                "task": task.prompt,
                "A": a_payload,
                "B": b_payload,
            });
            let (j_out, _) =
                run_single_prompt(backend, judge_model, &judge_prompt, &judge_in.to_string(), &usage)?;
            let winner = j_out["winner"].as_str().unwrap_or("tie");
            let pair_score = match (winner, oficio_is_a) {
                ("A", true) | ("B", false) => {
                    wins.oficio += 1;
                    1.0
                }
                ("B", true) | ("A", false) => {
                    wins.neutral += 1;
                    -1.0
                }
                _ => {
                    wins.tie += 1;
                    0.0
                }
            };
            let code_diff = (oficio_ok as i32 - neutral_ok as i32) as f64;
            diffs.push((code_diff + pair_score) / 2.0);
        }
    }

    let mk_metrics = |task_passes: &[usize], tokens: u64, ver: usize, unver: usize| {
        let passes: usize = task_passes.iter().sum();
        let mean_pass_pow_k = task_passes
            .iter()
            .map(|&p| pass_pow_k(p, k, k))
            .sum::<f64>()
            / task_passes.len().max(1) as f64;
        ArmMetrics {
            pass_rate: passes as f64 / total_runs as f64,
            pass_pow_k: mean_pass_pow_k,
            avg_tokens: tokens as f64 / total_runs as f64,
            cost_per_solved: if passes == 0 { 0.0 } else { tokens as f64 / passes as f64 },
            verified_items: ver,
            unverified_items: unver,
        }
    };

    let mut arms = BTreeMap::new();
    arms.insert(Arm::Bare.as_str().into(), mk_metrics(&bare_task_passes, bare_tokens, 0, 0));
    arms.insert(Arm::Neutral.as_str().into(), mk_metrics(&neutral_task_passes, neutral_tokens, 0, 0));
    arms.insert(
        Arm::Oficio.as_str().into(),
        mk_metrics(&oficio_task_passes, oficio_tokens, oficio_verified, oficio_unverified),
    );

    let paired_diff = diffs.iter().sum::<f64>() / diffs.len() as f64;
    let bootstrap_ci_95 = paired_bootstrap_ci(&diffs, 1000, 42);

    Ok(BenchReport {
        oficio_id: oficio.spec.id.clone(),
        set: set_name.to_string(),
        tasks_sha256,
        runs_per_task: k,
        arms,
        paired_diff,
        bootstrap_ci_95,
        pairwise_wins: wins,
    })
}

/// Compares two saved benchmark reports, rejecting comparisons across mismatched task fingerprints.
pub fn compare_reports(a: &BenchReport, b: &BenchReport) -> Result<String, String> {
    if a.tasks_sha256 != b.tasks_sha256 {
        return Err(format!(
            "huellas de tareas distintas ({} vs {}): no se pueden comparar corridas de conjuntos diferentes",
            a.tasks_sha256, b.tasks_sha256
        ));
    }
    let a_of = a.arms.get("oficio").ok_or("reporte A sin brazo `oficio`")?;
    let b_of = b.arms.get("oficio").ok_or("reporte B sin brazo `oficio`")?;
    Ok(format!(
        "set={} sha256={}\npass_rate: {:.3} -> {:.3}\npass^k: {:.3} -> {:.3}\ncost_per_solved_tokens: {:.1} -> {:.1}",
        a.set,
        a.tasks_sha256,
        a_of.pass_rate,
        b_of.pass_rate,
        a_of.pass_pow_k,
        b_of.pass_pow_k,
        a_of.cost_per_solved,
        b_of.cost_per_solved,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oficio::load_package;
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct AlternatingBenchBackend {
        judge_prompts: Mutex<Vec<String>>,
        replies: Mutex<HashMap<String, Vec<Value>>>,
    }

    impl ChatBackend for AlternatingBenchBackend {
        fn chat_tools(
            &self,
            model: &str,
            messages: &[Value],
            _: &[Value],
            _: ToolChoice,
            usage: &Usage,
        ) -> Result<Value, String> {
            usage.add(&json!({"usage": {"prompt_tokens": 40, "completion_tokens": 10}}));
            let last = messages.last().and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
            if last.contains("\"A\"") && last.contains("\"B\"") {
                self.judge_prompts.lock().unwrap().push(last);
                let parsed: Value = serde_json::from_str(
                    self.judge_prompts.lock().unwrap().last().unwrap(),
                )
                .unwrap();
                let winner = if parsed["A"]["answer"].as_str().unwrap_or("").contains("OFICIO_WIN") {
                    "A"
                } else {
                    "B"
                };
                return Ok(json!({"role": "assistant", "content": json!({"winner": winner, "reason": "citado"}).to_string()}));
            }
            if model == "gemini" {
                return Ok(json!({"role": "assistant", "content": r#"{"ok":true}"#}));
            }
            let mut map = self.replies.lock().unwrap();
            let q = map.get_mut(model).unwrap();
            Ok(q.remove(0))
        }
    }

    #[test]
    fn runs_three_arms_alternating_judge_and_rejects_mismatched_fingerprint() {
        let dir = std::env::temp_dir().join(format!("obsession-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("prompts")).unwrap();
        std::fs::create_dir_all(dir.join("tasks")).unwrap();
        std::fs::write(dir.join("prompts/planner.md"), "Plan").unwrap();
        std::fs::write(dir.join("prompts/integrar.md"), "Integra").unwrap();
        std::fs::write(dir.join("prompts/verifier.md"), "Verifica").unwrap();
        std::fs::write(dir.join("prompts/judge.md"), "Juzga A vs B").unwrap();
        std::fs::write(dir.join("prompts/neutral.md"), "Responde con claridad.").unwrap();
        std::fs::write(
            dir.join("tasks/held_out.json"),
            r#"[{"id":"t1","prompt":"Pregunta 1","topic":"A"}]"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("tasks/search.json"),
            r#"[{"id":"s1","prompt":"Pregunta 0","topic":"B"}]"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("obsession-package.json"),
            r#"{
                "name": "inv",
                "version": "0.1.0",
                "oficio": {
                    "id": "inv",
                    "prompts": {
                        "planner": "prompts/planner.md",
                        "integrar": "prompts/integrar.md",
                        "verifier": "prompts/verifier.md",
                        "judge": "prompts/judge.md"
                    },
                    "recheck": [{ "kind": "contains", "attr": "quote", "check_field": "text" }],
                    "roles": { "worker": "haiku", "planner": "opus", "judge": "opus", "verifier": "gemini" },
                    "max_rounds": 1,
                    "tasks": { "search": "tasks/search.json", "held_out": "tasks/held_out.json" },
                    "arms": { "neutral": "prompts/neutral.md" }
                }
            }"#,
        )
        .unwrap();

        let m = load_package(&dir).unwrap();
        let oficio = LoadedOficio { root: dir.clone(), spec: m.oficio.clone().unwrap(), manifest: m };

        let msg = |v: Value| json!({"role": "assistant", "content": v.to_string()});
        let mut replies = HashMap::new();
        // 2 runs over 1 task: each run calls bare (haiku), neutral (haiku), worker (haiku)
        replies.insert(
            "haiku".into(),
            vec![
                msg(json!({"answer": "bare 1"})),
                msg(json!({"answer": "neutral 1"})),
                msg(json!({"items": [{"id": "i1", "source": "web", "url": "https://ok.test", "quote": "evidencia"}]})),
                msg(json!({"answer": "bare 2"})),
                msg(json!({"answer": "neutral 2"})),
                msg(json!({"items": [{"id": "i1", "source": "web", "url": "https://ok.test", "quote": "evidencia"}]})),
            ],
        );
        // Each oficio run calls opus for planner + integrar
        replies.insert(
            "opus".into(),
            vec![
                msg(json!({"goal_real": "g", "pieces": [{"id": "p1", "brief": "b", "done_when": "d"}]})),
                msg(json!({"answer": "OFICIO_WIN 1\n\n## Sin evidencia\nNada.", "claims": [{"text": "c", "cites": ["i1"]}], "unsupported": [], "missing": []})),
                msg(json!({"goal_real": "g", "pieces": [{"id": "p1", "brief": "b", "done_when": "d"}]})),
                msg(json!({"answer": "OFICIO_WIN 2\n\n## Sin evidencia\nNada.", "claims": [{"text": "c", "cites": ["i1"]}], "unsupported": [], "missing": []})),
            ],
        );

        let backend = AlternatingBenchBackend {
            judge_prompts: Mutex::new(vec![]),
            replies: Mutex::new(replies),
        };
        let reopen = |_: &Item| Check::Ok(json!({"text": "Texto con EVIDENCIA real."}));
        let report = run_bench(&backend, &oficio, "held_out", 2, &reopen).unwrap();

        assert_eq!(report.pairwise_wins.oficio, 2);
        assert_eq!(report.arms["oficio"].pass_rate, 1.0);
        assert_eq!(report.arms["oficio"].pass_pow_k, 1.0);
        assert!(report.paired_diff > 0.5);

        // Verify A/B order alternated between run 0 and run 1
        let prompts = backend.judge_prompts.lock().unwrap();
        let j0: Value = serde_json::from_str(&prompts[0]).unwrap();
        let j1: Value = serde_json::from_str(&prompts[1]).unwrap();
        assert!(j0["A"]["answer"].as_str().unwrap().contains("OFICIO_WIN"));
        assert!(j1["B"]["answer"].as_str().unwrap().contains("OFICIO_WIN"));

        // Mismatched fingerprint rejection
        let mut other = report.clone();
        other.tasks_sha256 = "0000".into();
        assert!(compare_reports(&report, &other).is_err());
        assert!(compare_reports(&report, &report).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
