use obsession_core::bench::{self, BenchReport};
use obsession_core::guards::GuardHook;
use obsession_core::hooks::HookRegistry;
use obsession_core::item::{Check, Item};
use obsession_core::kernel::{KernelConfig, run_loop};
use obsession_core::llm::HttpBackend;
use obsession_core::mcp::{self, check_from_open};
use obsession_core::memory::{MemoryJournal, SaidBy};
use obsession_core::oficio;
use obsession_core::providers;
use obsession_core::run::{RunOptions, resume_oficio, run_code_checks, run_oficio_with_options};
use obsession_core::tools::ToolBox;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn main() {
    if let Err(e) = dispatch() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn dispatch() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage();
        return Ok(());
    };
    match cmd {
        "run" => cmd_run(&args[1..]),
        "oficio" => cmd_oficio(&args[1..]),
        "notas" => cmd_notas(&args[1..]),
        "bench" => cmd_bench(&args[1..]),
        "provider" => cmd_provider(&args[1..]),
        "key" => cmd_key(&args[1..]),
        "hooks" => cmd_hooks(),
        "-h" | "--help" | "help" => {
            print_usage();
            Ok(())
        }
        _ => Err(format!("subcomando desconocido: `{cmd}` (usa `obsession --help`)")),
    }
}

fn print_usage() {
    println!(
        "obsession — harness kernel neutral (compatible con hooks de Claude Code)\n\
         \n\
         Uso:\n\
           obsession run [--model <id>] [--max-steps <n>] \"<encargo>\"\n\
           obsession oficio list\n\
           obsession oficio run <id> \"<encargo>\" [--person <p>] [--checkpoint-dir <dir>]\n\
           obsession oficio resume <id> <checkpoint.json> [--person <p>]\n\
           obsession notas list [--person <p>]\n\
           obsession notas add --person <p> --scope <s|global> --said-by <persona|agente> \"<texto>\"\n\
           obsession notas invalidate <note_id> [--by <motivo>]\n\
           obsession bench --oficio <id> [--runs <n>] [--set search|held_out]\n\
           obsession bench compare <a.json> <b.json>\n\
           obsession hooks\n\
           obsession provider add <nombre> <url> | list\n\
           obsession key set <nombre> | remove <nombre>"
    );
}

fn next_arg<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    let val = args
        .get(*i + 1)
        .map(String::as_str)
        .ok_or_else(|| format!("falta valor para `{flag}`"))?;
    *i += 2;
    Ok(val)
}

fn notes_journal() -> Result<MemoryJournal, String> {
    MemoryJournal::open(providers::data_dir()?.join("notes.jsonl"))
}

fn make_reopen(loaded: &oficio::LoadedOficio, warn_missing: bool) -> impl Fn(&Item) -> Check {
    let opener = open_bridge(&loaded.root, &loaded.manifest.mcp_servers);
    if warn_missing && opener.is_none() {
        eprintln!("aviso: el oficio no trae un MCP con la tool `open`; las citas quedan bloqueadas");
    }
    move |item: &Item| match &opener {
        Some(m) => check_from_open(
            m.lock()
                .map_err(|e| e.to_string())
                .and_then(|mut c| c.call("open", open_args(item))),
        ),
        None => Check::Blocked("sin servidor MCP con `open`".into()),
    }
}

fn run_oficio_opts(loaded: &oficio::LoadedOficio, checkpoint_dir: Option<PathBuf>) -> RunOptions<'static> {
    RunOptions {
        checkpoint_dir,
        max_worker_steps: 12,
        enable_mcp_workers: !loaded.manifest.mcp_servers.is_empty(),
        toolbox_factory: None,
    }
}

