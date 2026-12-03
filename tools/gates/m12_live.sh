#!/usr/bin/env bash
# M12 live gate: a real Claude Code session (subscription login, no API key) runs as the Studio's
# animator (`claude -p --agent animator`, M12 12.14) and keys a wave on the mannequin's right arm
# through MCP, within the role's scope and paths (the generated hook stamps its calls); a checker
# asserts the outcomes (never transcripts). Artifacts for every attempt go to
# target/gate-live/M12/<timestamp>-<attempt>/.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
ATTEMPTS="${M12_LIVE_ATTEMPTS:-3}"
PROMPT="$ROOT/tools/gates/m12_live_prompt.md"
EXAMPLE="$ROOT/examples/m12-rig"
STAMP="$(date +%Y%m%dT%H%M%S)"

command -v claude >/dev/null || { echo "error: the claude CLI is not installed" >&2; exit 2; }
echo "claude: $(claude --version)" >&2
cargo build -q --release -p concordia-cli --manifest-path "$ROOT/Cargo.toml" 1>&2
# The generated hooks run bare `concordia`: make it this build.
export PATH="$ROOT/target/release:$PATH"

# Remove every API key or token from the agent's environment, whatever the provider:
# the run must work on the subscription login alone (never --bare, which skips it).
strip_keys() {
  local name
  for name in $(compgen -e); do
    case "$name" in *_API_KEY | *_AUTH_TOKEN) unset "$name" ;; esac
  done
}

# A project skeleton: a new Studio project (`[rig]`, the synced animator and its skills) with the
# example's mannequin (imported, as the modeler would leave it) and its rig (the agent imports it),
# both with their committed sidecars so their ids are the example's; no scenes or clips. The MCP
# server's log is kept.
skeleton() {
  local project="$1" out="$2"
  "$ROOT/target/release/concordia" new "$project" --name "M12 live" >&2
  rm -rf "$project/scenes"/*
  grep -q '^\[rig\]' "$project/concordia.toml" || { echo "error: the project has no [rig]" >&2; return 1; }
  [ -f "$project/.claude/agents/animator.md" ] || { echo "error: the animator isn't synced" >&2; return 1; }
  [ -f "$project/.claude/skills/concordia-rig-and-keyframe/SKILL.md" ] || { echo "error: the rig skill isn't synced" >&2; return 1; }
  mkdir -p "$project/assets/models" "$project/assets/anim/rigs" "$project/assets/anim/clips" "$project/assets/anim/previews"
  cp "$EXAMPLE/assets/characters/mannequin.glb" "$EXAMPLE/assets/characters/mannequin.glb.import.ron" "$project/assets/models/"
  cp "$EXAMPLE/assets/anim/rigs/mannequin.rig.ron" "$EXAMPLE/assets/anim/rigs/mannequin.rig.ron.import.ron" "$project/assets/anim/rigs/"
  "$ROOT/target/release/concordia" import --project "$project" assets/models/mannequin.glb >&2
  cat >"$out/mcp.sh" <<SH
#!/usr/bin/env bash
export CONCORDIA_LOG=info,concordia::rig=debug
exec "$ROOT/target/release/concordia" mcp --project "$project" 2>>"$out/mcp.log"
SH
  chmod +x "$out/mcp.sh"
  printf '{"mcpServers": {"concordia": {"command": "%s", "args": []}}}\n' "$out/mcp.sh" >"$project/.mcp.json"
}

attempt_once() {
  local n="$1" out="$ROOT/target/gate-live/M12/$STAMP-$1" project
  project="$(mktemp -d)/live"
  mkdir -p "$out"
  skeleton "$project" "$out"
  (
    cd "$project"
    strip_keys
    compgen -e >"$out/env-names.txt"
    timeout 1800 claude -p "$(cat "$PROMPT")" --agent animator \
      --mcp-config .mcp.json --strict-mcp-config \
      --allowedTools "mcp__concordia,Read,Write(assets/anim/**),Edit(assets/anim/**)" \
      --disallowedTools "Bash,NotebookEdit" \
      --output-format json >"$out/result.json" || true
  )
  cp -R "$project/assets/anim" "$out/" 2>/dev/null || true
  cp -R "$project/.concordia/journal" "$out/" 2>/dev/null || true
  echo "attempt $n: project $project, artifacts $out" >&2
  M12_LIVE_PROJECT="$project" M12_LIVE_RESULT="$out/result.json" M12_LIVE_ENV="$out/env-names.txt" \
    cargo nextest run --workspace --manifest-path "$ROOT/Cargo.toml" \
    --run-ignored only -E 'binary_id(concordia-tests::integration) & test(=m12_live_animator::m12_live_animator_keys_a_wave)'
}

for n in $(seq 1 "$ATTEMPTS"); do
  if attempt_once "$n"; then
    echo "M12 live gate passed on attempt $n of $ATTEMPTS ($(claude --version))" >&2
    exit 0
  fi
done
echo "M12 live gate failed $ATTEMPTS attempts; see target/gate-live/M12/$STAMP-*" >&2
exit 1
