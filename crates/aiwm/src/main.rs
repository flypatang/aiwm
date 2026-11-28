//! aiwm: a zero-configuration window manager for the river compositor.
//!
//! aiwm runs as a river window manager client (river-window-management-v1)
//! and serves its live configuration over a Unix socket.
//!
//! Status: scaffold. The IPC server works; the river protocol client is TODO.

use aiwm_config::{Config, History};
use aiwm_ipc::{socket_path, Request, Response};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;

fn handle(history: &mut History, req: Request) -> Response {
    let result = match req {
        Request::GetConfig => Ok(history.current().clone()),
        Request::Apply { changes } => history.apply(&changes).cloned().map_err(|e| e.to_string()),
        Request::Undo => history.undo().cloned().ok_or_else(|| "nothing to undo".to_string()),
    };
    match result {
        Ok(config) => Response::Config { config },
        Err(message) => Response::Error { message },
    }
}

fn main() -> std::io::Result<()> {
    // TODO: load persisted config from $XDG_CONFIG_HOME/aiwm/config.json.
    let mut history = History::new(Config::default());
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
            Ok(req) => handle(&mut history, req),
            Err(e) => Response::Error { message: format!("bad request: {e}") },
        };
        serde_json::to_writer(&mut stream, &resp)?;
        stream.write_all(b"\n")?;
    }
    Ok(())
}
