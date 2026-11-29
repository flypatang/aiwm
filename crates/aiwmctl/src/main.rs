//! aiwmctl: command-line client for the aiwm daemon.
//!
//! Usage:
//!   aiwmctl get
//!   aiwmctl undo
//!   aiwmctl apply '<json array of changes>'
//!   aiwmctl run '<json action>'      e.g. '{"type":"workspace","index":2}'
//!   aiwmctl ask [--yes] <natural language request>
//!
//! `ask` uses a local Ollama server (`OLLAMA_HOST`, model from `AIWM_MODEL`).

use aiwm_agent::Ollama;
use aiwm_config::{Action, Change, Config};
use aiwm_ipc::{socket_path, Request, Response};
use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

const USAGE: &str =
    "usage: aiwmctl get | undo | apply '<json changes>' | run '<json action>' | ask [--yes] <request>";

enum Command {
    Send(Request),
    Ask { request: String, yes: bool },
}

fn parse_args(args: &[String]) -> Result<Command, String> {
    match args.first().map(String::as_str) {
        Some("get") => Ok(Command::Send(Request::GetConfig)),
        Some("undo") => Ok(Command::Send(Request::Undo)),
        Some("apply") => {
            let json = args.get(1).ok_or("apply needs a JSON array of changes")?;
            let changes = serde_json::from_str(json).map_err(|e| e.to_string())?;
            Ok(Command::Send(Request::Apply { changes }))
        }
        Some("run") => {
            let json = args.get(1).ok_or("run needs a JSON action")?;
            let action = serde_json::from_str(json).map_err(|e| e.to_string())?;
            Ok(Command::Send(Request::Run { action }))
        }
        Some("ask") => {
            let mut rest = &args[1..];
            let yes = rest.first().is_some_and(|a| a == "--yes" || a == "-y");
            if yes {
                rest = &rest[1..];
            }
            let request = rest.join(" ");
            if request.trim().is_empty() {
                return Err("ask needs a request, e.g. aiwmctl ask make the gaps smaller".into());
            }
            Ok(Command::Ask { request, yes })
        }
        _ => Err(USAGE.into()),
    }
}

fn send(req: &Request) -> Result<Response, String> {
    let path = socket_path();
    let mut stream = UnixStream::connect(&path)
        .map_err(|e| format!("cannot connect to {}: {e}", path.display()))?;
    let mut msg = serde_json::to_vec(req).map_err(|e| e.to_string())?;
    msg.push(b'\n');
    stream.write_all(&msg).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).map_err(|e| e.to_string())?;
    match serde_json::from_str::<Response>(&line).map_err(|e| e.to_string())? {
        Response::Error { message } => Err(message),
        resp => Ok(resp),
    }
}

fn get_config() -> Result<Config, String> {
    match send(&Request::GetConfig)? {
        Response::Config { config } => Ok(config),
        other => Err(format!("unexpected response {other:?}")),
    }
}

fn print_config(config: &Config) -> Result<(), String> {
    println!("{}", serde_json::to_string_pretty(config).map_err(|e| e.to_string())?);
    Ok(())
}

/// Binding a key to `spawn` means a command will run on that key press, so
/// such changes are called out explicitly before confirmation.
fn spawns(change: &Change) -> Option<&str> {
    match change {
        Change::Bind { binding } => match &binding.action {
            Action::Spawn { command } => Some(command),
            _ => None,
        },
        _ => None,
    }
}

fn confirm() -> Result<bool, String> {
    if !std::io::stdin().is_terminal() {
        return Err("not a terminal; pass --yes to apply without confirmation".into());
    }
    eprint!("Apply? [y/N] ");
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).map_err(|e| e.to_string())?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

fn ask(request: &str, yes: bool) -> Result<(), String> {
    let config = get_config()?;
    let changes = aiwm_agent::plan(&Ollama::from_env(), &config, request)?;
    if changes.is_empty() {
        eprintln!("Nothing to change.");
        return Ok(());
    }
    eprintln!("Proposed changes:");
    for c in &changes {
        eprintln!("  {}", serde_json::to_string(c).map_err(|e| e.to_string())?);
        if let Some(cmd) = spawns(c) {
            eprintln!("    note: this runs the command {cmd:?} when the key is pressed");
        }
    }
    if !yes && !confirm()? {
        eprintln!("Not applied.");
        return Ok(());
    }
    send(&Request::Apply { changes })?;
    eprintln!("Applied. Run `aiwmctl undo` to revert.");
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_args(&args)? {
        Command::Send(req) => match send(&req)? {
            Response::Config { config } => print_config(&config),
            _ => Ok(()),
        },
        Command::Ask { request, yes } => ask(&request, yes),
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
