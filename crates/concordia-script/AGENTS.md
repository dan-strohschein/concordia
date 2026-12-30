# concordia-script: agent guide

## Purpose
The engine side of gameplay scripting (ADR-0062), written once against a backend trait so the host is swappable. A backend (WASM in `concordia-script-wasm`, native in 2.6c, the in-process `TestBackend` here) only loads modules and carries protocol calls; registration, scheduling, batching, staging, fault containment, logging and seeding live here.

## Public entry points
- `ScriptBackend` (`name`, `load(&ModuleSource)`), `ScriptModule` (`describe`, `run(&self, ..) -> RunReport`, `stats`), `ModuleSource` (`File`, `Bytes`, `Linked`), `ModuleStats`
- `ScriptHost` (`load`, `processors(&registry, &templates)`, `set_templates`, `enable_all`, `emit_logs`, `faults`, `logs`, `is_disabled`, `stats`, `reload(module, &mut registry, &mut world)` → `ReloadReport` of `TypeMigration`s), `HostConfig` (`session_seed`), `FaultReport`, `LogLine`, `Templates`
- `ScriptProcessor` (a Terra `Processor`), `register_module`, `changed_types`, `processor_seed`
- `schedule_hosts(hosts, &registry, &templates, &mut schedule, emit_logs)`: hosts' processors plus one Presentation system emitting their logs; `ScriptsModule` and the plugins module both start play with it (M6 6.5b)
- `linked_module::<M>()`: a module type as an `Arc<dyn LinkedModule>` (M19 19.5's linked game code).
- `TestBackend` (`link::<M: Module>()`, `link_value(name, Arc<dyn LinkedModule>)`), `LinkedModule` (a module value: `describe`, `run`; M6 6.3's static plugin path)
- `ScriptError`, `ScriptFault` (`Trap`, `OutOfFuel`, `Returned`, `Protocol`)
- Feature `conformance`: `conformance_suite!(loader)`, `conformance::{Rig, run_all, PROCESSORS, SESSION_SEED, mover_template}` (`Rig::with_loaded` takes a host loaded elsewhere, e.g. by the plugin host)
- Protocol types re-exported from `concordia-script-protocol` (`protocol`, `Batch`, `RunOutput`, ...)
- M21 21.35: `OpenLevel`/`StreamLevel` commands are checked and set the play world's `Level` request at the end of the phase; runs see the level through `HostWorld::level`; `carry_subsystems(from, to, registry)` copies game-instance subsystems' values into the new level's holders (ADR-0450).
- M21 21.41 (ADR-0456): `prefabs::PrefabFill`: a `Command::SpawnPrefab` checked against the play world's `PrefabLibrary` and the component types, recorded as one buffer spawn per further entity plus one `edit_group` running `instantiate_prefab_mapped` (root components it already has are kept; transform, parent and overrides last); processors read `PrefabLibrary`. `edits::insert_json` shared with `patch`.

## Invariants
- **One crossing per processor per tick:** `ScriptProcessor::run` builds one batch (reads then writes, every match; received signals by entity then raise order) and makes one `ScriptModule::run` call, whatever the entity count.
- **Nothing applies from a bad run:** column writes (declared, once each, `rows × stride`, valid wire) and commands (known types, valid values, known templates, earlier pending targets, none in `Presentation`) are decoded and checked in full before any is written or queued. A fault (trap, out of fuel, returned error, protocol violation) applies nothing, disables that processor until a reload, is recorded as a `FaultReport` and logged (`tracing::warn!`) as `script:<module>`; the rest of the schedule keeps running.
- Commands go to the processor's `CommandBuffer`, so they apply at phase end in plan order like every Terra command; `spawn-template` records a `CompiledTemplate` spawn into it.
- Asset commands (M21 21.9) are checked with the run (`asset command: …` faults), named from the processor's seed in run order, and staged as one `CommandBuffer::world` op that pushes a `QueuedAsset` (actor `script:<module>`, tick) onto the world's `AssetQueue`; `concordia-assets` applies the queue after the step through `TransientSession::apply_as`. Not from `Presentation`.
- Saves (M21 21.26, ADR-0445): a processor that declares `SaveCache` (`concordia_script_protocol::SAVE_CACHE`) gets no query term for it; it reads (or, declared as a write, writes) the `PlaySaveCache` resource and its batch gets the cache's one-row column (an empty cache when the world has none). Save commands are checked with the run (`save command: …` faults) and staged as one `CommandBuffer::world` op each: it applies the op to the cache (unless the run already did, as a `SaveCache` writer does when its run applies) and calls the world's `SaveService` (a `SaveHandler` the saves module inserts; without one the file isn't written and a warning says so). This crate holds no file code. Not from `Presentation`. `apply_settings(world, settings)` is the one way settings go into effect (the play world's `AppliedSettings`): script `ApplySettings` commands, the saves module's loaded settings and the Engine API's `settings.set` (M19 19.6) all call it.
- Subsystems and lookups (M21 21.32, ADR-0447): `subsystems.rs` marks a component a subsystem (its registration carries `SubsystemScope` as type data: `declare_subsystem`, also for native modules; `register_module` declares a description's `subsystems`; the type must build from its default). `spawn_subsystems` (the scripts module at play start, `Rig` in the suite) keeps exactly one entity per subsystem: a scene-authored one is kept, a missing one spawned with its default and `subsystem_id` (name-based); two holders are an error. A processor's `subsystem:<c>` and `lookup:<c>` access names (`Access::parse`, which also covers `SaveCache`) become `Side` columns: declared to Terra as `reads_named`/`writes_named` (so writers and readers are ordered, never in one wave), fetched with a one-component `View::batch` when it runs, packed as ids + wire (`pack_rows`). A `subsystem:<c>` write must be declared and is applied to the singleton as the run applies; a lookup is read only. A processor with only side columns gets no query rows. Reloads may not change subsystems.
- Log lines (the `log` import, and on WASM stdout/stderr) are kept even for a faulting run and attributed to `script:<module>`. Processors only record lines and faults (they run on worker threads); `emit_logs`, called on the engine thread, sends the new ones to `tracing` ordered by tick, then processor declaration order, so the log is the same at any thread count (2.6d).
- Each run gets `TickContext { tick, dt, time: SimClock::time, seed: processor_seed(session, tick, name) }`; processors never touch `SimRng`. Script processors declare `reads_resource::<SimClock>()`.
- Modules keep no state between runs (`run(&self)`); WASM enforces it with fresh instances. The test backend can't (statics survive natively; 2.6c's source check covers native modules).
- `register_module` validates the description, then registers helper types, components and signals as dynamic types (`register_dynamic_component`) and traits as parameterless dynamic traits (`concordia_terra_sim::register_dynamic_trait`).
- A reload may change behavior and types, not the module's name or processors (names, phases, access, order), and may not remove types (`ReloadChangesProcessors`; schedule rebuilds are 2.6d). Only changed component and signal types are re-registered (all of them when a helper type changed); the world's values, tag values and pending signals move to the new versions through reflect `migrate`, all at once (`World::migrate_dynamic_all`). If any value can't convert, the old versions are registered again and the world is untouched (`ScriptError::Migration`). Traits are re-registered; processors take the new versions from the next run; templates holding changed types must be recompiled and passed to `set_templates`. A reload re-enables disabled processors (ADR-0061).
- M21 21.46 (ADR-0481): a module's helper types, components and signals register in dependency order (`register::register_types`, shared by load and reload), so declaration order never matters; registration is all or nothing (the registry snapshot is restored on failure), so a failed module leaves no stale types.

- M21 21.111 (ADR-0546): `Phase::EndPlay` processors are left out of `ScriptHost::processors` (`end_play_processors` lists them) and run once by `run_end_play` in a one-shot schedule as play ends; their asset commands carry `QueuedAsset.processor`.
- M22 22.3-pre-c (ADR-0460): `ProcessorDesc.side` becomes the Terra processor's `NetSide`; `run_end_play` follows the play world's `NetRunRole`. A reload that changes a side is refused like any processor change.
## How to test
`cargo nextest run -p concordia-script --features conformance` (seed unit tests, the conformance suite on the test backend, `test_backend_passes_conformance`, and `tests/reload.rs`: migration, rollback and refusals with in-test modules). Every backend crate runs the same suite: `concordia_script::conformance_suite!(load)` in its tests, with a loader for the conformance module (`tests/fixtures/script/conformance-guest`).

## Common tasks
- **Add a conformance behavior:** add a processor to the conformance module (`tests/fixtures/script/conformance-guest`), a `pub fn <behavior>(load: Loader)` in `src/conformance.rs`, and its name to `conformance_suite!` and `run_all`; rebuild fixtures with `just wasm`. Every backend picks it up.
- **Add a backend:** implement `ScriptBackend` and `ScriptModule` in a new crate; run `conformance_suite!` in its tests.
- **Run a module in a world:** `let host = ScriptHost::load(backend.load(&source)?, &mut registry, HostConfig { session_seed })?;` then add `host.processors(&registry, &templates)?` to the `Schedule`.

## Don'ts
- Don't apply any part of a run's output before all of it is checked.
- Don't give script processors `SimRng` or wall-clock time; time and randomness ride in the `TickContext`.
- Don't put backend-specific logic here (Wasmtime, `libloading`); keep this crate binding-neutral.

## References
- M21 21.38 reserved spawn ids (ADR-0453): Epic's public docs: `UWorld::SpawnActor`.
- Unreal Engine's public Mass documentation on processors, processing phases, deferred commands and signals, concepts only (clean room, ADR-0067); no Unreal source.
- WebAssembly Component Model documentation (one call per batch to keep boundary crossings flat; ADR-0003).
- Glenn Fiedler, "Floating Point Determinism" (Gaffer on Games), for per-processor seeds and simulated time only.
- blake3 specification (seed derivation).
- M21 21.27: as `concordia-script-protocol` (Epic trace, bone and pause docs).
- M21 21.32: Epic's public "Programming Subsystems" page (`UGameInstanceSubsystem`, `UWorldSubsystem`, `GetSubsystem<T>()`) and `AGameStateBase` docs; Godot's "Singletons (Autoload)" page and `Engine.get_singleton` reference. No engine source.
- M21 21.35 (ADR-0450): Epic's public docs on `UGameplayStatics::OpenLevel` and travel URLs (`ParseOption`, `HasOption`, `GetIntOption`), `UGameInstance` and `UGameInstanceSubsystem` lifetime, Level Streaming (`LoadStreamLevel`, `UnloadStreamLevel`) and the `PreLoadMap`/`PostLoadMapWithWorld` delegates; Godot's `SceneTree` class reference. No engine source was read.
- M21 21.41 (ADR-0456): Epic's public docs (`UWorld::SpawnActor`, `SpawnActorDeferred`/`FinishSpawning`, `FSoftClassPath`, `UProceduralMeshComponent` `bUseComplexAsSimpleCollision`, Landscape collision, Slate input) and Godot's class reference (`PackedScene`, `ResourceLoader`, `Node.add_child`, `StaticBody3D`, `CollisionShape3D`, `ConcavePolygonShape3D`, `HeightMapShape3D`, `ConvexPolygonShape3D`, `MeshInstance3D`).
- M21 21.46: Clean room (ADR-0481): Epic's public docs on the Unreal Header Tool and reflection system (every reflected type gathered before references resolve) and the Navigation System's runtime generation (`Dynamic`, dirty areas, tile rebuilds, `UNavigationSystemV1::Build`); Godot's class reference (`NavigationRegion3D.bake_navigation_mesh`), behaviour only. No engine code read.
- M21 21.109 (ADR-0544): `Command::MoveChild` (`edits::move_child` renumbers the UI siblings' `UiNode.order`; `sibling_slot` counts negatives from the end and clamps), `Command::SetCursorMode` (the `CursorMode` resource) and `HostWorld.entities` (`Shared::live_entities`, one snapshot per terra id-set version). Test: `tests/scene_order.rs`. Epic's public docs (`EInputEvent::IE_Repeat`, `APlayerController::SetShowMouseCursor`, `SetInputMode` and `FInputModeUIOnly`, viewport mouse lock and capture, UMG `UPanelWidget::InsertChildAt`/`ShiftChild`, `IsValid`, `UWidget::SetToolTip`) and Godot's class reference (`InputEvent.is_echo`, `is_action_pressed` `allow_echo`, `Input.mouse_mode`, `Popup`, `AcceptDialog.dialog_close_on_escape`, `Window.exclusive`, `Node.move_child`, `is_instance_valid`, `Control._make_custom_tooltip`); no engine source was read.

- M21 21.111 (ADR-0546): Epic's public docs (`AActor::EndPlay`, `UWorld::CleanupWorld`); no engine source.
## Status
M2 phase 2.6b complete (2026-11-20); 2.6c added reload migration (ADR-0061); 2.6d added `emit_logs`, `enable_all` and `changed_types`.

M21 21.27: `ScriptModule::run_in` gives a run a `WorldQuery` (the default ignores it); script processors read `QueryServices` and `GamePause` and stage `Command::SetPaused` as a `GamePause` change at the end of the phase. Tests: `tests/queries.rs`.
- M21 21.45 (ADR-0480): a script's `Command::Despawn` also despawns what the entity owned (`edits::despawn_owned`, same phase); `despawn_tree` takes owned entities through `subtree`. References: Epic's public docs (`AActor::Destroy` and actor components, soft object references and cooking, `FGeometry` and widget hit testing, decal materials, `CreateDynamicMaterialInstance`, `SetTextureParameterValue`) and Godot's class reference (`Node.queue_free`, `PhysicsBody3D`, `ShaderMaterial`, `Shader`, `ResourceLoader`, `Control` anchors and offsets, `Decal`); no engine source was read.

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
