//! OpenAI-compatible chat client, token ledger accumulator, and pluggable backend trait.
use crate::providers;
use serde_json::{Value, json};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static HTTP_CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();

fn http_client() -> Result<&'static reqwest::blocking::Client, String> {
    if let Some(client) = HTTP_CLIENT.get() {
        return Ok(client);
    }
    let built = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(420))
        .build()
        .map_err(|e| e.to_string())?;
    let _ = HTTP_CLIENT.set(built);
    Ok(HTTP_CLIENT.get().expect("HTTP_CLIENT initialized"))
}

/// Tokens spent in a run, shared across threads. Optional cap (off by default per filosofia IX).
pub struct Usage {
    prompt: AtomicU64,
    completion: AtomicU64,
    cached: AtomicU64,
    preamble: AtomicU64,
    max: Option<u64>,
}

impl Usage {
    pub fn new(max: Option<u64>) -> Self {
        Usage {
            prompt: AtomicU64::new(0),
            completion: AtomicU64::new(0),
            cached: AtomicU64::new(0),
            preamble: AtomicU64::new(0),
            max,
        }
    }

    /// Reads optional `OBSESSION_MAX_TOKENS`; unlimited when unset.
    pub fn from_env() -> Self {
        let max = std::env::var("OBSESSION_MAX_TOKENS").ok().and_then(|v| v.parse().ok());
        Self::new(max)
    }

    /// Adds the `usage` block of one chat completion response (OpenAI, DeepSeek native, and Anthropic formats).
    pub fn add(&self, resp: &Value) {
        let u = &resp["usage"];
        self.prompt.fetch_add(u["prompt_tokens"].as_u64().unwrap_or(0), Ordering::Relaxed);
        self.completion.fetch_add(u["completion_tokens"].as_u64().unwrap_or(0), Ordering::Relaxed);
        let cached = u["prompt_cache_hit_tokens"]
            .as_u64()
            .or_else(|| u["prompt_tokens_details"]["cached_tokens"].as_u64())
            .or_else(|| u["cache_read_input_tokens"].as_u64())
            .unwrap_or(0);
        self.cached.fetch_add(cached, Ordering::Relaxed);
    }

    /// Approximate tokens re-sent as system preamble on each step (4 chars ~= 1 token).
    pub fn add_preamble_chars(&self, chars: usize) {
        self.preamble.fetch_add((chars as u64).div_ceil(4), Ordering::Relaxed);
    }

    pub fn prompt_tokens(&self) -> u64 {
        self.prompt.load(Ordering::Relaxed)
    }

    pub fn cached_tokens(&self) -> u64 {
        self.cached.load(Ordering::Relaxed)
    }

    /// Cache hit ratio over total prompt tokens (0.0..=100.0).
    pub fn cache_hit_pct(&self) -> f64 {
        let p = self.prompt_tokens();
        if p == 0 {
            0.0
        } else {
            (self.cached_tokens() as f64 / p as f64) * 100.0
        }
    }

    pub fn total(&self) -> u64 {
        self.prompt.load(Ordering::Relaxed) + self.completion.load(Ordering::Relaxed)
    }

    pub fn max(&self) -> Option<u64> {
        self.max
    }

    pub fn spent(&self) -> bool {
        self.max.is_some_and(|m| self.total() >= m)
    }

    pub fn json(&self) -> Value {
        json!({
            "prompt": self.prompt_tokens(),
            "completion": self.completion.load(Ordering::Relaxed),
            "cached": self.cached_tokens(),
            "cache_hit_pct": (self.cache_hit_pct() * 100.0).round() / 100.0,
            "preamble_est": self.preamble.load(Ordering::Relaxed),
            "total": self.total(),
        })
    }
}

/// Tool selection mode sent to OpenAI-compatible `tool_choice`.
/// Using `None` with the same `tools` array preserves the KV-cache prefix on wrap-up turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolChoice {
    Auto,
    Required,
    None,
}

impl ToolChoice {
    fn as_str(&self) -> &'static str {
        match self {
            ToolChoice::Auto => "auto",
            ToolChoice::Required => "required",
            ToolChoice::None => "none",
        }
    }
}

/// Pluggable LLM backend so the kernel and tests can run with fake models.
pub trait ChatBackend: Send + Sync {
    fn chat_tools(
        &self,
        model: &str,
        messages: &[Value],
        tools: &[Value],
        choice: ToolChoice,
        usage: &Usage,
    ) -> Result<Value, String>;
}

