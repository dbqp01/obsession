//! Generic multi-piece run loop (Requirement 3, 4 & long-horizon checkpoints).
//! Planner (frozen contract) -> Parallel waves -> Deterministic recheck -> Integrar -> Independent Verifier (no profile) -> Revision/Rounds.
use crate::guards::{self, GuardHook};
use crate::hooks::HookRegistry;
use crate::item::{Check, Item, ItemStatus, apply_recheck};
use crate::kernel::{DEFAULT_CONTEXT_BUDGET_BYTES, KernelConfig, run_loop_with_usage};
use crate::ledger::Ledger;
use crate::llm::{ChatBackend, ToolChoice, Usage, extract_json};
use crate::mcp;
use crate::oficio::LoadedOficio;
use crate::tools::ToolBox;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PieceSpec {
    pub id: String,
    pub brief: String,
    pub done_when: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub expert: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Contract {
    pub goal_real: String,
    pub pieces: Vec<PieceSpec>,
    #[serde(default)]
    pub unknowns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunReport {
    pub oficio_id: String,
    pub contract: Contract,
    pub draft: Value,
    pub verdict: Value,
    pub verified: Vec<Item>,
    pub unverified: Vec<Item>,
    pub blocked: Vec<Item>,
    pub rounds: usize,
    pub usage: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunCheckpoint {
    pub run_id: String,
    pub oficio_id: String,
    pub encargo: String,
    pub contract: Contract,
    pub frozen_hashes: HashMap<String, String>,
    pub completed_ids: Vec<String>,
    pub all_items: Vec<Item>,
    pub all_notes: Vec<Value>,
    pub round: usize,
    pub pending: Vec<PieceSpec>,
    /// Last integrated draft and verdict, so a spent token cap closes with them instead of losing the run.
    #[serde(default)]
    pub draft: Value,
    #[serde(default)]
    pub verdict: Value,
}

type ToolboxFactory<'a> = dyn Fn(&PieceSpec) -> Result<ToolBox, String> + Sync + 'a;

pub struct RunOptions<'a> {
    pub checkpoint_dir: Option<PathBuf>,
    pub max_worker_steps: usize,
    pub enable_mcp_workers: bool,
    pub toolbox_factory: Option<&'a ToolboxFactory<'a>>,
}

impl Default for RunOptions<'_> {
    fn default() -> Self {
        Self {
            checkpoint_dir: None,
            max_worker_steps: 12,
            enable_mcp_workers: false,
            toolbox_factory: None,
        }
    }
}

fn call_json(
    backend: &dyn ChatBackend,
    model: &str,
    system: &str,
    user: &str,
    usage: &Usage,
) -> Result<Value, String> {
    let clean_sys = guards::strip_html_comments(system);
    let mut msgs = vec![
        json!({"role": "system", "content": clean_sys}),
        json!({"role": "user", "content": user}),
    ];
    let mut last_err = String::new();
    // Retry once on invalid JSON with explicit repair feedback (design.md Error Handling).
    for attempt in 0..2 {
        if usage.spent() {
            return Err("se alcanzó el tope explícito de tokens (OBSESSION_MAX_TOKENS)".into());
        }
        let msg = backend.chat_tools(model, &msgs, &[], ToolChoice::Auto, usage)?;
        let content = msg["content"].as_str().unwrap_or("");
        if let Some(v) = extract_json(content) {
            return Ok(v);
        }
        let parse_err = serde_json::from_str::<Value>(content.trim())
            .err()
            .map(|e| e.to_string())
            .unwrap_or_else(|| "sin JSON".into());
        let tail: String = content.chars().rev().take(120).collect::<String>().chars().rev().collect();
        last_err = format!(
            "{model} no devolvió JSON ({parse_err}; len={}): {} ... {}",
            content.len(),
            content.chars().take(140).collect::<String>(),
            tail,
        );
        if attempt == 0 {
            msgs.push(json!({"role": "user", "content": format!(
                "Tu respuesta anterior no fue JSON válido ({parse_err}). Devuelve únicamente el objeto JSON completo, correctamente escapado y cerrado, sin recortar el análisis ni añadir texto fuera del JSON."
            )}));
        }
    }
    Err(last_err)
}

/// Parses optional YAML frontmatter (`--- ... ---`), returning `(prompt_rel_path, body_without_frontmatter)`.
fn split_expert_frontmatter(raw: &str) -> (Option<String>, &str) {
    let trimmed = raw.trim_start_matches('\u{feff}');
    let Some(rest) = trimmed.strip_prefix("---") else {
        return (None, raw);
    };
    let rest = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n')).unwrap_or(rest);
    let Some(end) = rest.find("\n---") else {
        return (None, raw);
    };
    let fm = &rest[..end];
    let after = &rest[end + 4..];
    let body = after.strip_prefix("\r\n").or_else(|| after.strip_prefix('\n')).unwrap_or(after);
    let mut prompt_rel = None;
    for line in fm.lines() {
        let l = line.trim();
        if let Some(val) = l.strip_prefix("prompt:") {
            let clean = val.trim().trim_matches('"').trim_matches('\'');
            if !clean.is_empty() {
                prompt_rel = Some(clean.to_string());
            }
        }
    }
    (prompt_rel, body.trim_start())
}

fn build_worker_system_prompt(oficio: &LoadedOficio) -> Result<String, String> {
    let mut parts = vec![crate::NUCLEO_PROMPT.to_string()];
    let mut loaded_prompts = HashSet::new();
    for rel in &oficio.manifest.experts {
        let raw = oficio.read_rel(rel)?;
        let (prompt_rel, body) = split_expert_frontmatter(&raw);
        if let Some(pr) = prompt_rel
            && loaded_prompts.insert(pr.clone())
        {
            parts.push(oficio.read_rel(&pr)?);
        }
        if !body.trim().is_empty() {
            parts.push(body.to_string());
        }
    }
    for rel in &oficio.manifest.skills {
        parts.push(oficio.read_rel(rel)?);
    }
    Ok(parts.join("\n\n"))
}

fn build_mcp_toolbox(oficio: &LoadedOficio) -> Result<Option<ToolBox>, String> {
    if oficio.manifest.mcp_servers.is_empty() {
        return Ok(None);
    }
    let mut tb = ToolBox::empty(&oficio.root);
    let mut names: Vec<&String> = oficio.manifest.mcp_servers.keys().collect();
    names.sort();
    for name in names {
        let client = mcp::Client::from_package_config(&oficio.root, &oficio.manifest.mcp_servers[name])
            .map_err(|e| format!("falló al iniciar MCP `{name}`: {e}"))?;
        tb.attach_mcp(name, client)
            .map_err(|e| format!("falló `tools/list` en MCP `{name}`: {e}"))?;
    }
    Ok(Some(tb))
}

fn save_checkpoint(dir: Option<&Path>, ckpt: &RunCheckpoint) -> Result<(), String> {
    let Some(dir) = dir else { return Ok(()) };
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join("checkpoint.json");
    let tmp = dir.join("checkpoint.json.tmp");
    let body = serde_json::to_string_pretty(ckpt).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, body).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn load_checkpoint(path: &Path) -> Result<RunCheckpoint, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("checkpoint inválido: {e}"))
}

fn build_prior_context(items: &[Item], notes: &[Value]) -> Value {
    let mut tried_urls: Vec<&str> = Vec::new();
    let mut blocked_urls: Vec<Value> = Vec::new();
    for it in items {
        if matches!(it.status, ItemStatus::Blocked(_)) {
            if let ItemStatus::Blocked(reason) = &it.status {
                blocked_urls.push(json!({"url": it.url, "reason": reason}));
            }
        } else {
            tried_urls.push(&it.url);
        }
    }
    let mut open_questions: Vec<Value> = Vec::new();
    for n in notes {
        if let Some(arr) = n.get("open_questions").and_then(Value::as_array) {
            for q in arr {
                if open_questions.len() < 12 {
                    open_questions.push(q.clone());
                }
            }
        }
    }
    json!({
        "tried_urls": tried_urls,
        "blocked_urls": blocked_urls,
        "open_questions": open_questions,
    })
}

