//! Typed configuration for aiwm.
//!
//! The config is never edited as free text by the AI. Instead, every change is
//! expressed as a [`Change`], validated against the schema and applied to a
//! [`Config`]. This keeps natural-language configuration safe and undoable.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

pub mod keys;
pub mod layout;

/// Workspaces are numbered 1 to this.
pub const WORKSPACES: u32 = 9;

/// The complete window manager configuration. `Default` is the zero-config
/// experience: aiwm must be fully usable without any user changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub layout: Layout,
    pub appearance: Appearance,
    pub rules: Vec<WindowRule>,
    pub bindings: Vec<KeyBinding>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            layout: Layout::default(),
            appearance: Appearance::default(),
            rules: Vec::new(),
            bindings: default_bindings(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutKind {
    Tile,
    Monocle,
    Floating,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub kind: LayoutKind,
    /// Fraction of the output width given to the main area, 0.1..=0.9.
    pub main_ratio: f32,
    pub main_count: u32,
    /// Gap between windows in logical pixels.
    pub gaps: u32,
}

impl Default for Layout {
    fn default() -> Self {
        Self { kind: LayoutKind::Tile, main_ratio: 0.55, main_count: 1, gaps: 6 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub border_width: u32,
    /// Colors as `#rrggbb` or `#rrggbbaa`.
    pub border_focused: String,
    pub border_unfocused: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            border_width: 2,
            border_focused: "#89b4fa".into(),
            border_unfocused: "#45475a".into(),
        }
    }
}

/// Applies settings to windows whose app id matches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowRule {
    pub app_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floating: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyBinding {
    /// e.g. `"Super+Return"`.
    pub keys: String,
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Spawn {
        command: String,
    },
    CloseWindow,
    FocusNext,
    FocusPrevious,
    SwapMain,
    ToggleFloating,
    Workspace {
        index: u32,
    },
    MoveToWorkspace {
        index: u32,
    },
    /// Opens the natural-language prompt.
    AskAi,
    /// Ends the Wayland session (exits river).
    ExitSession,
}

fn default_bindings() -> Vec<KeyBinding> {
    let b = |keys: &str, action| KeyBinding { keys: keys.into(), action };
    let mut v = vec![
        b("Super+Return", Action::Spawn { command: "ghostty".into() }),
        b("Super+Q", Action::CloseWindow),
        b("Super+J", Action::FocusNext),
        b("Super+K", Action::FocusPrevious),
        b("Super+space", Action::SwapMain),
        b("Super+F", Action::ToggleFloating),
        b("Super+A", Action::AskAi),
        b("Super+Shift+E", Action::ExitSession),
    ];
    for i in 1..=9 {
        v.push(b(&format!("Super+{i}"), Action::Workspace { index: i }));
        v.push(b(&format!("Super+Shift+{i}"), Action::MoveToWorkspace { index: i }));
    }
    v
}

/// A single structured edit to the configuration. This is the vocabulary the
/// AI agent's tool calls are translated into.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Change {
    SetLayoutKind { kind: LayoutKind },
    SetMainRatio { ratio: f32 },
    SetMainCount { count: u32 },
    SetGaps { gaps: u32 },
    SetBorderWidth { width: u32 },
    SetBorderColor { focused: bool, color: String },
    AddRule { rule: WindowRule },
    RemoveRule { app_id: String },
    Bind { binding: KeyBinding },
    Unbind { keys: String },
    Reset,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValidationError(pub String);

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ValidationError {}

fn invalid<T>(msg: impl Into<String>) -> Result<T, ValidationError> {
    Err(ValidationError(msg.into()))
}

fn validate_color(c: &str) -> Result<(), ValidationError> {
    let hex = c.strip_prefix('#').unwrap_or("");
    if (hex.len() == 6 || hex.len() == 8) && hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Ok(())
    } else {
        invalid(format!("invalid color {c:?}, expected #rrggbb or #rrggbbaa"))
    }
}

fn validate_workspace(index: u32) -> Result<(), ValidationError> {
    if (1..=WORKSPACES).contains(&index) {
        Ok(())
    } else {
        invalid(format!("workspace must be between 1 and {WORKSPACES}"))
    }
}

fn validate_action(action: &Action) -> Result<(), ValidationError> {
    match action {
        Action::Spawn { command } if command.trim().is_empty() => {
            invalid("spawn command must not be empty")
        }
        Action::Workspace { index } | Action::MoveToWorkspace { index } => {
            validate_workspace(*index)
        }
        _ => Ok(()),
    }
}

