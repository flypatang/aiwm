//! aiwmctl: command-line client for the aiwm daemon.
//!
//! Usage:
//!   aiwmctl get
//!   aiwmctl undo
//!   aiwmctl apply '<json array of changes>'

use aiwm_ipc::{socket_path, Request, Response};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

fn parse_args(args: &[String]) -> Result<Request, String> {
    match args.first().map(String::as_str) {
        Some("get") => Ok(Request::GetConfig),
        Some("undo") => Ok(Request::Undo),
        Some("apply") => {
            let json = args.get(1).ok_or("apply needs a JSON array of changes")?;
            let changes = serde_json::from_str(json).map_err(|e| e.to_string())?;
            Ok(Request::Apply { changes })
        }
        _ => Err("usage: aiwmctl get | undo | apply '<json>'".into()),
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let req = parse_args(&args)?;
    let path = socket_path();
    let mut stream = UnixStream::connect(&path)
        .map_err(|e| format!("cannot connect to {}: {e}", path.display()))?;
    let mut msg = serde_json::to_vec(&req).map_err(|e| e.to_string())?;
    msg.push(b'\n');
    stream.write_all(&msg).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).map_err(|e| e.to_string())?;
    match serde_json::from_str::<Response>(&line).map_err(|e| e.to_string())? {
        Response::Config { config } => {
            println!("{}", serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?);
            Ok(())
        }
        Response::Error { message } => Err(message),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("aiwmctl: {e}");
            ExitCode::FAILURE
        }
    }
}
