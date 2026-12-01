#!/usr/bin/env bash
# M11 live gate: a real Claude Code session (subscription login, no API key) as the VFX artist
# builds a pickup sparkle through MCP; a checker asserts the outcomes (never transcripts).
# Written with the gate (M11 11.0); it can pass once 11.11 (`vfx.*`) and 11.12 (the VFX artist)
# are built. Artifacts for every attempt go to target/gate-live/M11/<timestamp>-<attempt>/.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
ATTEMPTS="${M11_LIVE_ATTEMPTS:-3}"
PROMPT="$ROOT/tools/gates/m11_live_prompt.md"
STAMP="$(date +%Y%m%dT%H%M%S)"

command -v claude >/dev/null || { echo "error: the claude CLI is not installed" >&2; exit 2; }
echo "claude: $(claude --version)" >&2
cargo build -q --release -p concordia-cli --manifest-path "$ROOT/Cargo.toml" 1>&2

# Remove every API key or token from the agent's environment, whatever the provider:
# the run must work on the subscription login alone (never --bare, which skips it).
strip_keys() {
  local name
  for name in $(compgen -e); do
    case "$name" in *_API_KEY | *_AUTH_TOKEN) unset "$name" ;; esac
  done
}

# A project skeleton: a new project with the sample's `[vfx]` section; no scenes or effects.
# The MCP server's log is kept for the checker.
skeleton() {
  local project="$1" out="$2"
  "$ROOT/target/release/concordia" new "$project" --name "M11 live" >&2
  rm -rf "$project/scenes"/*
  grep -q '^\[vfx\]' "$project/concordia.toml" || printf '\n[vfx]\n' >>"$project/concordia.toml"
  mkdir -p "$project/assets/vfx"
  cat >"$out/mcp.sh" <<SH
#!/usr/bin/env bash
export CONCORDIA_LOG=info,concordia::render=debug
exec "$ROOT/target/release/concordia" mcp --project "$project" 2>>"$out/mcp.log"
SH
  chmod +x "$out/mcp.sh"
  printf '{"mcpServers": {"concordia": {"command": "%s", "args": []}}}\n' "$out/mcp.sh" >"$project/.mcp.json"
}

attempt_once() {
  local n="$1" out="$ROOT/target/gate-live/M11/$STAMP-$1" project
  project="$(mktemp -d)/live"
  mkdir -p "$out"
  skeleton "$project" "$out"
  (
    cd "$project"
    strip_keys
    compgen -e >"$out/env-names.txt"
    timeout 1800 claude -p "$(cat "$PROMPT")" \
      --mcp-config .mcp.json --strict-mcp-config \
      --allowedTools "mcp__concordia,Read,Write(assets/vfx/**),Edit(assets/vfx/**)" \
      --disallowedTools "Bash,NotebookEdit" \
      --output-format json >"$out/result.json" || true
  )
  cp -R "$project/scenes" "$out/" 2>/dev/null || true
  cp -R "$project/.concordia/journal" "$out/" 2>/dev/null || true
  echo "attempt $n: project $project, artifacts $out" >&2
  cp -R "$project/assets/vfx" "$out/" 2>/dev/null || true
  M11_LIVE_PROJECT="$project" M11_LIVE_RESULT="$out/result.json" M11_LIVE_LOG="$out/mcp.log" \
    M11_LIVE_ENV="$out/env-names.txt" \
    cargo nextest run --workspace --manifest-path "$ROOT/Cargo.toml" \
    --run-ignored only -E 'binary_id(concordia-tests::integration) & test(=m11_live_vfx::m11_live_vfx_artist_builds_an_effect)'
}

for n in $(seq 1 "$ATTEMPTS"); do
  if attempt_once "$n"; then
    echo "M11 live gate passed on attempt $n of $ATTEMPTS ($(claude --version))" >&2
    exit 0
  fi
done
echo "M11 live gate failed $ATTEMPTS attempts; see target/gate-live/M11/$STAMP-*" >&2
exit 1
