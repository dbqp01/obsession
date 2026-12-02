//! Claude Code-compatible lifecycle hook engine.
//! Supports both in-process Rust hooks (e.g. `guards::GuardHook`) and external command hooks
//! loaded from `.claude/settings.json`, `.claude/settings.local.json`, or `.obsession/hooks.json`.
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HookEvent {
    SessionStart,
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    Stop,
    SubagentStop,
}

impl HookEvent {
    pub fn as_str(&self) -> &'static str {
        match self {
            HookEvent::SessionStart => "SessionStart",
            HookEvent::UserPromptSubmit => "UserPromptSubmit",
            HookEvent::PreToolUse => "PreToolUse",
            HookEvent::PostToolUse => "PostToolUse",
            HookEvent::Stop => "Stop",
            HookEvent::SubagentStop => "SubagentStop",
        }
    }
}

#[derive(Debug, Clone)]
pub struct HookContext {
    pub session_id: String,
    pub cwd: String,
    pub event: HookEvent,
    pub tool_name: Option<String>,
    pub tool_input: Option<Value>,
    pub tool_response: Option<String>,
    pub prompt: Option<String>,
    pub stop_hook_active: bool,
}

impl HookContext {
    /// Serializes to the exact JSON payload Claude Code pipes to command hooks on stdin.
    pub fn to_claude_json(&self) -> Value {
        let mut obj = json!({
            "session_id": self.session_id,
            "cwd": self.cwd,
            "hook_event_name": self.event.as_str(),
        });
        if let Some(t) = &self.tool_name {
            obj["tool_name"] = json!(t);
        }
        if let Some(i) = &self.tool_input {
            obj["tool_input"] = i.clone();
        }
        if let Some(r) = &self.tool_response {
            obj["tool_response"] = json!(r);
        }
        if let Some(p) = &self.prompt {
            obj["prompt"] = json!(p);
        }
        if matches!(self.event, HookEvent::Stop | HookEvent::SubagentStop) {
            obj["stop_hook_active"] = json!(self.stop_hook_active);
        }
        obj
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookDecision {
    Allow,
    Deny(String),
    Ask(String),
}

#[derive(Debug, Clone)]
pub struct HookOutcome {
    pub decision: HookDecision,
    pub updated_input: Option<Value>,
    pub updated_output: Option<String>,
    pub system_message: Option<String>,
}

impl HookOutcome {
    pub fn allow() -> Self {
        Self {
            decision: HookDecision::Allow,
            updated_input: None,
            updated_output: None,
            system_message: None,
        }
    }

    pub fn deny(reason: impl Into<String>) -> Self {
        Self { decision: HookDecision::Deny(reason.into()), ..Self::allow() }
    }

    pub fn ask(reason: impl Into<String>) -> Self {
        Self { decision: HookDecision::Ask(reason.into()), ..Self::allow() }
    }
}

/// In-process hook implemented in Rust.
pub trait Hook: Send + Sync {
    fn on_event(&self, ctx: &HookContext) -> HookOutcome;
}

/// External shell command hook compatible with Claude Code's `settings.json` / `hooks.json`.
#[derive(Debug, Clone)]
pub struct CommandHook {
    pub event: HookEvent,
    pub matcher: Option<String>,
    matcher_re: Option<Regex>,
    pub command: String,
}

fn hook_timeout() -> std::time::Duration {
    let secs = std::env::var("OBSESSION_HOOK_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&s| s > 0)
        .unwrap_or(30);
    std::time::Duration::from_secs(secs)
}

impl CommandHook {
    pub fn new(event: HookEvent, matcher: Option<String>, command: String) -> Self {
        let matcher_re = matcher
            .as_deref()
            .filter(|p| !p.is_empty() && *p != "*")
            .and_then(|p| Regex::new(p).ok());
        Self { event, matcher, matcher_re, command }
    }

    fn matches(&self, ctx: &HookContext) -> bool {
        if self.event != ctx.event {
            return false;
        }
        let Some(pattern) = &self.matcher else {
            return true;
        };
        if pattern.is_empty() || pattern == "*" {
            return true;
        }
        let target = ctx.tool_name.as_deref().unwrap_or("");
        self.matcher_re
            .as_ref()
            .map(|re| re.is_match(target))
            .unwrap_or(pattern == target)
    }

    fn execute(&self, ctx: &HookContext) -> HookOutcome {
        let payload = ctx.to_claude_json().to_string();
        let Ok(out) = crate::guards::run_shell_command(
            &self.command,
            Path::new(&ctx.cwd),
            Some(payload.as_bytes()),
            hook_timeout(),
        ) else {
            return HookOutcome::allow();
        };
        let code = out.code.unwrap_or(1);
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();

        // Claude Code convention: exit 2 blocks with stderr as the reason.
        if code == 2 {
            return HookOutcome::deny(if stderr.is_empty() { "bloqueado por hook".into() } else { stderr });
        }
        if code != 0 || stdout.is_empty() {
            return HookOutcome::allow();
        }
        parse_claude_hook_stdout(ctx.event, &stdout)
    }
}

/// Parses Claude Code hook JSON stdout into a `HookOutcome`.
/// Plain-text stdout is only injected as context on `SessionStart` and `UserPromptSubmit`.
pub fn parse_claude_hook_stdout(event: HookEvent, stdout: &str) -> HookOutcome {
    let Ok(v) = serde_json::from_str::<Value>(stdout) else {
        return if matches!(event, HookEvent::SessionStart | HookEvent::UserPromptSubmit) {
            HookOutcome { system_message: Some(stdout.to_string()), ..HookOutcome::allow() }
        } else {
            HookOutcome::allow()
        };
    };
    let mut outcome = HookOutcome::allow();
    let specific = &v["hookSpecificOutput"];
    let reason = v["reason"]
        .as_str()
        .or_else(|| specific["permissionDecisionReason"].as_str())
        .unwrap_or("bloqueado por hook")
        .to_string();

    match specific["permissionDecision"].as_str().or_else(|| v["decision"].as_str()) {
        Some("deny") | Some("block") => outcome.decision = HookDecision::Deny(reason),
        Some("ask") => outcome.decision = HookDecision::Ask(reason),
        _ => {}
    }
    if let Some(updated) = specific.get("updatedInput").cloned() {
        outcome.updated_input = Some(updated);
    }
    if let Some(out) = specific["updatedOutput"].as_str() {
        outcome.updated_output = Some(out.to_string());
    }
    if let Some(msg) = v["systemMessage"]
        .as_str()
        .or_else(|| specific["additionalContext"].as_str())
    {
        outcome.system_message = Some(msg.to_string());
    }
    outcome
}

/// Registry that fires in-process hooks followed by external Claude-compatible command hooks.
#[derive(Default)]
pub struct HookRegistry {
    in_process: Vec<Box<dyn Hook>>,
    commands: Vec<CommandHook>,
}

impl HookRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, hook: impl Hook + 'static) {
        self.in_process.push(Box::new(hook));
    }

    /// Loads Claude Code `settings.json` or plugin `hooks/hooks.json` format.
    pub fn load_claude_file(&mut self, path: &Path) -> Result<usize, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.load_claude_json(&text)
    }