/// Compares key strings by their canonical form, so "super+q" matches
/// "Super+Q". Unparseable strings (e.g. from a hand-edited file) compare raw.
fn same_keys(a: &str, b: &str) -> bool {
    match (keys::canonical(a), keys::canonical(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

impl Config {
    /// Returns a new config with `change` applied, or an error if the change
    /// is invalid. `self` is left untouched so callers can keep history.
    pub fn apply(&self, change: &Change) -> Result<Config, ValidationError> {
        let mut next = self.clone();
        match change {
            Change::SetLayoutKind { kind } => next.layout.kind = *kind,
            Change::SetMainRatio { ratio } => {
                if !(0.1..=0.9).contains(ratio) {
                    return invalid("main ratio must be between 0.1 and 0.9");
                }
                next.layout.main_ratio = *ratio;
            }
            Change::SetMainCount { count } => {
                if *count == 0 {
                    return invalid("main count must be at least 1");
                }
                next.layout.main_count = *count;
            }
            Change::SetGaps { gaps } => {
                if *gaps > 200 {
                    return invalid("gaps must be at most 200 pixels");
                }
                next.layout.gaps = *gaps;
            }
            Change::SetBorderWidth { width } => {
                if *width > 50 {
                    return invalid("border width must be at most 50 pixels");
                }
                next.appearance.border_width = *width;
            }
            Change::SetBorderColor { focused, color } => {
                validate_color(color)?;
                let slot = if *focused {
                    &mut next.appearance.border_focused
                } else {
                    &mut next.appearance.border_unfocused
                };
                *slot = color.clone();
            }
            Change::AddRule { rule } => {
                if rule.app_id.trim().is_empty() {
                    return invalid("rule app_id must not be empty");
                }
                if let Some(ws) = rule.workspace {
                    validate_workspace(ws)?;
                }
                next.rules.retain(|r| r.app_id != rule.app_id);
                next.rules.push(rule.clone());
            }
            Change::RemoveRule { app_id } => {
                let before = next.rules.len();
                next.rules.retain(|r| &r.app_id != app_id);
                if next.rules.len() == before {
                    return invalid(format!("no rule for app_id {app_id:?}"));
                }
            }
            Change::Bind { binding } => {
                let keys = keys::canonical(&binding.keys).map_err(ValidationError)?;
                validate_action(&binding.action)?;
                next.bindings.retain(|b| !same_keys(&b.keys, &keys));
                next.bindings.push(KeyBinding { keys, action: binding.action.clone() });
            }
            Change::Unbind { keys } => {
                let before = next.bindings.len();
                next.bindings.retain(|b| !same_keys(&b.keys, keys));
                if next.bindings.len() == before {
                    return invalid(format!("no binding for {keys:?}"));
                }
            }
            Change::Reset => next = Config::default(),
        }
        Ok(next)
    }
}

/// Default config location: `$XDG_CONFIG_HOME/aiwm/config.json`, falling back
/// to `~/.config/aiwm/config.json`.
pub fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("aiwm").join("config.json"))
}

impl Config {
    /// Loads a config from `path`. A missing file yields the defaults, so a
    /// fresh install needs no config at all.
    pub fn load(path: &Path) -> io::Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(s) => {
                serde_json::from_str(&s).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e),
        }
    }

    /// Writes the config atomically (temp file and rename) so a crash never
    /// leaves a truncated file behind.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let mut json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        json.push(b'\n');
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)
    }
}

/// Keeps applied configs so changes can be undone.
#[derive(Debug, Clone, Default)]
pub struct History {
    current: Config,
    past: Vec<Config>,
}

impl History {
    pub fn new(current: Config) -> Self {
        Self { current, past: Vec::new() }
    }

    pub fn current(&self) -> &Config {
        &self.current
    }

    pub fn apply(&mut self, changes: &[Change]) -> Result<&Config, ValidationError> {
        let mut next = self.current.clone();
        for c in changes {
            next = next.apply(c)?;
        }
        self.past.push(std::mem::replace(&mut self.current, next));
        Ok(&self.current)
    }

    pub fn undo(&mut self) -> Option<&Config> {
        let prev = self.past.pop()?;
        self.current = prev;
        Some(&self.current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_roundtrips_through_json() {
        let c = Config::default();
        let s = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&s).unwrap(), c);
    }

    #[test]
    fn rejects_bad_values() {
        let c = Config::default();
        assert!(c.apply(&Change::SetMainRatio { ratio: 1.5 }).is_err());
        assert!(c.apply(&Change::SetBorderColor { focused: true, color: "red".into() }).is_err());
    }

    #[test]
    fn history_applies_atomically_and_undoes() {
        let mut h = History::new(Config::default());
        h.apply(&[Change::SetGaps { gaps: 12 }]).unwrap();
        assert_eq!(h.current().layout.gaps, 12);
        // A batch with one invalid change leaves the config untouched.
        assert!(h
            .apply(&[Change::SetGaps { gaps: 0 }, Change::SetMainCount { count: 0 }])
            .is_err());
        assert_eq!(h.current().layout.gaps, 12);
        h.undo().unwrap();
        assert_eq!(h.current().layout.gaps, 6);
    }

    #[test]
    fn load_missing_is_default_and_save_roundtrips() {
        let dir = std::env::temp_dir().join(format!("aiwm-test-{}", std::process::id()));
        let path = dir.join("nested").join("config.json");
        assert_eq!(Config::load(&path).unwrap(), Config::default());
        let c = Config::default().apply(&Change::SetGaps { gaps: 20 }).unwrap();
        c.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), c);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn default_bindings_parse() {
        for b in &Config::default().bindings {
            assert_eq!(keys::canonical(&b.keys).unwrap(), b.keys, "non-canonical default");
        }
    }

    #[test]
    fn bind_canonicalizes_and_validates() {
        let spawn = |keys: &str| Change::Bind {
            binding: KeyBinding {
                keys: keys.into(),
                action: Action::Spawn { command: "x".into() },
            },
        };
        let c = Config::default().apply(&spawn("super+q")).unwrap();
        // Replaced the existing Super+Q binding instead of adding a duplicate.
        assert_eq!(c.bindings.len(), Config::default().bindings.len());
        assert!(c.bindings.iter().any(|b| b.keys == "Super+Q"));
        assert!(c.apply(&Change::Unbind { keys: "SUPER+q".into() }).is_ok());
        assert!(c.apply(&spawn("Super+Banana")).is_err());
        let ws = Change::Bind {
            binding: KeyBinding { keys: "Super+0".into(), action: Action::Workspace { index: 10 } },
        };
        assert!(c.apply(&ws).is_err());
    }

    #[test]
    fn change_json_shape() {
        let c: Change = serde_json::from_str(r#"{"op":"set_gaps","gaps":10}"#).unwrap();
        assert_eq!(c, Change::SetGaps { gaps: 10 });
    }
}
