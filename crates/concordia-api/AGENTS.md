# concordia-api: agent guide

## Purpose
The one Engine API: typed `domain.verb` methods with generated schemas, JSON-RPC 2.0 over stdio and localhost WebSocket, sessions with default actors, transaction ownership, edit and play worlds, and agent-actionable errors. The MCP server and CLI are thin adapters over it.

## Public entry points
- `Engine` (`new`, `open_session`, `call`, `handle_jsonrpc`, `close_session`, `poll`, `spawn`, `scene_text`, `methods`, `world`, `play_state`) and `EngineConfig` (`modules`)
- `EngineHandle` (async `open_session`, `handle_jsonrpc`, `call`, `close_session`; `methods`)
- `EngineModule` and `PlaySetup` (ADR-0046): how other crates add types, methods, play systems and play-time state; `start_play_in(&mut engine, world)` sees the engine (registry, templates, seed, module states such as the asset database) when play starts (2.6d; `&mut` since 2.4.1, ADR-0074), and `Engine::registry_and_state_mut::<T>()` borrows the registry beside a module's state M21 21.8: `EngineModule::stop_play(&mut engine, world)` runs once as a play world is discarded (`sim.stop`, `restart_play`, a scene new/open/close), before it is dropped, e.g. to report leaks or free what the module holds for it elsewhere; `Engine::state_and_play_mut::<T>()` borrows a module state and the play world together.
- Text documents written by methods (M8 8.7b): `Engine::read_text(path, extension)` and `Engine::write_text(ctx, label, path, extension, text)` (one undoable `EditOp::Document` by the caller's actor, none when the text is unchanged); fracture recipes, garments and `graph.apply` use them. M12 12.8: `EngineModule::documents_changed(engine, changes)` runs after the command log changed documents (an edit, undo, redo or abort): from `write_text` at once, and after every call, poll and session close. Assets re-imports, scripts reload graphs. A document conflict is `TxnConflict` with `data.path`, `data.expected` and `data.found` (BLAKE3 hex). A refused abort or rollback leaves the transaction open and held by its session (a module's `commit_edits_as` has no session to hold it, an accepted gap).
- For modules' own edits (2.6d): `Engine::commit_edits_as(actor, label, ops)` (one transaction by a non-session actor, e.g. `script:<module>`; refused while a transaction is open), `Engine::undo_as(actor, txn)`, `Engine::registry_and_play_mut`, `Engine::template_catalog`, `Engine::compiled_templates` (every template that compiles, by name; M6 6.5b, shared by the scripts and plugins modules), `Engine::sim_seed`; error kind `ScriptFailed` (−32018)
- Module resources (M12 12.7, R6, ADR-0260 item 6): `EngineModule::resources` → `ModuleResource::new(uri, name, description, mime_type, reader)` (`reader: Fn(&Engine) -> Result<String, ApiError>`); `module_resources(modules)` lists them in module order; `Engine::new` refuses a URI outside `concordia://` (`RESOURCE_SCHEME`), without a path, name or MIME type, or served twice. `resource.read { uri }` → `{ uri, mime_type, text }` (audience `editor`, so it is no MCP tool; an unknown URI is `InvalidParams` at `/uri` with the nearest URI). `concordia-mcp` lists them after its fixed resources and reads them through `resource.read`.
- For replays (2.8, ADR-0072): `EngineModule::fingerprints` → `Fingerprint` (module, name, kind, hash: the code a module runs) and `Engine::fingerprints`; `Engine::restart_play(rate)` (a fresh paused play world at tick 0), `Engine::step_play(ticks)` (what `sim.step` runs, returning the hash), `Engine::scene_path`, `threads`, `sim_rate`, `project_file(path, extension)` (project-relative, no `..`); error kind `ReplayMismatch` (−32019)
- Debug layers (M2 2.5a, ADR-0077): `EngineModule::debug_layers` names a module's layers and `debug_geometry(engine, world, layer)` supplies world-space `DebugGeometry` (`DebugLine`, `DebugTriangle`, linear RGBA); `Engine::debug_layers` (sorted) and `Engine::debug_geometry(layer, world)`. Layer names are unique across modules (checked by `Engine::new`); the renderer draws them (`capture.screenshot` / `viewport.overlays` `debug`). `DebugGeometry::line` and `circle(centre, u, v, radius, segments, color)` build them (8.10c; audio, cloth and destruction use them).
- `methods()` → the core `MethodRegistry`; `Engine::methods()` is the full set. `MethodRegistry::build`, `params_schema`, `result_schema`, the `Method` trait
- The dynamic method tier (M6 6.2b, ADR-0143): `DynMethodInfo` (owned; `invoke: DynInvoke`), `MethodRegistry::register_dyn(owner, info)` / `remove_owner(owner)` (both `&self`, behind the shared `Arc`), `get_dyn`, `lookup` and `all` (`AnyMethod`: static or dynamic, name order), `all_names`, `generation`/`subscribe` (a watch counter adapters use for `tools/list_changed`). `get`, `iter` and `names` stay static-only.
- Opaque components (M6 6.5a, ADR-0142): `EngineConfig.known_plugins` and `Engine::scene_read_options()`; `scene.open` keeps a known plugin's unregistered components opaque, `entity.duplicate` copies them with remapped references, `component.set|patch|add|remove` on them return `NotPermitted` naming the plugin, and `component.get` returns `{opaque: true, plugin, ron}`. `PluginId` comes from `concordia-evolve-api`, its home (not `concordia-evolve`, which depends on `concordia-api` since M6 6.3).
- Plugins in the engine (M6 6.5b): `EngineModule::started(engine)` runs once after `Engine::new` built the engine (the plugins module loads enabled plugins there); `Engine::set_inactive_plugins`/`known_plugins` (a known plugin that is disabled or failed reads as opaque even when its types are registered); the `methods` event topic (`{generation, dynamic}`: every dynamic method's `schema.get` description, published after a call or poll that moved the dynamic tier); `RemoteEngine::connect` mirrors the host's dynamic tier from it (`transport/mirror.rs`; mirrored methods only describe, calls run on the host).
- `ApiError`, `ApiErrorKind`, `ErrorData`
- `transport::stdio::serve`, `transport::ws::{serve, WsConfig, WsServer}` (dropping the server closes its connections)
- `transport::connection::{ConnectionInfo, HostKind}`: `.concordia/headless.json` (ADR-0082)
- `transport::remote::RemoteEngine` and the `EngineLink` trait: one interface to an in-process `EngineHandle` or a live engine in another process
- Level travel (M21 21.35, ADR-0450, `src/level.rs`): `Engine::open_level(scene, options)` (now, between ticks; empty scene reloads; logged as an external input `TRAVEL_SOURCE` so replays travel again) and `Engine::level`; script requests in the play world's `Level` are made before the next tick by `Engine::step_one` on every stepping path. A travel reads the target first, runs every module's `stop_play` on the old world, starts the new one (`start_play_world`, shared with `ensure_play`) and calls `EngineModule::carry_level(engine, &mut LevelChange)` (`carry::<R>()`, `old_state`, `keep_state`, `schedule`); the core carries `SimClock` (dilation reset to 1), `SimRng` and `ExternalInputs`. Streaming loads and despawns a scene's entities. `sim` events carry `{level: {phase, scene, tick}}`. `methods::scene::{read_scene_file, scene_world}` are shared with `scene.open`.

## Invariants
- Every mutating method requires an actor (explicit `actor` or the session default) and changes the edit world only through `methods::edit` → `CommandLog`. A grep for direct world mutation finds only the play world's `SimRng`.
- Only the session holding an open transaction may mutate; others get `TxnConflict` with `holder`. Open transactions abort on session close and after `txn_timeout` (journal reasons `session_closed`, `timeout`).
- Dynamic methods never shadow: `register_dyn` refuses (`NotPermitted`, naming both owners) a name or MCP tool name that any static or dynamic method holds, and dispatch tries the static tier first. With no dynamic method, `schema.get`, suggestions and every listing are byte-identical to the static set.
- A client attached through `RemoteEngine` sees the host's plugin methods: its mirror subscribes to `methods` and replaces its dynamic tier only when the set changed, so `generation` moves (and MCP sends `tools/list_changed`) once per real change.
- Simulation runs only on the play world (ADR-0032). `component.set`, `component.patch`, `component.add` and `component.remove` (M21 21.6 cleanup) with `world: "play"` (2.4.3, ADR-0075) write the running play world: validated, never journaled or undoable, `NotPlaying` without one, logged at info (`concordia::api`, "play world changed", with actor, method, entity and component). The next tick sees them. Replay v0 doesn't record them.
- Every error kind has a code, a default message and a suggestion (ADR-0031); mapping lives in `src/map.rs`.
- Method docs (the marker type's doc comment) and param/result field docs are agent-facing: they become tool descriptions and schemas. Params and results are `#[derive(Reflect)]`; nothing is hand-written.
- Scene paths are project-relative `.scene.ron` paths without `..`. WebSocket binds to loopback only, requires the token, and rejects non-local Origins.
- All engine state lives on one thread; transports only forward messages.
- Modules run in order: core first, then `EngineConfig::modules`. Module and method names are unique (`Engine::new` fails otherwise). `start_play` runs once per new play world; its state is dropped with the play world (`sim.stop`, `scene.open`, `scene.new`). Non-`Clone` runtime objects (physics, GPU) live in play state or in systems, never in `World` resources.
- `sim.*` accept an attribution-only `actor`; `sim.step` logs `sim stepped` (actor, ticks, world_hash). Nothing in `sim.*` is journaled.

## How to test
`cargo nextest run -p concordia-api` (dispatch, errors, sessions, sim, transports, log, schema snapshots; the dynamic tier in `tests/dyn_methods.rs`).

## Common tasks
- **Add a method:** create a doc-commented marker struct, `Params` and `Result` types (`#[derive(Reflect)]`, doc comments on every field, `actor: Option<Actor>` if it mutates) in `src/methods/<domain>.rs`; implement `Method`; add it to that module's `methods()`; mutate only via `edit` or `CommandLog`; add tests; accept the `method_index_snapshot` change. MCP picks it up automatically.
- **Add a module:** implement `EngineModule` in your crate (types via `register_component`, methods via `MethodInfo::of`, play systems and state in `start_play`); read worlds with `Engine::world` and state with `Engine::play_state`; add it to the engine's `EngineConfig::modules`. Its methods become MCP tools automatically.
- **Add an error kind:** add it to `ApiErrorKind` and `ALL` with a code, name, message and suggestion; map the source error in `src/map.rs`; update `docs/guides/agents-engine-api.md`.

## Don'ts
- Don't write to stdout from this crate (stdio transports own it).
- Don't mutate `scene.world` outside `methods::edit` or `CommandLog`.
- Don't hand-write JSON Schemas for params or results.

## References
- JSON-RPC 2.0 specification; RFC 7396 (JSON Merge Patch); RFC 6901 (JSON Pointer); RFC 6455 (WebSocket).
- OWASP guidance on cross-site WebSocket hijacking (Origin checks, tokens).
- ADR-0046 (engine modules) and ADR-0143 (the dynamic method tier).
- M21 21.35 (ADR-0450): Epic's public docs on `UGameplayStatics::OpenLevel` and travel URLs (`ParseOption`, `HasOption`, `GetIntOption`), `UGameInstance` and `UGameInstanceSubsystem` lifetime, Level Streaming (`LoadStreamLevel`, `UnloadStreamLevel`) and the `PreLoadMap`/`PostLoadMapWithWorld` delegates; Godot's `SceneTree` class reference. No engine source was read.

## Status
M2 phase 2.5a: debug layers. M0 phase 0.6 complete. M1 phase 1.0: engine modules. M2 phase 2.6d: module hooks for scripts; 2.8: fingerprints and play helpers for replays; 2.4.1: `start_play_in` takes `&mut Engine`, `registry_and_state_mut`; 2.4.3: play-world writes through `component.set` / `component.patch` (ADR-0075); 2.4b.1: `terra.stats` reports `lod` (viewers, entities per level, due; ADR-0076). 2.7b.1: the UI draw list (`UiDrawList`, `UiQuad`, `UiPaint`, `UiMask`, `UiStop`, `UiTexture`, `UiFrame`, `UI_BOUNDS_LAYER`), the `EngineModule::ui_draw` hook and `Engine::ui_draw` (every module's list, in module order; ADR-0060). M2 phase 2.7b.3: `UiFrame::clip_from_world` (the drawing camera, for world-space UI). M3 phase 3.1c: `Engine::step_play_observed` (one play tick observed after each wave and phase flush; replay's `ab` mode). M6 6.2b: the dynamic method tier (`src/dyn_method.rs`). M6 6.5b: the `started` hook, inactive plugins, the `methods` topic and the remote mirror.
- M21 21.45 (ADR-0480): `entity.despawn` (recursive or not) also despawns what the entities own (`OwnedBy`) in the same undo step; `entity.duplicate` copies owned entities with their owner. References: Epic's public docs (`AActor::Destroy` and actor components, soft object references and cooking, `FGeometry` and widget hit testing, decal materials, `CreateDynamicMaterialInstance`, `SetTextureParameterValue`) and Godot's class reference (`Node.queue_free`, `PhysicsBody3D`, `ShaderMaterial`, `Shader`, `ResourceLoader`, `Control` anchors and offsets, `Decal`); no engine source was read.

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
