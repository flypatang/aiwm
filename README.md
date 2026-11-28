# aiwm

A zero-configuration Wayland window manager for the
[river](https://codeberg.org/river/river) compositor, configured by talking
to a local AI in natural language.

> "make the gaps smaller", "always open Firefox on workspace 2",
> "bind Super+B to launch my browser"

There is no config file to learn. aiwm works out of the box, and every change
you ask for is turned into a validated, undoable edit to a typed config.

**Status:** early. The config schema, persistence, tiling geometry, IPC and an
Ollama-backed `aiwmctl ask` work; the river protocol client is not implemented
yet, so aiwm does not manage windows yet.

## Architecture

```
          natural language
user ──▶ aiwm-agent ──▶ local LLM (Ollama / llama.cpp)
              │  validated Change list
              ▼
aiwmctl ──▶ aiwm (daemon) ◀──▶ river (river-window-management-v1)
         unix socket, JSON
```

| Crate | Role |
|-------|------|
| `aiwm` | Window manager daemon: talks to river, owns live config, serves IPC |
| `aiwm-config` | Typed config schema, zero-config defaults, validation, undo history |
| `aiwm-ipc` | Newline-delimited JSON protocol over `$XDG_RUNTIME_DIR/aiwm-$WAYLAND_DISPLAY.sock` |
| `aiwm-agent` | Turns natural language into `Change`s via a local model, validated before use |
| `aiwmctl` | CLI client (`get`, `undo`, `apply '<json>'`, `ask <request>`) |

The model never writes files or runs commands directly. It can only propose
`Change`s from a fixed vocabulary, which are validated and applied atomically.

## Talking to it

```sh
aiwm &                                   # the daemon
aiwmctl ask make the gaps a bit smaller  # shows proposed changes, asks y/N
aiwmctl undo
```

`ask` uses a local [Ollama](https://ollama.com) server. Set `OLLAMA_HOST`
(default `127.0.0.1:11434`) and `AIWM_MODEL` (default `qwen2.5`, the 7B model). Proposed
changes are always shown before they apply, and binding a key to launch a
command is called out explicitly. `--yes` skips the prompt.

Config is saved to `$XDG_CONFIG_HOME/aiwm/config.json` after every change. You
never need to edit it; a missing file means defaults, and an unreadable one is
moved aside to `config.json.bad`.

## Building

```sh
cargo build
cargo test
```

Running requires river 0.4 or newer (which delegates window management to a
separate client) and, for AI features, a local model server.

## Roadmap

- [ ] river-window-management-v1 client (tile geometry is done in `aiwm_config::layout`)
- [x] Config persistence under `$XDG_CONFIG_HOME/aiwm/`
- [x] Ollama backend for `aiwm-agent`
- [ ] llama.cpp backend
- [ ] Prompt UI on `Super+A`
- [ ] Packaging (AUR)

## License

MIT
