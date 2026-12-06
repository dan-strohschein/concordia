#!/usr/bin/env bash
# Builds polyglot_csharp.wasm (a wasm32-wasip2 component) into the directory given as $1.
# componentize-dotnet's compiler (NativeAOT-LLVM) ships for Linux and Windows only: on Linux this
# uses the local .NET 10 SDK (x86-64); elsewhere it runs the build in the .NET SDK container (Docker).
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../../../.." && pwd)"
OUT="$(mkdir -p "$1" && cd "$1" && pwd)"
IMAGE="mcr.microsoft.com/dotnet/sdk:10.0"
build='dotnet build -c Release fixtures/polyglot/csharp/Polyglot.csproj \
  && cp "$(find fixtures/polyglot/csharp/bin/Release -name polyglot_csharp.wasm -path "*native*" | head -1)" "$OUT_DIR/polyglot_csharp.wasm"'
if [[ "$(uname -s)" == "Linux" ]]; then
  (cd "$ROOT/tests" && OUT_DIR="$OUT" bash -c "$build")
else
  # x86-64 even on Apple silicon: componentize-dotnet downloads an x86-64-only wasi-sdk.
  docker run --rm --platform linux/amd64 -v "$ROOT/tests:/src/tests" -v "$ROOT/wit:/src/wit:ro" -v "$OUT:/out" \
    -v polyglot-nuget-amd64:/root/.nuget -w /src/tests -e OUT_DIR=/out "$IMAGE" bash -c "$build"
fi
wasm-tools validate "$OUT/polyglot_csharp.wasm"