/// Runs a complete domain-neutral `oficio` over `encargo` with default options.
pub fn run_oficio(
    backend: &dyn ChatBackend,
    oficio: &LoadedOficio,
    encargo: &str,
    perfil: Option<&str>,
    reopen: &(dyn Fn(&Item) -> Check + Sync),
    on_event: impl FnMut(Value),
) -> Result<RunReport, String> {
    run_oficio_with_options(backend, oficio, encargo, perfil, reopen, &RunOptions::default(), on_event)
}

/// Runs a complete domain-neutral `oficio` over `encargo` with long-horizon checkpoints & worker tools.
pub fn run_oficio_with_options(
    backend: &dyn ChatBackend,
    oficio: &LoadedOficio,
    encargo: &str,
    perfil: Option<&str>,
    reopen: &(dyn Fn(&Item) -> Check + Sync),
    opts: &RunOptions<'_>,
    mut on_event: impl FnMut(Value),
) -> Result<RunReport, String> {
    guards::assert_verifier_independent(
        oficio.worker_model(),
        oficio.planner_model(),
        oficio.verifier_model(),
    )?;

    let usage = Usage::from_env();
    let ledger = Ledger::new();
    let nucleo = crate::NUCLEO_PROMPT;
    let planner_prompt = format!("{nucleo}\n\n{}", oficio.read_rel(&oficio.spec.prompts.planner)?);

    // 1. Planner -> frozen contract (with Perfil if present)
    let mut planner_input = json!({ "encargo": encargo });
    if let Some(p) = perfil {
        planner_input["perfil"] = json!(p);
    }
    let before = usage.json();
    let contract_val = call_json(
        backend,
        oficio.planner_model(),
        &planner_prompt,
        &planner_input.to_string(),
        &usage,
    )?;
    ledger.record_delta("planner", oficio.planner_model(), &before, &usage.json());

    let contract: Contract = serde_json::from_value(contract_val)
        .map_err(|e| format!("contrato de planner inválido: {e}"))?;

    let frozen_hashes: HashMap<String, String> = contract
        .pieces
        .iter()
        .map(|p| (p.id.clone(), guards::freeze_hash(&p.done_when)))
        .collect();
    on_event(json!({"type": "contract_frozen", "pieces": contract.pieces.len(), "goal_real": contract.goal_real}));

    let ckpt = RunCheckpoint {
        run_id: format!("run-{}", std::process::id()),
        oficio_id: oficio.spec.id.clone(),
        encargo: encargo.to_string(),
        contract: contract.clone(),
        frozen_hashes,
        completed_ids: Vec::new(),
        all_items: Vec::new(),
        all_notes: Vec::new(),
        round: 1,
        pending: contract.pieces.clone(),
        draft: Value::Null,
        verdict: Value::Null,
    };
    save_checkpoint(opts.checkpoint_dir.as_deref(), &ckpt)?;

    execute_from_checkpoint(backend, oficio, ckpt, perfil, reopen, opts, &usage, &ledger, on_event)
}

/// Resumes a previously checkpointed run, verifying frozen `done_when` hashes before continuing.
pub fn resume_oficio(
    backend: &dyn ChatBackend,
    oficio: &LoadedOficio,
    checkpoint_path: &Path,
    perfil: Option<&str>,
    reopen: &(dyn Fn(&Item) -> Check + Sync),
    opts: &RunOptions<'_>,
    on_event: impl FnMut(Value),
) -> Result<RunReport, String> {
    guards::assert_verifier_independent(
        oficio.worker_model(),
        oficio.planner_model(),
        oficio.verifier_model(),
    )?;
    let ckpt = load_checkpoint(checkpoint_path)?;
    if ckpt.oficio_id != oficio.spec.id {
        return Err(format!(
            "el checkpoint pertenece a `{}`, no a `{}`",
            ckpt.oficio_id, oficio.spec.id
        ));
    }
    for p in &ckpt.contract.pieces {
        if let Some(expected) = ckpt.frozen_hashes.get(&p.id) {
            guards::assert_frozen(&p.done_when, expected)?;
        }
    }
    let usage = Usage::from_env();
    let ledger = Ledger::new();
    execute_from_checkpoint(backend, oficio, ckpt, perfil, reopen, opts, &usage, &ledger, on_event)
}

struct RunCtx<'a> {
    backend: &'a dyn ChatBackend,
    oficio: &'a LoadedOficio,
    perfil: Option<&'a str>,
    reopen: &'a (dyn Fn(&Item) -> Check + Sync),
    opts: &'a RunOptions<'a>,
    usage: &'a Usage,
    ledger: &'a Ledger,
    worker_prompt: &'a str,
    integrar_prompt: &'a str,
    env_secrets: &'a [String],
    shared_mcp_tb: Option<&'a ToolBox>,
}

struct WaveState<'a> {
    ckpt: &'a mut RunCheckpoint,
    completed_ids: &'a mut HashSet<String>,
    seen_item_ids: &'a mut HashSet<String>,
}

fn run_piece(
    ctx: &RunCtx<'_>,
    run_id: &str,
    goal_real: &str,
    round: usize,
    prior_ctx: Option<&Value>,
    piece: &PieceSpec,
) -> Result<(Vec<Item>, Value), String> {
    let mut input = json!({
        "goal_real": goal_real,
        "piece": piece,
    });
    if let Some(p) = ctx.perfil {
        input["perfil"] = json!(p);
    }
    if let Some(prior) = prior_ctx {
        input["prior_context"] = prior.clone();
    }

    let maybe_tb = if let Some(factory) = ctx.opts.toolbox_factory {
        Some(factory(piece)?)
    } else {
        ctx.shared_mcp_tb.cloned()
    };

    let out = if let Some(mut tb) = maybe_tb {
        let mut hooks = HookRegistry::new();
        hooks.add(GuardHook::new(tb.irreversible_names(), ctx.env_secrets.to_vec()));
        let cfg = KernelConfig {
            session_id: format!("{run_id}-{}-r{round}", piece.id),
            cwd: ctx.oficio.root.to_string_lossy().into_owned(),
            model: ctx.oficio.worker_model().to_string(),
            system_prompt: ctx.worker_prompt.to_string(),
            max_steps: ctx.opts.max_worker_steps.max(1),
        };
        let res = run_loop_with_usage(
            ctx.backend,
            &mut tb,
            &hooks,
            &cfg,
            &input.to_string(),
            DEFAULT_CONTEXT_BUDGET_BYTES,
            ctx.usage,
            |_| {},
            |_, _| false,
        )?;
        extract_json(&res.final_text).ok_or_else(|| {
            format!(
                "worker `{}` no devolvió JSON: {}",
                piece.id,
                res.final_text.chars().take(200).collect::<String>()
            )
        })?
    } else {
        call_json(
            ctx.backend,
            ctx.oficio.worker_model(),
            ctx.worker_prompt,
            &input.to_string(),
            ctx.usage,
        )?
    };

    let items: Vec<Item> = out
        .get("items")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|e| format!("items inválidos en pieza {}: {e}", piece.id))?
        .unwrap_or_default();
    Ok((items, out))
}

