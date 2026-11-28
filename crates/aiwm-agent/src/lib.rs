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
objects. Each object has an \"op\" field. Allowed ops: set_layout_kind{kind: \
tile|monocle|floating}, set_main_ratio{ratio: 0.1-0.9}, set_main_count{count}, \
set_gaps{gaps}, set_border_width{width}, set_border_color{focused: bool, color: \
\"#rrggbb\"}, add_rule{rule:{app_id, workspace?, floating?}}, remove_rule{app_id}, \
bind{binding:{keys, action}}, unbind{keys}, reset. Reply [] if the request is \
not about configuring the window manager.";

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
    fn rejects_invalid_changes() {
        let b = Canned(r#"[{"op":"set_main_ratio","ratio":5.0}]"#);
        assert!(plan(&b, &Config::default(), "huge main area").is_err());
    }
}