fn cmd_oficio(args: &[String]) -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let catalog = oficio::load_all(&cwd.join("oficios"))?;
    match args.first().map(String::as_str) {
        Some("list") => {
            if catalog.is_empty() {
                println!("no hay oficios en oficios/");
                return Ok(());
            }
            let mut ids: Vec<&String> = catalog.keys().collect();
            ids.sort();
            for id in ids {
                let of = &catalog[id];
                println!("{id}\t{}\tworker={} verifier={}", of.manifest.version, of.worker_model(), of.verifier_model());
            }
            Ok(())
        }
        Some("run") if args.len() >= 3 => {
            let id = &args[1];
            let mut person: Option<String> = None;
            let mut checkpoint_dir: Option<PathBuf> = None;
            let mut parts = Vec::new();
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--person" => person = Some(next_arg(args, &mut i, "--person")?.to_string()),
                    "--checkpoint-dir" => {
                        checkpoint_dir = Some(PathBuf::from(next_arg(args, &mut i, "--checkpoint-dir")?));
                    }
                    other => {
                        parts.push(other.to_string());
                        i += 1;
                    }
                }
            }
            let encargo = parts.join(" ");
            if encargo.trim().is_empty() {
                return Err("falta el encargo".into());
            }
            let loaded = oficio::find(&catalog, id)?;
            let perfil = match &person {
                Some(p) => notes_journal()?.build_profile(p, Some(id))?,
                None => None,
            };
            let reopen = make_reopen(loaded, true);
            let opts = run_oficio_opts(loaded, checkpoint_dir);
            let report = run_oficio_with_options(&HttpBackend, loaded, &encargo, perfil.as_deref(), &reopen, &opts, |ev| eprintln!("{ev}"))?;
            let code_failures = run_code_checks(loaded, &report);
            if !code_failures.is_empty() {
                eprintln!("chequeos de código fallaron: {}", code_failures.join("; "));
            }
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            Ok(())
        }
        Some("resume") if args.len() >= 3 => {
            let id = &args[1];
            let ckpt_path = PathBuf::from(&args[2]);
            let mut person: Option<String> = None;
            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "--person" => person = Some(next_arg(args, &mut i, "--person")?.to_string()),
                    other => return Err(format!("flag desconocido en oficio resume: `{other}`")),
                }
            }
            let loaded = oficio::find(&catalog, id)?;
            let perfil = match &person {
                Some(p) => notes_journal()?.build_profile(p, Some(id))?,
                None => None,
            };
            let reopen = make_reopen(loaded, true);
            let opts = run_oficio_opts(loaded, ckpt_path.parent().map(Path::to_path_buf));
            let report = resume_oficio(&HttpBackend, loaded, &ckpt_path, perfil.as_deref(), &reopen, &opts, |ev| eprintln!("{ev}"))?;
            let code_failures = run_code_checks(loaded, &report);
            if !code_failures.is_empty() {
                eprintln!("chequeos de código fallaron: {}", code_failures.join("; "));
            }
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            Ok(())
        }
        _ => Err("uso: obsession oficio list | run <id> \"<encargo>\" | resume <id> <checkpoint.json>".into()),
    }
}

fn cmd_notas(args: &[String]) -> Result<(), String> {
    let journal = notes_journal()?;
    match args.first().map(String::as_str) {
        Some("list") => {
            let mut person: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--person" => person = Some(next_arg(args, &mut i, "--person")?.to_string()),
                    other => return Err(format!("flag desconocido en notas list: `{other}`")),
                }
            }
            let notes = journal.all_notes(person.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&notes).unwrap());
            Ok(())
        }
        Some("add") => {
            let mut person = "default".to_string();
            let mut scope = "global".to_string();
            let mut said_by = SaidBy::Persona;
            let mut text_parts = Vec::new();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--person" => person = next_arg(args, &mut i, "--person")?.to_string(),
                    "--scope" => scope = next_arg(args, &mut i, "--scope")?.to_string(),
                    "--said-by" => {
                        let val = next_arg(args, &mut i, "--said-by")?;
                        said_by = match val {
                            "agente" => SaidBy::Agente,
                            "persona" => SaidBy::Persona,
                            other => return Err(format!("said-by inválido `{other}`; usa persona o agente")),
                        };
                    }
                    other => {
                        text_parts.push(other.to_string());
                        i += 1;
                    }
                }
            }
            let note = journal.add(&person, &text_parts.join(" "), &scope, "cli", said_by)?;
            println!("{}", serde_json::to_string_pretty(&note).unwrap());
            Ok(())
        }
        Some("invalidate") if args.len() >= 2 => {
            let note_id = &args[1];
            let mut by = "cli".to_string();
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--by" => by = next_arg(args, &mut i, "--by")?.to_string(),
                    other => return Err(format!("flag desconocido en notas invalidate: `{other}`")),
                }
            }
            let changed = journal.invalidate(note_id, &by)?;
            println!("{}", if changed { "nota invalidada" } else { "nota no encontrada o ya invalidada" });
            Ok(())
        }
        _ => Err("uso: obsession notas list | add | invalidate <id>".into()),
    }
}