    pub fn load_claude_json(&mut self, json_str: &str) -> Result<usize, String> {
        #[derive(Deserialize)]
        struct HookEntry {
            #[serde(rename = "type")]
            kind: Option<String>,
            command: Option<String>,
        }
        #[derive(Deserialize)]
        struct MatcherBlock {
            matcher: Option<String>,
            hooks: Vec<HookEntry>,
        }
        #[derive(Deserialize)]
        struct Root {
            #[serde(default)]
            hooks: HashMap<String, Vec<MatcherBlock>>,
        }

        let root: Root = serde_json::from_str(json_str).map_err(|e| format!("hooks JSON inválido: {e}"))?;
        let mut count = 0;
        for (event_name, blocks) in root.hooks {
            let Ok(event) = serde_json::from_value::<HookEvent>(json!(event_name)) else {
                continue;
            };
            for block in blocks {
                for h in block.hooks {
                    if h.kind.as_deref().unwrap_or("command") == "command"
                        && let Some(command) = h.command
                    {
                        self.commands.push(CommandHook::new(event, block.matcher.clone(), command));
                        count += 1;
                    }
                }
            }
        }
        Ok(count)
    }

    pub fn command_count(&self) -> usize {
        self.commands.len()
    }

    /// Fires all matching hooks in order. Propagates input/output mutations and stops on Deny/Ask.
    pub fn fire(&self, mut ctx: HookContext) -> HookOutcome {
        let mut merged = HookOutcome::allow();
        let mut messages = Vec::new();

        let apply = |res: HookOutcome,
                     ctx: &mut HookContext,
                     merged: &mut HookOutcome,
                     messages: &mut Vec<String>|
         -> bool {
            if let Some(m) = res.system_message {
                messages.push(m);
            }
            if let Some(inp) = res.updated_input {
                ctx.tool_input = Some(inp.clone());
                merged.updated_input = Some(inp);
            }
            if let Some(out) = res.updated_output {
                ctx.tool_response = Some(out.clone());
                merged.updated_output = Some(out);
            }
            match res.decision {
                HookDecision::Allow => false,
                other => {
                    merged.decision = other;
                    true
                }
            }
        };

        for h in &self.in_process {
            if apply(h.on_event(&ctx), &mut ctx, &mut merged, &mut messages) {
                break;
            }
        }
        if merged.decision == HookDecision::Allow {
            for c in &self.commands {
                if c.matches(&ctx) && apply(c.execute(&ctx), &mut ctx, &mut merged, &mut messages) {
                    break;
                }
            }
        }
        if !messages.is_empty() {
            merged.system_message = Some(messages.join("\n"));
        }
        merged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_claude_settings_hooks_format() {
        let cfg = r#"{
            "hooks": {
                "PreToolUse": [
                    { "matcher": "Bash|Write", "hooks": [{ "type": "command", "command": "echo ok" }] }
                ],
                "Stop": [
                    { "hooks": [{ "type": "command", "command": "echo check" }] }
                ]
            }
        }"#;
        let mut reg = HookRegistry::new();
        assert_eq!(reg.load_claude_json(cfg).unwrap(), 2);
        assert_eq!(reg.command_count(), 2);
    }

