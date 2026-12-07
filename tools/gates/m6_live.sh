#!/usr/bin/env bash
# M6 live gate: a real Claude Code session (subscription login, no API key) writes a small WASM
# plugin from `concordia plugin new --kind wasm`, builds and adds it, enables it live over MCP and
# calls its tool; a checker asserts the outcomes (never transcripts). The project has no Agent
# Studio (`concordia new --no-studio`): no default role holds `plugin_enable` or plugin tools
# (decision D5), so the agent is the main session, as in M3's gates. Artifacts for every attempt
# go to target/gate-live/M6/<timestamp>-<attempt>/. Needs the wasm32-wasip2 target.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
ATTEMPTS="${M6_LIVE_ATTEMPTS:-3}"
PROMPT="$ROOT/tools/gates/m6_live_prompt.md"
STAMP="$(date +%Y%m%dT%H%M%S)"

command -v claude >/dev/null || { echo "error: the claude CLI is not installed" >&2; exit 2; }
rustup target list --installed | grep -qx wasm32-wasip2 \
  || { echo "error: rustup target add wasm32-wasip2" >&2; exit 2; }
echo "claude: $(claude --version)" >&2
cargo build -q --release -p concordia-cli --manifest-path "$ROOT/Cargo.toml" 1>&2
# The agent runs bare `concordia`: make it this build. Generated plugins find the SDK here.
export PATH="$ROOT/target/release:$PATH"
export CONCORDIA_ENGINE_SRC="$ROOT"

# Remove every API key or token from the agent's environment, whatever the provider:
# the run must work on the subscription login alone (never --bare, which skips it).
strip_keys() {
  local name
  for name in $(compgen -e); do
    case "$name" in *_API_KEY | *_AUTH_TOKEN) unset "$name" ;; esac
  done
}

# A new project without Studio, with an empty [plugins] table so the server advertises
# tools.listChanged; the MCP server's log (plugin logs included) is kept for the checker.
skeleton() {
  local project="$1" out="$2"
  "$ROOT/target/release/concordia" new "$project" --name "M6 live" --no-studio >&2
  grep -q '^\[plugins\]' "$project/concordia.toml" || printf '\n[plugins]\n' >>"$project/concordia.toml"
  cat >"$out/mcp.sh" <<SH
#!/usr/bin/env bash
export CONCORDIA_LOG=info
exec "$ROOT/target/release/concordia" mcp --project "$project" 2>>"$out/mcp.log"
SH
  chmod +x "$out/mcp.sh"
  printf '{"mcpServers": {"concordia": {"command": "%s", "args": []}}}\n' "$out/mcp.sh" >"$project/.mcp.json"
}

attempt_once() {
  local n="$1" out="$ROOT/target/gate-live/M6/$STAMP-$1" project nonce
  project="$(mktemp -d)/live"
  nonce="$(( (RANDOM << 15 | RANDOM) % 900000 + 100000 ))"
  mkdir -p "$out"
  skeleton "$project" "$out"
  echo "$nonce" >"$out/nonce.txt"
  (
    cd "$project"
    strip_keys
    compgen -e >"$out/env-names.txt"
    timeout 2400 claude -p "$(sed "s/{{NONCE}}/$nonce/g" "$PROMPT")" \
      --mcp-config .mcp.json --strict-mcp-config \
      --allowedTools "mcp__concordia,Read,Write(plugins/**),Edit(plugins/**),Bash(concordia plugin new *),Bash(concordia plugin check *),Bash(concordia plugin build *),Bash(concordia plugin add *),Bash(cargo test *),Bash(cargo build *)" \
      --disallowedTools "NotebookEdit" \
      --output-format json >"$out/result.json" || true
  )
  cp -R "$project/plugins" "$out/" 2>/dev/null || true
  cp "$project/concordia.toml" "$project/evolve.lock" "$out/" 2>/dev/null || true
  echo "attempt $n: project $project, artifacts $out" >&2
  M6_LIVE_PROJECT="$project" M6_LIVE_RESULT="$out/result.json" M6_LIVE_LOG="$out/mcp.log" \
    M6_LIVE_ENV="$out/env-names.txt" M6_LIVE_NONCE="$nonce" \
    cargo nextest run --workspace --manifest-path "$ROOT/Cargo.toml" \
    --run-ignored only -E 'binary_id(concordia-tests::integration) & test(=m6_live_plugin::m6_live_agent_writes_enables_and_uses_a_wasm_plugin)'
}

for n in $(seq 1 "$ATTEMPTS"); do
  if attempt_once "$n"; then
    echo "M6 live gate passed on attempt $n of $ATTEMPTS ($(claude --version))" >&2
    exit 0
  fi
done
echo "M6 live gate failed $ATTEMPTS attempts; see target/gate-live/M6/$STAMP-*" >&2
exit 1
