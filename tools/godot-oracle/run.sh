#!/usr/bin/env bash
# Regenerates the Godot oracle's measured files (`just godot-oracle [case]`): runs Godot 4.7
# headless on every tests/fixtures/anim/oracle/<case>.spec.json, or on the one named case.
# Godot is only needed to regenerate them; CI never runs it and reads the committed JSON.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
godot="${GODOT_BIN:-$root/target/toolchain/godot/4.7/godot}"
if [ ! -x "$godot" ]; then
    echo "godot-oracle: no Godot binary at $godot." >&2
    echo "Set GODOT_BIN to the official Godot 4.7 binary (never a source build). Only regenerating" >&2
    echo "the oracle needs it; CI and the tests read the committed tests/fixtures/anim/oracle/*.json." >&2
    exit 1
fi

# `run.sh sample [kind...]` (M5 5.3): imports the Godot sample (GODOT_SAMPLE, default
# examples/godot-sample), then runs oracle.gd from outside it for each capture kind (default all),
# writing <kind>.json to GODOT_ORACLE_OUT (default tests/fixtures/godot/oracle). Any Godot error
# line fails the run, except Godot's own leak report at exit: headless, the dummy audio driver
# never releases a played sound's playback (the pickup's), so Godot reports it still in use.
if [ "${1:-}" = sample ]; then
    shift
    sample="${GODOT_SAMPLE:-$root/examples/godot-sample}"
    out="${GODOT_ORACLE_OUT:-$root/tests/fixtures/godot/oracle}"
    kinds=("$@")
    [ ${#kinds[@]} -eq 0 ] && kinds=(scene_bounds probe trace anim_tree)
    mkdir -p "$out"
    log="$(mktemp)"
    trap 'rm -f "$log"' EXIT
    check() {
        if grep -E '^(SCRIPT )?ERROR|^USER ERROR|Parse Error' "$log" | grep -vE '^ERROR: [0-9]+ resources still in use at exit' >&2; then
            echo "godot-oracle: Godot reported errors ($*)" >&2
            exit 1
        fi
    }
    "$godot" --headless --path "$sample" --import >"$log" 2>&1 || { cat "$log" >&2; exit 1; }
    check import
    for kind in "${kinds[@]}"; do
        "$godot" --headless --fixed-fps 60 --path "$sample" -s "$root/tools/godot-oracle/oracle.gd" \
            -- --sample "$kind" --out "$out" >"$log" 2>&1 || { cat "$log" >&2; exit 1; }
        check "$kind"
        grep '^oracle:' "$log"
    done
    exit 0
fi

args=(--cases "$root/tests/fixtures/anim/oracle")
if [ $# -gt 1 ]; then
    echo "usage: just godot-oracle [case] | run.sh sample [kind...]" >&2
    exit 2
fi
if [ $# -eq 1 ] && [ -n "$1" ]; then
    if [ ! -f "$root/tests/fixtures/anim/oracle/$1.spec.json" ]; then
        echo "godot-oracle: no case $1 (tests/fixtures/anim/oracle/$1.spec.json)" >&2
        exit 1
    fi
    args+=(--case "$1")
fi
"$godot" --headless --path "$root/tools/godot-oracle" -s res://oracle.gd -- "${args[@]}"
