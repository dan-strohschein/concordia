#!/usr/bin/env bash
# Builds polyglot_cpp.wasm (a wasm32-wasip2 component) into the directory given as $1, with the
# pinned wasi-sdk and wit-bindgen from tools/polyglot/fetch.sh. Bindings are generated, not committed.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../../../.." && pwd)"
OUT="$1"
{ read -r SDK; read -r WIT_BINDGEN; } < <("$ROOT/tools/polyglot/fetch.sh")
GEN="$(mktemp -d)"
trap 'rm -rf "$GEN"' EXIT
"$WIT_BINDGEN" cpp "$ROOT/wit/concordia-game" --world gameplay --out-dir "$GEN" >/dev/null
mkdir -p "$OUT"
"$SDK/bin/clang++" --target=wasm32-wasip2 --sysroot="$SDK/share/wasi-sysroot" \
  -std=c++23 -O2 -ffp-contract=off -fno-exceptions -mexec-model=reactor \
  -I"$GEN" "$GEN/gameplay.cpp" "$GEN/gameplay_component_type.o" "$HERE/module.cpp" \
  -o "$OUT/polyglot_cpp.wasm"
wasm-tools validate "$OUT/polyglot_cpp.wasm"
