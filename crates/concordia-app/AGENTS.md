# concordia-app: agent guide

## Purpose
The composition root: `concordia-runtime`'s play-time modules plus the editor and agent tools (M19 19.1a), the engine modules a project uses, so the CLI, MCP server and editor never repeat the list (ADR-0046). It also decides whether a process attaches to the project's live engine or hosts one (ADR-0082).

## Public entry points
- Everything in `concordia-runtime` (the manifest, `Project` loading and `engine_config`, the play-time modules, `Player`, `AppError`), re-exported at its old paths; `Project` here is `concordia_runtime::ProjectWith<AppTools>`.
- `AppTools` (M19 19.1a): the tools this crate adds through `concordia_runtime::ProjectTools`: the model importers (before the play-time ones), file watching (`watch_files`) and the import-time Slang check on `[assets]`; `ImportModule` (every format, full translation units through `concordia_translate::unit::TranslateUnits`, `[import.<format>]` settings) and `TranslateModule` after `[assets]`; the path tracer after the renderer; `StudioModule` (`[studio]`) and `GenModule` (`[gen]`) after the render modules; the first-party plugins linked into `[plugins]`.
- `OsClipboard` (arboard, opened lazily, warned about once when missing): `concordia run` passes it to `Player::with_clipboard`.
- `first_party_plugins()` (`FirstPartyPlugin { id, manifest, linked }`), `first_party()` (their pinned hashes as a `concordia_evolve::FirstParty`) and `enable_first_party(root, at)` (what `concordia new` runs, `FirstPartyError`), `link_first_party(NativeHost)` (the plugins module links them, with their in-process importers): the engine's first-party plugins, `concordia.obj` (M6 6.7a) and `concordia.sfx` (6.7b, its in-process `SfxProvider`). `model_importers()` keeps the built-in OBJ importer, which takes over when the plugin is off
- `SharedEngine::attach_or_host[_on]`, `SharedEngine::attach_live`, `HostedEngine`: one engine per project (ADR-0082)
- `model_importers()`: the glTF, FBX (2.3d) and OBJ (M15 15.2a) importers; `asset_importers()`: those plus the audio (`sound`, `cue`) and UI (`font`, `theme`) importers, the one list both `[assets]` and `concordia import` register (2.10b)
- `packager(root)` (M19 19.9): `concordia_package::Packager` opening the project's assets with every importer; with `[assets]`, `Project::modules` adds its `PackageModule` after `TranslateModule`.
- `import_formats()` (M5 5.4, 5.11): the source formats beside the built-in interchange document, Godot (`GodotFormat`) and Unreal (`UnrealFormat`), with the glTF and FBX outline readers. With `[assets]`, `Project::modules` adds `ImportModule` (every format, full translation units through `concordia_translate::unit::TranslateUnits`) and `TranslateModule` (M5 5.1, 5.7).

## Invariants
- Every tool joins at a `concordia_runtime::Stage`, so the module order is the one before the split (M19 19.1a).
- One engine per project: attach-or-host runs under `.concordia/engine.lock`; a stale `headless.json` (dead pid, refused token) is replaced; a live engine of another version is never attached; a host removes its file on drop only if the file still names it.
- The play-time invariants (manifest keys, paths, module gating, `[render]` settings) are `concordia-runtime`'s.

## How to test
`cargo nextest run -p concordia-app`

## Common tasks
- **Start an engine in a new process kind:** use `SharedEngine::attach_or_host` with a `HostKind`, never `Engine::new` plus `ws::serve` directly.
- **Add a play-time module:** in `concordia-runtime` (`ProjectWith::modules_for`), tested in `tests/project.rs`.
- **Add a tool module:** in `AppTools::extend` at its `Stage`.

## Don'ts
- Don't build module lists anywhere else.

