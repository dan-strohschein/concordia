# ADR-0144: The concordia:evolve WIT world
- Status: Accepted (M6 gate, 6.8, 2026-12-06; written as a 6.0 stub 2026-12-05, completed by 6.4)
- Date: 2026-12-05
- Builds on: ADR-0011 (Evolve), ADR-0062 (concordia:game world)

## Context
WASM plugins need a world that offers the extension points WASM can safely provide: everything in D1 except render passes and panels. It lives beside `concordia:game` and runs on the same `WasmBackend`.

## Decision
- Package `concordia:evolve`. **Shape A** (spike S1; the author's decision, 2026-12-05): one world, `concordia:evolve/plugin@0.1.0`, exporting every extension point. The guest SDK (`export_plugin!`) answers `unsupported: this plugin does not provide <export>` for the ones an author doesn't write.
  - Measured on the same `hello-wasm`: guest lines A 48 against B 69 (1.44×, failing the ≤ 1.2× rule); instantiate + describe 10.95 µs against 11.22 µs; `.wasm` 99,427 against 99,365 bytes; host bindings 52 against 87 lines.
- **Versioning (A's risk):** adding an export breaks components built against the older world (`no export … found`). So the host loads **the current and the previous minor world version (N-1)**. A minor version adds exports, a major version may remove them, and a component older than N-1 is refused with an error naming both versions.
- World names are fully qualified. `concordia:game`'s types are mapped with `with:` to `concordia_script_guest::wasm::bindings`, never generated twice.

### As built (6.4)
- **The world** (`wit/concordia-evolve/world.wit`): `import concordia:game/host` (`log`) and `concordia:evolve/host` (`plugin-id`, `api-invoke(method, params) -> result<string, string>`); export `describe-plugin() -> result<string, string>`, `call-method(method, params)`, `import-asset(importer, path, bytes, settings) -> result<import-output, string>`, `generate(provider, request, seed) -> result<list<u8>, string>` and `run(processor, tick-context, batch) -> result<run-output, string>`, which reuses `concordia:game`'s types.
- **Descriptors and params cross as JSON:** `describe-plugin` returns `PluginDesc::to_json`, the form the native ABI uses (ADR-0140), so one validator (`PluginDesc::from_json`) checks both hosts' plugins and the WIT stays small. Every export's error, except `run`'s (the gameplay contract), is a JSON `PluginError`, so `unsupported` and `capability_denied` stay typed across the boundary.
- **The id comes from the host** (`plugin-id`, from `evolve.toml`), not the guest, and the guest SDK calls it in every export, so every component imports `concordia:evolve/host@<version>`.
- **N-1 detection:** the host reads the component's world version from that import's name, then `WorldVersion::accepts` decides: the same minor is current, the previous minor (same major) loads, anything else is refused with an error naming the component's and the host's versions. **Bindings are kept per version** (`concordia-script-wasm/src/plugin/v0_1.rs`); when 0.2.0 ships, `v0_1` stays as the N-1 bindings beside `v0_2`, behind the same `PluginComponent` API. Today only 0.1.0 exists, so the tests prove the rule by pretending the host speaks 0.2.0 (0.1.0 loads as N-1) and 0.3.0 (0.1.0 is refused naming both).
- **The guest SDK** is `concordia-evolve-api`'s `wasm` feature: the `WasmPlugin` trait (`import_asset`, `generate`, each defaulting to `unsupported`) beside `Plugin::register` and `Plugin::run` (the systems' bodies, shared with native plugins since the 6.3 merge; its default answers `unsupported` too), and `export_plugin!`, which on `wasm32` emits the world's exports. Its bindings map `concordia:game` with `with:` to `concordia_script_guest::wasm::bindings`; systems run through the gameplay SDK's `run` (one batch conversion).
- **One engine:** plugins load through `WasmBackend::load_plugin`, on the same engine, pooling allocator, fuel settings and DDC cache as gameplay modules. Each export call is a fresh, fuelled instance.

## Verified at the M6 gate (6.8)
- `hello-wasm`, built against `concordia:evolve/plugin@0.1.0`, loads in a project over MCP, registers its component, system and method, is denied an ungranted `api-invoke` with −32020 (`m6_denied_capability`), and its seeded system replays bit-identically at 1 and 8 threads beside a native plugin's (`m6_replay_deterministic`). `just gate-tests M6` also runs 6.4's `wasm_plugin_systems_are_deterministic_across_threads`.

## Consequences
- Adding an extension point is a minor world bump: a new export in the WIT, a new `vN_M` bindings module, the old one kept for N-1, and a default in `WasmPlugin`.
- A component two minors behind must be rebuilt; the error says against which version.
- WASM plugin systems run on the existing script host and Terra schedule, so they keep the gameplay determinism rules (frozen clocks, `SimRng`, NaN canonicalisation, fuel per run).

## Alternatives considered
- Shape B (a core world plus `include` worlds per extension point): rejected by S1's rule (guest code 1.44× A). Its strength, adding extensions without breaking old components, is covered by N-1 loading.
- Extending `concordia:game`: rejected, because it would couple gameplay modules to plugin capabilities.