fn cmd_bench(args: &[String]) -> Result<(), String> {
    if args.first().map(String::as_str) == Some("compare") {
        if args.len() != 3 {
            return Err("uso: obsession bench compare <a.json> <b.json>".into());
        }
        let a: BenchReport = serde_json::from_str(&std::fs::read_to_string(&args[1]).map_err(|e| e.to_string())?)
            .map_err(|e| format!("reporte A inválido: {e}"))?;
        let b: BenchReport = serde_json::from_str(&std::fs::read_to_string(&args[2]).map_err(|e| e.to_string())?)
            .map_err(|e| format!("reporte B inválido: {e}"))?;
        println!("{}", bench::compare_reports(&a, &b)?);
        return Ok(());
    }

    let mut oficio_id: Option<String> = None;
    let mut runs: usize = 3;
    let mut set_name = "held_out".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--oficio" => oficio_id = Some(next_arg(args, &mut i, "--oficio")?.to_string()),
            "--runs" => {
                runs = next_arg(args, &mut i, "--runs")?
                    .parse()
                    .map_err(|_| "--runs debe ser entero positivo")?;
            }
            "--set" => set_name = next_arg(args, &mut i, "--set")?.to_string(),
            other => return Err(format!("flag desconocido en bench: `{other}`")),
        }
    }
    let id = oficio_id.ok_or("falta `--oficio <id>`")?;
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let catalog = oficio::load_all(&cwd.join("oficios"))?;
    let loaded = oficio::find(&catalog, &id)?;
    let reopen = make_reopen(loaded, false);
    let report = bench::run_bench(&HttpBackend, loaded, &set_name, runs, &reopen)?;
    let out_dir = cwd.join("bench").join(&id);
    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let json_path = out_dir.join(format!("{set_name}.json"));
    std::fs::write(&json_path, serde_json::to_string_pretty(&report).unwrap()).map_err(|e| e.to_string())?;
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    eprintln!("reporte guardado en {}", json_path.display());
    Ok(())
}

fn open_args(item: &Item) -> Value {
    let mut args = json!({ "url": item.url });
    if let Some(title) = item.attrs.get("title").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        args["title"] = json!(title);
    }
    args
}

/// Starts the first package MCP server that exposes `open`, for the deterministic recheck.
/// `{package}` in its args becomes the package folder, and OPEN_ALLOW_ANY=1 lets it reopen URLs found in other processes.
fn open_bridge(root: &Path, servers: &HashMap<String, Value>) -> Option<Mutex<mcp::Client>> {
    let mut names: Vec<&String> = servers.keys().collect();
    names.sort();
    for name in names {
        let mut cfg = mcp::expand_package_config(root, &servers[name]);
        if !cfg["env"].is_object() {
            cfg["env"] = json!({});
        }
        cfg["env"]["OPEN_ALLOW_ANY"] = json!("1");
        let Ok(mut client) = mcp::Client::from_config(&cfg) else { continue };
        if client.list_tools().is_ok_and(|t| t.iter().any(|t| t["name"] == "open")) {
            return Some(Mutex::new(client));
        }
    }
    None
}

fn load_hooks(cwd: &Path, irreversible: Vec<String>) -> HookRegistry {
    let mut reg = HookRegistry::new();
    reg.add(GuardHook::new(irreversible, obsession_core::guards::collect_env_secrets()));
    for rel in [".claude/settings.json", ".claude/settings.local.json", ".obsession/hooks.json"] {
        let p = cwd.join(rel);
        if p.exists() {
            let _ = reg.load_claude_file(&p);
        }
    }
    reg
}

fn cmd_hooks() -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let reg = load_hooks(&cwd, vec!["Bash".into()]);
    println!("Guardas internas: activas (PreToolUse irreversibles + PostToolUse <datos> + redacción)");
    println!("Hooks externos cargados (formato Claude Code): {}", reg.command_count());
    Ok(())
}

