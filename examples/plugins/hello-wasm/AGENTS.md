# hello-wasm: agent guide

## Purpose
Evolve's sample WASM plugin (`concordia.hello-wasm`, M6 6.4): the smallest plugin that uses every extension point WASM offers except importers. It is the fixture of `concordia-script-wasm`'s plugin tests and of the M6 gate.

## Public entry points
- `HelloWasm` (`Plugin` + `WasmPlugin`), exported with `export_plugin!` (the `concordia:evolve/plugin` world on `wasm32-wasip2`).
- The component `concordia.hello-wasm.Counter { count }` and the system `concordia.hello-wasm.count` (`PostPhysics`: each counter steps by a seeded 1 to 3 per tick).
- The method `hello-wasm.spawn_counter { start }`: spawns `{Name, Counter}` through `entity.spawn` (`api-invoke`), so it needs `api.mutate` for `entity.spawn`.
- The gen provider `hello-wasm.noise` (`sfx`, `.wav`): seeded white noise, `samples` 1 to 44,100; `noise_wav(samples, seed)`.

## Invariants
- Names are namespaced: components and systems `concordia.hello-wasm.<Item>`, methods `hello-wasm.<verb>` (D5, D6).
- Deterministic: the system draws only from `RunCtx::rng`, the provider only from its seed; the same seed gives the same bytes natively and in WASM.
- The `v2` feature only adds the read-only `hello-wasm.wave` (same components and system, so it hot-reloads); `just wasm` builds it as `hello_wasm_v2.wasm` for `concordia-script-wasm`'s reload test (M6 6.5b).
- `evolve.toml` declares `api.mutate = ["entity.*"]`, `fs.read = ["assets/hello/**"]` and `net = true`; `net` can never be granted in M6 (D2), and nothing is granted until `concordia plugin grant`.

## How to test
`cargo nextest run -p hello-wasm` (native). The WASM build: `just wasm` writes `target/wasm-fixtures/wasm32-wasip2/release/hello_wasm.wasm` and copies it to `build/hello_wasm.wasm` (the module path in `evolve.toml`); then `cargo nextest run -p concordia-script-wasm --test plugin`.

## Common tasks
- **Add a method:** register a `MethodDesc` with generated schemas in `register`, write its handler `fn(&Value, &mut dyn HostApi)`, and declare the capabilities its `api-invoke` calls need in `evolve.toml`.
- **Rebuild:** `just wasm`.

## Don'ts
- Don't read host time or OS randomness; use `RunCtx` and the provider's seed.
- Don't grant `net`; it is declared only to show it stays ungranted.

## References
- ADR-0141 (capabilities), ADR-0144 (the `concordia:evolve` world), `wit/concordia-evolve/world.wit`.
- RIFF/WAVE PCM header layout (Microsoft's public WAVE format notes).

## Status
M6 6.4 (2026-12-06).
