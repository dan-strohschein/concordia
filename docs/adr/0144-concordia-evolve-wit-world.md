# ADR-0144: The concordia:evolve WIT world
- Status: Proposed (M6 6.0 stub, 2026-12-05; completed by 6.4, accepted at the M6 gate)
- Date: 2026-12-05
- Builds on: ADR-0011 (Evolve), ADR-0062 (concordia:game world)

## Context
WASM plugins need a world that offers the extension points WASM can safely provide: everything in D1 except render passes and panels. It lives beside `concordia:game` and runs on the same `WasmBackend`.

## Decision
- Package `concordia:evolve`. **Shape A** (spike S1; the author's decision, 2026-12-05): one world, `concordia:evolve/plugin@0.1.0`, exporting every extension point. The guest SDK (`export_plugin!`) answers `unsupported: this plugin does not provide <export>` for the ones an author doesn't write.
  - Measured on the same `hello-wasm`: guest lines A 48 against B 69 (1.44×, failing the ≤ 1.2× rule); instantiate + describe 10.95 µs against 11.22 µs; `.wasm` 99,427 against 99,365 bytes; host bindings 52 against 87 lines.
- **Versioning (A's risk):** adding an export breaks components built against the older world (`no export … found`). So the host loads **the current and the previous minor world version (N-1)**. A minor version adds exports, a major version may remove them, and a component older than N-1 is refused with an error naming both versions.
- World names are fully qualified. `concordia:game`'s types are mapped with `with:` to `concordia_script_guest::wasm::bindings`, never generated twice.

## Consequences
To be completed by 6.4.

## Alternatives considered
- Shape B (a core world plus `include` worlds per extension point): rejected by S1's rule (guest code 1.44× A). Its strength, adding extensions without breaking old components, is covered by N-1 loading.
- Extending `concordia:game`: rejected, because it would couple gameplay modules to plugin capabilities.
