//! aiwm: a zero-configuration window manager for the river compositor.
//!
//! aiwm runs as a river window manager client (river-window-management-v1)
//! and serves its live configuration over a Unix socket. Without river it
//! still serves the config, so `aiwmctl` can be tried anywhere.

mod ipc;
mod protocol;
mod river;
mod wm;

use aiwm_config::{config_path, History};
use aiwm_ipc::socket_path;
use std::os::unix::net::UnixListener;
use std::process::ExitCode;

fn run() -> Result<(), String> {
    let store = config_path();
    let config = store.as_deref().map(ipc::load_config).unwrap_or_default();
    let mut history = History::new(config);

    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let listener =
        UnixListener::bind(&path).map_err(|e| format!("cannot bind {}: {e}", path.display()))?;
    eprintln!("aiwm: listening on {}", path.display());

    let result = match river::connect(history.clone(), store.clone()) {
        Ok((queue, state)) => {
            listener.set_nonblocking(true).map_err(|e| e.to_string())?;
            eprintln!("aiwm: managing windows");
            river::run(queue, state, &listener)
        }
        Err(e) => {
            eprintln!("aiwm: not managing windows: {e}");
            eprintln!("aiwm: serving config only");
            let mut run = |_| Err("aiwm is not managing windows (not running under river)".into());
            loop {
                ipc::serve(&listener, &mut history, store.as_deref(), &mut run);
            }
        }
    };
    let _ = std::fs::remove_file(&path);
    result
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aiwm: {e}");
            ExitCode::FAILURE
        }
    }
}
