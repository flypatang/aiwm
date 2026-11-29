//! Serving the config over the aiwm Unix socket.

use aiwm_config::{Action, Config, History};
use aiwm_ipc::{Request, Response};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::time::Duration;

/// Loads the persisted config. A broken file is moved aside rather than
/// overwritten, and aiwm falls back to the defaults.
pub fn load_config(path: &Path) -> Config {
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

/// Runs an action in the window manager, or explains why it cannot.
pub type RunAction<'a> = &'a mut dyn FnMut(Action) -> Result<(), String>;

/// Handles one request. Returns the response and whether the config changed.
pub fn handle(
    history: &mut History,
    store: Option<&Path>,
    run: RunAction,
    req: Request,
) -> (Response, bool) {
    let mutates = !matches!(req, Request::GetConfig);
    let result = match req {
        Request::Run { action } => {
            let resp = match run(action) {
                Ok(()) => Response::Ok,
                Err(message) => Response::Error { message },
            };
            return (resp, false);
        }
        Request::GetConfig => Ok(history.current().clone()),
        Request::Apply { changes } => history.apply(&changes).cloned().map_err(|e| e.to_string()),
        Request::Undo => history.undo().cloned().ok_or_else(|| "nothing to undo".to_string()),
    };
    let changed = mutates && result.is_ok();
    if let (true, Ok(config), Some(path)) = (changed, &result, store) {
        if let Err(e) = config.save(path) {
            eprintln!("aiwm: cannot save {}: {e}", path.display());
        }
    }
    let resp = match result {
        Ok(config) => Response::Config { config },
        Err(message) => Response::Error { message },
    };
    (resp, changed)
}

/// Accepts and serves one pending connection, if any. Returns whether the
/// config changed. Errors on a single connection are logged, not fatal.
pub fn serve(
    listener: &UnixListener,
    history: &mut History,
    store: Option<&Path>,
    run: RunAction,
) -> bool {
    let stream = match listener.accept() {
        Ok((s, _)) => s,
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return false,
        Err(e) => {
            eprintln!("aiwm: accept: {e}");
            return false;
        }
    };
    let mut serve_stream = || -> std::io::Result<bool> {
        // A slow or stuck client must not freeze window management.
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line)?;
        let (resp, changed) = match serde_json::from_str::<Request>(&line) {
            Ok(req) => handle(history, store, run, req),
            Err(e) => (Response::Error { message: format!("bad request: {e}") }, false),
        };
        let mut out = serde_json::to_vec(&resp)?;
        out.push(b'\n');
        (&stream).write_all(&out)?;
        Ok(changed)
    };
    serve_stream().unwrap_or_else(|e| {
        eprintln!("aiwm: IPC client: {e}");
        false
    })
}