fn cmd_run(args: &[String]) -> Result<(), String> {
    let mut model = std::env::var("OBSESSION_MAIN").unwrap_or_else(|_| "workbuddy-ai/hy4flash-free".into());
    let mut max_steps: usize = 20;
    let mut prompt_parts = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--model" => model = next_arg(args, &mut i, "--model")?.to_string(),
            "--max-steps" => {
                max_steps = next_arg(args, &mut i, "--max-steps")?
                    .parse()
                    .map_err(|_| "max-steps debe ser entero")?;
            }
            other => {
                prompt_parts.push(other.to_string());
                i += 1;
            }
        }
    }
    let prompt = prompt_parts.join(" ");
    if prompt.trim().is_empty() {
        return Err("falta el encargo: `obsession run \"...\"`".into());
    }

    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut toolbox = ToolBox::with_builtins(&cwd);
    let hooks = load_hooks(&cwd, toolbox.irreversible_names());
    let cfg = KernelConfig {
        session_id: format!("cli-{}", std::process::id()),
        cwd: cwd.to_string_lossy().into_owned(),
        model,
        system_prompt: obsession_core::NUCLEO_PROMPT.into(),
        max_steps,
    };

    let res = run_loop(
        &HttpBackend,
        &mut toolbox,
        &hooks,
        &cfg,
        &prompt,
        |ev| eprintln!("{ev}"),
        |reason, tool_args| {
            if !io::stdin().is_terminal() {
                eprintln!("Confirmar ({reason}) {tool_args} -> denegado (stdin no interactivo)");
                return false;
            }
            eprint!("Confirmar ({reason}) {tool_args} [s/N]: ");
            let _ = io::stderr().flush();
            let mut ans = String::new();
            let _ = io::stdin().read_line(&mut ans);
            matches!(ans.trim().to_ascii_lowercase().as_str(), "s" | "si" | "y" | "yes")
        },
    )?;

    println!("{}", res.final_text);
    eprintln!("uso: {}", res.usage);
    Ok(())
}

fn cmd_provider(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("add") if args.len() == 3 => {
            providers::add(&args[1], &args[2])?;
            println!("proveedor `{}` guardado", args[1]);
            Ok(())
        }
        Some("list") => {
            for (name, url, has_key) in providers::list()? {
                println!("{name}\t{url}\tclave={}", if has_key { "si" } else { "no" });
            }
            Ok(())
        }
        _ => Err("uso: obsession provider add <nombre> <url> | list".into()),
    }
}

fn cmd_key(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("set") if args.len() == 2 => {
            let mut key = String::new();
            io::stdin().read_to_string(&mut key).map_err(|e| e.to_string())?;
            providers::set_key(&args[1], &key)?;
            println!("clave guardada para `{}`", args[1]);
            Ok(())
        }
        Some("remove") if args.len() == 2 => {
            let removed = providers::remove_key(&args[1])?;
            println!("{}", if removed { "clave eliminada" } else { "no había clave" });
            Ok(())
        }
        _ => Err("uso: obsession key set <nombre> | remove <nombre>".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_arg_reads_value_and_rejects_trailing_flag() {
        let args: Vec<String> = vec!["--person".into(), "ana".into(), "--checkpoint-dir".into()];
        let mut i = 0;
        assert_eq!(next_arg(&args, &mut i, "--person").unwrap(), "ana");
        assert_eq!(i, 2);
        let err = next_arg(&args, &mut i, "--checkpoint-dir").unwrap_err();
        assert!(err.contains("--checkpoint-dir"), "unexpected error: {err}");
        assert_eq!(i, 2);
    }

    /// Runs the real investigar MCP when its dependencies are installed; an http URL is rejected without network.
    #[test]
    fn bridges_investigar_open_tool() {
        let pkg = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oficios/investigar");
        if !pkg.join("mcp/node_modules").exists() {
            eprintln!("omitido: falta `npm install` en oficios/investigar/mcp");
            return;
        }
        let servers: HashMap<String, Value> =
            HashMap::from([("investigar".into(), json!({"command": "node", "args": ["{package}/mcp/server.mjs"]}))]);
        let opener = open_bridge(&pkg, &servers).expect("el MCP de investigar expone `open`");
        let r = opener.lock().unwrap().call("open", json!({"url": "http://example.com/"}));
        // Sin OPEN_ALLOW_ANY el motivo sería "no viene de un resultado de búsqueda": así se comprueba que el puente lo activa.
        assert_eq!(check_from_open(r), Check::Blocked("solo https".into()));
    }

    #[test]
    fn open_args_forwards_optional_title() {
        let with_title: Item = serde_json::from_value(json!({
            "id": "i1",
            "source": "web",
            "url": "https://example.com/a",
            "title": "Documento A"
        }))
        .unwrap();
        assert_eq!(open_args(&with_title), json!({"url": "https://example.com/a", "title": "Documento A"}));

        let without_title: Item = serde_json::from_value(json!({
            "id": "i2",
            "source": "web",
            "url": "https://example.com/b"
        }))
        .unwrap();
        assert_eq!(open_args(&without_title), json!({"url": "https://example.com/b"}));
    }
}
