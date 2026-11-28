//! Natural-language configuration agent.
//!
//! The agent sends the user's request, the current config and the [`Change`]
//! schema to a local LLM, and expects back a JSON list of changes. Those are
//! parsed and validated here before anything is sent to the daemon, so the
//! model can never put the window manager into an invalid state.

use aiwm_config::{Change, Config};

/// A local language model backend (e.g. Ollama or a llama.cpp server).
pub trait Backend {
    /// Returns the raw model output for `prompt`.
    fn complete(&self, system: &str, prompt: &str) -> Result<String, String>;
}

pub const SYSTEM_PROMPT: &str = "\
You configure the aiwm window manager. Reply ONLY with a JSON array of change \
objects, no prose. Each object has an \"op\" field. Allowed ops:
- {\"op\":\"set_layout_kind\",\"kind\":\"tile\"|\"monocle\"|\"floating\"}
- {\"op\":\"set_main_ratio\",\"ratio\":0.1-0.9}
- {\"op\":\"set_main_count\",\"count\":N}  (N >= 1)
- {\"op\":\"set_gaps\",\"gaps\":N}  (pixels, 0-200)
- {\"op\":\"set_border_width\",\"width\":N}  (pixels, 0-50)
- {\"op\":\"set_border_color\",\"focused\":true|false,\"color\":\"#rrggbb\"}
- {\"op\":\"add_rule\",\"rule\":{\"app_id\":\"firefox\",\"workspace\":2,\"floating\":true}}  (workspace and floating optional)
- {\"op\":\"remove_rule\",\"app_id\":\"firefox\"}
- {\"op\":\"bind\",\"binding\":{\"keys\":\"Super+B\",\"action\":ACTION}}
- {\"op\":\"unbind\",\"keys\":\"Super+B\"}
- {\"op\":\"reset\"}
ACTION is one of {\"type\":\"spawn\",\"command\":\"firefox\"}, {\"type\":\"close_window\"}, \
{\"type\":\"focus_next\"}, {\"type\":\"focus_previous\"}, {\"type\":\"swap_main\"}, \
{\"type\":\"toggle_floating\"}, {\"type\":\"workspace\",\"index\":N}, \
{\"type\":\"move_to_workspace\",\"index\":N}, {\"type\":\"ask_ai\"}.
Reply [] if the request is not about configuring the window manager.";

/// Turns a natural-language request into validated changes.
pub fn plan(backend: &dyn Backend, config: &Config, request: &str) -> Result<Vec<Change>, String> {
    let current = serde_json::to_string(config).map_err(|e| e.to_string())?;
    let prompt = format!("Current config: {current}\nUser request: {request}");
    let raw = backend.complete(SYSTEM_PROMPT, &prompt)?;
    let changes = parse_changes(&raw)?;
    // Validate against the current config before returning.
    let mut next = config.clone();
    for c in &changes {
        next = next.apply(c).map_err(|e| e.to_string())?;
    }
    Ok(changes)
}

/// Extracts the JSON array from model output, tolerating surrounding prose or
/// code fences.
pub fn parse_changes(raw: &str) -> Result<Vec<Change>, String> {
    let start = raw.find('[').ok_or("model output contains no JSON array")?;
    let end = raw.rfind(']').ok_or("model output contains no JSON array")?;
    serde_json::from_str(&raw[start..=end]).map_err(|e| format!("invalid changes: {e}"))
}

/// Backend for an [Ollama](https://ollama.com) server's `/api/chat` endpoint.
pub struct Ollama {
    pub host: String,
    pub model: String,
}

impl Ollama {
    pub const DEFAULT_MODEL: &'static str = "qwen2.5:3b";

    /// Reads `OLLAMA_HOST` (default `127.0.0.1:11434`) and `AIWM_MODEL`.
    pub fn from_env() -> Self {
        let host = std::env::var("OLLAMA_HOST").unwrap_or_default();
        let model = std::env::var("AIWM_MODEL").unwrap_or_default();
        Self::new(&host, &model)
    }

    pub fn new(host: &str, model: &str) -> Self {
        let host = match host.trim().trim_end_matches('/') {
            "" => "http://127.0.0.1:11434".to_string(),
            h if h.contains("://") => h.to_string(),
            h => format!("http://{h}"),
        };
        let model = if model.is_empty() { Self::DEFAULT_MODEL } else { model };
        Self { host, model: model.to_string() }
    }
}

impl Backend for Ollama {
    fn complete(&self, system: &str, prompt: &str) -> Result<String, String> {
        let body = serde_json::json!({
            "model": self.model,
            "stream": false,
            "options": { "temperature": 0 },
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": prompt },
            ],
        });
        let url = format!("{}/api/chat", self.host);
        let resp: serde_json::Value = ureq::post(&url)
            .send_json(body)
            .map_err(|e| format!("ollama request to {url} failed: {e}"))?
            .into_json()
            .map_err(|e| format!("bad ollama response: {e}"))?;
        resp["message"]["content"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| format!("unexpected ollama response: {resp}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Canned(&'static str);
    impl Backend for Canned {
        fn complete(&self, _: &str, _: &str) -> Result<String, String> {
            Ok(self.0.to_string())
        }
    }

    #[test]
    fn plans_from_fenced_output() {
        let b = Canned("Sure!\n```json\n[{\"op\":\"set_gaps\",\"gaps\":2}]\n```");
        let changes = plan(&b, &Config::default(), "smaller gaps").unwrap();
        assert_eq!(changes, vec![Change::SetGaps { gaps: 2 }]);
    }

    #[test]
    fn ollama_host_normalization() {
        assert_eq!(Ollama::new("", "").host, "http://127.0.0.1:11434");
        assert_eq!(Ollama::new("0.0.0.0:11434/", "m").host, "http://0.0.0.0:11434");
        assert_eq!(Ollama::new("https://x:1", "").model, Ollama::DEFAULT_MODEL);
    }

    #[test]
    fn system_prompt_examples_parse() {
        // Every example in the prompt must be accepted by the real schema.
        let examples = r##"[
            {"op":"add_rule","rule":{"app_id":"firefox","workspace":2,"floating":true}},
            {"op":"bind","binding":{"keys":"Super+B","action":{"type":"spawn","command":"firefox"}}},
            {"op":"bind","binding":{"keys":"Super+M","action":{"type":"move_to_workspace","index":3}}},
            {"op":"set_border_color","focused":true,"color":"#ff0000"}
        ]"##;
        assert_eq!(parse_changes(examples).unwrap().len(), 4);
    }

    #[test]
    fn rejects_invalid_changes() {
        let b = Canned(r#"[{"op":"set_main_ratio","ratio":5.0}]"#);
        assert!(plan(&b, &Config::default(), "huge main area").is_err());
    }
}