fn run_wave(
    ctx: &RunCtx<'_>,
    state: &mut WaveState<'_>,
    ready: &[PieceSpec],
    round: usize,
    warm_first: bool,
    prior_ctx: Option<&Value>,
    on_event: &mut impl FnMut(Value),
) -> Result<(usize, bool), String> {
    let run_id = state.ckpt.run_id.as_str();
    let goal_real = state.ckpt.contract.goal_real.as_str();

    let before_w = ctx.usage.json();
    let mut wave_results: Vec<Result<(Vec<Item>, Value), String>> = Vec::with_capacity(ready.len());
    // Warm prefix cache with piece 0 on round 1 wave 1 before fanning out siblings.
    let parallel_slice = if warm_first && ready.len() > 1 {
        wave_results.push(run_piece(ctx, run_id, goal_real, round, prior_ctx, &ready[0]));
        &ready[1..]
    } else {
        ready
    };
    let rest: Vec<Result<(Vec<Item>, Value), String>> = std::thread::scope(|s| {
        let handles: Vec<_> = parallel_slice
            .iter()
            .map(|piece| s.spawn(|| run_piece(ctx, run_id, goal_real, round, prior_ctx, piece)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err("hilo de pieza falló".into())))
            .collect()
    });
    wave_results.extend(rest);
    ctx.ledger.record_delta("worker", ctx.oficio.worker_model(), &before_w, &ctx.usage.json());

    let mut new_verified = 0usize;
    let mut had_blocked = false;
    for (piece, res) in ready.iter().zip(wave_results) {
        match res {
            Ok((mut items, raw)) => {
                let (mut p_ver, mut p_fail, mut p_blk) = (0usize, 0usize, 0usize);
                for item in &mut items {
                    item.attrs
                        .entry("piece_id".to_string())
                        .or_insert_with(|| json!(piece.id));
                    if !state.seen_item_ids.insert(item.id.clone()) {
                        let mut unique = format!("{}-{}", piece.id, item.id);
                        let mut n = 2usize;
                        while !state.seen_item_ids.insert(unique.clone()) {
                            unique = format!("{}-{}-{n}", piece.id, item.id);
                            n += 1;
                        }
                        item.id = unique;
                    }
                    let check = (ctx.reopen)(item);
                    apply_recheck(&ctx.oficio.spec.recheck, item, &check);
                    match item.status {
                        ItemStatus::Verified => {
                            new_verified += 1;
                            p_ver += 1;
                        }
                        ItemStatus::Blocked(_) => {
                            had_blocked = true;
                            p_blk += 1;
                        }
                        ItemStatus::Failed(_) | ItemStatus::Pending => p_fail += 1,
                    }
                }
                on_event(json!({
                    "type": "piece_done",
                    "round": round,
                    "piece": piece.id,
                    "items": items.len(),
                    "verified": p_ver,
                    "failed": p_fail,
                    "blocked": p_blk,
                }));
                state.ckpt.all_items.extend(items);
                state.ckpt.all_notes.push(raw);
            }
            Err(e) => {
                on_event(json!({"type": "piece_error", "round": round, "piece": piece.id, "error": e}));
            }
        }
        state.completed_ids.insert(piece.id.clone());
        state.ckpt.completed_ids.push(piece.id.clone());
    }
    save_checkpoint(ctx.opts.checkpoint_dir.as_deref(), state.ckpt)?;
    Ok((new_verified, had_blocked))
}

fn collect_missing(
    draft: &Value,
    verdict: &Value,
    completed_ids: &HashSet<String>,
    round: usize,
) -> Vec<PieceSpec> {
    let mut missing: Vec<PieceSpec> = Vec::new();
    let mut missing_ids: HashSet<String> = HashSet::new();
    for src in [draft, verdict] {
        if let Some(arr) = src.get("missing").and_then(Value::as_array) {
            for m in arr {
                if let Ok(mut piece) = serde_json::from_value::<PieceSpec>(m.clone()) {
                    if completed_ids.contains(&piece.id) {
                        piece.id = format!("{}-r{round}", piece.id);
                    }
                    if missing_ids.insert(piece.id.clone()) {
                        missing.push(piece);
                    }
                }
            }
        }
    }
    missing
}

fn maybe_revise_draft(
    ctx: &RunCtx<'_>,
    ckpt: &RunCheckpoint,
    last_draft: &mut Value,
    last_verdict: &Value,
    round: usize,
    on_event: &mut impl FnMut(Value),
) {
    let needs_revision = last_verdict["ok"] == false
        || last_verdict
            .get("unsupported")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
    if !needs_revision || ctx.oficio.spec.prompts.integrar.is_none() {
        return;
    }
    let mut rev_in = json!({
        "contract": ckpt.contract,
        "draft": last_draft,
        "verdict": last_verdict,
        "items": ckpt.all_items,
        "revision_required": true,
    });
    if let Some(p) = ctx.perfil {
        rev_in["perfil"] = json!(p);
    }
    let before_r = ctx.usage.json();
    match call_json(
        ctx.backend,
        ctx.oficio.planner_model(),
        ctx.integrar_prompt,
        &rev_in.to_string(),
        ctx.usage,
    ) {
        Ok(revised) => {
            *last_draft = revised;
            on_event(json!({"type": "draft_revised", "round": round}));
        }
        Err(e) => {
            on_event(json!({"type": "draft_revision_failed", "round": round, "error": e}));
        }
    }
    ctx.ledger.record_delta("integrar", ctx.oficio.planner_model(), &before_r, &ctx.usage.json());
}

