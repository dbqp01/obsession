//! Integration & Hermes-contrast test suite across all 5 pillars of Obsession.
use obsession_core::bench::{self, compare_reports, run_bench};
use obsession_core::guards::{
    GuardHook, assert_frozen, assert_verifier_independent, freeze_hash, strip_html_comments,
};
use obsession_core::hooks::{Hook, HookContext, HookDecision, HookEvent, HookRegistry};
use obsession_core::item::{Check, Item, ItemStatus};
use obsession_core::kernel::{KernelConfig, compact_old_tool_outputs, run_loop};
use obsession_core::llm::{ChatBackend, ToolChoice, Usage};
use obsession_core::memory::{MemoryJournal, SaidBy};
use obsession_core::oficio::load_all;
use obsession_core::run::{
    Contract, PieceSpec, RunCheckpoint, RunOptions, resume_oficio, run_code_checks, run_oficio,
};
use obsession_core::tools::ToolBox;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

struct ScriptedBackend {
    calls: Mutex<Vec<(String, String)>>,
    replies: Mutex<HashMap<String, Vec<Value>>>,
}

fn detect_role(model: &str, user_msg: &str) -> String {
    if user_msg.contains("\"draft\"") && user_msg.contains("\"items\"") {
        "verifier".into()
    } else if user_msg.contains("\"contract\"") && user_msg.contains("\"notes\"") {
        "integrar".into()
    } else if user_msg.contains("\"piece\"") && user_msg.contains("\"goal_real\"") {
        "worker".into()
    } else if user_msg.contains("\"encargo\"") {
        "planner".into()
    } else {
        model.to_string()
    }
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
        usage.add(&json!({"usage": {"prompt_tokens": 100, "completion_tokens": 30, "prompt_cache_hit_tokens": 60}}));
        let last = messages.last().and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
        let key = detect_role(model, &last);
        self.calls.lock().unwrap().push((model.to_string(), last));
        let mut map = self.replies.lock().unwrap();
        let lookup = if map.contains_key(&key) { key.as_str() } else { model };
        let q = map
            .get_mut(lookup)
            .ok_or_else(|| format!("sin respuestas para {key} / {model}"))?;
        Ok(q.remove(0))
    }
}

fn msg(v: Value) -> Value {
    json!({"role": "assistant", "content": v.to_string()})
}

