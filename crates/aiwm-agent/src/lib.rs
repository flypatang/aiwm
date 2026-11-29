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
You configure the aiwm window manager. Reply ONLY with a JSON object of the \
form {\"changes\":[CHANGE, ...]}, no prose. Each CHANGE is a JSON object with \
an \"op\" field. Allowed CHANGE objects:
- {\"op\":\"set_layout_kind\",\"kind\":\"tile\"|\"monocle\"|\"floating\"}
- {\"op\":\"set_main_ratio\",\"ratio\":0.1-0.9}
- {\"op\":\"set_main_count\",\"count\":N}  (N >= 1)
- {\"op\":\"set_gaps\",\"gaps\":N}  (pixels, 0-200)
- {\"op\":\"set_border_width\",\"width\":N}  (pixels, 0-50)
- {\"op\":\"set_border_color\",\"focused\":true|false,\"color\":\"#rrggbb\"}
- {\"op\":\"add_rule\",\"rule\":{\"app_id\":APP,\"workspace\":N,\"floating\":true|false}}  (workspace and floating optional)
- {\"op\":\"remove_rule\",\"app_id\":APP}
- {\"op\":\"bind\",\"binding\":{\"keys\":KEYS,\"action\":ACTION}}
- {\"op\":\"unbind\",\"keys\":KEYS}
- {\"op\":\"reset\"}
ACTION is one of {\"type\":\"spawn\",\"command\":COMMAND}, {\"type\":\"close_window\"}, \
{\"type\":\"focus_next\"}, {\"type\":\"focus_previous\"}, {\"type\":\"swap_main\"}, \
{\"type\":\"toggle_floating\"}, {\"type\":\"workspace\",\"index\":N}, \
{\"type\":\"move_to_workspace\",\"index\":N} (N 1-9), {\"type\":\"ask_ai\"}, \
{\"type\":\"exit_session\"}.
APP is a Wayland app id such as \"mpv\", KEYS looks like \"Super+Shift+X\", \
COMMAND is a shell command.
Rules:
- Make only the changes the user asked for, nothing extra.
- For a terminal, use the command already bound to Super+Return in the \
current config.
- Reply {\"changes\":[]} if the request is not about configuring the window manager.";

/// JSON schema for the reply, for backends that support constrained output
/// (Ollama's `format`). It pins every op to its exact fields so a small model
/// cannot emit malformed or incomplete changes. Value ranges are still checked
/// by [`Config::apply`].
pub fn response_schema() -> serde_json::Value {
    use serde_json::{json, Map, Value};
    // Key order matters: under constrained decoding the model must write the
    // discriminating key ("op" / "type") first, so it decides which change it
    // is making before filling in values. This relies on serde_json's
    // `preserve_order` feature.
    // Each field is (name, schema, required).
    fn obj(fields: &[(&str, Value, bool)]) -> Value {
        let mut props = Map::new();
        let mut required = Vec::new();
        for (name, schema, req) in fields {
            props.insert(name.to_string(), schema.clone());
            if *req {
                required.push(json!(name));
            }
        }
        json!({ "type": "object", "properties": props, "required": required,
                "additionalProperties": false })
    }
    fn op(name: &str, fields: &[(&str, Value, bool)]) -> Value {
        let mut all = vec![("op", json!({ "const": name }), true)];
        all.extend_from_slice(fields);
        obj(&all)
    }
    let int = || json!({ "type": "integer", "minimum": 0 });
    let string = || json!({ "type": "string" });
    let boolean = || json!({ "type": "boolean" });
    let action = json!({ "anyOf": [
        obj(&[("type", json!({ "const": "spawn" }), true), ("command", string(), true)]),
        obj(&[("type", json!({ "enum": ["close_window", "focus_next", "focus_previous",
            "swap_main", "toggle_floating", "ask_ai", "exit_session"] }), true)]),
        obj(&[("type", json!({ "enum": ["workspace", "move_to_workspace"] }), true),
              ("index", int(), true)]),
    ]});
    let rule = obj(&[
        ("app_id", string(), true),
        ("workspace", int(), false),
        ("floating", boolean(), false),
    ]);
    let binding = obj(&[("keys", string(), true), ("action", action, true)]);
    let change = json!({ "anyOf": [
        op("set_layout_kind", &[("kind", json!({ "enum": ["tile", "monocle", "floating"] }), true)]),
        op("set_main_ratio", &[("ratio", json!({ "type": "number" }), true)]),
        op("set_main_count", &[("count", int(), true)]),
        op("set_gaps", &[("gaps", int(), true)]),
        op("set_border_width", &[("width", int(), true)]),
        op("set_border_color", &[("focused", boolean(), true), ("color", string(), true)]),
        op("add_rule", &[("rule", rule, true)]),
        op("remove_rule", &[("app_id", string(), true)]),
        op("bind", &[("binding", binding, true)]),
        op("unbind", &[("keys", string(), true)]),
        op("reset", &[]),
    ]});
    obj(&[("changes", json!({ "type": "array", "items": change, "maxItems": 10 }), true)])
}

/// Turns a natural-language request into validated changes. If the first
/// reply does not parse or validate, the error is shown to the model and it
/// gets one more try.
pub fn plan(backend: &dyn Backend, config: &Config, request: &str) -> Result<Vec<Change>, String> {
    let current = serde_json::to_string(config).map_err(|e| e.to_string())?;
    let prompt = format!("Current config: {current}\nUser request: {request}");
    let first = attempt(backend, config, &prompt);
    let Err((raw, err)) = first else { return first.map_err(|(_, e)| e) };
    let retry = format!(
        "{prompt}\nYour previous reply was:\n{raw}\nIt was rejected: {err}\nReply again, correctly."
    );
    attempt(backend, config, &retry).map_err(|(_, e)| e)
}

/// One round trip. On failure returns the raw reply along with the error.
fn attempt(
    backend: &dyn Backend,
    config: &Config,
    prompt: &str,
) -> Result<Vec<Change>, (String, String)> {
    let raw = backend.complete(SYSTEM_PROMPT, prompt).map_err(|e| (String::new(), e))?;
    if std::env::var_os("AIWM_DEBUG").is_some() {
        eprintln!("aiwm-agent: raw model output:\n{raw}");
    }
    let changes = parse_changes(&raw).map_err(|e| (raw.clone(), e))?;
    // Validate against the current config before returning.
    let mut next = config.clone();
    for c in &changes {
        next = next.apply(c).map_err(|e| (raw.clone(), e.to_string()))?;
    }
    Ok(changes)
}

/// Extracts changes from model output: either `{"changes":[...]}` or a bare
/// array, tolerating surrounding prose or code fences.
pub fn parse_changes(raw: &str) -> Result<Vec<Change>, String> {
    #[derive(serde::Deserialize)]
    struct Reply {
        changes: Vec<Change>,
    }
    if let (Some(start), Some(end)) = (raw.find('{'), raw.rfind('}')) {
        if let Ok(reply) = serde_json::from_str::<Reply>(&raw[start..=end]) {
            return Ok(reply.changes);
        }
    }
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
    pub const DEFAULT_MODEL: &'static str = "qwen2.5";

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
            "format": response_schema(),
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

    /// Replies with each canned output in turn, repeating the last one.
    struct Canned(std::cell::RefCell<Vec<&'static str>>);
    fn canned(replies: &[&'static str]) -> Canned {
        Canned(std::cell::RefCell::new(replies.iter().rev().copied().collect()))
    }
    impl Backend for Canned {
        fn complete(&self, _: &str, _: &str) -> Result<String, String> {
            let mut v = self.0.borrow_mut();
            Ok(if v.len() > 1 { v.pop().unwrap() } else { v[0] }.to_string())
        }
    }

    #[test]
    fn plans_from_fenced_output() {
        let b = canned(&["Sure!\n```json\n[{\"op\":\"set_gaps\",\"gaps\":2}]\n```"]);
        let changes = plan(&b, &Config::default(), "smaller gaps").unwrap();
        assert_eq!(changes, vec![Change::SetGaps { gaps: 2 }]);
    }

    /// Every variant the schema allows must deserialize as a real `Change`,
    /// so the schema and the Rust types cannot drift apart unnoticed.
    #[test]
    fn schema_variants_match_change_type() {
        let schema = response_schema();
        let variants = schema["properties"]["changes"]["items"]["anyOf"].as_array().unwrap();
        assert_eq!(variants.len(), 11);
        let samples = r##"{"changes":[
            {"op":"set_layout_kind","kind":"tile"}, {"op":"set_main_ratio","ratio":0.5},
            {"op":"set_main_count","count":1}, {"op":"set_gaps","gaps":1},
            {"op":"set_border_width","width":1}, {"op":"set_border_color","focused":false,"color":"#000000"},
            {"op":"add_rule","rule":{"app_id":"a"}}, {"op":"remove_rule","app_id":"a"},
            {"op":"bind","binding":{"keys":"Super+X","action":{"type":"ask_ai"}}},
            {"op":"unbind","keys":"Super+X"}, {"op":"reset"}]}"##;
        let parsed = parse_changes(samples).unwrap();
        for (v, c) in variants.iter().zip(&parsed) {
            let name = serde_json::to_value(c).unwrap()["op"].clone();
            assert_eq!(v["properties"]["op"]["const"], name);
        }
    }

    #[test]
    fn schema_puts_discriminator_first() {
        let schema = response_schema();
        for v in schema["properties"]["changes"]["items"]["anyOf"].as_array().unwrap() {
            assert_eq!(v["properties"].as_object().unwrap().keys().next().unwrap(), "op");
        }
    }

    #[test]
    fn parses_wrapped_object() {
        let raw = r#"{"changes":[{"op":"unbind","keys":"Super+F"}]}"#;
        assert_eq!(parse_changes(raw).unwrap(), vec![Change::Unbind { keys: "Super+F".into() }]);
        assert_eq!(parse_changes(r#"{"changes":[]}"#).unwrap(), vec![]);
    }

    #[test]
    fn retries_once_after_bad_output() {
        // The malformed reply small models actually produced.
        let b = canned(&[
            r#"["op":"set_gaps","gaps":2]"#,
            r#"{"changes":[{"op":"set_gaps","gaps":2}]}"#,
        ]);
        assert_eq!(plan(&b, &Config::default(), "x").unwrap(), vec![Change::SetGaps { gaps: 2 }]);
        let always_bad = canned(&[r#"["op":"set_gaps"]"#]);
        assert!(plan(&always_bad, &Config::default(), "x").is_err());
    }

    #[test]
    fn ollama_host_normalization() {
        assert_eq!(Ollama::new("", "").host, "http://127.0.0.1:11434");
        assert_eq!(Ollama::new("0.0.0.0:11434/", "m").host, "http://0.0.0.0:11434");
        assert_eq!(Ollama::new("https://x:1", "").model, Ollama::DEFAULT_MODEL);
    }

    #[test]
    fn system_prompt_examples_parse() {
        // Concrete instances of the shapes the prompt describes must parse.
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
        let b = canned(&[r#"[{"op":"set_main_ratio","ratio":5.0}]"#]);
        assert!(plan(&b, &Config::default(), "huge main area").is_err());
    }
}
