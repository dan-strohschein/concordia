# concordia-runtime: agent guide

## Purpose
The play-time composition (M19 19.1a, ADR-0400 D1): loads a project's `concordia.toml` and builds the engine modules a game plays with, and turns a window's events into Engine API calls. It links no editor or agent crate; `concordia-app` builds on it and adds the tools through `ProjectTools`.

## Public entry points
- Feature `render` (default, ADR-0463): the renderer, windows and the sound device. What the renderer adds to other modules goes in `graphics.rs`, with a stand-in in `no_graphics.rs`; check both with `cargo clippy -p concordia-runtime --no-default-features`. `Playback::Server` mixes no sound.
- `Project::load(root)`, `Project::engine_config()` (modules plus `[sim]` rate and seed and `[journal]` sync: every process that builds an engine from a project starts here, 2.8), `Project::modules()`, `Project::input_map()`
- `Manifest` and its sections (`[project]`, `[scene]`, `[sim]`, `[journal]`, `[window]`, `[input]`, `[physics]`, `[assets]`, `[scripts]` with `[[scripts.module]]` `kind`/`path`/`source`; the scripts module is added last, 2.6d; `[package]` (`PackageSection`: `version`, `icon`, `identifier`, read by the packager and left out of the packaged game; M19 19.9); `[replay]`, no keys yet, adds the replay module before scripts, 2.8; `[anim]`, no keys yet, adds the animation module after assets, 2.4.1; `[nav]` adds the navigation module after physics, 2.5a, and the crowd module (`concordia-terra-crowd`) after it, 2.5c.1; `plans_per_tick`, at least 1, default 32, 2.5b.1; `[audio]` (`voices` 1–256, `buses` a project-relative `.buses.ron`, `backend` `auto` / `offline` / `none`) adds the audio module after animation, 2.7a.2; `[rig]`, no keys yet, needs `[assets]` and `[anim]`: adds `concordia_rig::engine::RigModule` after animation, its `RigImporter` to `[assets]` and its edit-world pose source to `[render]`, M12 12.6b; `Project::with_rig_units` registers a project's own Rust units on it, R5, M12 12.15)
- `Player` (`new(draws)` with no OS clipboard (`NoClipboard`), `with_clipboard(draws, Box<dyn Clipboard>)`, `event(&WindowEvent, &mut ApiCall)`): windowed play as Engine API calls. It sends `sim.play` and `viewport.present` (the game camera) on open, `input.inject` for input (cursor moves plus their `PointerRay` from `viewport.pointer_ray` over the logical window size), releases held keys and buttons on focus loss, and sends `sim.stop` on close (2.5b.2b, ADR-0078). Tested headless with synthetic events (`tests/player.rs`).
- `AppError`, `FirstPartyError`
- `[scripts] fuel_per_run` / `fuel_per_row` (M21 21.35; defaults 10,000,000 / 50,000, at least 1, checked when the project loads by `ScriptsSection::fuel`) set the WASM and graph fuel budget. `[scripts] memory_mib` (1..=4096, default 64; `ScriptsSection::memory_cap`) sets the largest linear memory a WASM module may grow to.
- M21 21.41 (ADR-0456): `Project::play_input_map`: the project's map plus the engine's `ui_*` actions it lacks when `[ui]` is on; `[ui]` alone starts the input module.
- `ProjectWith<T: ProjectTools>` (M19 19.1a): `Project` is `ProjectWith<PlayTools>`, the play-time set alone; `concordia-app`'s `Project` is `ProjectWith<AppTools>`. `ProjectTools` hooks (each defaults to nothing): `importers()` (before the play-time ones), `extend_assets` (file watching, the import-time Slang check), `extend(project, Stage, &mut modules)` at `Stage::Assets` (after `[assets]`), `Stage::Render { device, text }` (after the renderer and `AppliedSettingsModule`) and `Stage::Tools` (before `[fracture]`), `link_plugins(NativeHost)` and `first_party()`.
- **The game loop** (M19 19.1b, moved from `concordia run`): `run_game(EngineConfig, GameLoop)` starts an engine, opens `GameLoop::scene`, runs `GameLoop::on_start` (what it returns lives until the window closes: the player's dev Engine API) and runs the window on the calling (main) thread until it closes, then stops the engine (30 s at most). `GameLoop::play(name, window, scene)`; `LoopMode::{Play, Edit, Bench(LatencyBench)}` (`LatencyBench::new(out, frames, hz)` checks 1..=1000 Hz and at least one frame); `exit_after`; `clipboard: ClipboardFactory` (`NoClipboard` by default; `concordia run` passes the OS one). `PlayError::{Api, Failed}`. File watching is the caller's (`with_file_watching` on its project); the attach lock is `SharedEngine`'s and no window takes it.
- `run_windowless(EngineConfig, scene, stop)` (M22 22.3e): plays a project in real time without a window until `stop` resolves (a development server, a client nobody looks at).
- `ProjectWith::with_state_dir(dir)` (engine state, scene journals through `EngineConfig::journal_dir` and native module copies, under `dir` instead of `<root>/.concordia`), `with_user_folder(UserFolder)` (the folder `[saves]` uses, whatever its `location`), `user_folder_in(saves, &PlatformEnv)` (M19 19.1b; the player sets all three).
- The shader compiler (M19 19.2): `ProjectWith::shader_compiler()` is the one compiler the renderer, cloth, `vfx` and the app's tools share: the injected one (`with_shader_compiler`, a packaged game's `PrecompiledCompiler`), else `ProjectTools::shader_compiler` (none in `PlayTools`; `concordia-app`'s is `slangc` behind the project DDC), asked for once. Without one the renderer gets an `UnavailableCompiler`. `shader_roots(ddc)` and `shader_requests(target, ddc, budget, (materials, effects))` are the cook's one inventory: the renderer's (`concordia_render::inventory`) plus cloth's 4 kernels.
- `play_importers()`: the audio and UI importers every `[assets]` registers (a build's tools add the model importers before them).
- `ReportsModule` (with `[saves]`, M21 21.58) and `AppliedSettingsModule` (with `[render]`, M21 21.33; it follows the play world's `AppliedSettings` after each advance and, since M19 19.6, at each poll, so `settings.set` applies while paused).
- `ProjectTools::extend_scripts` and `extend_wasm_plugins` (M19 19.5): how the player hands over a packaged game's code. `ProjectWith::scripts()` is the resolved `[scripts]`; `reached_with` is re-exported from the renderer.

## Invariants
- **Links no editor or agent crate** (ADR-0400 D1): no importer or import format, `concordia-translate`, `concordia-studio`, `concordia-gen` (only `concordia-gen-api`), the path tracer, the OS clipboard, `concordia-mcp` or `concordia-app`, anywhere in its dependency tree (`repo_hygiene::runtime_links_no_editor_or_agent_crates`). File watching is a tool too: `watch_files` is honoured only by tools that watch, and the watcher is `concordia-watch` (19.1b), so neither the runtime nor `concordia-platform` links `notify` (it is on the hygiene test's deny list).
- The tools' modules keep their places in the module list: with no tools the list is the full one with them left out (`app_adds_the_tools_to_the_runtime_play_set_in_order`).
- Unknown manifest keys are errors; a missing `concordia.toml` means all defaults.
- `[plugins]` adds `concordia-evolve`'s `PluginsModule` after every other module (M6 6.5b), with 6.3's `NativeHost` (library copies in `.concordia/plugins/native`) and `concordia-script-wasm`'s `WasmPluginHost` (precompiled into `.concordia/ddc`); without `[plugins]` there is no plugins module.
- Paths in the manifest are project-relative and may not escape the project.
- A module is included only if the manifest configures it (input needs `[input] map`; physics, assets and render need their sections), so M0 projects keep the M0 tool set.
- Importers of a module that is off (`[vfx]`, `[anim]`) are gated, not missing: `AssetsModule::with_gated_importers` makes their files fail with `AssetError::ModuleOff`, naming the section to add (M5 5.6).
- `[render] closure_budget` (1..=8) is checked when the project loads and can only lower the platform's closure budget (ADR-0068); `Project::closure_budget` passes it to `RenderModule::with_closure_budget`.
- `[render] backend = "auto" | "metal" | "vulkan"` (M4 4.1v(b), ADR-0088): the render and pathtrace modules' device, through `concordia-rhi-select`; `CONCORDIA_BACKEND` beats it, and `auto` is Metal on macOS, Vulkan elsewhere (`Project::backend_choice`, `render_backend`, `render_backend_with`; a bad env value is `AppError::Backend`).
- `[render] perf_mode = true` (default false) times every frame's passes through `RenderModule::with_perf_mode` (M4 4.1a, ADR-0089); `concordia perf run` sets it in memory.
- `[render] meshlets` (default true; M4 4.3a) and `[render] culling` (default true; M4 4.4) reach the renderer through `RenderModule::with_meshlets` / `with_culling`: the meshlet path, and its GPU culling (`false` draws every candidate meshlet).
- M21 21.46: `[nav] rebuild_tiles_per_tick` (at least 1, default 4) goes to `NavModule::with_rebuild_tiles_per_tick`.

## How to test
`cargo nextest run -p concordia-runtime` (the play set); the module lists with every tool, the player and the manifest are tested through `concordia-app` (`cargo nextest run -p concordia-app`); the dependency rule is `cargo nextest run -p concordia-tests -E 'test(runtime_links_no_editor_or_agent_crates)'`.

## Common tasks
- **Add a play-time module:** read its settings from a new manifest section, append it in `ProjectWith::modules_for`, and add a test in `concordia-app`'s `tests/project.rs`.
- **Add an editor or agent tool:** add it in `concordia-app`'s `AppTools` at the right `Stage`, never here.

## Don'ts
- Don't depend on an editor or agent crate (the hygiene test lists them); add a `ProjectTools` hook instead.
- Don't build module lists anywhere else.

## References
- TOML 1.0 specification.
- Applied settings (21.33, ADR-0448): Epic's public `UGameUserSettings` docs (`ApplySettings`, `SetFrameRateLimit`, `SetResolutionScaleNormalized`). No engine source read.
- M21 21.35 (ADR-0450): Epic's public docs on `UGameplayStatics::OpenLevel` and travel URLs (`ParseOption`, `HasOption`, `GetIntOption`), `UGameInstance` and `UGameInstanceSubsystem` lifetime, Level Streaming (`LoadStreamLevel`, `UnloadStreamLevel`) and the `PreLoadMap`/`PostLoadMapWithWorld` delegates; Godot's `SceneTree` class reference. No engine source was read.
- M21 21.41 (ADR-0456): Epic's public docs (`UWorld::SpawnActor`, `SpawnActorDeferred`/`FinishSpawning`, `FSoftClassPath`, `UProceduralMeshComponent` `bUseComplexAsSimpleCollision`, Landscape collision, Slate input) and Godot's class reference (`PackedScene`, `ResourceLoader`, `Node.add_child`, `StaticBody3D`, `CollisionShape3D`, `ConcavePolygonShape3D`, `HeightMapShape3D`, `ConvexPolygonShape3D`, `MeshInstance3D`).
- M21 21.46: Clean room (ADR-0481): Epic's public docs on the Unreal Header Tool and reflection system (every reflected type gathered before references resolve) and the Navigation System's runtime generation (`Dynamic`, dirty areas, tile rebuilds, `UNavigationSystemV1::Build`); Godot's class reference (`NavigationRegion3D.bake_navigation_mesh`), behaviour only. No engine code read.
- M21 21.58 (ADR-0493): `ReportsModule` (with `[saves]`) inserts `MachineGpu` from the render thread's device at play start and renders queued `PendingCaptures` into the user folder's reports after each advance (Unreal's `FScreenshotRequest::RequestScreenshot`, `GetPrimaryGPUBrand`).

## Status
M19 19.1b: the windowed game loop (`game_loop.rs`, from `concordia-cli`'s `run.rs`), `PlayError`, `with_state_dir`, `with_user_folder`, `user_folder_in`. M19 19.1a: split from `concordia-app` (the manifest, `Project`, `engine_config`, the play-time modules, `Player`, `ReportsModule`, `AppliedSettingsModule`, `AppError`). Earlier history is in `concordia-app/AGENTS.md`'s Status.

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
