#!/usr/bin/env bash
# Installs the pinned wasi-sdk (verified by SHA-256) and wit-bindgen CLI into target/toolchain/.
# Prints two lines: the wasi-sdk directory, then the wit-bindgen binary. Idempotent.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
PIN="$ROOT/tools/polyglot/toolchains.toml"

field() { # field <section> <key>
  awk -v section="[$1]" -v key="$2" '
    $0 == section { inside = 1; next }
    /^\[/ { inside = 0 }
    inside && $1 == key { gsub(/"/, "", $3); print $3; exit }' "$PIN"
}

host() {
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) echo "macos-aarch64" ;;
    Linux-x86_64) echo "linux-x86_64" ;;
    *) echo "error: no pinned wasi-sdk for $(uname -s)-$(uname -m)" >&2; exit 2 ;;
  esac
}

sdk_version="$(field wasi-sdk version)"
platform="$(host)"
url="$(field "wasi-sdk.archives.$platform" url)"
sha="$(field "wasi-sdk.archives.$platform" sha256)"
sdk="$ROOT/target/toolchain/wasi-sdk/$sdk_version"
if [[ ! -f "$sdk/.complete" ]]; then
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  echo "downloading wasi-sdk $sdk_version ($platform)" >&2
  # A stalled transfer is dropped and tried again, rather than hanging.
  curl --fail --location --silent --show-error \
    --connect-timeout 20 --speed-limit 1024 --speed-time 30 --retry 3 \
    --output "$tmp/sdk.tar.gz" "$url"
  actual="$(shasum -a 256 "$tmp/sdk.tar.gz" | cut -d' ' -f1)"
  if [[ "$actual" != "$sha" ]]; then
    echo "error: SHA-256 mismatch for $url: expected $sha, got $actual" >&2
    exit 1
  fi
  rm -rf "$sdk"
  mkdir -p "$sdk"
  tar -xzf "$tmp/sdk.tar.gz" -C "$sdk" --strip-components 1
  touch "$sdk/.complete"
fi

wb_version="$(field wit-bindgen-cli version)"
wb="$ROOT/target/toolchain/wit-bindgen/$wb_version"
if [[ ! -x "$wb/bin/wit-bindgen" ]]; then
  echo "installing wit-bindgen-cli $wb_version" >&2
  cargo install --quiet --locked --root "$wb" wit-bindgen-cli --version "=$wb_version"
fi

echo "$sdk"
echo "$wb/bin/wit-bindgen"
