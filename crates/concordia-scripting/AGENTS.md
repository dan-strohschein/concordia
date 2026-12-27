# concordia-scripting: agent guide

## Purpose
The engine module that connects gameplay scripts (`concordia-script` and its WASM and native backends) to the Engine API, the edit world and play sessions. It owns `[scripts]` loading, the play schedule's script processors, and `script.reload`.

## Public entry points
- `ScriptsModule` (`new(ScriptsConfig)`, `link::<M>()` for statically linked modules); an `EngineModule` named `scripts`
- `ScriptsConfig` (`modules`, `cache`, `copies`, `session_seed`; `for_project`), `ScriptEntry` (`kind`, `path`, `source`; `file`), `ScriptKind` (`Wasm`, `Native`)
- `script.reload`: `ScriptReload`, `ScriptReloadParams` (`module`, `actor`), `ScriptReloadResult` (`ReloadedModule`: name, backend, version, `MigratedType`s, `edit_txn`)
- `script.signal` (M21 21.32): `ScriptSignal`, `ScriptSignalParams` (`signal`, `value?`, `target?` or `subsystem?`, `actor?`), `ScriptSignalResult` (`target`, `deliver_tick`); raises a script signal into the play world (Unreal's `CallFunctionByNameWithArguments`), delivered next tick; missing value fields take the type's defaults (`src/signal_api.rs`)
- `script.build` / `script.modules` (editor only, ADR-0384): `ScriptBuild`, `ScriptModules`, `BuildOutcome`, `BuildDiagnostic`; `cargo_args`, `read_line`, `pick_artifact` (`src/build.rs`, `src/build_api.rs`)
- M21 21.35 (ADR-0450): `level.open` (`LevelOpen`, `src/level_api.rs`) travels the play world through `Engine::open_level`; `carry_level` carries game-instance subsystems and `AppliedSettings`; `ScriptsConfig::fuel` (`[scripts] fuel_per_run`/`fuel_per_row`) sets the WASM and graph backends' fuel.
- `ScriptsModule::with_packaged(PackagedScripts)` (M19 19.5): a packaged game's precompiled WASM and linked native modules, by `[[scripts.module]] path`, used instead of the files (graphs still load from theirs).

## Invariants
- **Fingerprints (2.8, ADR-0072):** `fingerprints()` reports each loaded module as `scripts/<name>` with its backend and a BLAKE3 hash of the build it loaded: a WASM file's bytes; a native module's description JSON plus its declared source folder's `.rs` files (not the library's bytes, which differ between builds; `fingerprint.rs`, M4's end); or the JSON of a linked module's description. A reload updates the hash; replays use it to refuse a recording made with other code.
- **Load at engine start:** every configured module (files, then linked modules) is loaded in `register_types`, so script components work in scenes and the API before play. A module that fails to load (missing file, bad ABI, hidden state in a native module's `source`) is logged at error level and skipped; the engine still starts, and `script.reload` reports it (`ScriptFailed`) or loads it once fixed.
- The app adds this module last, so script types may refer to every other module's types.
- **Subsystems (M21 21.32):** `start_play_in` calls `concordia_script::spawn_subsystems` on the play world first (even with no module loaded), so every declared subsystem has its one entity before tick 1.
- **`script.signal` is a verification tool:** the signal is raised directly in the play world; replays don't record it (drive recorded sessions with `input.inject`).
- **Play:** each session gets every module's processors (after `enable_all`, so faulted processors get a fresh start) and one exclusive `Presentation` system, `scripts.emit_logs`, that sends script log lines and faults to the log on the engine thread in tick, then processor declaration order (the same at any thread count).
- **`script.reload` never builds:** it loads what is on disk. Per module:
  1. the changed component and signal types the edit world has stored are migrated as one transaction by `script:<module>` (`EditOp::MigrateType`, undoable to the exact previous version and values);
  2. the registry and the play world move to the new build (`ScriptHost::reload`);
  3. if step 2 fails, step 1 is undone (`Engine::undo_as`), so nothing changes.
  It is logged (`script reloaded`, with the caller's `actor`, `module`, `version`, `migrated`). A reload that changes processors is refused until a later phase rebuilds schedules.
- WASM modules are precompiled into the project's DDC (`.concordia/ddc`); native libraries are copied to `.concordia/native` before loading.
- Session seeds come from `[sim] seed`.
- **Build & Reload (M18 18.22, ADR-0384):** `script.build {path}` finds the module whose `source` crate (the folder with a `Cargo.toml` at or above `source`) holds `path`, and runs the user's own cargo on a worker thread: `--message-format=json`, `--target-dir <project>/.concordia/build`, `wasm32-wasip2 --release` for WASM, `--features dylib` for native. One build at a time. The module's `poll` finishes it: a good build is copied to the module's file and reloaded (or loaded for the first time); compiler messages come back project-relative on the `build` topic and in the log (`concordia::script`). A failure that isn't a compiler error carries the end of cargo's stderr.
- M21 21.46 (ADR-0481): `load_errors` reports each module that failed to load (or reload), with its file (`Source::label`) and why, so the Engine API names it as the cause of later unknown-component errors.

## How to test
`just wasm` and `just native-fixtures`, then `cargo nextest run -p concordia-scripting` (`tests/build.rs` builds a tiny crate: it needs cargo and the `wasm32-wasip2` target): loading, play, faults across sessions, failed loads, the hidden-state check, reload logging, edit-world migration with undo/redo, the native edit-and-reload done criterion, and the `wanderers` sample on every backend (identical hashes at 1 and 8 threads). The app side: `concordia-app`'s `scripts_section_*` and `m2_scripting_example_*` tests; MCP: `binary_serves_script_reload_when_scripts_are_configured`.

## Common tasks
- **Graph methods** (M4 4.10c, `src/graph_api.rs`): `graph.list_nodes`, `graph.check`, `graph.compile`, `graph.apply` (an `EditOp::Document` through `Engine::write_text`; the module's `documents_changed` hook reloads a changed graph that checks clean, so undo and redo reload too, M12 12.8), `graph.trace` (clones the module out of the state before stepping: starting play locks it).
- **Run a gameplay graph** (M4 4.10b): `[[scripts.module]] kind = "graph", path = "graphs/x.graph.ron"`; graphs load after the other modules (they may use their types); attach with the `graph.x.Vars` component (`{}` takes every variable's default). `script.reload` recompiles it; a graph that doesn't check keeps the old version and the error lists its diagnostics. Like scripts, a reload can't change processors' access (a graph that starts touching other components needs a new play session).
- **Add a module to a project:** build it, then add `[[scripts.module]]` with `kind` and `path` (and `source`, its crate folder or its `src/`: the editor's Build & Reload builds it, and a native module's is checked for hidden state) to `concordia.toml`.
- **Link a module into a game binary:** `ScriptsModule::new(config).link::<MyModule>()`.

## Don'ts
- Don't emit tracing from script processors (worker threads); record and let `emit_logs` send it.
- Don't migrate the edit world outside the command log.
- `script.reload` never builds. Only `script.build` (the editor's Build & Reload) runs cargo, never on the engine thread; agents build with their own tools.

## References
- ADR-0061 (native tier, migration), ADR-0062 (protocol, WASM), ADR-0032 (edit world vs play world), ADR-0046 (engine modules).
- Unreal Engine's public documentation on Live Coding and hot reload (the developer builds, the editor swaps code), concepts only; no Unreal source.
- M21 21.35 (ADR-0450): Epic's public docs on `UGameplayStatics::OpenLevel` and travel URLs (`ParseOption`, `HasOption`, `GetIntOption`), `UGameInstance` and `UGameInstanceSubsystem` lifetime, Level Streaming (`LoadStreamLevel`, `UnloadStreamLevel`) and the `PreLoadMap`/`PostLoadMapWithWorld` delegates; Godot's `SceneTree` class reference. No engine source was read.
- M21 21.46: Clean room (ADR-0481): Epic's public docs on the Unreal Header Tool and reflection system (every reflected type gathered before references resolve) and the Navigation System's runtime generation (`Dynamic`, dirty areas, tile rebuilds, `UNavigationSystemV1::Build`); Godot's class reference (`NavigationRegion3D.bake_navigation_mesh`), behaviour only. No engine code read.
- M21 21.58 (ADR-0493): `seed_machine` / `probe_machine` seed `MachineFacts` once per session (logged as `machine.facts`, replayed from the log, carried across travel) through `seed_logged`, which the wall clock shares; Epic's public `FPlatformMisc` docs. Tests: `tests/machine.rs`.

## Status
M2 phase 2.6d complete (2026-11-20); 2.8 added fingerprints.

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
