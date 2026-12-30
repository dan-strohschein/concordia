# M19: Ship it (export a game as a standalone build)
Status: **Done 2026-12-29** (19.7, Windows, waits until after M17). **19.0 built 2026-12-26** (the shader survey, `docs/m19-shader-survey.md`, and ADR-0400's amendment), approved by the author 2026-12-26 with D16–D18; ADR-0400 Accepted; **19.1–19.6, 19.8 and 19.9 built and merged by 2026-12-27; the gate passes on Linux and the package workflow on macOS and Linux (2026-12-28). The by-hand macOS check (D11) and 60 fps on the author's Mac (D22) passed 2026-12-29.** 19.7 (Windows) waits until after M17 (D19) · added by the author's decision, 2026-12-06; D1–D13 settled 2026-12-11; D14–D18 2026-12-26 · Depends on: M2 (scripting, replay, audio, in-game UI), M4 (the renderer, Vulkan), M6 (plugins), M8, M11 and M16 (their shader variants), **M21 (M19 runs after it finishes)**, M18 18.30 (the File → Export… entry) · Detail level: **Outline, re-tightened against `main` at M21 21.134 on 2026-12-26 (19.0)** · Estimated effort: ~10 weeks (range 8–14), author plus agents

> Added on 2026-12-06 by the author's decision, after noticing the engine can make a game but not export one. Tightened on 2026-12-11 against `main` at M21 21.18, and again on 2026-12-26 (19.0) against `main` at M21 21.134 (1f44cf9f). M14 stays the last milestone. It takes over `plans/later-backlog.md` §11's "Cooking and packaging" item.
>
> **Not test-first.** M19 follows the author's development path of 2026-12-11 (below): code is built in parallel by subagents, then the new tests are written and run suite by suite.

## Goal & context
Today a Concordia game runs only on a machine that has the repository.
- **Shaders:** `concordia run` compiles them with `slangc` while the game runs. Five places call `SlangToolchain::locate` on their own (`SLANG_DIR`, else the repository's `target/toolchain/slang`):

  | Place | What it builds | In the player? |
  |---|---|---|
  | `concordia-render/src/module.rs` `make_renderer` | The renderer's compiler (`Renderer::new` already takes a `Box<dyn ShaderCompiler>`) | Yes |
  | `concordia-render/src/sparx/mod.rs` `vfx_compiler` (from `concordia-app/src/project.rs`) | `vfx.validate` and effect reloads (optional: the module runs without it) | No: the renderer compiles the kernels it draws |
  | `concordia-cloth/src/play.rs` | GPU cloth; a failed compile falls back to the CPU quietly | Yes |
  | `concordia-render/src/slang_material.rs` | The import-time check of Slang materials (21.14a) | No: import only |
  | `concordia-pathtrace/src/module.rs` | The GPU path tracer | No: a tool (D1) |
- **Paths baked in at build time:** `concordia_shaders::builtin_dir`, the toolchain fallback, and each shader crate's `shader_dir` (`concordia-render`'s `pipelines::shader_dir`, `concordia-material`, `concordia-material-graph`, `concordia-bvh`, `concordia-cloth`, `concordia-pathtrace`) are `CARGO_MANIFEST_DIR` paths into the repository. Sparx's built-in modules are embedded (`include_str!`).
- **Shader cache keys read sources:** `concordia_shaders::cache_key` hashes the request's dependency files from disk, so a player without sources can't compute it (see the survey).
- **Assets:** they're read through `AssetDb`, which re-imports from the source file when a DDC entry is missing (`AssetDb::load_artifact`).
- **Native gameplay modules** load as dynamic libraries.
- **`concordia-app`**, the composition root every process starts from, depends on every importer, `concordia-translate`, `concordia-studio`, `concordia-gen`, the path tracer and the clipboard.
- **`concordia run`** turns on file watching (`Project::with_file_watching`). The one-engine-per-project attach lock (ADR-0082, `.concordia/engine.lock`) is taken by `SharedEngine` hosts (`concordia headless`, MCP, Studio), not by `run`.
- **There was nowhere to keep player data:** no per-user folder and no save code (M21 21.26 has since added both: `concordia-save`).

M19 makes a game you can hand to a player: one command turns a project into a standalone build that plays from a double-click on a machine with no Rust, Node, `slangc` or engine source.
- **The build:** a lean **player** binary plus a **cooked pack** of the game's data.
- **The wrapper:** a macOS app, a Linux folder or a Windows folder (ADR-0400).

It stays agent-first: packaging is an Engine API method and MCP tool, with a report an agent can read, and a Studio skill.

**Already in place, to reuse:**
- the `ShaderCompiler` trait, `CachedCompiler` and `ShaderCache` (`concordia-shaders`)
- the `AssetSource` trait (`concordia-assets/src/source.rs`)
- the static link path in `concordia-script-native` (`ModuleSource::Linked`)
- WASM components precompiled into the DDC (`concordia-script-wasm`)
- `concordia_app::Player` (windowed input as Engine API calls)
- the M5 licence report (`import.licenses`)
- the "Export…" entry M18 18.30 added to the File menu (`editor/ui/src/shell/useFileMenu.tsx`)
- `concordia-save` (21.26, ADR-0445) and `AppliedSettingsModule` (21.33, ADR-0448)
- the project DDC's `material-shaders` (generated shader-graph modules) and `sparx-kernels` (generated emitter kernels), both content-addressed
- the `*_compile_for_metal_and_vulkan` tests and the `shaders.yml` workflow (21.129, 21.132), which compile variants for both targets on every shader PR

## The author's decisions (2026-12-11)
| # | Question | Decision |
|---|---|---|
| D1 | How to keep editor tools out of the player | A new **`concordia-runtime`** crate holds the play-time module set; `concordia-app` builds on it and adds the tools |
| D2 | Native scripts | **Linked statically into each game's player.** Packaging needs Rust; players don't |
| D3 | A missing shader variant at run time | **A loud error that names it.** No `slangc` ships; packaging discovers every variant |
| D4 | Platforms | **macOS (Apple silicon), Linux x86_64 and Windows x86_64** |
| D5 | The GPU API on Windows | **Vulkan**, through the existing backend. D3D12 stays in the backlog |
| D6 | Windows testing | **CI only** (a GitHub Windows runner with software Vulkan) until the engine reaches Unreal parity; no real-GPU run in M19 |
| D7 | Pack layout | **A chunked format from day one:** a base pack plus optional packs listed in `package.ron`. M19 writes one pack by default |
| D8 | The Engine API in a shipped game | **Off in release builds.** `concordia package --dev` turns it on for localhost only, so agents and tests can drive the real build |
| D9 | Saves | **Per-user folders plus a small save API** (`save.write/read/list/delete`, RON or bytes) and settings that persist. Mostly built by M21 21.26 (`concordia-save`, ADR-0445) and 21.33; M19 adds the Engine API methods and the player's `location = "user"` |
| D10 | Order | **After M21 finishes.** M21 compiles shaders on the dev machine until then, and M19's inventory covers M21's features |
| D11 | The by-hand gate | **A fresh macOS user account** with no Rust, repository or environment variables |
| D12 | Building for other platforms | **Host-only packaging.** A CI workflow packages all three platforms on their own runners; cross-compiling goes to the backlog |
| D13 | The game that proves the gate | **Lamplight** (`examples/m2-lamplight`) |
| D14 | Proving the port ships (2026-12-26) | **A local-only gate check:** package the reference port for the host and run its playthrough from the bundle, with the repository out of reach. Local only (the port is private), run with the port check, not in CI |
| D15 | When Windows starts (2026-12-26) | **19.7 stays in wave 2** |
| D16 | Effects scripts build at run time (2026-12-26) | **Constant effect descriptions in scripts are lowered to effect assets at import** (as 21.55 does for shader code), so their kernels are cooked; anything still built at run time gets the D3 error |
| D17 | Quality levels and the closure budget (2026-12-26) | **One fixed closure budget in M19.** A player setting that lowers it goes to the backlog |
| D18 | Metal start-up (2026-12-26) | **Ship MSL text.** A `.metallib` cache goes to the backlog |
| D19 | Windows waits (2026-12-27) | **All Windows work (19.7) moves after M17's Unity import.** M19 closes on macOS and Linux. Replaces D15, and D4 and D12 for Windows |
| D20 | `wayland-protocols-plasma` (2026-12-28) | **Including the LGPL text in the package's notices is enough** for this one dependency |
| D21 | Quality on Macs (2026-12-28) | **A Mac's first launch starts at low quality:** low GI, and a Retina window drawn at half its pixels and scaled up. `UserSettings.quality` takes effect, so a player can raise it |
| D22 | Frame rate (2026-12-29) | **60 fps in play on the author's MacBook (M3 Pro, 18 GB) is part of the gate:** the packaged Lamplight at the quality its first launch chooses, 4 lamps lit, on mains and on battery. Measured over 60 seconds: at least 58 fps on average, with no lasting drop |

## Scope / Non-goals
**Scope**
- **`concordia-runtime`:** the play-time module set, split out of `concordia-app`.
- **`concordia-player`:** a run-time-only binary (no MCP, importers, translation, Studio or file watching; no Engine API unless built with `--dev`).
- **Cooking:**
  - reachability from the manifest's scenes
  - derived data only
  - editor-only data stripped
  - deterministic output
- **Precompiled shaders:** every variant the game can ask for, including generated material shaders, shader-graph Slang and M21's features. The player never runs `slangc`.
- **The pack:** a chunked, read-only, content-addressed format with a text `package.ron`.
- **Game code:** native gameplay modules and enabled native plugins linked statically; WASM modules precompiled.
- **User data:** saves, settings and logs go in the platform's user folder, and the install folder stays read-only. A small save API.
- **Windows on Vulkan:** the workspace builds and tests on Windows (MSVC).
- **Bundles:**
  - a macOS `.app` (Apple silicon, ad-hoc signed)
  - a Linux x86_64 folder and tarball
  - a Windows x86_64 folder and zip (unsigned)
- **Licences:** a third-party notices file and the project's asset licence report in every bundle.
- **A CI `package` workflow** that builds all three bundles on their own runners.
- **Entry points:**
  - `concordia package`
  - `package.build` / `package.report` over the Engine API and MCP
  - a Studio skill
  - the editor's File → Export…

**Non-goals**
- **D3D12, and a real-GPU Windows check:** these stay in the later backlog (§3, §11).
- **Packaging for another platform from one machine (cross-compiling):** later backlog (§11).
- **Notarization, Windows signing, Steam, crash reporting and mod packaging:** they stay in the later backlog (§11) and build on this milestone.
- **Consoles, mobile and the web.**
- **Patching and downloadable content:** the pack format allows them (D7), but M19 ships one complete build per release.
- **Cloud saves and world-state snapshots** (save slots came with M21 21.26).
- **Stripping engine features a game doesn't use** (smaller players per game): measured here, done later if the size calls for it.

## Dependencies (what must already exist, from which milestone)
- **M2:** script hosts (native and WASM), replay with world hashes, audio and in-game UI.
- **M4:** the renderer on Metal and Vulkan, and its shader library.
- **M5:** the asset licence report (`import.licenses`).
- **M6:** native and WASM plugins.
- **M8, M11, M16:** cloth, Sparx and post-processing kernels, all shader variants the cook must find.
- **M18 18.27 and 18.30:** generated shader-graph Slang (ADR-0386) and the File → Export… entry.
- **M21, finished (21.134):** decals, vertex colour, material matrices, SceneColor and SceneDepth, Billboard and TextRender, the Modulate blend mode, script-made assets (meshes, textures, material instances, render targets, effects), sky and fog-volume materials, UI and post-process materials (before and after tonemapping), custom light models and light functions, World Position and Pixel Depth Offset, translated `.gdshader` and VisualShader materials, and baked noise and gradient textures. The survey says which add shader variants and which only add assets or pipeline state.

## Crates, modules & directories (created / touched)
**New crates**
- `crates/concordia-runtime`: the play-time module set and the shared windowed game loop.
- `crates/concordia-player`: the player binary.
- `crates/concordia-package`: the cook, the shader inventory, the pack writer and reader, bundles and notices.

**Touched**
- `crates/concordia-app`: depends on `concordia-runtime` and adds the tools. Every current caller keeps its API.
- `crates/concordia-shaders`: a `PrecompiledCompiler` (implements `ShaderCompiler` and reads the pack), keyed by a **logical request key** (file relative to its shader root, entry, stage, target, defines, generated-module hash; no absolute paths), and a recording decorator for the discovery pass. The player never touches `builtin_dir()`, a crate's `shader_dir()` or `SlangToolchain`.
- `crates/concordia-render`, `crates/concordia-cloth`, `crates/concordia-pathtrace`: take an injected `Arc<dyn ShaderCompiler>` instead of each calling `SlangToolchain::locate` (the five places above). Each module that compiles exposes the requests it can make, for the cook and the compile tests (survey, discovery rule 2).
- `crates/concordia-assets`: a pack-backed source that never imports.
- `crates/concordia-script-native`, `crates/concordia-script-wasm`: static linking and precompiled modules for packaged games.
- **Per-user folders and the save API** already exist in `crates/concordia-save` (M21 21.26, ADR-0445): `UserFolder::for_game` resolves the per-user folder on macOS, Linux and Windows, `RunCtx` reads slots and the settings synchronously from a per-play-world save cache, and writes and deletes them through the `save` WIT interface. M19 adds the Engine API methods (with an `Actor`), the player's `[saves] location = "user"`, and logs there. *(Note, 2026-12-12: 21.26 built the save API before M19, so this replaces the earlier plan to put per-user folders in `concordia-platform` and the save API in `concordia-runtime`. `concordia-runtime` links `concordia-save` unchanged.)*
- `crates/concordia-cli`: `concordia package`. `concordia run` moves onto the shared loop.
- `crates/concordia-mcp`, `crates/concordia-studio`: the `package_build` / `package_report` tools and a Studio skill.
- **The `-sys` crates** (`jolt-sys`, `recast-sys`, `manifold-sys`, `meshopt-sys`, `ufbx-sys`) and window and surface code: MSVC and Windows fixes.

**Also**
- `editor/ui`: File → Export… calls `package.build` and shows the report.
- `.github/workflows/`: a Windows job in CI, and the `package` workflow.
- `tests/gates/m19_ship_it.rs`.

## How M19 is built and tested (the author's development path, 2026-12-11)
This replaces test-first. It applies to every step and to the milestone's end.
1. **Build in parallel.** Subagents write the code at the same time, one stream per phase or area, with no file overlap between streams. The order:
   - **Wave 1:** 19.1a alone.
   - **Wave 2, in parallel:** 19.1b, 19.2, 19.3 with 19.4, 19.6 and 19.7.
   - **Wave 3:** 19.5, 19.8 and 19.9.
2. **Write the new tests.** Once a wave's code is written, write new tests that cover its new use cases (each phase's test list below).
3. **Run the new tests one suite at a time.** Collect the failures, fix them, and **re-run only the fixed tests**. Repeat until every new test passes.
4. **Run the whole new test suite.** If anything fails, fix it and re-run only those tests, then run the whole new suite again. Repeat until it's green.
5. **Repeat steps 1–4** for each wave until the milestone's code is done.
6. **Full regression at the milestone's end.** Run the full regression suite. Fix only the failures and re-run only those until they pass. Then **re-run the whole regression suite once more**.
7. **Close the milestone.**
   - Do the gate, the Status line and As built.
   - Then **clean up the disk:** prune `build/<hash>` folders, stale target and artefact folders, and scratch worktrees. Never `cargo clean`.

