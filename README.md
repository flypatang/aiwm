# aiwm

A zero-configuration Wayland window manager for the
[river](https://codeberg.org/river/river) compositor, configured by talking
to a local AI in natural language.

> "make the gaps smaller", "always open Firefox on workspace 2",
> "bind Super+B to launch my browser"

There is no config file to learn. aiwm works out of the box, and every change
you ask for is turned into a validated, undoable edit to a typed config.

**Status:** early scaffold. The config schema, IPC and agent plumbing exist;
the river protocol client and LLM backend are not implemented yet.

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
| `aiwmctl` | CLI client (`get`, `undo`, `apply '<json>'`) |

The model never writes files or runs commands directly. It can only propose
`Change`s from a fixed vocabulary, which are validated and applied atomically.

## Building

```sh
cargo build
cargo test
```

Running requires river 0.4 or newer (which delegates window management to a
separate client) and, for AI features, a local model server.

## Roadmap

- [ ] river-window-management-v1 client and tiling layout
- [ ] Config persistence under `$XDG_CONFIG_HOME/aiwm/`
- [ ] Ollama / llama.cpp backend for `aiwm-agent`
- [ ] Prompt UI on `Super+A`
- [ ] Packaging (AUR)

## License

MIT