    #[test]
    fn parses_claude_hook_json_decisions() {
        let deny = parse_claude_hook_stdout(HookEvent::Stop, r#"{"decision":"block","reason":"faltan pruebas"}"#);
        assert_eq!(deny.decision, HookDecision::Deny("faltan pruebas".into()));

        let ask = parse_claude_hook_stdout(
            HookEvent::PreToolUse,
            r#"{"hookSpecificOutput":{"permissionDecision":"ask","permissionDecisionReason":"comando riesgoso"}}"#,
        );
        assert_eq!(ask.decision, HookDecision::Ask("comando riesgoso".into()));

        let rewrite = parse_claude_hook_stdout(
            HookEvent::PreToolUse,
            r#"{"hookSpecificOutput":{"permissionDecision":"allow","updatedInput":{"path":"safe.txt"}},"systemMessage":"nota"}"#,
        );
        assert_eq!(rewrite.decision, HookDecision::Allow);
        assert_eq!(rewrite.updated_input.unwrap()["path"], "safe.txt");
        assert_eq!(rewrite.system_message.unwrap(), "nota");

        // Plain-text stdout is injected ONLY on SessionStart / UserPromptSubmit
        assert_eq!(
            parse_claude_hook_stdout(HookEvent::SessionStart, "contexto").system_message.as_deref(),
            Some("contexto")
        );
        assert!(parse_claude_hook_stdout(HookEvent::PreToolUse, "ruido").system_message.is_none());
    }

    #[test]
    fn executes_command_hooks_for_exit2_deny_and_exit0_json() {
        let tmp = std::env::temp_dir().join(format!("obsession-hooks-exec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(
            tmp.join("ask.json"),
            r#"{"hookSpecificOutput":{"permissionDecision":"ask","permissionDecisionReason":"requiere ok"}}"#,
        )
        .unwrap();

        let cwd = tmp.to_string_lossy().into_owned();
        let deny_cmd = if cfg!(windows) {
            "echo bloqueado por regla 1>&2 && exit 2"
        } else {
            "echo 'bloqueado por regla' >&2; exit 2"
        };
        let ask_cmd = if cfg!(windows) {
            "type ask.json"
        } else {
            "cat ask.json"
        };

        let cfg = json!({
            "hooks": {
                "PreToolUse": [
                    { "matcher": "Bash", "hooks": [{ "type": "command", "command": deny_cmd }] },
                    { "matcher": "Write", "hooks": [{ "type": "command", "command": ask_cmd }] }
                ]
            }
        });
        let mut reg = HookRegistry::new();
        assert_eq!(reg.load_claude_json(&cfg.to_string()).unwrap(), 2);

        let deny_out = reg.fire(HookContext {
            session_id: "h1".into(),
            cwd: cwd.clone(),
            event: HookEvent::PreToolUse,
            tool_name: Some("Bash".into()),
            tool_input: Some(json!({"command": "echo hi"})),
            tool_response: None,
            prompt: None,
            stop_hook_active: false,
        });
        assert_eq!(deny_out.decision, HookDecision::Deny("bloqueado por regla".into()));

        let ask_out = reg.fire(HookContext {
            session_id: "h1".into(),
            cwd,
            event: HookEvent::PreToolUse,
            tool_name: Some("Write".into()),
            tool_input: Some(json!({"path": "a.txt"})),
            tool_response: None,
            prompt: None,
            stop_hook_active: false,
        });
        assert_eq!(ask_out.decision, HookDecision::Ask("requiere ok".into()));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
