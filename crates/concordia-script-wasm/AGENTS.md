# concordia-script-wasm: agent guide

## Purpose
The WASM binding of the script protocol (ADR-0062): loads WebAssembly components that implement the WIT world `concordia:game/gameplay` (`wit/concordia-game`) and runs them on Wasmtime, deterministically and sandboxed. Everything engine-side (registration, batching, staging, faults) is `concordia-script`'s; this crate is only a `ScriptBackend`. It also hosts Evolve's WASM plugins (M6 6.4, ADR-0141, ADR-0144): components of `concordia:evolve/plugin` (`wit/concordia-evolve`), on the same engine, pool and DDC.

## Public entry points
- `WasmBackend` (`new(WasmConfig)`, `with_cache(Ddc)`, `cache_key`, `load_wasm`; `ScriptBackend::load` takes `ModuleSource::File` or `Bytes`)
- `WasmModule` (`ScriptModule`; `from_cache`)
- `WasmConfig` (`fuel`, `nan_canonicalization`, `memory_cap`, `max_instances`, `max_table_elements`; `Default`, `unguarded`), `Fuel` (`per_run`, `per_row`, `budget`)
- `sim_nanos` (what the guest's clocks read), `WASMTIME_VERSION`
- Plugins: `WasmBackend::load_plugin(wasm, PluginConfig { root, policy, world })` → `PluginComponent` (`id`, `world`, `desc`, `describe_plugin`, `call_method(method, params, &mut dyn HostApi)`, `import_asset`, `generate`; `ScriptModule` for its systems), `OUT_OF_FUEL`; `WasmPluginHost::new(cache)`, the engine's `PluginHost` for `wasm` modules (M6 6.5b: grants from `evolve.lock`, methods through `concordia_evolve::register_plugin_methods`, importers and gen providers as `PluginCalls`, systems via `LoadedPlugin::script_host`); world versions: `EVOLVE_WORLD`, `WorldVersion` (`speaking`, `accepts`), `WorldMatch`, `WorldError`, `imported_world`
- M21 21.35: `queries.level`, `open-level`, `stream-level`; `Fuel::default` (10M per run, 50k per row), `Fuel::new` (both at least 1) and `WasmConfig::with_fuel`, so a project's `[scripts]` budget reaches the backend.
- M21 21.62 (ADR-0497): `config::used` reports each run's fuel (budget less what the store has left) in `RunReport.fuel` for scripts and plugin components; test `tests/wasm.rs` `each_run_reports_the_fuel_it_used_and_a_heavier_run_uses_more`. wasmtime's `Store::get_fuel` docs; Epic's public `stat game` docs.
- M21 21.36: `queries.list-assets` and `queries.text`, answered by the run's `WorldQuery`.
- Precompiled artifacts (M19 19.5, `precompiled.rs`): `WasmBackend::portable(config)` (baseline CPU of this platform) and `precompile(wasm)` for the packager; `PrecompiledWasm::from_trusted` (unsafe: only `precompile`'s own bytes), `load_precompiled`, `load_precompiled_plugin` and `WasmPluginHost::with_packaged` for the player. An artifact for another engine configuration is an error naming both.

## Invariants
- **Ahead of time:** a component is compiled once with Cranelift; with a DDC it is cached under `DdcKey::of([namespace, wasm, WASMTIME_VERSION, blake3(engine.precompile_compatibility_hash())])`, so a new wasm, Wasmtime version or config never reuses a stale entry. An entry Wasmtime rejects is recompiled and replaced. Nothing is JIT-compiled or interpreted during play.
- **Deterministic engine:** NaN canonicalization (default on), no wasm threads (Wasmtime is built without its `threads` and `cache` features), `relaxed_simd_deterministic(true)`, fuel metering (no epoch interruption), Cranelift only.
- **Fuel per run:** each run starts with `per_run + per_row × (batch rows + delivered signals)`. Running out is `ScriptFault::OutOfFuel` with a fixed message (no backtrace), so the same inputs fault identically.
- **Fresh instance per run:** every `describe` and `run` instantiates from one `InstancePre` into a new `Store`, using the pooling allocator; guest statics never survive a run.
- **Memory cap:** the pooling allocator's `max_memory_size` is `memory_cap` (a project sets it with `[scripts] memory_mib`); growing past it fails inside the guest.
- **Table cap:** the pool's `table_elements` is `max_table_elements` (default 200,000, ten times Wasmtime's 20,000): a module's indirect-call table grows with its functions, and a large translated game passed 20,000.
- **Virtual WASI:** wall and monotonic clocks are frozen at the run's simulated time (`sim_nanos(time)`); secure random is `SimRng::new(seed).fork(1)`, insecure random `fork(2)`; no preopens, env, args or stdin; stdout and stderr are captured and appended to the run's log lines.
- Traps, fuel exhaustion and malformed outputs become `ScriptFault`s; the host process never panics on guest behavior.
- Imports offered: `concordia:game/host` (`log`, counted as an outbound crossing) and WASI p2. `describe` and `run` calls count as inbound crossings.
- `concordia:game/assets` (M21 21.9, `assets.rs`) is offered to gameplay modules: each call converts, checks (`AssetOp::check`, an `err` string to the guest), names creates from the run's seed and appends a `Command::Asset` after the run's own commands; nothing reaches the world until the run's output is staged. Guests that don't import it (older ones, Evolve plugins) load unchanged; the package stays `@0.1.0`.
- The `unsafe` blocks: `Component::deserialize` of a DDC entry (the DDC is trusted local build output, and the key and Wasmtime's header checks bind the blob to this engine), and `plugin/state.rs`'s `HostSlot`, which lets a method call's `api-invoke` reach the caller's borrowed `HostApi` (Wasmtime store data must be `'static`): it is set only for one export call and cleared before the borrow ends, and the store never leaves `PluginComponent::call`.
- **Plugins:** each export call is a fresh instance with `per_run` fuel (systems: plus `per_row`), sandboxed WASI (simulated clocks, the seed's randomness, no network) plus preopens of the `fs.read`/`fs.write` directories the `Policy` grants (read-only or read-write, never outside the project root: `Policy::dirs` re-validates a hand-edited lock's items and the sandbox refuses `..`, absolute or symlinked-out grants at load). `api-invoke` checks the policy in the host before the engine sees the call (no fuel spent), sets `actor = plugin:<id>` on mutating calls and strips it from reads; only `call-method` reaches a host (systems change the world through their run output). Export errors cross as JSON `PluginError`s (`run`'s stays the gameplay string). Out of fuel is `OUT_OF_FUEL`, fixed text.
- **World versions:** the component's version is read from its `concordia:evolve/host@<v>` import; the host's own minor and the previous one (N-1) load, with bindings kept per version (`plugin/v0_1.rs`); anything else is refused naming both versions.
- `concordia:game/save` (M21 21.26, `save.rs`, ADR-0445; `write`, `delete`, `write-settings`; reads come from the batch's `SaveCache` column): each call converts to a `SaveOp`, is checked (`SaveOp::check`, an `err` string to the guest) and appended as a `Command::Save` after the run's own commands, with the asset commands. Nothing touches a file here.
- `assets.edit-instances` (M21 21.11) converts the WIT `instance-edit` (flat float lists) to `AssetOp::Instances`, checked like every asset command.

## How to test
`just wasm` (builds `conformance_guest.wasm` and `conformance_guest_v2.wasm`, `hello_wasm.wasm` and its `v2` build `hello_wasm_v2.wasm`, `evolve_probe_guest.wasm` and `evolve_impostor_guest.wasm`), then `cargo nextest run -p concordia-script-wasm`: the conformance suite on WASM (`tests/conformance.rs`), the WASM-only promises (`tests/wasm.rs`: fuel, NaN canonicalization, virtual WASI, statics, the AOT cache, reload, the WIT world, the guest build) and the plugin host (`tests/plugin.rs`: registration, scoped grants and denials, preopens, fuel, determinism at 1 and 8 threads, `net`, journaled `plugin:<id>` edits, `unsupported` exports, N-1 loading, the seeded gen provider), and plugins in an engine (`tests/engine_plugins.rs`: live enable, systems in play, hot reload to v2, the DDC cache, unknown methods gated as mutating, −32020 with the grant line, `api.read`-only reads, gen through `gen.run`). Benchmarks: `just bench -p concordia-script-wasm` (record in `benches/BASELINE.md`).

**Other languages** (ADR-0003's promise that the WIT world serves any language): `just polyglot-test` builds the C++ and C# modules in `tests/fixtures/polyglot/` and runs `tests/polyglot.rs` (ignored in the workspace run), which checks each declares the same types as the Rust conformance module and integrates bit for bit like it. C++ uses the pinned wasi-sdk and wit-bindgen (`tools/polyglot/`). C# uses componentize-dotnet, whose compiler ships only for Linux and Windows x86-64, so on macOS it builds in an x86-64 Linux container (Docker). Verified 2026-12-06: Rust, C++ and C#. C#'s .NET start-up needs about 80M fuel per run against the default 10M (M7 7.0o). GDScript isn't a compiled language: it reaches the engine through M5's translation, not WASM.

## Common tasks
- **Change the plugin world:** edit `wit/concordia-evolve/world.wit` and bump its minor version; add a `plugin/vN_M.rs` bindings module and a `Pre` variant, keep the previous one for N-1, and drop the one before; add the export's default to `concordia-evolve-api`'s `WasmPlugin`.
- **Change the WIT world:** edit `wit/concordia-game/world.wit`, then the guest glue (`concordia-script-guest/src/wasm.rs`) and `src/convert.rs`; bump the package version for breaking changes; `just wasm`. Then `just polyglot-test` (C#'s namespaces carry the package version, `…game.v0_1_0`).
- **Tune guards:** change `WasmConfig::default` only with new numbers in `benches/BASELINE.md`.
- **Upgrade Wasmtime:** bump the workspace pin and `WASMTIME_VERSION` together (the cache key changes, so old entries are ignored); keep the M-1 gate and this crate's tests green.

## Don'ts
- Don't enable epoch interruption, Wasmtime's `threads` feature or non-deterministic relaxed SIMD; don't enable Wasmtime's `cache` feature (MPL-2.0 dependency; the DDC caches instead).
- Don't hand guests real clocks, OS randomness, files, sockets or the environment; a plugin's only files are its granted preopens.
- Don't let `api-invoke` reach the engine before `Policy::check_api`, or pass a guest-chosen `actor` through.
- Don't keep instances or stores between runs.
- Don't deserialize anything that didn't come from this engine's DDC key.

## References
- Wasmtime documentation (docs.wasmtime.dev): `Config` determinism settings (`cranelift_nan_canonicalization`, `relaxed_simd_deterministic`), fuel, the pooling allocator, `InstancePre`, `Component::serialize`/`deserialize` and `Engine::precompile_compatibility_hash`.
- `wasmtime-wasi` documentation: `WasiCtxBuilder`, `HostWallClock`, `HostMonotonicClock`, `MemoryOutputPipe`.
- WebAssembly specification notes on NaN nondeterminism and the relaxed-SIMD deterministic profile.
- The M-1 scaffold gate (`tests/gates/m_minus1_scaffold.rs`) for the closed `WasiCtx` pattern (ADR-0021).
- The WebAssembly Component Model and WIT documentation (component-model.bytecodealliance.org): worlds, interface versions, semver-compatible imports, `use` across packages.
- WASI 0.2 filesystem preopens (`wasi:filesystem/preopens`) and `wasmtime-wasi`'s `WasiCtxBuilder::preopened_dir`, `FsPerms`, `allow_tcp`/`allow_udp`/`allow_ip_name_lookup`.
- Wasmtime's `component::bindgen!` (`with:` remapping) and `Component::component_type().imports` (reading a component's world version), and fuel (`Store::set_fuel`, `Trap::OutOfFuel`).
- Instanced meshes (M21 21.11): Epic's public Instanced Static Mesh and Hierarchical Instanced Static Mesh documentation (one mesh, per-instance transforms and PerInstanceCustomData, instances culled one by one and in clusters, AddInstances / BatchUpdateInstancesTransforms / RemoveInstance / ClearInstances) and Godot's `MultiMesh` / `MultiMeshInstance3D` class reference (instance colour and custom data, `visible_instance_count`, the saved buffer layout), behaviour only; no engine code read.
- M21 21.27: the `queries` interface of `wit/concordia-game/world.wit`; M21 21.29 added `texture`.
- M21 21.35 (ADR-0450): Epic's public docs on `UGameplayStatics::OpenLevel` and travel URLs (`ParseOption`, `HasOption`, `GetIntOption`), `UGameInstance` and `UGameInstanceSubsystem` lifetime, Level Streaming (`LoadStreamLevel`, `UnloadStreamLevel`) and the `PreLoadMap`/`PostLoadMapWithWorld` delegates; Godot's `SceneTree` class reference. No engine source was read.
- M21 21.36 (ADR-0451): Epic's public Asset Registry docs (`FAssetData`, `IAssetRegistry::GetAssetsByPath`/`GetAssetsByClass`), `FSoftObjectPath`, `UAssetManager`, instanced sub-objects and `FFileHelper::LoadFileToString`; Godot's `DirAccess`, `ResourceLoader` and `FileAccess` class reference and its export `include_filter` docs, behaviour only. No engine source was read.
- M21 21.39 (ADR-0454): `queries.asset-ref`, `mesh`, `mesh-streams` (fuel counted on the output). References: Epic's public docs (`FSoftObjectPath`, `TSoftObjectPtr`, `PlayAnimation`, AnimInstance state machines, `Montage_Play`/`Montage_Stop`/`Montage_IsPlaying`/`Montage_GetPosition`/`OnMontageEnded`, `AttachToComponent` sockets, UE 5.1 Overlay Material, `UStaticMesh::GetBounds`); Godot's class reference (`AnimationPlayer`, `AnimationTree`, `AnimationNodeStateMachinePlayback`, `BoneAttachment3D`, `GeometryInstance3D.material_overlay`, `Mesh`).

## Status
M21 21.26: the `save` imports. M21 21.11: `assets.edit-instances`. M2 phase 2.6b complete (2026-11-20). M6 6.4 (2026-12-06): the WASM plugin host. M6 6.5b (2026-12-06): `WasmPluginHost`.

M21 21.29: `queries.texture`, answered by the run's `WorldQuery::texture` (`assets::wit_texture` builds the record). M21 21.27: `queries` imports (`trace`, `overlap`, `bone-transform`, `paused`, `set-paused`) answered from the run's `WorldQuery`; `set-paused` joins the run's side commands.

## Engineering rules
These apply to every change, by humans and agents alike.
1. **TDD on every phase.** Write the tests first, see them fail, implement, then refactor.
2. **SOLID.** Depend on abstractions at crate boundaries; extend through traits rather than by editing callers.
3. **No duplicate functionality.** Before writing any implementation, search for existing functionality (grep, `cargo doc`, crate `AGENTS.md` files). Extend or refactor what exists; never write a parallel version.
4. **Single responsibility at every level:** function, type, module and crate.
5. **Small functions** that do one thing.
6. **Validate parameters.** Every function checks its inputs:
   - Rust: encode invariants in types (newtypes, enums, `NonZero*`); validate at boundaries and return `Result` with a descriptive error; use `debug_assert!` for internal invariants. Public APIs never panic on bad input.
   - TypeScript: strict types, plus runtime validation at API and IPC boundaries.
7. **Short comments.** One-line doc comments on public items; no essays, and no comments that restate the code.
8. **Idiomatic code.**
   - Rust: follow the Rust API Guidelines and keep it clippy-clean; `thiserror` in libraries, `anyhow` only in binaries and tests.
   - Editor UI: idiomatic React and TypeScript, with function components, hooks, strict mode, ESLint and Prettier.