## Phases
### Phase 19.0: Refinement and the shader survey
- **Objective:** finish the parts of the outline that need the engine as it is after M21.
- **Deliverables:**
  - **The shader-variant survey** (built 2026-12-26: `docs/m19-shader-survey.md`): every source of variants, what selects one, how many, how the cook lists them, the discovery rule and the variants known only at run time.
  - **ADR-0400 Accepted** (amended with D1–D15 and the survey on 2026-12-26; Proposed until the author approves).
  - **Plan re-tightened** against `main` at M21 21.134 (2026-12-26).
  - ~~The save API's exact home and method list.~~ Settled by M21 21.26: `concordia-save` (ADR-0445).
- **Done criteria:** the author approves the survey and the ADR.

### Phase 19.1a: `concordia-runtime` (wave 1)
- **Objective:** a play-time module set with no editor or agent crates.
- **Deliverables:**
  - Move the play-time parts of `concordia-app` (the manifest, `Project`, `engine_config`, the play-time modules, `Player`) into `concordia-runtime`.
  - `concordia-app` re-exports them and adds the importers, translate, Studio, gen, the path tracer and the clipboard.
  - No caller changes its imports beyond what the re-exports cover.
- **Tests (end of step):**
  - `runtime_links_no_editor_or_agent_crates`: a cargo-metadata check over `concordia-runtime`'s dependency tree.
  - The existing `concordia-app` tests stay green.
