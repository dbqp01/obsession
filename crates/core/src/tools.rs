//! Unified tool registry: Claude Code-style workspace tools + dynamic MCP tools (`mcp__<server>__<tool>`).
use crate::mcp;
use regex::Regex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub irreversible: bool,
}

impl ToolSpec {
    pub fn to_openai_tool(&self) -> Value {
        json!({
            "type": "function",
            "function": {
                "name": self.name,
                "description": self.description,
                "parameters": self.input_schema,
            }
        })
    }
}

#[derive(Clone)]
pub struct ToolBox {
    workspace: PathBuf,
    specs: Vec<ToolSpec>,
    mcp_servers: HashMap<String, Arc<Mutex<mcp::Client>>>,
    mcp_routes: HashMap<String, (String, String)>,
}

impl ToolBox {
    /// Creates a toolbox with Claude Code-style built-in workspace tools.
    pub fn with_builtins(workspace: impl Into<PathBuf>) -> Self {
        let workspace = workspace.into();
        let specs = vec![
            ToolSpec {
                name: "Read".into(),
                description: "Lee un archivo de texto dentro del espacio de trabajo.".into(),
                input_schema: json!({
                    "type": "object",
                    "required": ["path"],
                    "properties": {
                        "path": {"type": "string"},
                        "offset": {"type": "integer", "description": "línea inicial (1-indexed)"},
                        "limit": {"type": "integer", "description": "máximo de líneas"}
                    }
                }),
                irreversible: false,
            },
            ToolSpec {
                name: "Write".into(),
                description: "Crea o sobrescribe un archivo dentro del espacio de trabajo.".into(),
                input_schema: json!({
                    "type": "object",
                    "required": ["path", "content"],
                    "properties": {
                        "path": {"type": "string"},
                        "content": {"type": "string"}
                    }
                }),
                irreversible: false,
            },
            ToolSpec {
                name: "Edit".into(),
                description: "Reemplaza una coincidencia exacta en un archivo del espacio de trabajo.".into(),
                input_schema: json!({
                    "type": "object",
                    "required": ["path", "old_string", "new_string"],
                    "properties": {
                        "path": {"type": "string"},
                        "old_string": {"type": "string"},
                        "new_string": {"type": "string"}
                    }
                }),
                irreversible: false,
            },
            ToolSpec {
                name: "Glob".into(),
                description: "Lista archivos dentro del espacio de trabajo (opcionalmente bajo `path`) que coinciden con `pattern`.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "pattern": {"type": "string", "description": "patrón glob (*.rs, **/*.md) o subcadena, p.ej. .rs"},
                        "path": {"type": "string", "description": "subdirectorio relativo donde buscar, p.ej. crates/core/src"}
                    }
                }),
                irreversible: false,
            },
            ToolSpec {
                name: "Grep".into(),
                description: "Busca un patrón regex en los archivos del espacio de trabajo (opcionalmente bajo `path`).".into(),
                input_schema: json!({
                    "type": "object",
                    "required": ["pattern"],
                    "properties": {
                        "pattern": {"type": "string"},
                        "path": {"type": "string", "description": "subdirectorio o archivo relativo donde buscar"}
                    }
                }),
                irreversible: false,
            },
            ToolSpec {
                name: "Bash".into(),
                description: "Ejecuta un comando de shell en el espacio de trabajo.".into(),
                input_schema: json!({
                    "type": "object",
                    "required": ["command"],
                    "properties": {
                        "command": {"type": "string"}
                    }
                }),
                irreversible: true,
            },
        ];
        Self {
            workspace,
            specs,
            mcp_servers: HashMap::new(),
            mcp_routes: HashMap::new(),
        }
    }

    /// Empty toolbox (useful for pure-MCP agents or tests).
    pub fn empty(workspace: impl Into<PathBuf>) -> Self {
        Self {
            workspace: workspace.into(),
            specs: Vec::new(),
            mcp_servers: HashMap::new(),
            mcp_routes: HashMap::new(),
        }
    }

    /// Attaches an MCP server and registers its tools as `mcp__<server>__<tool>` (Claude Code convention).
    pub fn attach_mcp(&mut self, server_name: &str, mut client: mcp::Client) -> Result<usize, String> {
        let tools = client.list_tools()?;
        let mut added = 0;
        for t in tools {
            let Some(raw_name) = t["name"].as_str() else { continue };
            let full_name = format!("mcp__{server_name}__{raw_name}");
            let irreversible = t["annotations"]["destructiveHint"].as_bool().unwrap_or(false)
                || t["irreversible"].as_bool().unwrap_or(false);
            self.specs.push(ToolSpec {
                name: full_name.clone(),
                description: t["description"].as_str().unwrap_or("").to_string(),
                input_schema: t.get("inputSchema").cloned().unwrap_or_else(|| json!({"type": "object"})),
                irreversible,
            });
            self.mcp_routes.insert(full_name, (server_name.to_string(), raw_name.to_string()));
            added += 1;
        }
        self.mcp_servers.insert(server_name.to_string(), Arc::new(Mutex::new(client)));
        Ok(added)
    }

    pub fn specs(&self) -> &[ToolSpec] {
        &self.specs
    }

    pub fn irreversible_names(&self) -> Vec<String> {
        self.specs.iter().filter(|s| s.irreversible).map(|s| s.name.clone()).collect()
    }

    /// Deterministic, lexicographically sorted OpenAI tool schemas (keeps KV-cache prefix stable).
    pub fn openai_schemas(&self) -> Vec<Value> {
        let mut sorted: Vec<&ToolSpec> = self.specs.iter().collect();
        sorted.sort_by(|a, b| a.name.cmp(&b.name));
        sorted.into_iter().map(ToolSpec::to_openai_tool).collect()
    }

    pub fn call(&mut self, name: &str, args: &Value) -> Result<String, String> {
        if let Some((server, raw_tool)) = self.mcp_routes.get(name).cloned() {
            let client = self
                .mcp_servers
                .get(&server)
                .ok_or_else(|| format!("servidor MCP no conectado: {server}"))?;
            let mut guard = client
                .lock()
                .map_err(|_| format!("bloqueo MCP envenenado: {server}"))?;
            return guard.call(&raw_tool, args.clone());
        }
        match name {
            "Read" => self.tool_read(args),
            "Write" => self.tool_write(args),
            "Edit" => self.tool_edit(args),
            "Glob" => self.tool_glob(args),
            "Grep" => self.tool_grep(args),
            "Bash" => self.tool_bash(args),
            _ => Err(format!("herramienta desconocida: {name}")),
        }
    }

    /// Resolves a relative path strictly inside `self.workspace` (blocks `..`, drive prefixes, and symlink escapes).
    fn resolve_inside(&self, rel: &str) -> Result<PathBuf, String> {
        crate::guards::resolve_inside(&self.workspace, rel, false)
    }

    fn tool_read(&self, args: &Value) -> Result<String, String> {
        let path = self.resolve_inside(args["path"].as_str().ok_or("falta `path`")?)?;
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let offset = args["offset"].as_u64().unwrap_or(1).saturating_sub(1) as usize;
        let limit = args["limit"].as_u64().unwrap_or(400) as usize;
        let out: Vec<String> = text
            .lines()
            .enumerate()
            .skip(offset)
            .take(limit)
            .map(|(i, l)| format!("{}: {l}", i + 1))
            .collect();
        Ok(out.join("\n"))
    }

    fn tool_write(&self, args: &Value) -> Result<String, String> {
        let rel = args["path"].as_str().ok_or("falta `path`")?;
        let content = args["content"].as_str().ok_or("falta `content`")?;
        let path = self.resolve_inside(rel)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, content).map_err(|e| e.to_string())?;
        Ok(format!("escrito: {rel} ({} bytes)", content.len()))
    }

    fn tool_edit(&self, args: &Value) -> Result<String, String> {
        let rel = args["path"].as_str().ok_or("falta `path`")?;
        let old = args["old_string"].as_str().ok_or("falta `old_string`")?;
        let new = args["new_string"].as_str().ok_or("falta `new_string`")?;
        let path = self.resolve_inside(rel)?;
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let count = text.matches(old).count();
        if count == 0 {
            return Err("`old_string` no encontrado".into());
        }
        if count > 1 {
            return Err(format!("`old_string` aparece {count} veces; da más contexto"));
        }
        std::fs::write(&path, text.replacen(old, new, 1)).map_err(|e| e.to_string())?;
        Ok(format!("editado: {rel}"))
    }

    fn tool_glob(&self, args: &Value) -> Result<String, String> {
        let pat = args["pattern"].as_str().unwrap_or("");
        let matcher = GlobMatcher::parse(pat)?;
        let canon_root = std::fs::canonicalize(&self.workspace).unwrap_or_else(|_| self.workspace.clone());
        let start = match args["path"].as_str() {
            Some(p) if !p.is_empty() => self.resolve_inside(p)?,
            _ => canon_root.clone(),
        };
        let mut out = Vec::new();
        walk_files(&canon_root, &start, &mut |rel| {
            if matcher.matches(&rel) {
                out.push(rel);
            }
        });
        out.sort();
        Ok(out.into_iter().take(200).collect::<Vec<_>>().join("\n"))
    }

    fn tool_grep(&self, args: &Value) -> Result<String, String> {
        let pat = args["pattern"].as_str().ok_or("falta `pattern`")?;
        let re = Regex::new(pat).map_err(|e| format!("regex inválido: {e}"))?;
        let canon_root = std::fs::canonicalize(&self.workspace).unwrap_or_else(|_| self.workspace.clone());
        let start = match args["path"].as_str() {
            Some(p) if !p.is_empty() => self.resolve_inside(p)?,
            _ => canon_root.clone(),
        };
        let mut hits = Vec::new();
        let mut scan_file = |rel: String, full: &Path| {
            if hits.len() >= 100 {
                return;
            }
            if let Ok(text) = std::fs::read_to_string(full) {
                for (i, line) in text.lines().enumerate() {
                    if re.is_match(line) {
                        hits.push(format!("{rel}:{}: {line}", i + 1));
                        if hits.len() >= 100 {
                            break;
                        }
                    }
                }
            }
        };
        if start.is_file() {
            let rel = start.strip_prefix(&canon_root).unwrap_or(&start).to_string_lossy().replace('\\', "/");
            scan_file(rel, &start);
        } else {
            walk_files(&canon_root, &start, &mut |rel| {
                let full = canon_root.join(&rel);
                scan_file(rel, &full);
            });
        }
        let joined = hits.join("\n");
        Ok(cap_output(joined, 8_000))
    }

    fn tool_bash(&self, args: &Value) -> Result<String, String> {
        let command = args["command"].as_str().ok_or("falta `command`")?;
        let out = crate::guards::run_shell_command(command, &self.workspace, None, bash_timeout())?;
        let mut combined = String::from_utf8_lossy(&out.stdout).to_string();
        let err = String::from_utf8_lossy(&out.stderr);
        if !err.is_empty() {
            if !combined.is_empty() {
                combined.push('\n');
            }
            combined.push_str(&err);
        }
        let capped = cap_output(combined, 12_000);
        if out.code == Some(0) {
            Ok(capped)
        } else {
            Err(format!("exit {}: {capped}", out.code.unwrap_or(-1)))
        }
    }
}

fn bash_timeout() -> std::time::Duration {
    let secs = std::env::var("OBSESSION_BASH_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&s| s > 0)
        .unwrap_or(60);
    std::time::Duration::from_secs(secs)
}

fn cap_output(s: String, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n...[truncado: {} bytes totales]", &s[..end], s.len())
}

enum GlobMatcher {
    All,
    Substring(String),
    BaseName(Regex),
    FullPath(Regex),
}

impl GlobMatcher {
    fn parse(pat: &str) -> Result<Self, String> {
        if pat.is_empty() {
            return Ok(Self::All);
        }
        if !pat.contains('*') && !pat.contains('?') {
            return Ok(Self::Substring(pat.to_string()));
        }
        let norm = pat.replace('\\', "/");
        let norm = norm.strip_prefix("./").unwrap_or(&norm);
        let re = glob_to_regex(norm)?;
        if norm.contains('/') {
            Ok(Self::FullPath(re))
        } else {
            Ok(Self::BaseName(re))
        }
    }

    fn matches(&self, rel: &str) -> bool {
        match self {
            Self::All => true,
            Self::Substring(sub) => rel.contains(sub),
            Self::BaseName(re) => {
                let base = rel.rsplit('/').next().unwrap_or(rel);
                re.is_match(base)
            }
            Self::FullPath(re) => re.is_match(rel),
        }
    }
}

fn glob_to_regex(norm: &str) -> Result<Regex, String> {
    let chars: Vec<char> = norm.chars().collect();
    let mut re = String::from("^");
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '*' {
            if i + 1 < chars.len() && chars[i + 1] == '*' {
                while i + 1 < chars.len() && chars[i + 1] == '*' {
                    i += 1;
                }
                if i + 1 < chars.len() && chars[i + 1] == '/' {
                    re.push_str("(?:.*/)?");
                    i += 2;
                    continue;
                } else {
                    re.push_str(".*");
                }
            } else {
                re.push_str("[^/]*");
            }
        } else if chars[i] == '?' {
            re.push_str("[^/]");
        } else {
            let mut buf = [0u8; 4];
            let s = chars[i].encode_utf8(&mut buf);
            re.push_str(&regex::escape(s));
        }
        i += 1;
    }
    re.push('$');
    Regex::new(&re).map_err(|e| format!("patrón glob inválido `{norm}`: {e}"))
}

