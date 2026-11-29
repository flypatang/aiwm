# aiwm

A zero-configuration Wayland window manager for the
[river](https://codeberg.org/river/river) compositor, configured by talking
to a local AI in natural language.

> "make the gaps smaller", "always open Firefox on workspace 2",
> "bind Super+B to launch my browser"

There is no config file to learn. aiwm works out of the box, and every change
you ask for is turned into a validated, undoable edit to a typed config.

**Status:** early but usable. aiwm tiles windows under river, has workspaces,
floating and fullscreen windows, key bindings, and an Ollama-backed
`aiwmctl ask`. Only the first monitor is managed so far.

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
| `aiwmctl` | CLI client (`get`, `undo`, `apply '<json>'`, `run '<action>'`, `ask <request>`) |

The model never writes files or runs commands directly. It can only propose
`Change`s from a fixed vocabulary, which are validated and applied atomically.

## Running

From a TTY:

```sh
river -c aiwm
```

Default keys (all changeable by asking):

| Keys | Action |
|------|--------|
| `Super+Return` | open a terminal (ghostty) |
| `Super+Q` | close window |
| `Super+J` / `Super+K` | focus next / previous |
| `Super+space` | swap with the main window |
| `Super+F` | toggle floating |
| `Super+1`..`9` | go to workspace |
| `Super+Shift+1`..`9` | move window to workspace |
| `Super+Shift+E` | exit river |

## Talking to it

```sh
aiwmctl ask make the gaps a bit smaller  # shows proposed changes, asks y/N
aiwmctl undo
aiwmctl run '{"type":"workspace","index":2}'   # trigger any action, e.g. from a bar
```

Outside river, `aiwm` still serves the config over its socket, so `aiwmctl`
can be tried from any session.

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
scripts/river-smoke.sh   # drives aiwm in a headless river (needs river, foot)
scripts/eval-ask.sh      # sample requests against a real Ollama model
```

Running requires river 0.4 or newer (which delegates window management to a
separate client) and, for AI features, a local model server.

## Roadmap

- [x] river-window-management-v1 client: tile/monocle/floating, workspaces, fullscreen, key bindings
- [ ] Multiple monitors (only the first output is managed today)
- [x] Config persistence under `$XDG_CONFIG_HOME/aiwm/`
- [x] Ollama backend for `aiwm-agent`
- [ ] llama.cpp backend
- [ ] Prompt UI on `Super+A`
- [ ] Packaging (AUR)

## License

MIT