- **Status:** built 2026-12-26 (wave 1).
- **As built:**
  - **Moved** (`git mv`, no copies) from `concordia-app` to `crates/concordia-runtime`: `manifest.rs`, `project.rs` (`Project` loading, `engine_config`, `modules_for`, audio, scripts, plugins), `player.rs`, `reports.rs` (`ReportsModule`), `settings.rs` (`AppliedSettingsModule`), `error.rs` (`AppError`, and `FirstPartyError` moved in from `first_party.rs`), and the `Clipboard` trait.
  - **The split (SOLID, no caller edits):** `concordia_runtime::ProjectWith<T: ProjectTools>`; `concordia_runtime::Project` is `ProjectWith<PlayTools>` (no tools) and `concordia_app::Project` is `ProjectWith<AppTools>`, so `concordia_app::Project::load` and every method keep their paths and behaviour. `ProjectTools` hooks: `importers()` (the model importers, first), `extend_assets` (the import-time Slang check, file watching), `extend(project, Stage, modules)` at `Stage::Assets` (import and translate), `Stage::Render { device, text }` (the path tracer) and `Stage::Tools` (Studio, gen), `link_plugins` and `first_party()` (the first-party plugins). The module order is unchanged (`app_adds_the_tools_to_the_runtime_play_set_in_order`). `concordia-app` keeps `AppTools`, `model_importers`/`asset_importers`/`import_formats`, `OsClipboard`, the first-party catalogue and `SharedEngine`, and re-exports the rest.
  - **Dependencies.** Runtime: ai, anim, api, assets, audio, cloth, core, destruction, evolve, fracture, gen-api, input, nav, net-engine, physics, platform, render, render-types, replay, rhi, rhi-select, rig, save, scene, script-protocol, script-wasm, scripting, sparx, terra, terra-crowd, ui. Tools (`concordia-app` only): arboard, every `concordia-import-*`, interchange, translate, studio, gen, pathtrace, plugin-obj, plugin-sfx.
  - **Two transitive tool links found and cut:** `concordia-evolve` (so scripting and the WASM host) linked `concordia-gen` (the provider interface) and `concordia-studio` (plugin offers). The interface moved to a new **`concordia-gen-api`** crate (`ContentProvider`, `ProviderRegistry`, `PluginProvider`, `GenConfig`, `skin`, `GenError`; `concordia-gen` re-exports them; `ProviderRegistry::procedural()` became `concordia_gen::procedural()`), and Studio offers became a `concordia_evolve_api::PluginOffers` engine state the plugin hosts fill and Studio's roster reads (`PluginOffer` moved there; `concordia_studio::offer_plugin`/`withdraw_plugin` removed).
  - **One caller changed:** `concordia run` passes `concordia_app::OsClipboard` through `Player::with_clipboard`, since the runtime's `Player::new` has no OS clipboard (`NoClipboard`).
  - **Ambiguous, left for 19.1b:** `concordia-platform` holds both the window and the file watcher, so the runtime still links `notify` (watching itself is a tool hook); the replay `ab` factory and `[plugins]` stay in the runtime (gameplay plugins play); `vfx_compiler` and the renderer's `slangc` stay until 19.2; `SharedEngine` (the attach lock) stays in `concordia-app`.
  - **Tests:** `repo_hygiene::runtime_links_no_editor_or_agent_crates` (cargo metadata, the whole normal tree, a deny list), `concordia-runtime`'s `play_set`, `concordia-gen-api`'s `registry`, `concordia-app`'s `project::app_adds_the_tools_to_the_runtime_play_set_in_order`.