#[allow(clippy::too_many_arguments)]
fn execute_from_checkpoint(
    backend: &dyn ChatBackend,
    oficio: &LoadedOficio,
    mut ckpt: RunCheckpoint,
    perfil: Option<&str>,
    reopen: &(dyn Fn(&Item) -> Check + Sync),
    opts: &RunOptions<'_>,
    usage: &Usage,
    ledger: &Ledger,
    mut on_event: impl FnMut(Value),
) -> Result<RunReport, String> {
    let nucleo = crate::NUCLEO_PROMPT;
    let worker_prompt = build_worker_system_prompt(oficio)?;
    let integrar_prompt = match &oficio.spec.prompts.integrar {
        Some(p) => format!("{nucleo}\n\n{}", oficio.read_rel(p)?),
        None => nucleo.to_string(),
    };
    let verifier_prompt = format!("{nucleo}\n\n{}", oficio.read_rel(&oficio.spec.prompts.verifier)?);
    let env_secrets = guards::collect_env_secrets();

    // Build shared MCP toolbox once per run so parallel workers, waves, and rounds reuse the same child sessions and caches.
    let shared_mcp_tb = if opts.toolbox_factory.is_none() && opts.enable_mcp_workers {
        build_mcp_toolbox(oficio)?
    } else {
        None
    };

    let ctx = RunCtx {
        backend,
        oficio,
        perfil,
        reopen,
        opts,
        usage,
        ledger,
        worker_prompt: &worker_prompt,
        integrar_prompt: &integrar_prompt,
        env_secrets: &env_secrets,
        shared_mcp_tb: shared_mcp_tb.as_ref(),
    };

    let mut completed_ids: HashSet<String> = ckpt.completed_ids.iter().cloned().collect();
    let mut seen_item_ids: HashSet<String> = ckpt.all_items.iter().map(|i| i.id.clone()).collect();
    let mut last_draft = if ckpt.draft.is_null() { json!({}) } else { ckpt.draft.clone() };
    let mut last_verdict = if ckpt.verdict.is_null() { json!({}) } else { ckpt.verdict.clone() };
    let has_draft = |d: &Value| d["answer"].as_str().is_some_and(|a| !a.trim().is_empty());
    let mut rounds_done = ckpt.round.saturating_sub(1);
    let max_rounds = oficio.spec.max_rounds.max(1);

    for round in ckpt.round..=max_rounds {
        if usage.spent() && has_draft(&last_draft) {
            on_event(json!({"type": "budget_spent", "round": round}));
            break;
        }
        rounds_done = round;
        ckpt.round = round;
        for p in &ckpt.contract.pieces {
            if let Some(expected) = ckpt.frozen_hashes.get(&p.id) {
                guards::assert_frozen(&p.done_when, expected)?;
            }
        }

        let mut remaining: Vec<PieceSpec> = ckpt
            .pending
            .iter()
            .filter(|p| !completed_ids.contains(&p.id))
            .cloned()
            .collect();
        let pieces_ran = remaining.len();
        on_event(json!({"type": "round_start", "round": round, "pieces": pieces_ran}));

        let prior_ctx = (round > 1).then(|| build_prior_context(&ckpt.all_items, &ckpt.all_notes));
        let mut new_verified = 0usize;
        let mut had_blocked = false;
        let mut first_wave = true;

        while !remaining.is_empty() {
            let (ready, blocked_deps): (Vec<PieceSpec>, Vec<PieceSpec>) = remaining
                .into_iter()
                .partition(|p| p.depends_on.iter().all(|d| completed_ids.contains(d)));
            if ready.is_empty() {
                let stuck: Vec<&str> = blocked_deps.iter().map(|p| p.id.as_str()).collect();
                return Err(format!("dependencia circular o inexistente en piezas: [{}]", stuck.join(", ")));
            }
            let mut state = WaveState {
                ckpt: &mut ckpt,
                completed_ids: &mut completed_ids,
                seen_item_ids: &mut seen_item_ids,
            };
            let (w_ver, w_blk) = run_wave(
                &ctx,
                &mut state,
                &ready,
                round,
                round == 1 && first_wave,
                prior_ctx.as_ref(),
                &mut on_event,
            )?;
            new_verified += w_ver;
            had_blocked |= w_blk;
            first_wave = false;
            remaining = blocked_deps;
        }

        // 4. Integrar (frontier model, with Perfil)
        let mut integrar_in = json!({
            "contract": ckpt.contract,
            "items": ckpt.all_items,
            "notes": ckpt.all_notes,
        });
        if let Some(p) = perfil {
            integrar_in["perfil"] = json!(p);
        }
        let before_i = usage.json();
        let draft = call_json(backend, oficio.planner_model(), &integrar_prompt, &integrar_in.to_string(), usage);
        if draft.is_err() && usage.spent() && has_draft(&last_draft) {
            on_event(json!({"type": "budget_spent", "round": round}));
            break;
        }
        let prev_draft = std::mem::replace(&mut last_draft, draft?);
        ledger.record_delta("integrar", oficio.planner_model(), &before_i, &usage.json());
        on_event(json!({
            "type": "integrar_done",
            "round": round,
            "answer_chars": last_draft["answer"].as_str().map_or(0, str::len),
            "claims": last_draft["claims"].as_array().map_or(0, Vec::len),
        }));

        // 5. Verifier (independent model, STRICTLY WITHOUT Perfil!)
        let verifier_in = json!({
            "contract": ckpt.contract,
            "draft": last_draft,
            "items": ckpt.all_items,
        });
        let before_v = usage.json();
        let verdict = call_json(backend, oficio.verifier_model(), &verifier_prompt, &verifier_in.to_string(), usage);
        if verdict.is_err() && usage.spent() && has_draft(&prev_draft) {
            // An unverified new draft must not replace the last verified one.
            last_draft = prev_draft;
            on_event(json!({"type": "budget_spent", "round": round}));
            break;
        }
        last_verdict = verdict?;
        ckpt.draft = last_draft.clone();
        ckpt.verdict = last_verdict.clone();
        ledger.record_delta("verifier", oficio.verifier_model(), &before_v, &usage.json());
        on_event(json!({
            "type": "verifier_done",
            "round": round,
            "ok": last_verdict["ok"],
            "unsupported": last_verdict["unsupported"].as_array().map_or(0, Vec::len),
        }));

        // 6. Deduplicate `missing` and suffix any reused IDs so round 2+ never drops them silently.
        let missing = collect_missing(&last_draft, &last_verdict, &completed_ids, round);
        on_event(json!({
            "type": "round_end",
            "round": round,
            "new_verified": new_verified,
            "missing": missing.len()
        }));

        let stop_now = missing.is_empty() || (pieces_ran > 0 && new_verified == 0 && !had_blocked) || round >= max_rounds;
        if stop_now {
            maybe_revise_draft(&ctx, &ckpt, &mut last_draft, &last_verdict, round, &mut on_event);
            ckpt.pending = Vec::new();
            save_checkpoint(opts.checkpoint_dir.as_deref(), &ckpt)?;
            break;
        }
        ckpt.pending = missing;
        save_checkpoint(opts.checkpoint_dir.as_deref(), &ckpt)?;
    }

    let mut verified = Vec::new();
    let mut unverified = Vec::new();
    let mut blocked = Vec::new();
    for item in ckpt.all_items {
        match item.status {
            ItemStatus::Verified => verified.push(item),
            ItemStatus::Blocked(_) => blocked.push(item),
            ItemStatus::Failed(_) | ItemStatus::Pending => unverified.push(item),
        }
    }

    append_verified_references(&mut last_draft, &verified);

    Ok(RunReport {
        oficio_id: oficio.spec.id.clone(),
        contract: ckpt.contract,
        draft: last_draft,
        verdict: last_verdict,
        verified,
        unverified,
        blocked,
        rounds: rounds_done,
        usage: ledger.summary(),
    })
}

fn append_verified_references(draft: &mut Value, verified: &[Item]) {
    if verified.is_empty() {
        return;
    }
    let Some(ans) = draft.get("answer").and_then(Value::as_str) else {
        return;
    };
    if ans.contains("## Referencias verificadas") {
        return;
    }
    let mut out = String::from(ans.trim_end());
    out.push_str("\n\n## Referencias verificadas\n");
    for item in verified {
        let title = item
            .attrs
            .get("title")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&item.source);
        let level = item.attrs.get("evidence_level").and_then(Value::as_str).unwrap_or("");
        let party = item.attrs.get("party_evidence").and_then(Value::as_bool);
        let mut meta = Vec::new();
        if !level.is_empty() {
            meta.push(level.to_string());
        }
        if let Some(p) = party {
            meta.push(if p { "party_evidence=true".into() } else { "independiente".into() });
        }
        let suffix = if meta.is_empty() { String::new() } else { format!(" ({})", meta.join(", ")) };
        out.push_str(&format!("- `[{}]` [{}]({}){}\n", item.id, title, item.url, suffix));
    }
    draft["answer"] = json!(out);
}

fn canonical_host(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let trimmed = host.trim_end_matches('.');
    let canon = trimmed.strip_prefix("www.").unwrap_or(trimmed);
    (!canon.is_empty()).then(|| canon.to_string())
}

