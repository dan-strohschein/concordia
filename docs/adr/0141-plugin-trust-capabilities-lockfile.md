# ADR-0141: Plugin trust, capabilities and the lockfile
- Status: Proposed (M6 6.0 stub, 2026-12-05; completed by 6.1 (lockfile), 6.3 (native approval) and 6.4 (WASM capabilities), accepted at the M6 gate)
- Date: 2026-12-05
- Builds on: ADR-0011 (Evolve), ADR-0022 (supply chain), ADR-0080 (Studio scopes)

## Context
Native plugins are trusted code with full engine privileges. The M2 WASM host gives every component the same fixed, closed imports and has no per-module gating. M6 needs explicit trust and scoped capabilities that a user grants (decisions D2 and D3).

## Decision
- **Native:** a plugin loads only when `evolve.lock` holds a human approval of its exact BLAKE3 content hash (directory files in sorted order, excluding `target/`). `concordia plugin approve` is CLI-only and refused over MCP. A changed hash means the plugin is not loaded until it is re-approved.
- **WASM:** nothing is granted by default. The named, scoped grants are `fs.read`/`fs.write` (project-relative preopens), `api.read`, `api.mutate` (method globs, run as `plugin:<id>`) and `assets.import`. `net` is declared but cannot be granted in M6. A denial returns −32020 `CapabilityDenied`, with the grant line in `suggestions`. Fuel stops runaway plugins. Spike S1 sets the granularity.
- **`evolve.lock`** (canonical TOML) records id, version, source (a path, or git with a full revision), hash, `evolve_api`, the resolved dependencies, modules, grants and `approved { hash, by, at }`.
- **Unreal has no approval step**, because its plugins are trusted code. This is a difference by design.

## Consequences
To be completed by 6.1 (lockfile), 6.3 (native approval) and 6.4 (WASM capabilities).

## Alternatives considered
- Trusting a plugin on first use without approval: rejected, because it is a supply-chain risk.
- Signing: deferred to the registry backlog item.