/// Default OpenAI-compatible HTTP backend (routes via `providers::route`).
pub struct HttpBackend;

impl ChatBackend for HttpBackend {
    fn chat_tools(
        &self,
        model: &str,
        messages: &[Value],
        tools: &[Value],
        choice: ToolChoice,
        usage: &Usage,
    ) -> Result<Value, String> {
        chat_tools(model, messages, tools, choice, usage)
    }
}

fn post<T>(
    model: &str,
    mut body: Value,
    usage: &Usage,
    parse: impl Fn(&Value) -> Result<T, String>,
) -> Result<T, String> {
    let route = providers::route(model)?;
    body["model"] = json!(route.model);
    let client = http_client()?;
    let mut last_err = String::new();
    for _ in 0..2 {
        let mut req = client.post(format!("{}/chat/completions", route.url)).json(&body);
        if let Some(key) = &route.key {
            req = req.bearer_auth(key);
        }
        match req.send().and_then(|r| r.error_for_status()).and_then(|r| r.json::<Value>()) {
            Ok(resp) => {
                usage.add(&resp);
                match parse(&resp) {
                    Ok(v) => return Ok(v),
                    Err(e) => last_err = e,
                }
            }
            Err(e) => last_err = format!("{model}: {e}"),
        }
    }
    Err(last_err)
}

/// One agent step: sends the conversation with optional tools and returns the assistant message.
pub fn chat_tools(
    model: &str,
    messages: &[Value],
    tools: &[Value],
    choice: ToolChoice,
    usage: &Usage,
) -> Result<Value, String> {
    if let Some(sys) = messages
        .first()
        .filter(|m| m["role"] == "system")
        .and_then(|m| m["content"].as_str())
    {
        usage.add_preamble_chars(sys.len());
    }
    let mut body = json!({ "messages": messages, "max_tokens": 32768 });
    if !tools.is_empty() {
        body["tools"] = json!(tools);
        body["tool_choice"] = json!(choice.as_str());
    }
    post(model, body, usage, |resp| Ok(resp["choices"][0]["message"].clone()))
}

/// Extracts the outermost JSON object or array from text that may carry fences or prose.
/// Tries JSON objects (`{...}`) before arrays (`[...]`) when prose contains citations like `Nota [1]: {...}`.
pub fn extract_json(text: &str) -> Option<Value> {
    let try_span = |open: char, close: char| -> Option<Value> {
        let start = text.find(open)?;
        let end = text.rfind(close)?;
        (end > start).then(|| text.get(start..=end))?.and_then(|s| serde_json::from_str(s).ok())
    };
    match (text.find('{'), text.find('[')) {
        (Some(o_idx), Some(a_idx)) => {
            if let Some(obj) = try_span('{', '}') {
                // Only prefer an outer array (`[{...}]`) when it actually encloses the object.
                if a_idx < o_idx
                    && text.rfind(']').is_some_and(|a_end| a_end > text.rfind('}').unwrap_or(0))
                    && let Some(arr) = try_span('[', ']')
                {
                    return Some(arr);
                }
                return Some(obj);
            }
            try_span('[', ']')
        }
        (Some(_), None) => try_span('{', '}'),
        (None, Some(_)) => try_span('[', ']'),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Usage, extract_json};
    use serde_json::json;

    #[test]
    fn extracts_fenced_and_prose_wrapped_json() {
        assert_eq!(extract_json("```json\n{\"a\":1}\n```").unwrap()["a"], 1);
        assert_eq!(extract_json("Claro: [1,2] listo").unwrap()[1], 2);
        assert_eq!(extract_json("Nota [1]: {\"ok\":true}").unwrap()["ok"], true);
        assert!(extract_json("sin json").is_none());
    }

    #[test]
    fn accumulates_usage_and_optional_cap() {
        let unlimited = Usage::new(None);
        let resp = json!({
            "choices": [],
            "usage": {
                "prompt_tokens": 1000,
                "completion_tokens": 150,
                "prompt_cache_hit_tokens": 990
            }
        });
        unlimited.add(&resp);
        assert!(!unlimited.spent());
        assert_eq!(unlimited.json()["cached"], 990);
        assert_eq!(unlimited.json()["cache_hit_pct"], 99.0);

        let capped = Usage::new(Some(1000));
        capped.add(&resp);
        assert!(capped.spent());
    }
}
