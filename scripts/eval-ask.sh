#!/usr/bin/env bash
# Runs sample requests through `aiwmctl ask` against a real Ollama model, each
# against a fresh daemon with default config in a throwaway directory, and
# prints the proposed changes. Usage: scripts/eval-ask.sh [model]
set -u
cd "$(dirname "$0")/.."
cargo build -q || exit 1
export AIWM_MODEL=${1:-${AIWM_MODEL:-qwen2.5}} WAYLAND_DISPLAY=eval
requests=(
  "make the gaps smaller"
  "always open firefox on workspace 2"
  "bind Super+B to launch my browser firefox"
  "make the focused border red and thicker"
  "use the monocle layout"
  "make the main window take up 70% of the screen"
  "what's the weather today"
  "let mpv windows float"
  "remove the Super+F shortcut"
  "no gaps at all, and put two windows in the main area"
  "Super+Shift+Return should open a terminal"
)
for q in "${requests[@]}"; do
  dir=$(mktemp -d /tmp/aiwm-eval.XXXX)  # short path: socket paths max 108 bytes
  XDG_RUNTIME_DIR=$dir XDG_CONFIG_HOME=$dir ./target/debug/aiwm 2>/dev/null &
  pid=$!
  sleep 0.2
  echo "=== $q"
  start=$(date +%s%N)
  XDG_RUNTIME_DIR=$dir XDG_CONFIG_HOME=$dir timeout 120 \
    ./target/debug/aiwmctl ask --yes "$q" 2>&1 | grep -v -e '^Proposed' -e '^Applied'
  echo "  ($(( ($(date +%s%N) - start) / 1000000 )) ms)"
  kill $pid; rm -rf "$dir"
done