## References
- TOML 1.0 specification.
- Applied settings (21.33, ADR-0448): Epic's public `UGameUserSettings` docs (`ApplySettings`, `SetFrameRateLimit`, `SetResolutionScaleNormalized`). No engine source read.
- M21 21.35 (ADR-0450): Epic's public docs on `UGameplayStatics::OpenLevel` and travel URLs (`ParseOption`, `HasOption`, `GetIntOption`), `UGameInstance` and `UGameInstanceSubsystem` lifetime, Level Streaming (`LoadStreamLevel`, `UnloadStreamLevel`) and the `PreLoadMap`/`PostLoadMapWithWorld` delegates; Godot's `SceneTree` class reference. No engine source was read.
- M21 21.41 (ADR-0456): Epic's public docs (`UWorld::SpawnActor`, `SpawnActorDeferred`/`FinishSpawning`, `FSoftClassPath`, `UProceduralMeshComponent` `bUseComplexAsSimpleCollision`, Landscape collision, Slate input) and Godot's class reference (`PackedScene`, `ResourceLoader`, `Node.add_child`, `StaticBody3D`, `CollisionShape3D`, `ConcavePolygonShape3D`, `HeightMapShape3D`, `ConvexPolygonShape3D`, `MeshInstance3D`).
- M21 21.46: Clean room (ADR-0481): Epic's public docs on the Unreal Header Tool and reflection system (every reflected type gathered before references resolve) and the Navigation System's runtime generation (`Dynamic`, dirty areas, tile rebuilds, `UNavigationSystemV1::Build`); Godot's class reference (`NavigationRegion3D.bake_navigation_mesh`), behaviour only. No engine code read.
- M21 21.58 (ADR-0493): `ReportsModule` (with `[saves]`) inserts `MachineGpu` from the render thread's device at play start and renders queued `PendingCaptures` into the user folder's reports after each advance (Unreal's `FScreenshotRequest::RequestScreenshot`, `GetPrimaryGPUBrand`).

## Status
M19 19.1a: the play-time parts moved to `concordia-runtime`; this crate re-exports them and adds the tools (`AppTools`). M1 phase 1.1; M3 phase 3.5b (shared engine); M2 phase 2.6d (`[scripts]`); M2 phase 2.8 (`[replay]`, `engine_config`); M2 phase 2.4.1 (`[anim]`); M2 phase 2.5a (`[nav]`); M2 phase 2.5c.1 (`[nav]` adds the crowd); M2 phase 2.5b.1 (`[nav] plans_per_tick`; `tests/nav_guest.rs`, a WASM guest that sets a `NavAgent` target and hears `AnimEvent` and `NavArrived`); M2 phase 2.7a.2 (`[audio]`; `Playback` and `engine_config_for` / `modules_for`: `concordia run` asks for `Windowed`, so `auto` opens the default device there and mixes offline everywhere else; `audio_settings` reads and validates the bus layout; every project registers the `sound` and `cue` importers; `tests/audio.rs`: clip-event cues on the fixture character, a WASM guest raising `PlayCue`, bus files and the backend choice). M2 phase 2.7b.1 (`[ui]` adds `concordia_ui::UiModule`; every project registers the `font` and `theme` importers; the player passes the window's scale factor to `viewport.present` so the UI draws at display density; `tests/ui.rs`: an imported font and theme reach `ui.inspect`). M2 phase 2.7b.2 (the player sends the window's logical size as `Viewport` input on open, resize and scale change, and asks `ui.hit_test` for the cursor on each pointer move, until a project without `[ui]` answers "no such method"; `tests/ui_click.rs`: a click on a HUD button never moves the hero, one elsewhere does; `tests/ui_replay.rs`: a session with clicks, a drag, the wheel, Tab and a resize replays exactly, at 1 and 8 threads). M2 phase 2.7b.3 (`Clipboard` and `OsClipboard` (arboard, opened lazily, warned about once when missing); `Player::with_clipboard`; a paste injects the OS clipboard's text as typed text, cut to 4096 bytes; after input the player reads `ui.clipboard` and writes each new generation to the OS; `tests/ui_replay.rs` gains typing). M2 phase 2.10b (`asset_importers()`, so `concordia import` imports sounds, cues, fonts and themes too). M3 phase 3.0c (with `[render]`, `[ui]`'s module gets the renderer's `world_ui_lens`, so world-space UI takes input; `tests/ui_world.rs`: a click at a world button's projected centre presses it, the queries see it, equal hashes at 1 and 8 threads; `tests/ui.rs`: a font only a template names loads for the simulation). M3 phase 3.1c (`[replay]`'s module gets an engine factory that builds another project's engine from its own manifest, for `replay.run`'s `ab` mode; `tests/replay_ab.rs`). M3 phase 3.7a (`[gen]` adds `concordia_gen::GenModule`; the manifest field is `generators`, as `gen` is reserved in Rust 2024). M8 phase 8.1c (`[fracture]` adds `concordia_fracture::FractureModule`). M8 phase 8.3 (`[destruction] breaks_per_tick` adds `concordia_destruction::DestructionModule`). M12 12.6b (`[rig]`; `tests/rig.rs`: a script drives a control by name, replays of Simulation rigs verify and refuse a changed rig by fingerprint, Presentation rigs leave checkpoints alone, an edit-world drag shows the solved pose). M5 5.1, 5.4, 5.7, 5.11: `import_formats`, the import and translate modules; 5.6: gated importers. M21 21.42 (ADR-0457): `[import.<format>]` tables (`Manifest::import`) go to the import module (`ImportModule::with_settings`), which hands each format its own (`[import.godot] always_import`).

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
