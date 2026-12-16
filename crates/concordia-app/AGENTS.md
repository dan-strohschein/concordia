# concordia-app: agent guide

## Purpose
The composition root: loads a project's `concordia.toml` and builds the engine modules it uses, so the CLI, MCP server and editor never repeat the list (ADR-0046). It also decides whether a process attaches to the project's live engine or hosts one (ADR-0082).

## Public entry points
- `Project::load(root)`, `Project::engine_config()` (modules plus `[sim]` rate and seed and `[journal]` sync: every process that builds an engine from a project starts here, 2.8), `Project::modules()`, `Project::input_map()`
- `Manifest` and its sections (`[project]`, `[scene]`, `[sim]`, `[journal]`, `[window]`, `[input]`, `[physics]`, `[assets]`, `[scripts]` with `[[scripts.module]]` `kind`/`path`/`source`; the scripts module is added last, 2.6d; `[replay]`, no keys yet, adds the replay module before scripts, 2.8; `[anim]`, no keys yet, adds the animation module after assets, 2.4.1; `[nav]` adds the navigation module after physics, 2.5a, and the crowd module (`concordia-terra-crowd`) after it, 2.5c.1; `plans_per_tick`, at least 1, default 32, 2.5b.1; `[audio]` (`voices` 1–256, `buses` a project-relative `.buses.ron`, `backend` `auto` / `offline` / `none`) adds the audio module after animation, 2.7a.2; `[rig]`, no keys yet, needs `[assets]` and `[anim]`: adds `concordia_rig::engine::RigModule` after animation, its `RigImporter` to `[assets]` and its edit-world pose source to `[render]`, M12 12.6b; `Project::with_rig_units` registers a project's own Rust units on it, R5, M12 12.15)
- `first_party_plugins()` (`FirstPartyPlugin { id, manifest, linked }`), `first_party()` (their pinned hashes as a `concordia_evolve::FirstParty`) and `enable_first_party(root, at)` (what `concordia new` runs, `FirstPartyError`), `link_first_party(NativeHost)` (the plugins module links them, with their in-process importers): the engine's first-party plugins, `concordia.obj` (M6 6.7a) and `concordia.sfx` (6.7b, its in-process `SfxProvider`). `model_importers()` keeps the built-in OBJ importer, which takes over when the plugin is off
- `SharedEngine::attach_or_host[_on]`, `SharedEngine::attach_live`, `HostedEngine`: one engine per project (ADR-0082)
- `model_importers()`: the glTF, FBX (2.3d) and OBJ (M15 15.2a) importers; `asset_importers()`: those plus the audio (`sound`, `cue`) and UI (`font`, `theme`) importers, the one list both `[assets]` and `concordia import` register (2.10b)
- `Player` (`new(draws)`, `event(&WindowEvent, &mut ApiCall)`): windowed play as Engine API calls. It sends `sim.play` and `viewport.present` (the game camera) on open, `input.inject` for input (cursor moves plus their `PointerRay` from `viewport.pointer_ray` over the logical window size), releases held keys and buttons on focus loss, and sends `sim.stop` on close (2.5b.2b, ADR-0078). Tested headless with synthetic events (`tests/player.rs`).
- `import_formats()` (M5 5.4, 5.11): the source formats beside the built-in interchange document, Godot (`GodotFormat`) and Unreal (`UnrealFormat`), with the glTF and FBX outline readers. With `[assets]`, `Project::modules` adds `ImportModule` (every format, full translation units through `concordia_translate::unit::TranslateUnits`) and `TranslateModule` (M5 5.1, 5.7).
- `AppError`
- `[scripts] fuel_per_run` / `fuel_per_row` (M21 21.35; defaults 10,000,000 / 50,000, at least 1, checked when the project loads by `ScriptsSection::fuel`) set the WASM and graph fuel budget. `[scripts] memory_mib` (1..=4096, default 64; `ScriptsSection::memory_cap`) sets the largest linear memory a WASM module may grow to.
- M21 21.41 (ADR-0456): `Project::play_input_map`: the project's map plus the engine's `ui_*` actions it lacks when `[ui]` is on; `[ui]` alone starts the input module.

## Invariants
- Unknown manifest keys are errors; a missing `concordia.toml` means all defaults.
- `[plugins]` adds `concordia-evolve`'s `PluginsModule` after every other module (M6 6.5b), with 6.3's `NativeHost` (library copies in `.concordia/plugins/native`) and `concordia-script-wasm`'s `WasmPluginHost` (precompiled into `.concordia/ddc`); without `[plugins]` there is no plugins module.
- Paths in the manifest are project-relative and may not escape the project.
- One engine per project: attach-or-host runs under `.concordia/engine.lock`; a stale `headless.json` (dead pid, refused token) is replaced; a live engine of another version is never attached; a host removes its file on drop only if the file still names it.
- A module is included only if the manifest configures it (input needs `[input] map`; physics, assets and render need their sections), so M0 projects keep the M0 tool set.
- Importers of a module that is off (`[vfx]`, `[anim]`) are gated, not missing: `AssetsModule::with_gated_importers` makes their files fail with `AssetError::ModuleOff`, naming the section to add (M5 5.6).
- `[render] closure_budget` (1..=8) is checked when the project loads and can only lower the platform's closure budget (ADR-0068); `Project::closure_budget` passes it to `RenderModule::with_closure_budget`.
- `[render] backend = "auto" | "metal" | "vulkan"` (M4 4.1v(b), ADR-0088): the render and pathtrace modules' device, through `concordia-rhi-select`; `CONCORDIA_BACKEND` beats it, and `auto` is Metal on macOS, Vulkan elsewhere (`Project::backend_choice`, `render_backend`, `render_backend_with`; a bad env value is `AppError::Backend`).
- `[render] perf_mode = true` (default false) times every frame's passes through `RenderModule::with_perf_mode` (M4 4.1a, ADR-0089); `concordia perf run` sets it in memory.
- `[render] meshlets` (default true; M4 4.3a) and `[render] culling` (default true; M4 4.4) reach the renderer through `RenderModule::with_meshlets` / `with_culling`: the meshlet path, and its GPU culling (`false` draws every candidate meshlet).
- M21 21.46: `[nav] rebuild_tiles_per_tick` (at least 1, default 4) goes to `NavModule::with_rebuild_tiles_per_tick`.

## How to test
`cargo nextest run -p concordia-app`

## Common tasks
- **Start an engine in a new process kind:** use `SharedEngine::attach_or_host` with a `HostKind`, never `Engine::new` plus `ws::serve` directly.
- **Add a module:** read its settings from a new manifest section, append it in `Project::modules`, and add a test in `tests/project.rs`.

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
M1 phase 1.1; M3 phase 3.5b (shared engine); M2 phase 2.6d (`[scripts]`); M2 phase 2.8 (`[replay]`, `engine_config`); M2 phase 2.4.1 (`[anim]`); M2 phase 2.5a (`[nav]`); M2 phase 2.5c.1 (`[nav]` adds the crowd); M2 phase 2.5b.1 (`[nav] plans_per_tick`; `tests/nav_guest.rs`, a WASM guest that sets a `NavAgent` target and hears `AnimEvent` and `NavArrived`); M2 phase 2.7a.2 (`[audio]`; `Playback` and `engine_config_for` / `modules_for`: `concordia run` asks for `Windowed`, so `auto` opens the default device there and mixes offline everywhere else; `audio_settings` reads and validates the bus layout; every project registers the `sound` and `cue` importers; `tests/audio.rs`: clip-event cues on the fixture character, a WASM guest raising `PlayCue`, bus files and the backend choice). M2 phase 2.7b.1 (`[ui]` adds `concordia_ui::UiModule`; every project registers the `font` and `theme` importers; the player passes the window's scale factor to `viewport.present` so the UI draws at display density; `tests/ui.rs`: an imported font and theme reach `ui.inspect`). M2 phase 2.7b.2 (the player sends the window's logical size as `Viewport` input on open, resize and scale change, and asks `ui.hit_test` for the cursor on each pointer move, until a project without `[ui]` answers "no such method"; `tests/ui_click.rs`: a click on a HUD button never moves the hero, one elsewhere does; `tests/ui_replay.rs`: a session with clicks, a drag, the wheel, Tab and a resize replays exactly, at 1 and 8 threads). M2 phase 2.7b.3 (`Clipboard` and `OsClipboard` (arboard, opened lazily, warned about once when missing); `Player::with_clipboard`; a paste injects the OS clipboard's text as typed text, cut to 4096 bytes; after input the player reads `ui.clipboard` and writes each new generation to the OS; `tests/ui_replay.rs` gains typing). M2 phase 2.10b (`asset_importers()`, so `concordia import` imports sounds, cues, fonts and themes too). M3 phase 3.0c (with `[render]`, `[ui]`'s module gets the renderer's `world_ui_lens`, so world-space UI takes input; `tests/ui_world.rs`: a click at a world button's projected centre presses it, the queries see it, equal hashes at 1 and 8 threads; `tests/ui.rs`: a font only a template names loads for the simulation). M3 phase 3.1c (`[replay]`'s module gets an engine factory that builds another project's engine from its own manifest, for `replay.run`'s `ab` mode; `tests/replay_ab.rs`). M3 phase 3.7a (`[gen]` adds `concordia_gen::GenModule`; the manifest field is `generators`, as `gen` is reserved in Rust 2024). M8 phase 8.1c (`[fracture]` adds `concordia_fracture::FractureModule`). M8 phase 8.3 (`[destruction] breaks_per_tick` adds `concordia_destruction::DestructionModule`). M12 12.6b (`[rig]`; `tests/rig.rs`: a script drives a control by name, replays of Simulation rigs verify and refuse a changed rig by fingerprint, Presentation rigs leave checkpoints alone, an edit-world drag shows the solved pose). M5 5.1, 5.4, 5.7, 5.11: `import_formats`, the import and translate modules; 5.6: gated importers. M21 21.42 (ADR-0457): `[import.<format>]` tables (`Manifest::import`) go to the import module (`ImportModule::with_settings`), which hands each format its own (`[import.godot] always_import`).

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
