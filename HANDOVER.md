# Handover

Context for whoever picks up this repo next (human or Claude session).

## Goal

aiwm is a zero-configuration Wayland window manager for the river compositor
(river 0.4 or newer, which runs window management as a separate client over
`river-window-management-v1`). Users configure it by talking to a local AI in
natural language. There is no config file to learn.

Decisions made: Rust, public repo `flypatang/aiwm`, MIT license.

## Architecture

See `README.md` for the diagram. In short:

- `crates/aiwm`: the daemon. It will talk to river, owns the live config, and
  serves JSON over `$XDG_RUNTIME_DIR/aiwm-$WAYLAND_DISPLAY.sock`.
- `crates/aiwm-config`: the typed config schema, zero-config defaults, the
  `Change` vocabulary, validation, and `History` (batches apply all-or-nothing
  and can be undone).
- `crates/aiwm-ipc`: `Request` and `Response` types, plus the socket path.
- `crates/aiwm-agent`: sends the request, the current config and the schema to
  a local LLM through the `Backend` trait, then parses and validates the
  returned `Change` list. The model can only propose `Change`s. It never
  writes files or runs commands.
- `crates/aiwmctl`: CLI with `get`, `undo` and `apply '<json array>'`.

## Built and verified (2026-11-28)

- `cargo build`, `cargo test` (7 tests) and `cargo clippy --all-targets` all
  pass with no warnings.
- Manual smoke test of the daemon and `aiwmctl` over the socket: setting gaps
  works, an invalid main ratio is rejected with an error, and undo restores
  the previous value.
- Initial scaffold is committed on `main`.

## Built and verified (2026-11-28, second session)

- Config persistence: `Config::load`/`save` and `config_path()` in
  `aiwm-config`. The daemon loads at startup and saves (atomically) after every
  successful apply/undo. A corrupt file is renamed to `config.json.bad`.
  Undo history is in memory only and does not survive a restart.
- `aiwm_config::layout::arrange`: pure tile/monocle/floating geometry with
  gaps, ready for the river client to call. Unit tested.
- `aiwm_agent::Ollama` backend (`/api/chat`, ureq without TLS, temperature 0),
  configured by `OLLAMA_HOST` and `AIWM_MODEL` (default `qwen2.5:3b`). The
  system prompt now spells out the exact JSON shape of every op and action,
  and a test checks those examples parse.
- `aiwmctl ask [--yes] <request>`: fetches config, plans with Ollama, prints
  proposed changes and asks y/N before applying. `bind` to `spawn` is called
  out because it means a command runs on key press. Without a TTY it refuses
  unless `--yes` is given.
- CI at `.github/workflows/ci.yml` (fmt, build, test, clippy with
  `-D warnings`). `rustfmt.toml` keeps the compact style.
- 14 tests pass, clippy clean. End-to-end smoke test against a fake Ollama
  server covered ask, confirmation, persistence across restart, a corrupt
  config and Ollama being down. Not yet tried against a real model.
- Gotcha: Unix socket paths are limited to 108 bytes, so a long
  `XDG_RUNTIME_DIR` (e.g. a deep temp dir) fails with "shorter than SUN_LEN".

## Not built yet

- The river protocol client in `aiwm`. The XML files go in `protocols/`, and
  `wayland-client` with `wayland-scanner` is the likely approach. Tiling layout
  and keybindings are part of this.
- A llama.cpp backend (Ollama is done).
- The prompt UI on `Super+A`.
- river, ollama and llama.cpp are not installed on this PC.

## Pending: GitHub repo not created yet

Claude Code's auto-mode classifier blocked creating the public repo. Run this
from the repo root:

```sh
gh repo create flypatang/aiwm --public \
  --description "Zero-configuration Wayland window manager for river, configured by talking to a local AI" \
  --source . --remote origin --push
```

`gh` is already logged in as flypatang.

## Git identity issue

`git config user.email` on this PC is the literal string `email`, so the
existing commits have that as the author email. If you change it, you can
amend before the first push with `git rebase --root --exec 'git commit --amend --no-edit --reset-author'`.

## Suggested next steps

1. Create and push the repo (see the command above).
2. Install river (0.4 or newer) and fetch `river-window-management-v1.xml`
   into `protocols/`.
3. Implement the river client in `aiwm`, using `layout::arrange` for
   geometry. The daemon will need an event loop that handles both the Wayland
   fd and the IPC socket (today the socket loop is blocking).
4. Install Ollama, pull a small model, and try `aiwmctl ask` for real; tune
   the system prompt from what the model gets wrong.
5. Prompt UI on `Super+A` (could shell out to `fuzzel --dmenu` or similar,
   then run the same path as `aiwmctl ask`).
