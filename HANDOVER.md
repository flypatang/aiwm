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
  configured by `OLLAMA_HOST` and `AIWM_MODEL` (default `qwen2.5`, the 7B model). The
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

## Real-model results (2026-11-29)

River 0.5.2, Ollama 0.40.18 with CUDA and `qwen2.5` (7B) are installed on the
PC. `river-window-management-v1.xml` and `river-xkb-bindings-v1.xml` are
vendored into `protocols/` from `/usr/share/river-protocols/stable/` (MIT) so
CI can build without river.

`scripts/eval-ask.sh [model]` runs 11 sample requests, each against a fresh
daemon. With qwen2.5 7B all 11 now produce correct changes, in about 1-4 s
each after the model has loaded. What it took to get there:

- Without constrained output the model sometimes dropped the braces around
  each change (`["op":"unbind","keys":"Super+F"]`). The fix is Ollama
  structured output: `response_schema()` is passed as `format`, and the reply
  is now `{"changes":[...]}`.
- The schema must be exact (one `anyOf` variant per op, with required fields
  and `maxItems`). A loose schema made the model repeat `{"op":"unbind"}`
  without `keys`.
- Key order matters: the discriminator (`op`, `type`) must come first in each
  variant, or the model has to commit to a variant before it has decided what
  change to make, and answers degrade badly. serde_json therefore has
  `preserve_order` enabled in aiwm-agent, and a test checks the order.
- Concrete examples in the system prompt leaked into answers (an unrequested
  firefox rule), so the prompt now uses placeholders (APP, KEYS, COMMAND).
- "open a terminal" now reuses the Super+Return command (ghostty by default)
  instead of guessing gnome-terminal.
- If a reply does not parse or validate, the error goes back to the model
  for one retry. `AIWM_DEBUG=1` prints raw model output.

Default terminal is now ghostty (user preference), not foot.

## Not built yet

- The river protocol client in `aiwm`. The XML files are in `protocols/`;
  `wayland-client` with `wayland-scanner` is the likely approach. Tiling layout
  and keybindings are part of this.
- A llama.cpp backend (Ollama is done).
- The prompt UI on `Super+A`.

## Repo and identity

Public at https://github.com/flypatang/aiwm, CI green. The git author email is
deliberately the literal string `email` so the user's address stays private.
Do not change it or rewrite history.

## Suggested next steps

1. (Done) Repo created and pushed.
2. (Done) river, ollama and ollama-cuda installed; protocol XMLs vendored.
3. Implement the river client in `aiwm`, using `layout::arrange` for
   geometry. The daemon will need an event loop that handles both the Wayland
   fd and the IPC socket (today the socket loop is blocking).
4. Keep growing `scripts/eval-ask.sh` with requests that fail in real use.
5. Prompt UI on `Super+A` (could shell out to `fuzzel --dmenu` or similar,
   then run the same path as `aiwmctl ask`).