### Phase 19.1b: The player runtime (wave 2)
- **Objective:** a binary that plays a game and nothing else.
- **Deliverables:**
  - Move the windowed game loop out of `concordia-cli/src/cmd/run.rs` into `concordia-runtime`. File watching and the attach lock become options that `concordia run` turns on and the player leaves off.
  - Per-user folders: `~/Library/Application Support/<game id>`, `$XDG_DATA_HOME/<game id>` and `%APPDATA%\<game id>` (built by M21 21.26 as `concordia_save::UserFolder::for_game`; the player uses `[saves] location = "user"`).
  - Logs and settings go there; the player applies `UserSettings` at start. **Built by M21 21.33** (ADR-0448): the frame-rate limit and resolution scale, applied at run time from the play world's `AppliedSettings` by `concordia-app`'s `AppliedSettingsModule` (when settings load and on a script's `apply-settings`), so the player only has to include that module. Left for M19: window mode, resolution, vsync, quality levels and volume.
- **Tests (end of step):**
  - `player_links_no_editor_or_agent_crates`.
  - `player_plays_a_project_like_run_does`: a Lamplight replay from scripted input gives the same world hashes in the player as in `concordia run`.
  - `player_never_writes_to_its_install_folder`.
  - `player_has_no_engine_api_unless_dev` (D8).
- **Status:** built 2026-12-26 (wave 2, batch 1); integration pass 2026-12-27.
- **As built:**
  - **The game loop moved** from `concordia-cli/src/cmd/run.rs` to `concordia-runtime/src/game_loop.rs`: `run_game(EngineConfig, GameLoop)` with `LoopMode::{Play, Edit, Bench(LatencyBench)}`, a `ClipboardFactory` (`NoClipboard` by default) and an `OnStart` hook whose result lives until the window closes. `concordia run` builds its config as before (`concordia_app::Project`, file watching on, `Playback::Windowed`), passes the OS clipboard and keeps its flags, messages and log lines. **File watching** stays the caller's (`with_file_watching`), and the player's `ProjectTools` has no watcher. **The attach lock:** `concordia run` never took it (it is `SharedEngine`'s start-up lock, ADR-0082, in `concordia-app`), so there was nothing to switch off; the player links no `SharedEngine`.
  - **`crates/concordia-player`:** the `concordia-player` binary (`--project`, `--exit-after-ms`; with the `dev` feature, `--engine-api-port`, which serves `concordia_api::transport::ws` on localhost with a token, D8). `Launch::prepare(install, &PlatformEnv)` loads a `PlayerProject` (`ProjectWith<PlayerTools>`), resolves the per-user folder as `location = "user"` (`[saves] game_id`, else the project name), sets `[saves]` there when the manifest has it, keeps the engine's state there (`engine/`: scene journals and native module copies) and the log (`logs/player.log`), and reads `UserSettings`. **The pack seam:** `PlayerTools::extend_assets` (empty now) is where 19.3/19.4's pack-backed source goes.
  - **Settings:** the window mode (either fullscreen mode opens borderless fullscreen; exclusive fullscreen isn't built) and the resolution are applied when the window opens (`window_for`); the frame-rate limit and resolution scale through `AppliedSettingsModule` as before. **Left:** vsync (the renderer has no present-mode switch), volume (the audio module has no master volume) and quality levels (D17 keeps one closure budget).
  - **Engine and runtime additions:** `EngineConfig::journal_dir` (default `<project>/.concordia/journal`), `ProjectWith::with_state_dir`, `with_user_folder`, `user_folder_in`, and `LogConfig::file` in `concordia-core` (a log file beside stderr).
  - **The watcher split:** `concordia-platform`'s `FileWatcher` moved (`git mv`) to a new **`concordia-watch`** crate (with `WatchError`); `concordia-app` uses it for `[assets]` watching. Neither the runtime nor the player links `notify` (`notify`, `notify-debouncer-full` and `concordia-watch` are on the hygiene deny list).
  - **Tests:** `repo_hygiene::runtime_links_no_editor_or_agent_crates` (deny list extended) and `player_links_no_editor_or_agent_crates`; `concordia-player`'s `player_never_writes_to_its_install_folder` (a Lamplight copy whose DDC a tool run filled, standing in for the pack: playing leaves every file and folder as it was, and the journal lands in the per-user folder), `player_has_no_engine_api_unless_dev` (run with and without `--features dev`) and `player_plays_a_project_like_run_does` (**ignored until the pack**: without a model importer the player doesn't load Lamplight's skeletons from the project folder, so `AnimGraphState` and `Pose` differ at tick 0; with the tools' importers the same overrides give `concordia run`'s hashes); `concordia-runtime`'s `latency_bench_settings_are_checked`; `concordia-player`'s `saved_settings_shape_the_window`.
  - **Integration pass (2026-12-27), the player plays a package:**
    - `Launch::prepare(install, env)` opens `package.ron` and its packs (`Package`), found beside the binary or in a macOS bundle's `Contents/Resources` (`install_dir`), or given with `--package` (which replaces `--project`). It opens the package's entry scene.
    - Assets come from `PackSource` (`AssetsModule::with_pack`; an import is refused, naming the file) and shaders from a `PrecompiledCompiler` over the packs.
    - The project files (scenes, templates, input maps, game code) are unpacked into `game/` in the per-user folder, because those systems read files; generated shader sources go in its `.concordia`. The install folder is never written.
    - Tests: `player_plays_a_project_like_run_does` is no longer ignored and plays a packaged Lamplight; `player_never_writes_to_its_install_folder` and 19.6's `packaged_player_saves_in_the_per_user_folder` run on real packages.

### Phase 19.2: One injected compiler, and precompiled shaders (wave 2)
- **Objective:** the player renders with no shader compiler.
- **Deliverables:**
  - The renderer (`module.rs`, `slang_material.rs`), cloth (`play.rs`) and the path tracer (`module.rs`) take an `Arc<dyn ShaderCompiler>` from their builder. `concordia-app` passes the `slangc` one; the player passes `PrecompiledCompiler`.
  - **Static enumeration first** (the survey's discovery rule): the fixed list (about 175 requests per target, less the editor-only ones), plus each reachable material's requests from its `ProgramShape` under the project's effective closure budget (forward, surface-cache capture, prepass, mask and page passes, and the sky, fog-volume, draw-target and sprite domains), plus 2 per distinct Sparx emitter stack.
  - **Replays check it:** the discovery pass plays the cooked scenes and the game's replays at every quality tier through the recording compiler; a request the static list lacks fails the cook and names it.
  - Not in the player: the path tracer's kernels, the import-time Slang check and the editor-only views (overlay, grid, debug, `hzb`, `gi`, `coc`, `bloom`).
  - Cloth's quiet CPU fallback becomes the D3 error in the player.
  - Code is stored per target: MSL text for Metal (the OS compiles it at pipeline creation) and SPIR-V for Vulkan; a pack holds only its target's. Pipeline state (formats, blends, sample counts) is built at run time and isn't cooked.
  - The `*_compile_for_metal_and_vulkan` tests take their variants from the enumerator.
- **Tests (end of step):**
  - `cook_compiles_every_variant_the_game_uses`, including generated material and shader-graph shaders.
  - `replays_request_nothing_the_static_list_lacks`.
  - `a_missing_variant_is_an_error_that_names_it`.
  - `player_renders_with_no_slangc`: with `SLANG_DIR` pointing nowhere and the repository out of reach, a frame matches `concordia run`'s within the golden tolerance.

- **Status:** built 2026-12-26 (wave 2, batch 1); integration pass 2026-12-27.
- **As built:**
  - **The injected compiler.** `RenderModule::new(factory, Arc<dyn ShaderCompiler>)`; `ClothModule::with_shader_compiler`, `PathTraceModule::with_shader_compiler`; `concordia_render::sparx::vfx_compiler(compiler, backend)` and `slang_material_compiler(compiler, project, backend)`. `concordia_shaders::dev_compiler(ddc)` is the one place that locates `slangc` (the five copies are gone). `concordia-runtime`: `ProjectWith::shader_compiler()` (injected by `with_shader_compiler`, else the `ProjectTools::shader_compiler` hook, asked once); `AppTools` returns `dev_compiler` over the project DDC, `PlayTools` none (the renderer then gets an `UnavailableCompiler`). `ShaderCompiler` is implemented for `Arc<T>` and `Box<T>`.
  - **The key.** `ShaderRoots` names shader folders; `RequestKey { file, entry, stage, target, defines, modules }` writes the file and include dirs `root:relative` (`render:forward.slang`, `material-shaders:<hash>`, `sparx-kernels:<key>.slang`), so a generated module is named by its hash; `digest()` is pinned. `ShaderStore::get(&RequestKey)`, `MemoryStore`, `PrecompiledCompiler` (a miss is `ShaderError::MissingVariant` naming file, entry, stage, target, defines and modules; another target's code is refused) and `RecordingCompiler` (`Recorded { keys, unkeyed }`). Code is stored per target: the module's `ShaderCode` (MSL text or SPIR-V words) as JSON.
  - **Static enumeration.** `concordia_render::inventory`: `shader_roots(ddc)`, `fixed_requests(target)` (every `[shader(..)]` entry of the render shaders less `*_check` harnesses and the editor-only `gi_view` and `dof_coc_view`, plus 31 `tonemap_post` mixes without the `bloom` view, `gi_trace` with `GI_RAY_QUERY`, `trace_hw` with `TRACE_RAY_QUERY`), `material_requests` (from the fitted `ProgramShape`, by domain), `effect_requests` (2 per distinct stack) and `requests(...)`, deduplicated by key. Requests are built by `pipelines::render_request`, shared with the renderer's compiles. The cook's one API is `concordia_runtime::shader_requests(target, ddc, budget, (materials, effects))` (the renderer's plus cloth's 4) with `concordia_runtime::shader_roots(ddc)`. Counts: 161 fixed renderer requests per target (Metal and Vulkan alike) plus cloth's 4, so 165, before materials and effects. `overlay`, `grid` and `hzb_view_fs` stay in: `Pipelines::new` compiles them at start (making them lazy would drop 5).
  - **Cloth (D3).** A `MissingVariant` kernel is `ClothError::MissingShader` and fails `start_play_in`; other GPU failures still fall back to the CPU.
  - **Tests:** `concordia-shaders` `tests/precompiled.rs` (`a_missing_variant_is_an_error_that_names_it`, `precompiled_compiler_serves_what_was_recorded`, `the_key_is_path_free_and_stable`, and 4 more); `concordia-render` `inventory::tests` (`the_fixed_list_covers_every_entry_for_both_targets`, `every_compile_site_names_a_listed_entry`, `a_shader_graph_material_is_listed`, `an_effect_adds_its_two_kernels_once`, `fixed_list_compiles_for_metal_and_vulkan`); `shape.rs`' three `*_compile_for_metal_and_vulkan` tests now compile what `inventory::material_requests` lists.
  - **Integration pass (2026-12-27):**
    - `concordia_package::ShaderContributor` compiles every listed request for the host's target into `shader/<digest>` entries, and `PackSet` is the player's `ShaderStore`. `concordia_render::inventory::reached_from` turns the cook's reach into `ReachedMaterial`s and `ReachedEffect`s, loaded as the renderer loads them.
    - Tests: `cook_compiles_every_variant_the_game_uses` (the fixed list, a shader-graph material, that material on particles, an effect's kernels), `replays_request_nothing_the_static_list_lacks` (Lamplight's scripted replay and a frame, recorded, at the default quality only) and `player_renders_with_no_slangc`.
    - **Left:** the cook doesn't run the recording discovery pass itself, and no test plays every quality tier (19.8's gate work). D16's import half moved to 19.5: until then an effect a script builds in code isn't turned into an asset at import, so the cook covers only effects its walk reaches.

### Phase 19.3: Cooking assets (wave 2, with 19.4)
- **Objective:** a package holds exactly the derived data the game loads.
- **Deliverables:**
  - Walk the scene, prefab, template, material (instances' parents included), graph, effect, UI and script references; scan scripts' string literals for asset paths (scripts name materials and effects by string).
  - Re-import stale DDC entries at cook time.
  - A pack-backed `AssetSource` and load path that **never imports**: a missing entry is an error that names the asset.
- **Tests (end of step):**
  - `cook_includes_everything_the_scenes_reach`, plus assets the manifest lists for loading by name.
  - `cook_leaves_out_unreferenced_assets_and_sources`.
  - `cook_strips_editor_only_data`: Studio, `.claude`, import provenance, and sidecars' editor fields.
  - `two_cooks_are_byte_identical`.
  - `pack_source_never_imports`.
- **Status:** built 2026-12-26 (wave 2, with 19.4).
- **As built:**
  - **`concordia_package::cook(root, &mut AssetDb, contributors)`** → `Cooked { entries, reach, game, entry_scene }`. The database is the project's own (opened with the tools' importers); each reached asset goes through the new `AssetDb::artifact_list`, which imports it again when its DDC entry is stale.
  - **Reach rules:**
    - **Roots:** `[scene] main`, every manifest string that names a project file, the string literals of each `[[scripts.module]] source`, and every `asset-registry.ron` with the files it lists, plus each data document's `source`. These are the by-name lists: `[assets]` has no load-by-name key, so the registries take that role.
    - **Imported files** (those with a sidecar) ship as their DDC artifacts only. The cook follows their source text's literals and the `asset:` references inside their artifacts (material parents and textures, cue sounds, model sub-assets).
    - **Other files** (scenes, templates, graphs, input maps, buses) ship as they are. The cook follows their literals: `asset:` references, project paths, `res://` sources and template names (the catalog names templates by file stem).
  - **Stripped:**
    - hidden folders (`.claude`, `.concordia`, `.git`), the Studio folder (`[studio] dir`), `target` and `node_modules`;
    - sidecars: the importer, settings and provenance stay behind, and `assets.index` (`PackedAssets`) keeps only each asset's path, artifact kinds and sub-asset ids;
    - from the manifest: `[studio]`, `[gen]`, `[import]` and each module's `source`.

    A reference to an editor-only file is listed in `Reach::stripped`. An unbuilt module is a warning (game code is 19.5's).
  - **`concordia_assets::PackSource`** (over `PackEntries`, which `PackSet` implements) is an `AssetSource` with `load_artifact`, `load`, `load_prefab_doc`, `file` and `id_at`. It never imports: a missing entry is `AssetError::NotPacked`, which names the asset.
  - **The shader hook:** the `CookContributor` trait. 19.2's enumerator adds `shader/…` entries in the integration pass. Reserved or clashing names are refused.
  - **Lamplight:** 56 assets and 8 files, 153 entries, 27.3 MB raw and 1.32 MB packed (its WASM and native modules are unbuilt in the test copy).
  - **Tests:** `tests/cook.rs` holds the five tests above plus `cook_includes_everything_lamplights_scenes_reach`.
  - **Integration pass (2026-12-27):** `AssetDb::packed` serves the engine's `AssetDb` users from a `PackSource`, so the UI and script services read the pack too. A built `[[scripts.module]]` ships as a file until 19.5 precompiles WASM and links native modules in.

### Phase 19.4: The chunked pack (wave 2, with 19.3)
- **Objective:** a read-only archive format that grows to many packs without a version change (D7).
- **Deliverables:**
  - **Each pack:** an index plus content-addressed entries (blake3), compressed per entry and memory-mapped.
  - **`package.ron`:** names the game, its version, the engine version, the backend, the entry scene and the ordered list of packs (the base pack first). M19 writes one pack.
  - **`--loose`** writes a folder instead, for debugging.
- **Tests (end of step):**
  - `pack_round_trips`.
  - `a_corrupt_entry_is_detected`.
  - `pack_bytes_are_deterministic`.
  - `a_second_pack_overlays_the_base`: a fixture with two packs.
  - `player_reads_assets_only_through_the_pack`.
- **Status:** built 2026-12-26 (wave 2, with 19.3); integration pass 2026-12-27.
- **As built:**
  - **The crate:** `crates/concordia-package`.
  - **`.cpak` layout:**
    1. the header `CPAK\0\0\0\x01`;
    2. the unique blobs, sorted by blake3 hash, each deflated (`flate2`'s pure-Rust backend, fixed level 6) or stored when deflating doesn't shrink it;
    3. a postcard index: names to hashes, and blobs to offset, lengths and codec;
    4. a footer: the index's offset, its length, its blake3 hash and `CPAKEND1`.
  - **Reading:** `PackFile` maps the pack with `memmap2` and checks every entry against its hash on read (`PackageError::Corrupt` names the entry). A bad header, footer or index is `PackageError::Format`.
  - **`--loose`** (`Layout::Loose`): a folder with `pack-index.ron` and `objects/<hex>`.
  - **Overlays:** `PackSet` reads later packs over earlier ones.
  - **`package.ron`:** `PackageManifest` holds `format`, `game`, `version`, `engine_version`, `backend`, `entry_scene` and `packs`, checked when read or written (plain, distinct pack names, base first). `write_package` writes the one base pack (`base.cpak`, or the folder `base`) and `open_package` reads it back.
  - **Entry names:** `file/<path>`, `asset/<uuid>[#sub]`, `assets.index`, and the contributors' own.
  - **New workspace dependencies:** `flate2` and `memmap2`, both already in the lockfile.
  - **Tests:** `tests/pack.rs` holds the four tests above; `player_reads_assets_only_through_the_pack` is in `concordia-player`.
  - **Integration pass (2026-12-27):** `package_project(root, db, out, &PackageOptions)` cooks for the host, writes `package.ron` and the pack, and puts the player binary beside them (a hard link where the file system allows). 19.8 must copy the binary before it strips or signs it, or it changes the build's own.

### Phase 19.5: Scripts and plugins (wave 3)
- **Objective:** a game's code, and the effects it builds, ship inside its build.
- **Deliverables:**
  - Packaging a game with native modules builds its own player binary with the modules linked statically (ADR-0061's static path, D2).
  - WASM modules ship precompiled for the target engine configuration.
  - Only enabled plugins ship.
  - **D16's import half** (moved here from the integration pass by the author, 2026-12-27): constant effect descriptions in scripts are lowered to effect assets at import, as 21.55 does for shader code, so the cook reaches them and compiles their kernels. An effect still built at run time gets the D3 error naming it.
- **Tests (end of step):**
  - `native_modules_link_into_the_player`: no dynamic library in the bundle, and the replay still matches.
  - `wasm_modules_ship_precompiled`.
  - `enabled_plugins_are_bundled_and_disabled_ones_are_not`.
  - `a_constant_effect_in_a_script_is_cooked`: its kernels are in the pack, and the packaged game plays it.
  - `an_effect_built_at_run_time_is_an_error_that_names_it`.
- **Status:** built 2026-12-27 (wave 3).
- **As built:**
  - **Native code (D2):** a game with a native `[[scripts.module]]` or plugin gets its own player. `concordia_package`'s `native.rs` writes a small crate to `<project>/.concordia/player` (its own workspace, the engine's profiles and lockfile), whose `main` is `concordia_player::run(GameCode::new().module::<…>(path)…)`, and builds it with the user's cargo into `.concordia/build/player`. It needs an engine checkout: `PlayerBuild::engine`, `$CONCORDIA_ENGINE_SRC`, or the one the packager was built from. A game without native code ships the stock player and needs no Rust. `export_module!` now names the module `ConcordiaModule`, so the crate can link it; a native module needs its `source` to be packaged.
  - **Same hashes:** the built player prints its modules' descriptions (`--describe-code`), from which the packager computes the fingerprint `concordia run` gives the library; the pack's `code.index` carries it. A player without the code a package needs refuses it, naming the module.
  - **WASM:** `WasmBackend::portable` compiles for the platform's baseline CPU, so the artifact runs on other machines; `script/<path>` and `plugin/<id>` entries hold the module's hash, the engine configuration and the code. Another configuration is an error naming both. No `.wasm` ships.
  - **Plugins:** enabled ones with a run-time native or WASM module ship with their content files, the project folders their `fs.read` grant names and a trimmed `evolve.lock`. The others stay listed as disabled, without files. Unapproved native plugin code stops the packaging. Process, editor and tool modules don't ship.
  - **D16:** "import" is the cook's scan, for native and Godot projects alike (a Godot script's particles are ported to Rust with constant text). It finds effect descriptions by shape in module sources and shipped text, lowers them with `ScriptEffectBuilder`, ships what they name and compiles their kernels. The script still calls `create_effect`, and its kernels are in the pack. A description that doesn't read is a cook warning. At run time a missing kernel is a logged error naming the effect, its emitter and the shader.
  - **Left:** the lowered effects aren't written as editable `.vfx.ron` assets; text a script puts together at run time isn't lowered; graph modules (`.graph.ron`) still ship as files and compile in the player; packaging is for the host only.
  - **With 19.8's bundles:** `Packaged::player` is the binary that ships (the stock one or the game's own); `bundle_project` takes the executable and its notices from it. Building a game's own player writes its third-party notices beside it.
  - **`PackageOptions` gained `native`** (`NativeCode::default()` builds what a game needs), which 19.8's and 19.9's callers must set.
  - **Tests:** `concordia-player` `tests/code.rs` (the five above) and `concordia-script-wasm` `tests/wasm.rs` (`a_precompiled_module_runs_as_the_compiled_one`, `a_precompiled_module_for_another_engine_is_refused`).

### Phase 19.6: Saves and settings (wave 2)
- **Objective:** a game can keep the player's progress and preferences.
- **Deliverables:**
  - **Built by M21 21.26** (`concordia-save`, ADR-0445): `save.write/read/list/delete` per slot and user index, holding JSON, RON, text or bytes, from scripts. Reads are synchronous, from a per-play-world save cache; writes are commands (the WIT `save` interface and `RunCtx`) that the cache sees at once and that are written atomically, only inside the game's user folder. Names are validated. Settings (`UserSettings`) persist with defaults. Replays seed the cache from the recording. Its tests (`concordia-save`'s `save_round_trips_in_every_format`, `save_names_cannot_escape_the_user_folder`, `settings_default_until_written_then_persist`, and `concordia-app`'s `save_guest`) cover this phase's four.
  - Left for M19: Engine API methods (`save.write/read/list/delete`, `settings.get/set`) over `SaveStore` with an `Actor`, and the packaged player's `[saves] location = "user"`.
  - **Built by M21 21.33** (ADR-0448): applying settings at run time (`AppliedSettings`, `save.apply-settings`, the frame-rate limit and resolution scale reaching the renderer) and the player's input remapping persisted in `UserSettings.input_mappings`. `settings.set` should apply through `AppliedSettings` rather than add a second path.
- **Tests (end of step):**
  - `save_methods_take_an_actor_and_stay_in_the_user_folder`.
  - `packaged_player_saves_in_the_per_user_folder`.
- **Status:** built 2026-12-26 (wave 2, batch 2).
- **As built:**
  - **The methods** (`concordia-save/src/methods.rs`, served by `SavesModule`, so they exist in projects with `[saves]` and become MCP tools there): `save.write {slot, user?, format?, text? | base64?, actor?}` → `{file}`, `save.read {slot, user?}` → `{exists, format, text, base64}`, `save.list {user?}` → `{slots, users}`, `save.delete {slot, user?, actor?}` → `{deleted}`, `settings.get {}` → `{settings, applied}` (saved, and the play world's in effect) and `settings.set {settings, apply?, actor?}` → `{file}`. Text formats take `text`, `Bytes` takes `base64`.
  - **One path for writes:** each write is a checked `SaveOp` carried out by the new `SaveStore::apply` (which `PlaySaves` now uses for script commands too), so names pass `check_slot` and files stay in the user folder; a bad name is `InvalidParams` at `/slot`. Writes are `MUTATES` (an actor, logged with it). They also reach a live play world's seeded `PlaySaveCache` (not in a replay), so the running game sees them; Engine API writes aren't recorded in replays (as `component.set` on the play world).
  - **Settings:** `settings.set` checks and saves the whole `UserSettings` and, unless `apply: false`, puts them into effect through the play world's `AppliedSettings`. The one function for that is now `concordia_script::apply_settings`, shared by script `ApplySettings` commands, the loaded settings (`PlaySaves::seed`) and `settings.set`. `AppliedSettingsModule` also follows at each `poll`, so a paused game applies them before the next request.
  - **The player:** 19.1b's `Launch::prepare` already forces `location = "user"` and keeps the log there; nothing was missing.
  - **Not done:** the default Studio roles don't list the new tools: a role naming them needs `[saves]` in every Studio project (`studio init` and the role-budget, role-scope and shared-engine test manifests). MCP serves them as for any module.
  - **Tests:** `concordia-save` `tests/methods.rs` (`save_methods_take_an_actor_and_stay_in_the_user_folder`, `settings_set_persists_and_applies_through_applied_settings`); `concordia-player` `tests/saves.rs` (`packaged_player_saves_in_the_per_user_folder`, the game installed as a project folder: the pack-backed player is the integration pass's, and saves don't depend on where assets come from).

### Phase 19.7: Windows on Vulkan (deferred until after M17, D19)
- **Objective:** the engine builds, tests and runs on Windows x86_64 with the existing Vulkan backend (D5).
- **Deliverables:**
  - The workspace builds with MSVC: fix the vendored C/C++ `-sys` crates, path handling, the window and surface code, and `concordia-rhi-select` choosing Vulkan on Windows.
  - A `windows-latest` CI job runs the workspace tests.
  - Rendering tests run on Mesa lavapipe for Windows; tests that need a real GPU skip, the way Vulkan tests skip on a Mac.
- **Tests (end of step):**
  - The workspace suite is green on the Windows job.
  - `player_runs_on_windows_lavapipe`: the Lamplight replay's hashes match the Mac's.
- **Status:** deferred 2026-12-27 (D19), not part of M19's gate. The work so far is draft PR #669: it builds on Windows and most of the suite passes on software Vulkan. Pick it up from there, then put Windows back in `package.yml`.

### Phase 19.8: Bundles, notices and the package workflow (wave 3)
- **Objective:** something a player double-clicks, on each platform.
- **Deliverables:**
  - **macOS:** a `.app` with Info.plist and icon, ad-hoc signed.
  - **Linux:** a folder and tarball.
  - **Windows:** a folder and zip with an `.exe` and icon, unsigned. SmartScreen is documented, like Gatekeeper.
  - **Notices** from `cargo metadata` over the player's dependency tree, plus the vendored C/C++ libraries (Jolt, Recast and Detour, Manifold, meshoptimizer) and bundled fonts.
  - **A `package` GitHub Actions workflow** that packages Lamplight on macOS, Linux and Windows runners and uploads the bundles (D12).
- **Tests (end of step):**
  - `macos_bundle_has_a_valid_layout_and_signature`: `codesign --verify`.
  - `linux_bundle_runs_from_any_folder`.
  - `windows_bundle_runs_from_any_folder`.
  - `notices_cover_every_linked_crate_and_vendored_library`.
  - `the_asset_licence_report_ships_with_the_game`.
- **Status:** built 2026-12-27 (wave 3). `package.yml` passes on macOS and Linux (2026-12-28); Windows waits for 19.7.
- **As built:**
  - **`concordia_package::bundle_project(root, db, out, &BundleOptions { package, icon, identifier })`** → `Bundle`, over `package_project`, for this machine's platform only (D12). 19.9 calls it, not `package_project`.
    - **macOS:** `<game>.app` (`Contents/MacOS/<game>`, the package in `Contents/Resources`, `Info.plist`, `icon.icns`), `codesign`ed ad hoc, in `<game>-<version>-macos-aarch64.zip`.
    - **Linux:** the folder `<game>-<version>-linux-x86_64` and its `.tar.gz`.
    - **Windows:** the folder `<game>-<version>-windows-x86_64` and its `.zip`. The copied `.exe` gets an icon resource and the windowed subsystem (no console). A player that already has resources keeps them, with a warning.
    - The bundle's player is a copy named after the game, so signing and icons never touch the build's binary. Archives have fixed times, order, owners and modes. It isn't stripped of symbols.
  - **Notices** (`THIRD-PARTY-NOTICES.txt`): `generate_notices` walks the player's normal dependencies for the host with `cargo metadata`, and adds the engine, the vendored libraries, `concordia-ui`'s fonts, what crates bundle themselves and the Rust standard library.
    - Crates published without a text get their project's own from `notices/notices.toml` and `notices/texts/`, tied to the licence they declare. Anything else without one is an error naming it.
    - **Packaging without Rust:** a player's notices sit beside it as `<player>.notices.txt` (`write_player_notices`); without that file they're generated from the checkout the player was built in, else packaging stops. **19.5's per-game player must write its own**, with its own manifest and package name, or the game's extra crates go unlisted.
  - **The asset licence report** (`ASSET-LICENSES.md`), made at package time: a row for every shipped asset and file, from `LICENSE.md` tables, licence files, sidecar provenance and imports' `license-report.ron`. Assets with no stated licence are listed and warned about, not refused.
  - **`package.yml`:** dispatch only. On each platform it builds the release player, packages Lamplight with the `package_game` example, runs `concordia-player`'s `tests/bundle.rs` and uploads the archives. The Windows job needs 19.7 (#669) on main.
  - **Left:** the bundle's run test plays the main scene for a few seconds; the replay with matching hashes on each platform is the gate's. An icon key in `concordia.toml` is 19.9's to choose (`BundleOptions::icon` takes a PNG).

### Phase 19.9: Packaging for agents and the editor (wave 3)
- **Objective:** an agent or the author can package a game and read what happened.
- **Deliverables:**
  - `concordia package [--dev] [--loose]`, for the host platform only.
  - `package.build` / `package.report` over the Engine API and MCP, kept within the per-role tool budget.
  - A Studio skill for the role that ships builds.
  - The editor's File → Export… (from 18.30) calls `package.build` and shows the report.
- **Tests (end of step):**
  - `package_build_over_mcp_writes_a_bundle_and_a_report`.
  - `the_report_lists_size_by_kind_missing_variants_and_warnings`.
  - `dev_builds_answer_the_engine_api_on_localhost_only`.
  - Editor unit and e2e tests for Export….
- **Status:** built 2026-12-27 (wave 3).
- **As built:**
  - **One packager.** `concordia_package::Packager` (made by `concordia_app::packager(root)`) runs `bundle_project` for the CLI, the API and the editor, and writes `package-report.ron` beside the bundle, also when the build fails.
  - **`concordia package`** `[--project] [--out] [--game-version] [--dev] [--loose] [--player] [--json]`; the default output is the project's `dist/` (which `concordia new` now ignores in git). It replaces the `package_game` example, in `package.yml` too.
  - **The stock player** is `concordia-player`, or `concordia-player-dev` for `--dev` (a second binary behind the `dev` feature), looked for in `$CONCORDIA_PLAYER_DIR`, beside the running program, then in the engine checkout's `target/release` (`just players` builds both). It is looked for only when the game has no native code. A missing one is an error that says where it looked and how to build it.
  - **D8 is checked, not assumed.** The packager asks the binary (`--describe-build`) and refuses an API-serving player in a normal package, one without the API in a dev one, and another version's. A dev build's version ends in `+dev`, so its archive never takes a release's name.
  - **`package.build`** `{out?, version?, dev?, loose?, actor?}` follows `script.build`: a worker thread, one build at a time, events on a new `package` topic. MCP has no events, so agents ask **`package.report`** `{out?}` → `{running, out, report, error}`. Both come with `[assets]`. `out` stays in the project (links followed) and out of hidden folders. A new error kind, `PackageFailed` (−32021).
  - **Gating:** `package.build` needs an actor and a role scope that names it. Only the gameplay programmer has it, since that role may already run cargo on the project; QA has `package_report`. Plugin code still needs its approval (19.5).
  - **The report:** sizes by kind, missing variants, warnings, assets with no stated licence, native code. A shader that doesn't compile still stops the build, but the report now lists every such variant, not the first.
  - **`[package]` in `concordia.toml`:** `version`, `icon` and `identifier`; the cook leaves it out of the game.
  - **The skill** is `concordia-ship-build`. **The editor's** File → Export… starts a build, can be closed while it runs, and shows the report.
  - **Left:** the report's missing variants are the listed ones that don't compile; the cook still doesn't replay the game to find unlisted ones (19.2's note). A build can't be cancelled.

## Milestone gate (the executable acceptance test: exact command and what it asserts)
`just gate M19`:
1. **The setup.** Record a Lamplight replay in `concordia run` from scripted input (Lamplight has none checked in). Package Lamplight for the host. Copy only the bundle into a clean environment: a fresh temporary folder with `PATH`, `HOME` and `SLANG_DIR` reset and the repository out of reach.
2. **The checks:**
   1. The game starts and plays the replay with no `slangc`, Rust, Node or source assets present.
   2. The replay's world hashes match `concordia run`'s.
   3. A frame matches `concordia run`'s within the golden tolerance.
   4. Two packages of the same project are byte-identical.
   5. The bundle contains no source assets, Studio or agent files, and its notices and licence report are complete.
   6. A save written in one run is read back in the next.
3. **Other platforms.** The CI `package` workflow produces the macOS and Linux bundles, and each plays the replay with the recorded hashes. Windows joins with 19.7 (D19).
4. **The reference port, local only (D14).** Package the reference port for the host and run its playthrough from the bundle, with the repository out of reach. The port is private, so this runs with the port check (`just gate-port M19`), not in CI. It is the gate's proof of the material, shader-graph and Sparx variants Lamplight doesn't have.
5. **By hand (D11).** The author plays the packaged Lamplight from a double-click while logged into a **fresh macOS user account**. **Passed 2026-12-29:** the author downloaded the build of 81db2d5b and everything on the checklist worked: title, play, sound, pause, the night's end, quitting and reopening.
6. **60 fps on the author's Mac (D22).** **Met at 183c0cc8 (2026-12-29):** 59.7 fps on mains and on battery, 59.9 to 60.0 in every 10 seconds, with 0.1% and 0.2% of the gaps between frames uneven.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| A shader variant the cook missed shows up only on a player's machine | Static enumeration from the reachable materials and effects, the replay check, a loud error that names the variant, and the gate playing whole replays (and the port's playthrough, D14) |
| Variants known only at run time: effects scripts build from text (`create_effect`), materials scripts name by string | The string-literal scan, the manifest's load-by-name list, the replay check; see the survey's risks and the open questions |
| A compiler or shader path is still baked in somewhere | The injected compiler (19.2); `player_renders_with_no_slangc` runs with the repository out of reach |
| The `concordia-runtime` split touches many callers | `concordia-app` re-exports the moved API; 19.1a runs alone, in wave 1, before anything else |
| Windows: MSVC builds of the `-sys` crates, path and surface code | 19.7 starts in wave 2, so problems surface early; each fix stays in its own crate |
| Software Vulkan on Windows CI is slow or flaky | Run the render tests serially there; keep real-GPU checks out of M19 (D6) |
| **Size:** the player carries every engine feature | The report measures it; stripping unused features is a later item |
| Native modules need Rust at packaging time | Said plainly in the report and docs; WASM modules don't |
| macOS Gatekeeper and Windows SmartScreen warn about unsigned builds | Documented (right-click, Open; More info, Run anyway); signing and notarization are the backlog items that follow |

## Open questions
None: D1–D13 were settled with the author on 2026-12-11 and D14–D18 on 2026-12-26 (D16–D18 answer the survey's three questions). The save API's home was settled by M21 21.26 (`concordia-save`, ADR-0445).

## ADRs to write
- **ADR-0400,** shipping games: the player runtime and cooked packages. Accepted 2026-12-26 with 19.0 (amended on 2026-12-11 with D1–D13 and on 2026-12-26 with D14–D18 and the survey).
- **Further numbers from 0401–0419** if 19.0 splits the decision (for example the pack format or the save API).

## Effort estimate
| Phase | Estimate |
|---|---|
| 19.0 Survey and ADR | 2–3 days |
| 19.1a `concordia-runtime` | 1 week |
| 19.1b Player | 1 week |
| 19.2 Compiler and shaders | 1.5–2 weeks |
| 19.3 Cooking and 19.4 the pack | 1.5 weeks |
| 19.5 Scripts and plugins | 3–4 days |
| 19.6 Saves and settings (most built by M21 21.26 and 21.33) | 1–2 days |
| 19.7 Windows on Vulkan | 2–3 weeks |
| 19.8 Bundles and workflow | 1 week |
| 19.9 Agents and editor | 3–4 days |
| Regression and close | 2–3 days |

The total is ~10 weeks (range 8–14) of agent time, shortened in wall time by the parallel waves. The shader inventory (19.2) and the Windows build (19.7) are the largest unknowns.

## As built
Each phase's own notes are under it. The close (2026-12-28):
- **The gate.** `just gate M19` runs `concordia-package`'s and `concordia-player`'s tests and packages a new project (`tests/gates/m19_new_project.rs`). `just gate-port M19` packages the reference port and plays it from the package (`tests/gates/port_m19.rs`).
- **One maths on every platform.** The same replay hashed differently on macOS and Linux: glam's ARM and x86 paths round differently, and `sinf`, `cosf` and the like came from each system's C library. The workspace now builds glam with `scalar-math` and `libm`, and simulation code takes its functions from `concordia_core::math::portable` (checked by `the_simulation_uses_only_portable_maths`). Lamplight's recorded hashes (`REPLAY_HASHES`) match on both.
  - Cost on the reference PC: none measurable on Lamplight's tick (7.7 ms); 1,000 animated characters on 8 threads go from 0.54 to 0.58 ms a tick, and their events and attachments from 2.4 to 3.1 ms; one rig solve from 3.2 to 4.5 µs.
  - Whole frames on the 3090: three of four perf scenes unchanged. The lantern hall takes the same time per frame (98.1 and 98.7 ms, 65 ms of it CPU), but its GPU median rose from about 31.3 to 32.7 ms: with the CPU the bottleneck there, the card more often drops to a low-power clock. Why more often is not known.
- **Found by packaging the port:** the engine's authoring plugins are left out of a package, and packaged scripts find assets by name and read models' meshes from the pack's index.
- **The whole suite** (`just check full`, Linux, RTX 3090): 7,945 of 7,947 passed. One failure was an old flake, a restart countdown that could end just below zero (fixed); the other a timing test that passes on its own (the lint was running beside it).
- **Lamplight on a Mac (D11's first try, 2026-12-28): 2–3 FPS.** Two causes:
  - **GI never left its catch-up mode in play.** While anything moves, each probe cascade ran three updates a frame, and every ray searched the list of moved bounds; Lamplight's villagers never stop. Now a mask of the probes near a move is built once an update, and the catch-up ends after 16 frames of unbroken motion (`gi/moved.rs`). GPU frame in play on the RTX 3090, median: 95.8 → 11.7 ms at 1280 × 720, 105.2 → 20.4 ms at 2560 × 1440. `lamplight-night` measures the edit world and never saw it; `lamplight-play` measures play.
  - **Every GPU with ray-tracing hardware got the high GI tier at every Retina pixel.** `UserSettings.quality` is now a ceiling on the project's settings (0 low, 1 medium and 2 high GI; 3, the default, and 4 change nothing; 0 and 1 draw logical pixels), and a Mac starts at 0 (D21).
  - A move that starts while something else has been moving for over 16 frames gets no catch-up; its bounce light follows at the usual adaptive blend.
- **Lamplight on a Mac, second try (M3 Pro, 2026-12-28): 6.3 fps as packaged.** The goal is close to 60. Three fixes; the frame rate on the Mac is still to be measured:
  - **Low quality was saved but never applied.** Only `SavesModule` applies the settings, and Lamplight has no `[saves]`. The player now turns `[saves]` on for every packaged game (`Launch::prepare_with`).
  - **A game's window overlaps two frames** (`GAME_FRAMES_IN_FLIGHT`; three drawables on Metal, `Device::set_surface_frames`), for up to a frame more input delay. The editor keeps one frame and two drawables.
  - **Low quality's light probes take turns:** each updates every fourth frame with at most 128 rays (`GiSettings::turns`, `Quality::limit_gi`), and only the turn's probes are dispatched. Probes that are fresh or near a new light still update at once. On the RTX 3090, GI in play goes from 2.3 to 0.6 ms and the frame from 5.6 to 4.5 ms (medians at 1280 × 720, `lamplight-play-low`). A still picture differs by at most 13 of 255. Bounce light follows changes more slowly, and at four turns the thin-wall leak was once measured at 2.25% against the 2% bound that the default setting keeps.
- **Lamplight on a Mac, third try (2026-12-28): the frame rate is fine, but light jumps around lit lamps "like a disco ball".** Four causes:
  - **Probe light flickered beside a lamp,** at every setting that uses probes and before M19. Few of a probe's rays hit the very bright surfaces beside the lamp, and the adaptive blend took that noise for a real change. Now, for probes that take turns (low quality, a Mac's default), falloff in the trace stops rising within half a probe spacing (`GI_NEAREST_LIGHT`) and settled probes average evenly unless a new light is near (`gi_blend_irradiance`). Largest jump between updates in the test: 96% → 3.5%, with brightness within 1% of four times the rays. *Tried and dropped:* ignoring changes within the rays' noise; judged by the samples themselves, that favours dark ones and dimmed other scenes. **Known fault:** the higher levels keep the adaptive blend, so some lamp flicker remains there.
  - **Switching a lamp wasn't a light event.** Only new lights were, and only within two probe spacings; the adaptive blend hid it. A light that comes, goes or changes by a factor of two is now noticed over its whole range (`GiInputs::light_changes`), so low quality follows a lamp within half a second.
  - **Overlapping frames shared GI's CPU-written buffers,** so preparing one frame changed what the last was still reading. Each write now goes to the next of `MAX_FRAMES_IN_FLIGHT` copies (`Slot`).
  - **Metal cleared a destroyed resource's bindless slot at once,** though frames in flight still read the table; GI replaces its acceleration structure whenever something moves. Slots are now freed when that work is done, as on Vulkan (`destroyed_buffer_keeps_its_slot_for_in_flight_work`, in both backends' conformance suite).
  - The flicker was seen on Linux. The two overlap faults were found by reading the code and never showed on the RTX 3090; the Mac has to confirm them.
- **The Mac's report (2026-12-28), on an M3 Pro:**
  - **Lamplight fell from 45 to 19 fps, and now holds 60.** The render thread waited for the GPU at every top-level acceleration-structure build, one a frame while anything moves. The Mac agent's fix queues those builds instead. GPU time is 16 of the 16.7 ms allowed, so there is almost no room left. `rebuilt_scenes_keep_overlapping_frames_apart` (conformance, both backends) covers it.
  - **Headroom:** low quality's froxel grid is at most 80 × 45 × 64 (`Quality::limit_fog`), a quarter of the default. `volume.light` goes from 0.65 to 0.28 ms on the RTX 3090 (`lamplight-play-low`); it was 2.1 ms on the Mac, not measured there since. The forward pass is now the largest cost by far. It is per-pixel material shading: neither the shadow technique nor GI changes it.
  - **Black blocks at quality 1 after a lamp burned out.** Light beside a lamp passes a 16-bit float's range. The RTX 3090 stores the largest value, other GPUs may store infinity, which history never loses. Stored light is now capped just under the format's largest value (`gi_stored`; a lower cap dimmed daylight scenes). The cause fits the pictures, but only the Mac can confirm it.
  - **`frame_rate_limit` did nothing:** the render thread's own frames between ticks ignored it. It now paces every frame. On GitHub's virtual Mac sleeps overrun by 49 ms (median), so limits run slow there; the real Mac holds 30.0 fps at a limit of 30.
  - **Two Photon picture tests fail on GitHub's virtual Mac:** `gi::photon::views_tests::view_modes_render_goldens` (`m9_views/radiance_cache`, FLIP 0.0305) and `moved_pieces_are_missing_from_gi_a_known_gap` (`wall_half_fallen`, 0.1426 against 0.1104 + 0.01). `main` fails both with the same numbers, so this work did not cause them. Both pass on the RTX 3090 and on the author's M3 Pro.
  - **Light still jumped on the Mac at 5c5ef46e** (60 fps held, black blocks gone). Three causes, all at low quality, where probes take turns:
    - *Anything setting off made all light jump:* the volume caught up with a move by three updates a frame at 50% blend, which few rays are too noisy for (`a_distant_move_leaves_a_lamp_lit_ground_steady`: 18 of 255 a frame, now 0.6). Probes taking turns no longer catch up; they follow moves at their usual pace.
    - *A lamp that switched:* probes chased single noisy samples for 32 frames. They now hold their ray directions for that time and fade to the new light (`light_changes_smoothly_when_a_lamp_switches`: a probe's back and forth 72%, now 3%).
    - *Outlines:* still rejection left old light on every depth edge. For two frames after a switch, edges in sight are clipped too; one only remembered may be a thin wire and stays (`a_lamp_that_goes_out_leaves_no_outlines`, `sub_pixel_wires_survive_a_lamp_that_switches`).
    - Lighting a lamp in Lamplight: jumps on empty ground 772, now 24. Quality 1 still shimmers on the Mac (its probes don't take turns); not addressed here.
  - **The Mac confirmed the light fixes at a0ebfb7f:** jumps after lighting a lamp 576 → 7; old outlines two frames after a lamp goes out 88–90% → 27–35% of display brightness, no longer visible. It couldn't show the jump when something sets off, even in the old build; `a_distant_move_leaves_a_lamp_lit_ground_steady` is the evidence for that one.
  - **Uneven frames at a0ebfb7f:** faster than 60 but short of the screen's 120 Hz, up to 43% of the gaps between frames were a refresh early or late. A game too heavy for a fast screen's full rate now holds each frame for the whole refreshes that fit in 1/60 s (`Cadence`, from the frames' GPU times; `Present::min_display`, Metal only). At 183c0cc8: 0.2% uneven. When another app keeps the GPU busy and frames take over 16.7 ms, no hold can make them even.
  - Left for later: `later-backlog.md` §11.