/// Deterministic post-run checks (code gates before any LLM judge).
pub fn run_code_checks(oficio: &LoadedOficio, report: &RunReport) -> Vec<String> {
    let mut failures = Vec::new();
    let verified_by_id: HashMap<&str, &Item> = report.verified.iter().map(|i| (i.id.as_str(), i)).collect();
    let blocked_ids: HashSet<&str> = report.blocked.iter().map(|i| i.id.as_str()).collect();

    for item in &report.verified {
        if !item.url.starts_with("https://") {
            failures.push(format!("item verificado `{}` no usa https: {}", item.id, item.url));
        }
        if item.status != ItemStatus::Verified {
            failures.push(format!("item `{}` en verified sin estado Verified", item.id));
        }
    }

    let mut contradicted_ids: HashSet<&str> = HashSet::new();

    if let Some(claims) = report.draft.get("claims").and_then(Value::as_array) {
        for (idx, claim) in claims.iter().enumerate() {
            let cites = claim.get("cites").and_then(Value::as_array);
            let Some(cites) = cites else {
                failures.push(format!("afirmación #{idx} sin arreglo `cites`"));
                continue;
            };
            if cites.is_empty() {
                failures.push(format!("afirmación #{idx} no cita ningún item"));
                continue;
            }
            let mut has_verified_cite = false;
            let mut supporting_verified_ids: HashSet<&str> = HashSet::new();
            for c in cites {
                let Some(cid) = c.as_str() else {
                    failures.push(format!("afirmación #{idx} contiene cita no textual"));
                    continue;
                };
                if verified_by_id.contains_key(cid) {
                    has_verified_cite = true;
                    supporting_verified_ids.insert(cid);
                } else if !blocked_ids.contains(cid) {
                    failures.push(format!("afirmación #{idx} cita item no verificado `{cid}`"));
                }
            }
            if !has_verified_cite {
                failures.push(format!("afirmación #{idx} solo cita fuentes bloqueadas o sin verificar"));
            }

            if let Some(supports) = claim.get("supports").and_then(Value::as_array) {
                for s in supports {
                    if let Some(sid) = s.as_str()
                        && verified_by_id.contains_key(sid)
                    {
                        supporting_verified_ids.insert(sid);
                    }
                }
            }

            if let Some(contradicts) = claim.get("contradicts").and_then(Value::as_array) {
                for c in contradicts {
                    if let Some(cid) = c.as_str() {
                        contradicted_ids.insert(cid);
                    }
                }
            }

            if claim
                .get("evidence_grade")
                .and_then(Value::as_str)
                .is_some_and(|g| g.eq_ignore_ascii_case("strong"))
            {
                let mut strong_hosts: HashSet<String> = HashSet::new();
                for sid in &supporting_verified_ids {
                    let Some(item) = verified_by_id.get(sid) else { continue };
                    let level_ok = match item.attrs.get("evidence_level").and_then(Value::as_str) {
                        Some(lvl) => lvl.eq_ignore_ascii_case("full"),
                        None => true,
                    };
                    let not_party = item.attrs.get("party_evidence").and_then(Value::as_bool) != Some(true);
                    if level_ok
                        && not_party
                        && let Some(host) = canonical_host(&item.url)
                    {
                        strong_hosts.insert(host);
                    }
                }
                if strong_hosts.len() < 2 {
                    failures.push(format!(
                        "afirmación #{idx} con `evidence_grade: strong` requiere >= 2 hosts independientes verificados con `evidence_level: full` y `party_evidence != true` (encontrados: {})",
                        strong_hosts.len()
                    ));
                }
            }
        }
    } else if oficio.spec.verdict_schema.is_some() {
        failures.push("falta arreglo `claims` en el borrador".into());
    }

    let has_contra_piece = report.contract.pieces.iter().any(|p| p.id.starts_with("contra-"));
    if has_contra_piece {
        let contra_verified_ids: HashSet<&str> = report
            .verified
            .iter()
            .filter(|i| {
                i.id.starts_with("contra-")
                    || i.attrs
                        .get("piece_id")
                        .and_then(Value::as_str)
                        .is_some_and(|p| p.starts_with("contra-"))
            })
            .map(|i| i.id.as_str())
            .collect();
        if !contra_verified_ids.is_empty() {
            let has_discarded = report
                .draft
                .get("discarded")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            let has_contra_in_claims = contra_verified_ids
                .iter()
                .any(|id| contradicted_ids.contains(id));
            if !has_discarded && !has_contra_in_claims {
                failures.push(
                    "las piezas `contra-` produjeron items verificados, pero ninguno aparece en `claims[*].contradicts` ni hay elementos en `draft.discarded`".into(),
                );
            }
        }
    }

    if report.draft.get("unsupported").is_some()
        && let Some(ans) = report.draft.get("answer").and_then(Value::as_str)
        && !ans.to_ascii_lowercase().contains("sin evidencia")
    {
        failures.push("falta la sección `Sin evidencia` en `draft.answer`".into());
    }

    if let Some(dc) = &oficio.spec.design_check {
        match Command::new(&dc.command)
            .args(&dc.args)
            .current_dir(&oficio.root)
            .output()
        {
            Ok(out) if !out.status.success() => failures.push(format!(
                "design_check `{}` falló (exit {}): {}",
                dc.command,
                out.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&out.stderr).trim()
            )),
            Err(e) => failures.push(format!("design_check `{}` no pudo ejecutarse: {e}", dc.command)),
            _ => {}
        }
    }

    failures
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oficio::load_package;
    use std::sync::Mutex;

    struct ScriptedBackend {
        calls: Mutex<Vec<(String, String)>>,
        replies: Mutex<HashMap<String, Vec<Value>>>,
    }

    impl ChatBackend for ScriptedBackend {
        fn chat_tools(
            &self,
            model: &str,
            messages: &[Value],
            _: &[Value],
            _: ToolChoice,
            usage: &Usage,
        ) -> Result<Value, String> {
            usage.add(&json!({"usage": {"prompt_tokens": 50, "completion_tokens": 25}}));
            let sys = messages.first().and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
            let user_msg = messages.last().and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
            self.calls.lock().unwrap().push((model.to_string(), format!("{sys}\n---\n{user_msg}")));
            let mut map = self.replies.lock().unwrap();
            let q = map.get_mut(model).ok_or_else(|| format!("sin respuestas para {model}"))?;
            Ok(q.remove(0))
        }
    }

    fn mk_oficio_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("obsession-run-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("prompts")).unwrap();
        std::fs::create_dir_all(dir.join("experts")).unwrap();
        std::fs::create_dir_all(dir.join("skills")).unwrap();
        std::fs::write(dir.join("prompts/planner.md"), "Plan").unwrap();
        std::fs::write(dir.join("prompts/integrar.md"), "Integra").unwrap();
        std::fs::write(dir.join("prompts/verifier.md"), "Verifica").unwrap();
        std::fs::write(dir.join("prompts/carril.md"), "PROMPT_CARRIL_CARGADO").unwrap();
        std::fs::write(dir.join("experts/worker.md"), "---\nid: w\nprompt: prompts/carril.md\n---\nBusca evidencia.").unwrap();
        std::fs::write(dir.join("skills/citar.md"), "Cita literal.").unwrap();
        std::fs::write(
            dir.join("obsession-package.json"),
            r#"{
                "name": "inv",
                "version": "0.1.0",
                "experts": ["experts/worker.md"],
                "skills": ["skills/citar.md"],
                "oficio": {
                    "id": "inv",
                    "prompts": {
                        "planner": "prompts/planner.md",
                        "integrar": "prompts/integrar.md",
                        "verifier": "prompts/verifier.md"
                    },
                    "recheck": [{ "kind": "contains", "attr": "quote", "check_field": "text" }],
                    "roles": { "worker": "haiku", "planner": "opus", "judge": "opus", "verifier": "gemini" },
                    "max_rounds": 3
                }
            }"#,
        )
        .unwrap();
        dir
    }

    fn msg(val: Value) -> Value {
        json!({"role": "assistant", "content": val.to_string()})
    }

    #[test]
    fn runs_two_rounds_rechecks_quotes_and_hides_profile_from_verifier() {
        let dir = mk_oficio_dir("2r");
        let manifest = load_package(&dir).unwrap();
        let oficio = LoadedOficio { root: dir.clone(), spec: manifest.oficio.clone().unwrap(), manifest };

        let mut replies = HashMap::new();
        replies.insert(
            "opus".into(),
            vec![
                msg(json!({
                    "goal_real": "entender X",
                    "pieces": [{"id": "p1", "brief": "buscar X", "done_when": "1 fuente"}]
                })),
                msg(json!({
                    "answer": "borrador 1",
                    "missing": [{"id": "p1", "brief": "buscar contraria", "done_when": "1 contraria"}]
                })),
                msg(json!({
                    "answer": "informe preliminar",
                    "claims": [{"text": "X es real", "cites": ["i1", "i4"]}],
                    "missing": []
                })),
                // Revision pass triggered because verifier returned ok=false
                msg(json!({
                    "answer": "informe revisado\n\n## Sin evidencia\nNinguna.",
                    "claims": [{"text": "X es real", "cites": ["i1", "i4"]}],
                    "unsupported": [],
                    "missing": []
                })),
            ],
        );
        replies.insert(
            "haiku".into(),
            vec![
                msg(json!({
                    "items": [
                        {"id": "i1", "source": "web", "url": "https://ok.test", "quote": "hecho real"},
                        {"id": "i2", "source": "web", "url": "https://fake.test", "quote": "cita inventada"},
                        {"id": "i3", "source": "web", "url": "https://blocked.test", "quote": "cualquiera"}
                    ]
                })),
                msg(json!({
                    "items": [
                        {"id": "i4", "source": "web", "url": "https://contra.test", "quote": "voz contraria"}
                    ]
                })),
            ],
        );
        replies.insert(
            "gemini".into(),
            vec![msg(json!({"ok": false})), msg(json!({"ok": false, "unsupported": [{"text": "mito", "reason": "sin respaldo"}]}))],
        );

        let backend = ScriptedBackend { calls: Mutex::new(vec![]), replies: Mutex::new(replies) };
        let reopen = |item: &Item| match item.url.as_str() {
            "https://ok.test" => Check::Ok(json!({"text": "Aquí dice un HECHO REAL comprobado."})),
            "https://fake.test" => Check::Ok(json!({"text": "La página habla de otra cosa."})),
            "https://blocked.test" => Check::Blocked("429 rate limit".into()),
            "https://contra.test" => Check::Ok(json!({"text": "Existe una voz contraria fuerte."})),
            _ => Check::Blocked("404".into()),
        };

        let report = run_oficio(
            &backend,
            &oficio,
            "investiga X",
            Some("PERFIL_SECRETO_DEL_USUARIO"),
            &reopen,
            |_| {},
        )
        .unwrap();

        assert_eq!(report.rounds, 2);
        assert_eq!(report.verified.len(), 2);
        assert_eq!(report.unverified.len(), 1);
        assert_eq!(report.blocked.len(), 1);
        let ans = report.draft["answer"].as_str().unwrap();
        assert!(ans.starts_with("informe revisado\n\n## Sin evidencia\nNinguna."), "answer inesperado: {ans}");
        assert!(ans.contains("## Referencias verificadas") && ans.contains("https://ok.test") && ans.contains("https://contra.test"));
        assert!(report.usage["by_role"]["worker"].is_object());
        assert!(run_code_checks(&oficio, &report).is_empty());

        let calls = backend.calls.lock().unwrap();
        for (model, payload) in calls.iter() {
            if model == "gemini" {
                assert!(!payload.contains("PERFIL_SECRETO_DEL_USUARIO"));
            }
            if model == "haiku" {
                assert!(payload.contains("PROMPT_CARRIL_CARGADO"), "debe cargar prompt del frontmatter");
                assert!(!payload.contains("id: w\nprompt:"), "el frontmatter YAML no debe filtrarse");
            }
        }
        assert!(calls.iter().any(|(m, p)| m == "haiku" && p.contains("prior_context")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resumes_dag_checkpoint_and_uses_worker_toolbox() {
        let dir = mk_oficio_dir("dag");
        std::fs::write(dir.join("evidencia.txt"), "dato verificado 2026").unwrap();
        let manifest = load_package(&dir).unwrap();
        let oficio = LoadedOficio { root: dir.clone(), spec: manifest.oficio.clone().unwrap(), manifest };

        let ckpt_dir = dir.join("ckpt");
        std::fs::create_dir_all(&ckpt_dir).unwrap();
        let p1 = PieceSpec { id: "p1".into(), brief: "wave 1".into(), done_when: "1".into(), depends_on: vec![], expert: String::new() };
        let p2 = PieceSpec { id: "p2".into(), brief: "wave 2".into(), done_when: "2".into(), depends_on: vec!["p1".into()], expert: String::new() };
        let contract = Contract { goal_real: "meta".into(), pieces: vec![p1.clone(), p2.clone()], unknowns: vec![] };
        let mut frozen_hashes = HashMap::new();
        frozen_hashes.insert("p1".into(), guards::freeze_hash(&p1.done_when));
        frozen_hashes.insert("p2".into(), guards::freeze_hash(&p2.done_when));

        let ckpt = RunCheckpoint {
            run_id: "r-ckpt".into(),
            oficio_id: "inv".into(),
            encargo: "probar resume".into(),
            contract,
            frozen_hashes,
            completed_ids: vec!["p1".into()],
            all_items: vec![serde_json::from_value(json!({
                "id": "i1", "source": "web", "url": "https://a.test", "quote": "q1",
                "status": {"state": "verified"}
            })).unwrap()],
            all_notes: vec![json!({"note": "de p1"})],
            round: 1,
            pending: vec![p1, p2],
            draft: Value::Null,
            verdict: Value::Null,
        };
        let ckpt_path = ckpt_dir.join("checkpoint.json");
        std::fs::write(&ckpt_path, serde_json::to_string_pretty(&ckpt).unwrap()).unwrap();

        let mut replies = HashMap::new();
        replies.insert(
            "haiku".into(),
            vec![
                json!({
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "tc1",
                        "type": "function",
                        "function": {"name": "Read", "arguments": "{\"path\":\"evidencia.txt\"}"}
                    }]
                }),
                msg(json!({
                    "items": [{"id": "i2", "source": "local", "url": "https://b.test", "quote": "dato verificado 2026"}]
                })),
            ],
        );
        replies.insert(
            "opus".into(),
            vec![msg(json!({
                "answer": "listo\n\n## Sin evidencia\nNada.",
                "claims": [{"text": "ok", "cites": ["i1", "i2"]}],
                "unsupported": [],
                "missing": []
            }))],
        );
        replies.insert("gemini".into(), vec![msg(json!({"ok": true}))]);

        let backend = ScriptedBackend { calls: Mutex::new(vec![]), replies: Mutex::new(replies) };
        let reopen = |item: &Item| match item.url.as_str() {
            "https://b.test" => Check::Ok(json!({"text": "Contenido: dato verificado 2026."})),
            _ => Check::Ok(json!({"text": "q1"})),
        };
        let factory = |_: &PieceSpec| Ok(ToolBox::with_builtins(&dir));
        let opts = RunOptions {
            checkpoint_dir: Some(ckpt_dir),
            max_worker_steps: 4,
            enable_mcp_workers: false,
            toolbox_factory: Some(&factory),
        };

        let report = resume_oficio(&backend, &oficio, &ckpt_path, None, &reopen, &opts, |_| {}).unwrap();
        assert_eq!(report.verified.len(), 2);
        // Shared usage ensures worker tool-loop tokens are accounted in ledger!
        assert!(report.usage["by_role"]["worker"]["prompt"].as_u64().unwrap() > 0);
        assert!(run_code_checks(&oficio, &report).is_empty());

        // Code checks reject blocked-only claim & missing "Sin evidencia"
        let mut bad_report = report.clone();
        bad_report.blocked.push(serde_json::from_value(json!({
            "id": "blk", "source": "web", "url": "https://blk.test", "status": {"state": "blocked", "reason": "403"}
        })).unwrap());
        bad_report.draft = json!({"answer": "sin seccion", "claims": [{"text": "falsa", "cites": ["blk"]}], "unsupported": []});
        let errs = run_code_checks(&oficio, &bad_report);
        assert!(errs.len() >= 2, "debe rechazar cita solo bloqueada y ausencia de Sin evidencia");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforces_triangulation_and_contra_coverage_in_code_checks() {
        let dir = mk_oficio_dir("triang");
        let manifest = load_package(&dir).unwrap();
        let oficio = LoadedOficio { root: dir.clone(), spec: manifest.oficio.clone().unwrap(), manifest };

        let mk_item = |id: &str, url: &str, level: Option<&str>, party: Option<bool>| -> Item {
            let mut obj = json!({
                "id": id,
                "source": "web",
                "url": url,
                "quote": "cita",
                "status": {"state": "verified"}
            });
            if let Some(l) = level {
                obj["evidence_level"] = json!(l);
            }
            if let Some(p) = party {
                obj["party_evidence"] = json!(p);
            }
            serde_json::from_value(obj).unwrap()
        };

        let base_contract = Contract {
            goal_real: "verificar X".into(),
            pieces: vec![
                PieceSpec { id: "p1".into(), brief: "a".into(), done_when: "1".into(), depends_on: vec![], expert: String::new() },
                PieceSpec { id: "contra-1".into(), brief: "obj".into(), done_when: "1".into(), depends_on: vec![], expert: String::new() },
            ],
            unknowns: vec![],
        };

        let mk_report = |verified: Vec<Item>, draft: Value| RunReport {
            oficio_id: "inv".into(),
            contract: base_contract.clone(),
            draft,
            verdict: json!({"ok": true}),
            verified,
            unverified: vec![],
            blocked: vec![],
            rounds: 1,
            usage: json!({}),
        };

        // 1. Valid strong claim (2 distinct canonical hosts, full, not party) + contra cited in contradicts
        let ok_report = mk_report(
            vec![
                mk_item("i1", "https://www.alpha.org/a", Some("full"), Some(false)),
                mk_item("i2", "https://beta.org/b", Some("full"), Some(false)),
                mk_item("contra-1-1", "https://gamma.org/c", Some("full"), Some(false)),
            ],
            json!({
                "answer": "ok",
                "claims": [{
                    "text": "afirmación fuerte",
                    "cites": ["i1", "i2"],
                    "contradicts": ["contra-1-1"],
                    "evidence_grade": "strong"
                }],
                "discarded": []
            }),
        );
        assert!(run_code_checks(&oficio, &ok_report).is_empty());

        // 2. Strong claim with same canonical host (www.alpha.org vs alpha.org) -> must fail
        let same_host = mk_report(
            vec![
                mk_item("i1", "https://www.alpha.org/a", Some("full"), Some(false)),
                mk_item("i2", "https://alpha.org:443/b", Some("full"), Some(false)),
                mk_item("contra-1-1", "https://gamma.org/c", Some("full"), Some(false)),
            ],
            json!({
                "answer": "ok",
                "claims": [{
                    "text": "mismo host",
                    "cites": ["i1", "i2"],
                    "contradicts": ["contra-1-1"],
                    "evidence_grade": "strong"
                }]
            }),
        );
        let errs = run_code_checks(&oficio, &same_host);
        assert!(errs.iter().any(|e| e.contains("evidence_grade: strong")), "esperado fallo por mismo host: {errs:?}");

        // 3. Strong claim with non-full evidence_level -> must fail
        let abstract_only = mk_report(
            vec![
                mk_item("i1", "https://alpha.org/a", Some("full"), Some(false)),
                mk_item("i2", "https://beta.org/b", Some("abstract"), Some(false)),
                mk_item("contra-1-1", "https://gamma.org/c", Some("full"), Some(false)),
            ],
            json!({
                "answer": "ok",
                "claims": [{
                    "text": "abstract",
                    "cites": ["i1", "i2"],
                    "contradicts": ["contra-1-1"],
                    "evidence_grade": "strong"
                }]
            }),
        );
        assert!(run_code_checks(&oficio, &abstract_only).iter().any(|e| e.contains("evidence_grade: strong")));

        // 4. Strong claim with party_evidence: true -> must fail
        let party_claim = mk_report(
            vec![
                mk_item("i1", "https://alpha.org/a", Some("full"), Some(false)),
                mk_item("i2", "https://beta.org/b", Some("full"), Some(true)),
                mk_item("contra-1-1", "https://gamma.org/c", Some("full"), Some(false)),
            ],
            json!({
                "answer": "ok",
                "claims": [{
                    "text": "parte interesada",
                    "cites": ["i1", "i2"],
                    "contradicts": ["contra-1-1"],
                    "evidence_grade": "strong"
                }]
            }),
        );
        assert!(run_code_checks(&oficio, &party_claim).iter().any(|e| e.contains("evidence_grade: strong")));

        // 5. Contra verified item ignored (neither in claims[*].contradicts nor non-empty discarded) -> must fail
        let ignored_contra = mk_report(
            vec![
                mk_item("i1", "https://alpha.org/a", None, None),
                mk_item("i2", "https://beta.org/b", None, None),
                mk_item("contra-1-1", "https://gamma.org/c", None, None),
            ],
            json!({
                "answer": "ok",
                "claims": [{
                    "text": "fuerte sin contra",
                    "cites": ["i1", "i2"],
                    "contradicts": [],
                    "evidence_grade": "strong"
                }],
                "discarded": []
            }),
        );
        let errs = run_code_checks(&oficio, &ignored_contra);
        assert_eq!(errs.len(), 1, "solo debe fallar por contra- no integrada: {errs:?}");
        assert!(errs[0].contains("contra-"));

        // 6. Contra verified item covered via non-empty draft.discarded -> must pass
        let discarded_contra = mk_report(
            vec![
                mk_item("i1", "https://alpha.org/a", None, None),
                mk_item("i2", "https://beta.org/b", None, None),
                mk_item("contra-1-1", "https://gamma.org/c", None, None),
            ],
            json!({
                "answer": "ok",
                "claims": [{
                    "text": "fuerte con descartada",
                    "cites": ["i1", "i2"],
                    "evidence_grade": "strong"
                }],
                "discarded": [{"hypothesis": "H0", "why": "refutada por contra-1-1"}]
            }),
        );
        assert!(run_code_checks(&oficio, &discarded_contra).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reuses_single_mcp_session_across_parallel_pieces_and_rounds() {
        let dir = mk_oficio_dir("shared-mcp");
        let spawn_log = dir.join("spawns.log");

        // Write a tiny mock MCP server script that appends one line per process start and counts calls in memory.
        let mcp_cfg = if cfg!(windows) {
            let script = dir.join("mock_mcp.ps1");
            std::fs::write(
                &script,
                format!(
                    "$log = '{}'\nAdd-Content -Path $log -Value 'spawn'\n$n = 0\nwhile ($null -ne ($line = [Console]::In.ReadLine())) {{\n  if (-not $line.Trim()) {{ continue }}\n  $m = $line | ConvertFrom-Json\n  if ($m.method -eq 'initialize') {{\n    [Console]::Out.WriteLine(('{{' + '\"jsonrpc\":\"2.0\",\"id\":' + $m.id + ',\"result\":{{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{{}},\"serverInfo\":{{\"name\":\"mock\",\"version\":\"1\"}}}}}}'))\n  }} elseif ($m.method -eq 'tools/list') {{\n    [Console]::Out.WriteLine(('{{' + '\"jsonrpc\":\"2.0\",\"id\":' + $m.id + ',\"result\":{{\"tools\":[{{\"name\":\"ping\",\"description\":\"ping\",\"inputSchema\":{{\"type\":\"object\"}}}}]}}}}'))\n  }} elseif ($m.method -eq 'tools/call') {{\n    $n++\n    [Console]::Out.WriteLine(('{{' + '\"jsonrpc\":\"2.0\",\"id\":' + $m.id + ',\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"call-' + $n + '\"}}]}}}}'))\n  }}\n  [Console]::Out.Flush()\n}}\n",
                    spawn_log.to_string_lossy().replace('\'', "''")
                ),
            )
            .unwrap();
            json!({
                "command": "powershell",
                "args": ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script.to_string_lossy()]
            })
        } else {
            let script = dir.join("mock_mcp.sh");
            std::fs::write(
                &script,
                format!(
                    "#!/bin/sh\necho spawn >> '{}'\nn=0\nwhile IFS= read -r line; do\n  id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n  case \"$line\" in\n    *\"initialize\"*) printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{{}},\"serverInfo\":{{\"name\":\"mock\",\"version\":\"1\"}}}}}}\\n' \"$id\" ;;\n    *\"tools/list\"*) printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"tools\":[{{\"name\":\"ping\",\"description\":\"ping\",\"inputSchema\":{{\"type\":\"object\"}}}}]}}}}\\n' \"$id\" ;;\n    *\"tools/call\"*) n=$((n+1)); printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"content\":[{{\"type\":\"text\",\"text\":\"call-%s\"}}]}}}}\\n' \"$id\" \"$n\" ;;\n  esac\ndone\n",
                    spawn_log.to_string_lossy()
                ),
            )
            .unwrap();
            json!({
                "command": "sh",
                "args": [script.to_string_lossy()]
            })
        };

        let mut manifest = load_package(&dir).unwrap();
        manifest.mcp_servers.insert("mock".into(), mcp_cfg);
        let oficio = LoadedOficio { root: dir.clone(), spec: manifest.oficio.clone().unwrap(), manifest };

        let mut replies = HashMap::new();
        replies.insert(
            "opus".into(),
            vec![
                // Planner: 2 parallel pieces in round 1
                msg(json!({
                    "goal_real": "probar mcp compartido",
                    "pieces": [
                        {"id": "p1", "brief": "uno", "done_when": "1"},
                        {"id": "p2", "brief": "dos", "done_when": "1"}
                    ]
                })),
                // Round 1 Integrar -> requests round 2 piece p3
                msg(json!({
                    "answer": "r1",
                    "claims": [{"text": "c1", "cites": ["i1"]}],
                    "missing": [{"id": "p3", "brief": "tres", "done_when": "1"}]
                })),
                // Round 2 Integrar -> done
                msg(json!({
                    "answer": "r2",
                    "claims": [{"text": "c2", "cites": ["i1"]}],
                    "missing": []
                })),
            ],
        );
        // Each of the 3 pieces calls `mcp__mock__ping` once, then returns an item.
        let tool_call = || {
            json!({
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "tc",
                    "type": "function",
                    "function": {"name": "mcp__mock__ping", "arguments": "{}"}
                }]
            })
        };
        replies.insert(
            "haiku".into(),
            vec![
                tool_call(),
                msg(json!({"items": [{"id": "i1", "source": "web", "url": "https://a.test", "quote": "ok"}]})),
                tool_call(),
                msg(json!({"items": [{"id": "i2", "source": "web", "url": "https://b.test", "quote": "ok"}]})),
                tool_call(),
                msg(json!({"items": [{"id": "i3", "source": "web", "url": "https://c.test", "quote": "ok"}]})),
            ],
        );
        replies.insert(
            "gemini".into(),
            vec![msg(json!({"ok": true})), msg(json!({"ok": true}))],
        );

        let backend = ScriptedBackend { calls: Mutex::new(vec![]), replies: Mutex::new(replies) };
        let reopen = |_: &Item| Check::Ok(json!({"text": "ok"}));
        let opts = RunOptions {
            checkpoint_dir: None,
            max_worker_steps: 4,
            enable_mcp_workers: true,
            toolbox_factory: None,
        };

        let report = run_oficio_with_options(&backend, &oficio, "probar", None, &reopen, &opts, |_| {}).unwrap();
        assert_eq!(report.rounds, 2);
        assert_eq!(report.verified.len(), 3);

        let spawns = std::fs::read_to_string(&spawn_log).unwrap();
        assert_eq!(
            spawns.lines().count(),
            1,
            "el proceso MCP debe iniciarse una sola vez para todas las piezas y rondas"
        );

        // Verify in-memory call counter reached call-3 across parallel wave + round 2.
        let calls = backend.calls.lock().unwrap();
        assert!(
            calls.iter().any(|(m, p)| m == "haiku" && p.contains("call-3")),
            "el estado en memoria del servidor MCP debe persistir entre piezas y rondas"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn spent_cap_closes_with_checkpointed_draft_instead_of_failing() {
        let dir = mk_oficio_dir("spent");
        let manifest = load_package(&dir).unwrap();
        let oficio = LoadedOficio { root: dir.clone(), spec: manifest.oficio.clone().unwrap(), manifest };
        let p1 = PieceSpec { id: "p1".into(), brief: "falta".into(), done_when: "1".into(), depends_on: vec![], expert: String::new() };
        let ckpt = RunCheckpoint {
            run_id: "r".into(),
            oficio_id: "inv".into(),
            encargo: "e".into(),
            contract: Contract { goal_real: "meta".into(), pieces: vec![p1.clone()], unknowns: vec![] },
            frozen_hashes: HashMap::new(),
            completed_ids: vec![],
            all_items: vec![serde_json::from_value(json!({
                "id": "i1", "source": "web", "url": "https://a.test", "quote": "q1", "status": {"state": "verified"}
            })).unwrap()],
            all_notes: vec![],
            round: 3,
            pending: vec![p1],
            draft: json!({"answer": "ronda 2

## Sin evidencia
Nada.", "claims": []}),
            verdict: json!({"ok": false}),
        };
        let backend = ScriptedBackend { calls: Mutex::new(vec![]), replies: Mutex::new(HashMap::new()) };
        let usage = Usage::new(Some(10));
        usage.add(&json!({"usage": {"prompt_tokens": 10, "completion_tokens": 0}}));
        let opts = RunOptions { checkpoint_dir: None, max_worker_steps: 1, enable_mcp_workers: false, toolbox_factory: None };
        let mut events = vec![];
        let report = execute_from_checkpoint(
            &backend, &oficio, ckpt, None, &|_: &Item| Check::Ok(json!({})), &opts, &usage, &Ledger::new(),
            |e| events.push(e["type"].as_str().unwrap_or("").to_string()),
        )
        .unwrap();
        assert!(report.draft["answer"].as_str().unwrap().starts_with("ronda 2"));
        assert_eq!(report.verified.len(), 1);
        assert!(events.contains(&"budget_spent".to_string()));
        assert!(backend.calls.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn call_json_stops_when_token_cap_is_spent() {
        let mut replies = HashMap::new();
        replies.insert(
            "opus".into(),
            vec![json!({"role": "assistant", "content": "no es json"}), msg(json!({"ok": true}))],
        );
        let backend = ScriptedBackend { calls: Mutex::new(vec![]), replies: Mutex::new(replies) };

        // Already spent before the first call: backend must not be invoked at all.
        let spent = Usage::new(Some(50));
        spent.add(&json!({"usage": {"prompt_tokens": 50, "completion_tokens": 0}}));
        let err = call_json(&backend, "opus", "sys", "user", &spent).unwrap_err();
        assert!(err.contains("OBSESSION_MAX_TOKENS"), "error inesperado: {err}");
        assert!(backend.calls.lock().unwrap().is_empty());

        // First call spends 75 tokens (exceeding cap 50) and returns non-JSON: must stop before retrying.
        let cap_on_retry = Usage::new(Some(50));
        let err = call_json(&backend, "opus", "sys", "user", &cap_on_retry).unwrap_err();
        assert!(err.contains("OBSESSION_MAX_TOKENS"), "error inesperado: {err}");
        assert_eq!(backend.calls.lock().unwrap().len(), 1);
    }
}