fn walk_files(root: &Path, dir: &Path, visit: &mut impl FnMut(String)) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_symlink()) {
            continue;
        }
        let p = entry.path();
        let name = entry.file_name();
        if matches!(name.to_str(), Some(".git" | "target" | "node_modules" | ".venv")) {
            continue;
        }
        if p.is_dir() {
            walk_files(root, &p, visit);
        } else if let Ok(rel) = p.strip_prefix(root) {
            visit(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_write_edit_and_blocks_traversal() {
        let tmp = std::env::temp_dir().join(format!("obsession-tools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let mut tb = ToolBox::with_builtins(&tmp);
        assert!(tb.call("Read", &json!({"path": "../secret.txt"})).is_err());
        #[cfg(windows)]
        assert!(tb.call("Read", &json!({"path": "C:secret.txt"})).is_err());
        tb.call("Write", &json!({"path": "a.txt", "content": "hola mundo"})).unwrap();
        tb.call("Edit", &json!({"path": "a.txt", "old_string": "mundo", "new_string": "taller"})).unwrap();
        let read = tb.call("Read", &json!({"path": "a.txt"})).unwrap();
        assert_eq!(read, "1: hola taller");

        // Verify deterministic lexicographical tool ordering for KV-cache stability
        let schemas = tb.openai_schemas();
        let names: Vec<&str> = schemas
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        let mut expected = names.clone();
        expected.sort();
        assert_eq!(names, expected);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn glob_supports_wildcards_substrings_and_skips_venv() {
        let tmp = std::env::temp_dir().join(format!("obsession-glob-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("src/nested")).unwrap();
        std::fs::create_dir_all(tmp.join("docs/sub")).unwrap();
        std::fs::create_dir_all(tmp.join(".venv/lib")).unwrap();
        std::fs::create_dir_all(tmp.join("mcp/.venv/bin")).unwrap();

        std::fs::write(tmp.join("README.md"), "root").unwrap();
        std::fs::write(tmp.join("docs/sub/guide.md"), "doc").unwrap();
        std::fs::write(tmp.join("src/lib.rs"), "fn a() {}").unwrap();
        std::fs::write(tmp.join("src/nested/mod.rs"), "fn b() {}").unwrap();
        std::fs::write(tmp.join("src/lib.rs.bak"), "backup").unwrap();
        std::fs::write(tmp.join("src/v1.txt"), "one").unwrap();
        std::fs::write(tmp.join("src/v10.txt"), "ten").unwrap();
        std::fs::write(tmp.join(".venv/lib/ignored.rs"), "skip").unwrap();
        std::fs::write(tmp.join("mcp/.venv/bin/ignored.md"), "skip").unwrap();

        let mut tb = ToolBox::with_builtins(&tmp);

        // Simple wildcard `*.rs` matches nested .rs files but not .rs.bak or .venv
        let rs = tb.call("Glob", &json!({"pattern": "*.rs"})).unwrap();
        assert_eq!(rs, "src/lib.rs\nsrc/nested/mod.rs");

        // Recursive glob `**/*.md` matches root and nested .md files, skipping .venv
        let md = tb.call("Glob", &json!({"pattern": "**/*.md"})).unwrap();
        assert_eq!(md, "README.md\ndocs/sub/guide.md");

        // Directory-scoped glob `src/*.rs` matches only direct children of src/
        let direct = tb.call("Glob", &json!({"pattern": "src/*.rs"})).unwrap();
        assert_eq!(direct, "src/lib.rs");

        // Single-char wildcard `?`
        let q = tb.call("Glob", &json!({"pattern": "v?.txt"})).unwrap();
        assert_eq!(q, "src/v1.txt");

        // Backwards-compatible substring match when no metacharacters exist
        let sub = tb.call("Glob", &json!({"pattern": "nested/mod"})).unwrap();
        assert_eq!(sub, "src/nested/mod.rs");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn grep_matches_lines_and_skips_symlinks() {
        let tmp = std::env::temp_dir().join(format!("obsession-grep-{}", std::process::id()));
        let outside = std::env::temp_dir().join(format!("obsession-grep-out-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(tmp.join("sub")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        std::fs::write(tmp.join("a.txt"), "primera linea\nclave_secreta=42\notra").unwrap();
        std::fs::write(tmp.join("sub/b.txt"), "sin match\nclave_secreta=99").unwrap();
        std::fs::write(outside.join("leak.txt"), "clave_secreta=OUTSIDE").unwrap();

        // Try creating a symlink pointing outside the workspace (skip check if OS denies symlink creation).
        let link_path = tmp.join("escape.txt");
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(outside.join("leak.txt"), &link_path).is_ok();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(outside.join("leak.txt"), &link_path).is_ok();

        let mut tb = ToolBox::with_builtins(&tmp);
        let hits = tb.call("Grep", &json!({"pattern": "clave_secreta=\\d+"})).unwrap();
        assert!(hits.contains("a.txt:2: clave_secreta=42"), "hits: {hits}");
        assert!(hits.contains("sub/b.txt:2: clave_secreta=99"), "hits: {hits}");

        let scoped = tb.call("Grep", &json!({"pattern": "clave_secreta", "path": "sub"})).unwrap();
        assert_eq!(scoped, "sub/b.txt:2: clave_secreta=99");

        if linked {
            let all_hits = tb.call("Grep", &json!({"pattern": "OUTSIDE"})).unwrap();
            assert!(all_hits.is_empty(), "Grep no debe seguir symlinks: {all_hits}");
            let glob_out = tb.call("Glob", &json!({"pattern": "escape"})).unwrap();
            assert!(glob_out.is_empty(), "Glob no debe seguir symlinks: {glob_out}");
        }

        let _ = std::fs::remove_dir_all(&tmp);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn bash_captures_stdout_stderr_nonzero_and_enforces_timeout() {
        let tmp = std::env::temp_dir().join(format!("obsession-bash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let mut tb = ToolBox::with_builtins(&tmp);

        // 1. stdout + stderr on success
        let ok_cmd = if cfg!(windows) {
            "echo hola_out && echo hola_err 1>&2"
        } else {
            "echo hola_out; echo hola_err >&2"
        };
        let out = tb.call("Bash", &json!({"command": ok_cmd})).unwrap();
        assert!(out.contains("hola_out"), "out: {out}");
        assert!(out.contains("hola_err"), "out: {out}");

        // 2. non-zero exit code
        let fail_cmd = if cfg!(windows) {
            "echo fallo 1>&2 && exit 3"
        } else {
            "echo fallo >&2; exit 3"
        };
        let err = tb.call("Bash", &json!({"command": fail_cmd})).unwrap_err();
        assert!(err.starts_with("exit 3:"), "err: {err}");
        assert!(err.contains("fallo"), "err: {err}");

        // 3. timeout enforcement via OBSESSION_BASH_TIMEOUT_SECS
        let prev = std::env::var_os("OBSESSION_BASH_TIMEOUT_SECS");
        // SAFETY: test-only env var override, reset immediately after the call.
        unsafe { std::env::set_var("OBSESSION_BASH_TIMEOUT_SECS", "1") };
        let slow_cmd = if cfg!(windows) {
            "ping -n 6 127.0.0.1 >nul"
        } else {
            "sleep 5"
        };
        let timeout_res = tb.call("Bash", &json!({"command": slow_cmd}));
        // SAFETY: reset previous OBSESSION_BASH_TIMEOUT_SECS state.
        unsafe {
            match prev {
                Some(v) => std::env::set_var("OBSESSION_BASH_TIMEOUT_SECS", v),
                None => std::env::remove_var("OBSESSION_BASH_TIMEOUT_SECS"),
            }
        }
        let timeout_err = timeout_res.unwrap_err();
        assert!(timeout_err.contains("tiempo de espera agotado"), "timeout_err: {timeout_err}");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
