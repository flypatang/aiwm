//! IPC protocol spoken over a Unix socket between the `aiwm` daemon and its
//! clients (`aiwm-agent`, `aiwmctl`). Messages are newline-delimited JSON.

use aiwm_config::{Action, Change, Config};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum Request {
    GetConfig,
    /// Apply a batch of changes atomically.
    Apply {
        changes: Vec<Change>,
    },
    Undo,
    /// Run an action as if its key binding had been pressed.
    Run {
        action: Action,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "response", rename_all = "snake_case")]
pub enum Response {
    Config { config: Config },
    Ok,
    Error { message: String },
}

/// Socket path: `$XDG_RUNTIME_DIR/aiwm-$WAYLAND_DISPLAY.sock`.
pub fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    PathBuf::from(dir).join(format!("aiwm-{display}.sock"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_json_shape() {
        let r: Request =
            serde_json::from_str(r#"{"request":"apply","changes":[{"op":"set_gaps","gaps":4}]}"#)
                .unwrap();
        assert_eq!(r, Request::Apply { changes: vec![Change::SetGaps { gaps: 4 }] });
    }
}
