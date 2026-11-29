#!/usr/bin/env bash
# Runs aiwm inside a headless river with foot windows, drives it with
# `aiwmctl run`/`apply`, and prints aiwm's command log. Needs river and foot.
# Usage: scripts/river-smoke.sh   (log kept in the printed directory)
set -u
cd "$(dirname "$0")/.."
cargo build -q || exit 1
dir=$(mktemp -d /tmp/aiwm-smoke.XXXX)  # short path: socket paths max 108 bytes
bin=$PWD/target/debug
log=$dir/aiwm.log

cat >"$dir/init.sh" <<EOF
#!/bin/sh
export XDG_CONFIG_HOME=$dir
step() { echo "=== \$*" >>$log; }
ctl() { $bin/aiwmctl "\$@" >/dev/null || echo "!!! aiwmctl \$* failed" >>$log; sleep 0.7; }
AIWM_DEBUG=1 $bin/aiwm >>$log 2>&1 &
sleep 1
step "open three windows";   for i in 1 2 3; do foot >/dev/null 2>&1 & sleep 0.8; done
step "focus next";           ctl run '{"type":"focus_next"}'
step "swap main";            ctl run '{"type":"swap_main"}'
step "toggle floating";      ctl run '{"type":"toggle_floating"}'
step "workspace 2";          ctl run '{"type":"workspace","index":2}'
step "spawn on 2";           ctl run '{"type":"spawn","command":"foot"}'
step "move to 1";            ctl run '{"type":"move_to_workspace","index":1}'
step "workspace 1";          ctl run '{"type":"workspace","index":1}'
step "monocle";              ctl apply '[{"op":"set_layout_kind","kind":"monocle"}]'
step "close focused";        ctl run '{"type":"close_window"}'
step "rule: float app";      ctl apply '[{"op":"set_layout_kind","kind":"tile"},{"op":"add_rule","rule":{"app_id":"floaty","floating":true}}]'
foot --app-id=floaty >/dev/null 2>&1 & sleep 1
step "done"
touch $dir/done
EOF
chmod +x "$dir/init.sh"

XDG_RUNTIME_DIR=$dir WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_HEADLESS_OUTPUTS=1 \
  timeout 40 river -no-xwayland -c "$dir/init.sh" >"$dir/river.log" 2>&1 &
river_pid=$!
timeout 38 bash -c "until [ -f $dir/done ]; do sleep 0.3; done"
kill $river_pid 2>/dev/null
wait $river_pid 2>/dev/null

grep -v -e SetBorders -e PlaceTop "$log"
echo "=== river errors:"
grep -iE 'error|protocol|disconnect' "$dir/river.log" || echo "(none)"
echo "log dir: $dir"
