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
args=(--cases "$root/tests/fixtures/anim/oracle")
if [ $# -gt 1 ]; then
    echo "usage: just godot-oracle [case]" >&2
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
