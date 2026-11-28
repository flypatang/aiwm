//! aiwm: a zero-configuration window manager for the river compositor.
//!
//! aiwm runs as a river window manager client (river-window-management-v1)
//! and serves its live configuration over a Unix socket.
//!
//! Status: scaffold. The IPC server and config persistence work; the river
//! protocol client is TODO.

use aiwm_config::{config_path, Config, History};
use aiwm_ipc::{socket_path, Request, Response};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;

/// Loads the persisted config. A broken file is moved aside rather than
/// overwritten, and aiwm falls back to the defaults.
fn load_config(path: &Path) -> Config {
    match Config::load(path) {
        Ok(c) => c,
        Err(e) => {
            let bad = path.with_extension("json.bad");
            eprintln!("aiwm: cannot load {}: {e}; moved to {}", path.display(), bad.display());
            let _ = std::fs::rename(path, &bad);
            Config::default()
        }
    }
}

fn handle(history: &mut History, store: Option<&Path>, req: Request) -> Response {
    let mutates = !matches!(req, Request::GetConfig);
    let result = match req {
        Request::GetConfig => Ok(history.current().clone()),
        Request::Apply { changes } => history.apply(&changes).cloned().map_err(|e| e.to_string()),
        Request::Undo => history.undo().cloned().ok_or_else(|| "nothing to undo".to_string()),
    };
    if let (true, Ok(config), Some(path)) = (mutates, &result, store) {
        if let Err(e) = config.save(path) {
            eprintln!("aiwm: cannot save {}: {e}", path.display());
        }
    }
    match result {
        Ok(config) => Response::Config { config },
        Err(message) => Response::Error { message },
    }
}

fn main() -> std::io::Result<()> {
    let store = config_path();
    let config = store.as_deref().map(load_config).unwrap_or_default();
    let mut history = History::new(config);
    // TODO: connect to river via river-window-management-v1 and drive layout.

    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    eprintln!("aiwm: listening on {}", path.display());

    for stream in listener.incoming() {
        let mut stream = stream?;
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line)?;
        let resp = match serde_json::from_str::<Request>(&line) {
            Ok(req) => handle(&mut history, store.as_deref(), req),
            Err(e) => Response::Error { message: format!("bad request: {e}") },
        };
        serde_json::to_writer(&mut stream, &resp)?;
        stream.write_all(b"\n")?;
    }
    Ok(())
}