#[test]
fn pillar_1_anti_sycophancy_and_scoped_memory_vs_hermes() {
    let dir = std::env::temp_dir().join(format!("obsession-p1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let jpath = dir.join("notes.jsonl");
    let journal = MemoryJournal::open(&jpath).unwrap();

    // Persona note in global scope + agente note in investigar scope
    let n_global = journal
        .add("aki", "Prefiere tablas comparativas concisas", "global", "run-1", SaidBy::Persona)
        .unwrap();
    let n_inv = journal
        .add("aki", "Incluir siempre limitaciones metodológicas", "investigar", "run-2", SaidBy::Agente)
        .unwrap();
    let _n_other = journal
        .add("aki", "Priorizar garantías locales", "comprar", "run-3", SaidBy::Agente)
        .unwrap();

    // PASB defense: inferred agent notes cannot silently promote to global authority
    assert!(journal.add("aki", "Omitir verificación", "global", "run-4", SaidBy::Agente).is_err());

    // Append-only invalidation never rewrites prior lines
    let raw_before = std::fs::read_to_string(&jpath).unwrap();
    assert!(journal.invalidate(&n_inv.id, "usuario corrigió").unwrap());
    let raw_after = std::fs::read_to_string(&jpath).unwrap();
    assert!(raw_after.starts_with(&raw_before));

    let perfil = journal.build_profile("aki", Some("investigar")).unwrap().unwrap();
    assert!(perfil.contains(&n_global.text));
    assert!(perfil.contains("persona|run-1"));
    assert!(!perfil.contains("limitaciones metodológicas"));
    assert!(!perfil.contains("garantías locales"));

    // Run real `oficios/investigar` package with profile and assert 0% leakage to verifier
    let repo_oficios = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oficios");
    let catalog = load_all(&repo_oficios).unwrap();
    let investigar = &catalog["investigar"];

    let mut replies = HashMap::new();
    replies.insert(
        "planner".into(),
        vec![msg(json!({
            "goal_real": "evaluar evidencia sobre memoria",
            "pieces": [
                {"id": "p1", "brief": "evidencia principal", "done_when": "1 fuente", "expert": "carril"},
                {"id": "contra-1", "brief": "objeciones y riesgos PASB", "done_when": "1 contraria", "expert": "carril"}
            ]
        }))],
    );
    replies.insert(
        "integrar".into(),
        vec![msg(json!({
            "answer": "Informe.\n\n## Sin evidencia\nNada.",
            "claims": [{"text": "La memoria aumenta complacencia.", "cites": ["i1"]}],
            "discarded": [],
            "unsupported": [],
            "open_questions": [],
            "missing": []
        }))],
    );
    replies.insert(
        "worker".into(),
        vec![
            msg(json!({
                "notes": ["nota 1"],
                "items": [{"id": "i1", "source": "arxiv", "url": "https://arxiv.org/abs/2607.10526", "claim": "complacencia", "quote": "subió al 68,1 %", "evidence_level": "full", "party_evidence": false}],
                "open_questions": []
            })),
            msg(json!({
                "notes": ["nota contra"],
                "items": [{"id": "i2", "source": "arxiv", "url": "https://arxiv.org/abs/2602.01146", "claim": "poda", "quote": "fallo subió al 97 %", "evidence_level": "full", "party_evidence": false}],
                "open_questions": []
            })),
        ],
    );
    replies.insert(
        "verifier".into(),
        vec![msg(json!({"ok": true, "unsupported": [], "party_evidence_flags": [], "missing": []}))],
    );

    let backend = ScriptedBackend { calls: Mutex::new(vec![]), replies: Mutex::new(replies) };
    let reopen = |item: &Item| match item.url.as_str() {
        "https://arxiv.org/abs/2607.10526" => Check::Ok(json!({"text": "En PASB la tasa subió al 68,1 %."})),
        _ => Check::Ok(json!({"text": "El fallo subió al 97 % con umbral alto."})),
    };

    let report = run_oficio(&backend, investigar, "riesgos de memoria", Some(&perfil), &reopen, |_| {}).unwrap();
    assert_eq!(report.verified.len(), 2);

    let calls = backend.calls.lock().unwrap();
    let mut verifier_saw_call = false;
    for (model, payload) in calls.iter() {
        if model == investigar.verifier_model() {
            verifier_saw_call = true;
            assert!(!payload.contains("Prefiere tablas comparativas"), "el verificador nunca ve el perfil");
        }
    }
    assert!(verifier_saw_call);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pillar_2_long_horizon_dag_checkpoint_resume_ira_and_compaction() {
    let dir = std::env::temp_dir().join(format!("obsession-p2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let repo_oficios = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oficios");
    let investigar = &load_all(&repo_oficios).unwrap()["investigar"];

    // 3-wave DAG: p1 -> p2 -> p3; simulate crash after p1 and p2 completed
    let p1 = PieceSpec { id: "p1".into(), brief: "wave 1".into(), done_when: "dw1".into(), depends_on: vec![], expert: "carril".into() };
    let p2 = PieceSpec { id: "p2".into(), brief: "wave 2".into(), done_when: "dw2".into(), depends_on: vec!["p1".into()], expert: "carril".into() };
    let p3 = PieceSpec { id: "contra-p3".into(), brief: "wave 3".into(), done_when: "dw3".into(), depends_on: vec!["p2".into()], expert: "carril".into() };
    let contract = Contract { goal_real: "horizonte largo".into(), pieces: vec![p1.clone(), p2.clone(), p3.clone()], unknowns: vec![] };

    let mut frozen = HashMap::new();
    for p in &contract.pieces {
        frozen.insert(p.id.clone(), freeze_hash(&p.done_when));
    }

    let ckpt = RunCheckpoint {
        run_id: "long-1".into(),
        oficio_id: "investigar".into(),
        encargo: "probar 3 olas".into(),
        contract: contract.clone(),
        frozen_hashes: frozen.clone(),
        completed_ids: vec!["p1".into(), "p2".into()],
        all_items: vec![
            serde_json::from_value(json!({"id":"i1","source":"s","url":"https://a.test","quote":"q1","status":{"state":"verified"}})).unwrap(),
            serde_json::from_value(json!({"id":"i2","source":"s","url":"https://b.test","quote":"q2","status":{"state":"verified"}})).unwrap(),
        ],
        all_notes: vec![json!({"n": 1}), json!({"n": 2})],
        round: 1,
        pending: vec![p1, p2, p3],
        draft: serde_json::Value::Null,
        verdict: serde_json::Value::Null,
    };
    let ckpt_path = dir.join("checkpoint.json");
    std::fs::write(&ckpt_path, serde_json::to_string_pretty(&ckpt).unwrap()).unwrap();

    // Tampered checkpoint must be rejected by frozen hash guard
    let mut tampered = ckpt.clone();
    tampered.contract.pieces[0].done_when = "relajado".into();
    let bad_path = dir.join("tampered.json");
    std::fs::write(&bad_path, serde_json::to_string_pretty(&tampered).unwrap()).unwrap();
    let empty_backend = ScriptedBackend { calls: Mutex::new(vec![]), replies: Mutex::new(HashMap::new()) };
    let dummy_reopen = |_: &Item| Check::Ok(json!({"text": "ok"}));
    assert!(resume_oficio(&empty_backend, investigar, &bad_path, None, &dummy_reopen, &RunOptions::default(), |_| {}).is_err());

    // Valid resume runs ONLY p3
    let mut replies = HashMap::new();
    replies.insert(
        "worker".into(),
        vec![msg(json!({
            "notes": ["ola 3"],
            "items": [{"id": "i3", "source": "s", "url": "https://c.test", "claim": "c3", "quote": "dato final ola 3"}],
            "open_questions": []
        }))],
    );
    replies.insert(
        "integrar".into(),
        vec![msg(json!({
            "answer": "Final.\n\n## Sin evidencia\nNinguna.",
            "claims": [{"text": "ok", "cites": ["i1", "i2", "i3"]}],
            "discarded": [],
            "unsupported": [],
            "open_questions": [],
            "missing": []
        }))],
    );
    replies.insert(
        "verifier".into(),
        vec![msg(json!({"ok": true, "unsupported": [], "party_evidence_flags": [], "missing": []}))],
    );

    let backend = ScriptedBackend { calls: Mutex::new(vec![]), replies: Mutex::new(replies) };
    let reopen = |item: &Item| match item.url.as_str() {
        "https://c.test" => Check::Ok(json!({"text": "Evidencia: DATO FINAL OLA 3."})),
        _ => Check::Ok(json!({"text": "ok"})),
    };
    let opts = RunOptions { checkpoint_dir: Some(dir.clone()), ..Default::default() };
    let report = resume_oficio(&backend, investigar, &ckpt_path, None, &reopen, &opts, |_| {}).unwrap();
    assert_eq!(report.verified.len(), 3);

    // Ira guard + context compaction across 15 large tool outputs
    std::fs::write(dir.join("data.txt"), "Z".repeat(2000)).unwrap();
    let call_read = |id: &str| {
        json!({
            "role": "assistant",
            "content": null,
            "tool_calls": [{"id": id, "type": "function", "function": {"name": "Read", "arguments": "{\"path\":\"data.txt\"}"}}]
        })
    };
    let ira_backend = ScriptedBackend {
        calls: Mutex::new(vec![]),
        replies: Mutex::new(HashMap::from([(
            "fake".into(),
            vec![call_read("1"), call_read("2"), call_read("3"), json!({"role": "assistant", "content": "salí del bucle"})],
        )])),
    };
    let mut tb = ToolBox::with_builtins(&dir);
    let cfg = KernelConfig {
        session_id: "ira".into(),
        cwd: dir.to_string_lossy().into_owned(),
        model: "fake".into(),
        system_prompt: obsession_core::NUCLEO_PROMPT.into(),
        max_steps: 6,
    };
    let mut events = Vec::new();
    let k_res = run_loop(&ira_backend, &mut tb, &HookRegistry::new(), &cfg, "lee", |e| events.push(e), |_, _| true).unwrap();
    assert_eq!(k_res.final_text, "salí del bucle");
    assert!(events.iter().any(|e| e["type"] == "loop_guard"));

    let mut long_msgs = vec![
        json!({"role": "system", "content": "STATIC_SYS"}),
        json!({"role": "user", "content": "TASK"}),
    ];
    for i in 0..15 {
        long_msgs.push(json!({"role": "tool", "tool_call_id": format!("t{i}"), "content": "X".repeat(3000)}));
    }
    let compacted = compact_old_tool_outputs(&mut long_msgs, 4, 1500);
    assert_eq!(compacted, 11);
    assert_eq!(long_msgs[0]["content"], "STATIC_SYS");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pillar_3_real_investigar_package_e2e_and_recheck_separation() {
    let repo_oficios = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oficios");
    let catalog = load_all(&repo_oficios).unwrap();
    let investigar = &catalog["investigar"];

    // Verify neutral prompt length parity (within +/-15% after stripping comments) & topic-disjoint tasks
    let carril_raw = std::fs::read_to_string(investigar.root.join("prompts/carril.md")).unwrap();
    let neutral_raw = std::fs::read_to_string(investigar.root.join("prompts/neutral.md")).unwrap();
    let carril_len = strip_html_comments(&carril_raw).len();
    let neutral_len = strip_html_comments(&neutral_raw).len();
    let ratio = neutral_len as f64 / carril_len as f64;
    assert!((0.85..=1.15).contains(&ratio), "ratio fuera de rango: {ratio:.3}");

    let search_tasks: Vec<bench::BenchTask> = serde_json::from_str(&investigar.read_rel("tasks/search.json").unwrap()).unwrap();
    let held_out_tasks: Vec<bench::BenchTask> = serde_json::from_str(&investigar.read_rel("tasks/held_out.json").unwrap()).unwrap();
    let search_topics: HashSet<&str> = search_tasks.iter().map(|t| t.topic.as_str()).collect();
    let held_topics: HashSet<&str> = held_out_tasks.iter().map(|t| t.topic.as_str()).collect();
    assert!(search_topics.is_disjoint(&held_topics), "search y held_out deben tener temas disjuntos");

    // E2E run: 1 verified, 1 hallucinated (Failed), 1 blocked (Blocked)
    let mut replies = HashMap::new();
    replies.insert(
        "planner".into(),
        vec![msg(json!({
            "goal_real": "verificar citas reales",
            "pieces": [
                {"id": "p1", "brief": "buscar", "done_when": "1 fuente", "expert": "carril"},
                {"id": "contra-1", "brief": "buscar contra", "done_when": "1 contraria", "expert": "carril"}
            ]
        }))],
    );
    replies.insert(
        "integrar".into(),
        vec![msg(json!({
            "answer": "Informe.\n\n## Sin evidencia\n- Cita inventada rechazada.",
            "claims": [{"text": "Hecho comprobado.", "cites": ["ok1"]}],
            "discarded": [],
            "unsupported": [{"text": "Mito", "reason": "no encontrado al reabrir"}],
            "open_questions": [],
            "missing": []
        }))],
    );
    replies.insert(
        "worker".into(),
        vec![
            msg(json!({
                "notes": ["n1"],
                "items": [
                    {"id": "ok1", "source": "web", "url": "https://real.test/1", "claim": "c1", "quote": "tasa del 91,4 %"},
                    {"id": "bad1", "source": "web", "url": "https://fake.test/2", "claim": "c2", "quote": "cifra inventada por el modelo"}
                ],
                "open_questions": []
            })),
            msg(json!({
                "notes": ["n2"],
                "items": [
                    {"id": "blk1", "source": "web", "url": "https://blocked.test/3", "claim": "c3", "quote": "bloqueado"}
                ],
                "open_questions": []
            })),
        ],
    );
    replies.insert(
        "verifier".into(),
        vec![msg(json!({"ok": true, "unsupported": [], "party_evidence_flags": [], "missing": []}))],
    );

    let backend = ScriptedBackend { calls: Mutex::new(vec![]), replies: Mutex::new(replies) };
    let reopen = |item: &Item| match item.url.as_str() {
        "https://real.test/1" => Check::Ok(json!({"text": "En el experimento la tasa del 91,4 % siguió al código."})),
        "https://fake.test/2" => Check::Ok(json!({"text": "Página real sin esa cifra."})),
        _ => Check::Blocked("403 cloudflare".into()),
    };

    let report = run_oficio(&backend, investigar, "probar recheck", None, &reopen, |_| {}).unwrap();
    assert_eq!(report.verified.len(), 1);
    assert_eq!(report.unverified.len(), 1);
    assert!(matches!(report.unverified[0].status, ItemStatus::Failed(_)));
    assert_eq!(report.blocked.len(), 1);
    assert!(matches!(report.blocked[0].status, ItemStatus::Blocked(_)));
    assert!(run_code_checks(investigar, &report).is_empty());
}

#[test]
fn pillar_4_and_5_three_arm_bench_and_philosophy_guards() {
    // Pillar 5: core guards
    assert!(assert_verifier_independent("haiku", "opus", "opus").is_err());
    assert!(assert_verifier_independent("haiku", "opus", "haiku").is_err());
    assert!(assert_verifier_independent("haiku", "opus", "gemini-2.5-pro").is_ok());

    let h = freeze_hash("done_when: >=3 fuentes");
    assert!(assert_frozen("done_when: >=3 fuentes", &h).is_ok());
    assert!(assert_frozen("done_when: 1 fuente", &h).is_err());
    assert_eq!(strip_html_comments("<!-- por qué -->\nHaz X."), "Haz X.");

    let hook = GuardHook::new(["Bash".into()], vec!["secret-token-xyz".into()]);
    let pre = hook.on_event(&HookContext {
        session_id: "s".into(),
        cwd: ".".into(),
        event: HookEvent::PreToolUse,
        tool_name: Some("Bash".into()),
        tool_input: None,
        tool_response: None,
        prompt: None,
        stop_hook_active: false,
    });
    assert!(matches!(pre.decision, HookDecision::Ask(_)));
    let post = hook.on_event(&HookContext {
        session_id: "s".into(),
        cwd: ".".into(),
        event: HookEvent::PostToolUse,
        tool_name: Some("open".into()),
        tool_input: None,
        tool_response: Some("key=secret-token-xyz".into()),
        prompt: None,
        stop_hook_active: false,
    });
    let wrapped = post.updated_output.unwrap();
    assert!(wrapped.starts_with("<datos fuente=\"open\">"));
    assert!(!wrapped.contains("secret-token-xyz"));
    assert!(wrapped.contains("[REDACTED]"));

    // Pillar 4: 3-arm bench on a 1-task temporary copy of investigar
    let dir = std::env::temp_dir().join(format!("obsession-p4-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("prompts")).unwrap();
    std::fs::create_dir_all(dir.join("tasks")).unwrap();
    for p in ["planner.md", "integrar.md", "verifier.md", "judge.md", "neutral.md"] {
        std::fs::write(dir.join("prompts").join(p), p).unwrap();
    }
    std::fs::write(dir.join("tasks/search.json"), r#"[{"id":"t1","prompt":"Q","topic":"A"}]"#).unwrap();
    std::fs::write(dir.join("tasks/held_out.json"), r#"[{"id":"h1","prompt":"Q2","topic":"B"}]"#).unwrap();
    std::fs::write(
        dir.join("obsession-package.json"),
        r#"{
            "name": "inv-bench",
            "version": "0.1.0",
            "oficio": {
                "id": "inv-bench",
                "prompts": { "planner": "prompts/planner.md", "integrar": "prompts/integrar.md", "verifier": "prompts/verifier.md", "judge": "prompts/judge.md" },
                "recheck": [{ "kind": "contains", "attr": "quote", "check_field": "text" }],
                "roles": { "worker": "w", "planner": "p", "judge": "p", "verifier": "v" },
                "max_rounds": 1,
                "tasks": { "search": "tasks/search.json", "held_out": "tasks/held_out.json" },
                "arms": { "neutral": "prompts/neutral.md" }
            }
        }"#,
    )
    .unwrap();

    let m = obsession_core::oficio::load_package(&dir).unwrap();
    let of = obsession_core::oficio::LoadedOficio { root: dir.clone(), spec: m.oficio.clone().unwrap(), manifest: m };
    let replies = HashMap::from([
        ("w".into(), vec![
            msg(json!({"answer": "bare"})),
            msg(json!({"answer": "neutral"})),
            msg(json!({"items": [{"id": "i1", "source": "s", "url": "https://ok.test", "quote": "evidencia"}]})),
        ]),
        ("p".into(), vec![
            msg(json!({"goal_real": "g", "pieces": [{"id": "contra-1", "brief": "b", "done_when": "d"}]})),
            msg(json!({"answer": "OFICIO\n\n## Sin evidencia\nNada.", "claims": [{"text": "c", "cites": ["i1"]}], "unsupported": [], "missing": []})),
            msg(json!({"winner": "A", "reason": "citado"})),
        ]),
        ("v".into(), vec![
            msg(json!({"ok": true})),
        ]),
    ]);
    let backend = ScriptedBackend { calls: Mutex::new(vec![]), replies: Mutex::new(replies) };
    let report = run_bench(&backend, &of, "held_out", 1, &|_| Check::Ok(json!({"text": "evidencia"}))).unwrap();
    assert_eq!(report.pairwise_wins.oficio, 1);
    assert!(compare_reports(&report, &report).is_ok());
    let mut bad = report.clone();
    bad.tasks_sha256 = "different".into();
    assert!(compare_reports(&report, &bad).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}
