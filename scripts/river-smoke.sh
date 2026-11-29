#!/usr/bin/env bash
# Runs aiwm inside a headless river with foot windows, drives it with real
# key presses (wtype) and `aiwmctl`, and checks that each step made aiwm send
# the expected command to river. Needs river and foot; wtype for key steps.
# Usage: scripts/river-smoke.sh [-v]   (-v prints the full command log)
set -u
cd "$(dirname "$0")/.."
cargo build -q || exit 1
dir=$(mktemp -d /tmp/aiwm-smoke.XXXX)  # short path: socket paths max 108 bytes
bin=$PWD/target/debug
log=$dir/aiwm.log
have_wtype=$(command -v wtype >/dev/null && echo 1 || echo 0)

# Each step: a label, the expected substring in aiwm's log for that step,
# and the shell command that performs it.
steps=(
  "open window|Focus(|foot"
  "open window|Focus(|foot"
  "open window|Focus(|foot"
  "focus next|Focus(|ctl run '{\"type\":\"focus_next\"}'"
  "swap main|ProposeDimensions(|ctl run '{\"type\":\"swap_main\"}'"
  "toggle floating|SetTiled(|ctl run '{\"type\":\"toggle_floating\"}'"
  "workspace 2|Hide(|ctl run '{\"type\":\"workspace\",\"index\":2}'"
  "spawn on 2|Spawn(\"foot\")|ctl run '{\"type\":\"spawn\",\"command\":\"foot\"}'"
  "move to 1|Hide(|ctl run '{\"type\":\"move_to_workspace\",\"index\":1}'"
  "workspace 1|Show(|ctl run '{\"type\":\"workspace\",\"index\":1}'"
  "monocle|ProposeDimensions(|ctl apply '[{\"op\":\"set_layout_kind\",\"kind\":\"monocle\"}]'"
  "close focused|Close(|ctl run '{\"type\":\"close_window\"}'"
  "float rule|SetTiled(|ctl apply '[{\"op\":\"set_layout_kind\",\"kind\":\"tile\"},{\"op\":\"add_rule\",\"rule\":{\"app_id\":\"floaty\",\"floating\":true}}]'; foot --app-id=floaty"
)
if [ "$have_wtype" = 1 ]; then
  steps+=(
    "key Super+Return|Spawn(\"foot\")|key -M logo -k Return -m logo"
    "key Super+K|Focus(|key -M logo k -m logo"
    "key Super+Shift+3|Hide(|key -M logo -M shift 3 -m shift -m logo"
    "key Super+3|Show(|key -M logo 3 -m logo"
    "key Super+Q|Close(|key -M logo q -m logo"
    "key Super+Shift+E|ExitSession|key -M logo -M shift e -m shift -m logo"
  )
fi

{
  echo "#!/bin/sh"
  echo "export XDG_CONFIG_HOME=$dir"
  echo "ctl() { $bin/aiwmctl \"\$@\" >/dev/null || echo \"!!! aiwmctl failed\" >>$log; }"
  echo "foot() { command foot \"\$@\" >/dev/null 2>&1 & }"
  echo "key() { wtype \"\$@\"; }"
  echo "AIWM_DEBUG=1 $bin/aiwm >>$log 2>&1 &"
  echo "sleep 1"
  # ghostty needs a GPU; use foot for the terminal binding.
  echo "ctl apply '[{\"op\":\"bind\",\"binding\":{\"keys\":\"Super+Return\",\"action\":{\"type\":\"spawn\",\"command\":\"foot\"}}}]'"
  echo "sleep 0.5"
  for s in "${steps[@]}"; do
    IFS='|' read -r label _ cmd <<<"$s"
    echo "echo '=== $label' >>$log"
    echo "$cmd"
    echo "sleep 1"
  done
  echo "touch $dir/done"
} >"$dir/init.sh"
chmod +x "$dir/init.sh"

XDG_RUNTIME_DIR=$dir WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=1 \
  timeout 60 river -no-xwayland -c "$dir/init.sh" >"$dir/river.log" 2>&1 &
river_pid=$!
timeout 58 bash -c "until [ -f $dir/done ]; do sleep 0.3; done"
kill $river_pid 2>/dev/null
wait $river_pid 2>/dev/null

[ "${1:-}" = -v ] && grep -v -e SetBorders -e PlaceTop "$log"

# Check each step's block of the log for its expected command.
fail=0
i=0
for s in "${steps[@]}"; do
  IFS='|' read -r label expect _ <<<"$s"
  i=$((i + 1))
  block=$(awk -v n="$i" '/^=== /{c++} c==n' "$log")
  if grep -qF "$expect" <<<"$block"; then
    printf 'ok    %s\n' "$label"
  else
    printf 'FAIL  %s (expected %s)\n' "$label" "$expect"
    fail=1
  fi
done
[ "$have_wtype" = 1 ] || echo "skip  key steps (wtype not installed)"
if grep -qiE 'protocol error|error.*aiwm' "$dir/river.log" || grep -q '^aiwm: [A-Z].*error\|!!!' "$log"; then
  echo "FAIL  errors in logs:"
  grep -iE 'protocol error|error.*aiwm' "$dir/river.log"
  grep -e '!!!' "$log"
  fail=1
fi
echo "logs: $dir"
exit $fail
