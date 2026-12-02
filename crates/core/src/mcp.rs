//! Minimal generic MCP client over stdio (newline-delimited JSON-RPC 2.0).
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const PROTOCOL: &str = "2025-06-18";
const DEFAULT_REQUEST_TIMEOUT_SECS: u64 = 60;
const MAX_STDERR_LINES: usize = 40;
const MAX_STDERR_LINE_CHARS: usize = 500;

fn default_request_timeout() -> Duration {
    let secs = std::env::var("OBSESSION_MCP_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&s| s > 0)
        .unwrap_or(DEFAULT_REQUEST_TIMEOUT_SECS);
    Duration::from_secs(secs)
}

pub struct Client {
    child: Child,
    stdin: ChildStdin,
    stdout_rx: mpsc::Receiver<Result<Option<String>, String>>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    request_timeout: Duration,
    next_id: u64,
}

/// Clones an MCP server config and expands `"{package}"` placeholders inside `args`.
pub fn expand_package_config(root: &std::path::Path, cfg: &Value) -> Value {
    let mut expanded = cfg.clone();
    if let Some(args) = expanded["args"].as_array_mut() {
        let root_str = root.to_string_lossy();
        for a in args.iter_mut() {
            if let Some(s) = a.as_str() {
                *a = json!(s.replace("{package}", &root_str));
            }
        }
    }
    expanded
}

impl Client {
    /// Starts an MCP server from a package manifest config, expanding `"{package}"` in `args`.
    pub fn from_package_config(root: &std::path::Path, cfg: &Value) -> Result<Self, String> {
        Self::from_config(&expand_package_config(root, cfg))
    }

    /// Starts an MCP server from a JSON config `{ "command": "...", "args": [...], "env": {...} }`.
    pub fn from_config(cfg: &Value) -> Result<Self, String> {
        let command = cfg["command"]
            .as_str()
            .ok_or("configuración MCP sin campo `command`")?;
        let args: Vec<String> = cfg["args"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a.as_str().map(String::from))
            .collect();
        let envs: Vec<(String, String)> = cfg["env"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
            .collect();
        Self::spawn_with_env(command, &args, &envs)
    }

    pub fn spawn(command: &str, args: &[String]) -> Result<Self, String> {
        Self::spawn_with_env(command, args, &[])
    }

    pub fn spawn_with_env(command: &str, args: &[String], envs: &[(String, String)]) -> Result<Self, String> {
        Self::spawn_with_env_and_timeout(command, args, envs, default_request_timeout())
    }

    pub fn spawn_with_env_and_timeout(
        command: &str,
        args: &[String],
        envs: &[(String, String)],
        request_timeout: Duration,
    ) -> Result<Self, String> {
        let mut cmd = Command::new(command);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().map_err(|e| format!("{command}: {e}"))?;
        let stdin = child.stdin.take().ok_or("no se pudo abrir stdin MCP")?;
        let stdout = child.stdout.take().ok_or("no se pudo abrir stdout MCP")?;
        let stderr = child.stderr.take().ok_or("no se pudo abrir stderr MCP")?;

        let (stdout_tx, stdout_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = stdout_tx.send(Ok(None));
                        break;
                    }
                    Ok(_) => {
                        if stdout_tx.send(Ok(Some(line.clone()))).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = stdout_tx.send(Err(e.to_string()));
                        break;
                    }
                }
            }
        });

        let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_STDERR_LINES)));
        let stderr_buf = Arc::clone(&stderr_tail);
        std::thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let clipped: String = trimmed.chars().take(MAX_STDERR_LINE_CHARS).collect();
                if let Ok(mut guard) = stderr_buf.lock() {
                    if guard.len() >= MAX_STDERR_LINES {
                        guard.pop_front();
                    }
                    guard.push_back(clipped);
                }
            }
        });

        let mut c = Client {
            child,
            stdin,
            stdout_rx,
            stderr_tail,
            request_timeout,
            next_id: 0,
        };
        c.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL,
                "capabilities": {},
                "clientInfo": {"name": "obsession", "version": env!("CARGO_PKG_VERSION")}
            }),
        )?;
        c.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(c)
    }

    /// Returns the most recent non-empty stderr lines captured from the MCP child process.
    pub fn stderr_tail(&self) -> Vec<String> {
        self.stderr_tail
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    fn with_stderr(&self, msg: String) -> String {
        let mut lines = self.stderr_tail();
        if lines.is_empty() {
            // Brief yield so a crashing child's final stderr line can flush into the ring buffer.
            std::thread::sleep(Duration::from_millis(20));
            lines = self.stderr_tail();
        }
        if lines.is_empty() {
            msg
        } else {
            let tail = lines.into_iter().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ");
            format!("{msg} [stderr: {tail}]")
        }
    }

    /// Tools declared by the server: `[{name, description, inputSchema}]`.
    pub fn list_tools(&mut self) -> Result<Vec<Value>, String> {
        Ok(self.request("tools/list", json!({}))?["tools"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    /// Calls a tool and returns its concatenated text content; `isError: true` returns `Err`.
    pub fn call(&mut self, tool: &str, arguments: Value) -> Result<String, String> {
        let r = self.request("tools/call", json!({"name": tool, "arguments": arguments}))?;
        let text: String = r["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["text"].as_str())
            .collect();
        if r["isError"] == true { Err(text) } else { Ok(text) }
    }

    fn send(&mut self, msg: &Value) -> Result<(), String> {
        writeln!(self.stdin, "{msg}")
            .and_then(|_| self.stdin.flush())
            .map_err(|e| self.with_stderr(e.to_string()))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let deadline = Instant::now() + self.request_timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(self.with_stderr(format!(
                    "tiempo de espera agotado ({:.1}s) durante {method}",
                    self.request_timeout.as_secs_f64()
                )));
            }
            match self.stdout_rx.recv_timeout(remaining) {
                Ok(Ok(Some(line))) => {
                    let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
                    if msg["id"] != id {
                        continue;
                    }
                    if let Some(err) = msg.get("error") {
                        return Err(self.with_stderr(format!("{method}: {}", err["message"])));
                    }
                    return Ok(msg["result"].clone());
                }
                Ok(Ok(None)) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(self.with_stderr(format!("el servidor MCP cerró durante {method}")));
                }
                Ok(Err(e)) => {
                    return Err(self.with_stderr(format!("error leyendo stdout MCP durante {method}: {e}")));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return Err(self.with_stderr(format!(
                        "tiempo de espera agotado ({:.1}s) durante {method}",
                        self.request_timeout.as_secs_f64()
                    )));
                }
            }
        }
    }
}

/// Maps an `open` tool result to a recheck `Check`: non-empty string or `true` in `blocked` or a tool error is Blocked, JSON is Ok, plain text becomes `{text}`.
pub fn check_from_open(result: Result<String, String>) -> crate::item::Check {
    use crate::item::Check;
    match result {
        Err(e) => Check::Blocked(e),
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(v) if v.get("blocked").is_some_and(|b| b == true || b.as_str().is_some_and(|s| !s.is_empty())) => {
                Check::Blocked(v["blocked"].as_str().unwrap_or("bloqueado").to_string())
            }
            Ok(v) if v.is_object() => Check::Ok(v),
            _ => Check::Ok(json!({ "text": text })),
        },
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Check;

    #[test]
    fn maps_open_results_to_checks() {
        assert_eq!(check_from_open(Ok(r#"{"url":"https://a","blocked":"403"}"#.into())), Check::Blocked("403".into()));
        assert_eq!(check_from_open(Err("caído".into())), Check::Blocked("caído".into()));
        assert_eq!(check_from_open(Ok(r#"{"text":"hola","blocked":null}"#.into())), Check::Ok(json!({"text": "hola", "blocked": null})));
        assert_eq!(check_from_open(Ok(r#"{"text":"hola","blocked":false}"#.into())), Check::Ok(json!({"text": "hola", "blocked": false})));
        assert_eq!(check_from_open(Ok(r#"{"text":"hola"}"#.into())), Check::Ok(json!({"text": "hola"})));
        assert_eq!(check_from_open(Ok("texto plano".into())), Check::Ok(json!({"text": "texto plano"})));
    }

    #[test]
    fn captures_stderr_on_child_exit_and_times_out_on_hang() {
        let (shell, flag, err_cmd, hang_cmd) = if cfg!(windows) {
            (
                "cmd",
                "/C",
                "echo boom_mcp_diag 1>&2 & exit /b 1",
                "ping -n 6 127.0.0.1 >nul",
            )
        } else {
            ("sh", "-c", "echo boom_mcp_diag >&2; exit 1", "sleep 5")
        };

        let err = Client::spawn_with_env_and_timeout(
            shell,
            &[flag.into(), err_cmd.into()],
            &[],
            Duration::from_secs(2),
        )
        .err()
        .expect("debe fallar al cerrar el proceso MCP");
        assert!(
            err.contains("boom_mcp_diag"),
            "el error debe incluir diagnóstico de stderr, recibido: {err}"
        );

        let started = Instant::now();
        let timeout_err = Client::spawn_with_env_and_timeout(
            shell,
            &[flag.into(), hang_cmd.into()],
            &[],
            Duration::from_millis(250),
        )
        .err()
        .expect("debe agotar tiempo de espera con hijo colgado");
        assert!(
            timeout_err.contains("tiempo de espera agotado"),
            "mensaje inesperado de timeout: {timeout_err}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "el timeout no debe bloquearse hasta el fin del proceso"
        );
    }
}
