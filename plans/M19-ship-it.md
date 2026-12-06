# M19: Ship it (export a game as a standalone build)
Status: Planned (added by the author's decision, 2026-12-06; ADR-0400 Proposed) · Depends on: M2 (scripting, replay, audio, in-game UI), M4 (the renderer, Vulkan), M6 (plugins, for 19.5's plugin bundling), M8, M11 and M16 (their shader variants) · Detail level: **Outline; refined at 19.0** · Estimated effort: ~6 weeks (range 4–10), author plus agents

> Added on 2026-12-06 by the author's decision, after noticing the engine can make a game but not export one. Recommended as the next milestone to start once M6 is done; M14 stays the last milestone. It takes over `plans/later-backlog.md` §11's "Cooking and packaging" item.

## Goal & context
Today a Concordia game runs only on a machine that has the repository. `concordia run` compiles shaders with `slangc` while the game runs, and finds `slangc` under the repository's `target/toolchain/slang`. It reads assets from source files and the project's DDC, loads native gameplay modules as dynamic libraries, and is the whole developer CLI (MCP, importers, translation, Studio, file watching).

M19 makes a game you can hand to a player: one command turns a project into a standalone build that plays from a double-click on a machine with no Rust, Node, `slangc` or engine source. The build is a lean **player** binary plus one **cooked pack** of the game's data, wrapped as a macOS app or a Linux folder (ADR-0400).

It stays agent-first: packaging is an Engine API method and MCP tool, with a report an agent can read, and a Studio skill.

## Scope / Non-goals
**Scope**
- `concordia-player`: a run-time-only binary (no MCP, importers, translation, Studio or file watching).
- Cooking: reachability from the manifest's scenes, derived data only, editor-only data stripped, deterministic output.
- Precompiled shaders for every variant the game can ask for; the player never runs `slangc`.
- The pack: one read-only, content-addressed archive and a text `package.ron`.
- Native gameplay modules and enabled native plugins linked statically; WASM modules precompiled.
- User data (saves, settings, logs) in the platform's user folder; the install folder stays read-only.
- Bundles: a macOS `.app` (Apple silicon, ad-hoc signed) and a Linux x86_64 folder and tarball (Vulkan).
- A third-party notices file and the project's asset licence report in every bundle.
- `concordia package`, `package.build` / `package.report` over the Engine API and MCP, a Studio skill, and an editor menu entry.

**Non-goals**
- **Windows:** with the Windows port (mid-2027).
- **Notarization, Windows signing, Steam, crash reporting and mod packaging:** they stay in the later backlog (§11) and build on this milestone.
- **Consoles, mobile and the web.**
- **Patching and downloadable content:** one complete build per release.
- **Stripping engine features a game doesn't use** (smaller players per game): measured here, done later if the size calls for it.

## Dependencies (what must already exist, from which milestone)
- **M2:** script hosts (native and WASM), replay with world hashes, audio and in-game UI.
- **M4:** the renderer on Metal and Vulkan, and its shader library.
- **M5:** the asset licence report (`import.licenses`).
- **M6:** native and WASM plugins (19.5 bundles enabled plugins; it can start without them and add them once M6's gate passes).
- **M8, M11, M16:** cloth, Sparx and post-processing kernels, all shader variants the cook must find.

## Crates, modules & directories (created / touched)
- `crates/concordia-player` (new): the player binary and its game loop, shared with `concordia run` through `concordia-app`.
- `crates/concordia-package` (new): cooking, the shader inventory, the pack writer and reader, bundles, notices.
- `crates/concordia-shaders`: a precompiled-only compiler that reads the pack and never calls `slangc`.
- `crates/concordia-assets`: an asset source that reads cooked data from a pack.
- `crates/concordia-script-native`, `crates/concordia-script-wasm`: static linking and precompiled modules for packaged games.
- `crates/concordia-cli`: `concordia package`.
- `crates/concordia-mcp`, `crates/concordia-studio`: the `package_build` / `package_report` tools and a Studio skill.
- `editor/ui`: an "Export game…" entry in the Project menu.
- `tests/gates/m19_ship_it.rs`.

## Phases
### Phase 19.0: Refinement and decisions
- **Objective:** turn this outline into steps against the engine as it is, and settle the open questions below with the author.
- **Deliverables:** the refined plan; ADR-0400 Accepted or amended; the shader-variant inventory surveyed (where variants come from: render passes and their defines, quality tiers, materials, Sparx kernels, cloth, post).
- **Done criteria:** the author approves the plan and the answers.

### Phase 19.1: The player runtime
- **Objective:** a binary that plays a game and nothing else.
- **Tests first:**
  - `player_links_no_editor_or_agent_crates`: the player's dependency tree has no `concordia-mcp`, importers, `concordia-translate` or `concordia-studio`.
  - `player_plays_a_project_like_run_does`: a replay of Lamplight recorded with scripted input in `concordia run` gives the same world hashes in the player (from the project folder) as in `concordia run`.
  - `player_never_writes_to_its_install_folder`: runs from a read-only copy.
- **Implementation notes:** move the windowed game loop out of `concordia run` into `concordia-app` so both share it; settings, saves and logs go to the platform's user folder (`~/Library/Application Support/<game id>`, `$XDG_DATA_HOME/<game id>`).

### Phase 19.2: Precompiled shaders
- **Objective:** the player renders with no shader compiler.
- **Tests first:**
  - `cook_compiles_every_variant_the_game_uses`: rendering the cooked scenes at every quality tier with the precompiled compiler requests no missing variant.
  - `a_missing_variant_is_an_error_that_names_it`.
  - `player_renders_with_no_slangc`: with `SLANG_DIR` pointing nowhere and the repository out of reach, a packaged scene's frame matches `concordia run`'s within the golden tolerance.
- **Implementation notes:** the inventory comes from declared variants where they are static, plus a discovery pass that plays the scenes (and the game's replays, if any) and records every compile request. Metal libraries and SPIR-V are stored per backend; the pack holds only the target's.

### Phase 19.3: Cooking assets
- **Objective:** a package holds exactly the derived data the game loads.
- **Tests first:**
  - `cook_includes_everything_the_scenes_reach`, and the assets the manifest lists for loading by name.
  - `cook_leaves_out_unreferenced_assets_and_sources`.
  - `cook_strips_editor_only_data` (Studio, `.claude`, import provenance, sidecars' editor fields).
  - `two_cooks_are_byte_identical`.
- **Implementation notes:** walk scene, prefab, material, graph, effect and script references; re-import anything whose DDC entry is missing or stale before cooking.

### Phase 19.4: The pack
- **Objective:** one read-only archive per game.
- **Tests first:** `pack_round_trips`; `a_corrupt_entry_is_detected` (blake3 per entry); `pack_bytes_are_deterministic`; `player_reads_assets_only_through_the_pack`.
- **Implementation notes:** an index plus content-addressed entries, compressed per entry, memory-mapped; `package.ron` names the game, its version, the engine version, the backend and the entry scene. `--loose` writes a folder instead, for debugging.

### Phase 19.5: Scripts and plugins
- **Objective:** a game's code ships inside its build.
- **Tests first:** `native_modules_link_into_the_player` (no dynamic library in the bundle, the replay still matches); `wasm_modules_ship_precompiled`; `enabled_plugins_are_bundled_and_disabled_ones_are_not` (once M6's gate passes).
- **Implementation notes:** packaging a game with native modules builds its own player binary with the modules linked statically (ADR-0061's static path), so the packaging machine needs the Rust toolchain; the player's machine doesn't.

### Phase 19.6: Bundles and notices
- **Objective:** something a player double-clicks.
- **Tests first:** `macos_bundle_has_a_valid_layout_and_signature` (Info.plist, icon, `codesign --verify` with an ad-hoc signature); `linux_bundle_runs_from_any_folder`; `notices_cover_every_linked_crate_and_vendored_library`; `the_asset_licence_report_ships_with_the_game`.
- **Implementation notes:** notices from `cargo metadata` over the player's dependency tree, plus the vendored C/C++ libraries (Jolt, Recast and Detour, Manifold, meshoptimizer) and bundled fonts.

### Phase 19.7: Packaging for agents and the editor
- **Objective:** an agent or the author can package a game and read what happened.
- **Tests first:** `package_build_over_mcp_writes_a_bundle_and_a_report`; `the_report_lists_size_by_kind_missing_variants_and_warnings`; the editor's "Export game…" entry calls `package.build` and shows the report (unit and e2e).
- **Implementation notes:** `concordia package [--target macos|linux] [--loose]`; a Studio skill for the role that ships builds.

## Milestone gate (the executable acceptance test: exact command and what it asserts)
`just gate M19` packages `examples/m2-lamplight` for the host, copies only the bundle into a clean environment (a fresh temporary folder with `PATH`, `HOME` and `SLANG_DIR` reset and the repository out of reach; on Linux CI, a container with only the GPU runtime), and asserts (the replay is recorded first in `concordia run` from scripted input; Lamplight has none checked in):
1. The game starts and plays that replay with no `slangc`, Rust, Node or source assets present.
2. The replay's world hashes match `concordia run`'s.
3. A frame matches `concordia run`'s within the golden tolerance.
4. Two packages of the same project are byte-identical.
5. The bundle contains no source assets, Studio or agent files, and its notices and licence report are complete.
6. **By hand:** the author plays the packaged Lamplight from a double-click on a Mac that has never built the engine.

## Risks & mitigations
- **A shader variant the cook missed** shows up only on a player's machine. Mitigation: the discovery pass, a loud error that names the variant, and the gate playing whole replays.
- **The `slangc` path is baked in at build time** (`SlangToolchain::locate`). Mitigation: the player gets the precompiled-only compiler and no toolchain lookup at all, and a test proves it.
- **Size:** the player carries every engine feature. Mitigation: the report measures it; stripping unused features is a later item.
- **Native modules need Rust at packaging time.** Mitigation: said plainly in the report and docs; WASM modules don't.
- **macOS Gatekeeper** blocks an ad-hoc signed app downloaded from the internet. Mitigation: documented (right-click, Open); notarization is the backlog item that follows.

## Open questions (for 19.0)
1. **Native scripts:** link them into each game's player (recommended), or ship them as dynamic libraries beside a shared player?
2. **A missing shader variant at run time:** fail with an error (recommended), or ship `slangc` in the bundle as a fallback?
3. **Platforms:** macOS on Apple silicon and Linux x86_64 in M19 (recommended), with Windows after its port?
4. **Pack shape:** one archive (recommended, with `--loose` for debugging), or a plain folder?
5. **Which game proves the gate:** Lamplight (recommended), or also the reference port's first level once M5's private gate allows?

## ADRs to write
- ADR-0400: shipping games: the player runtime and cooked packages (Proposed with this plan; decided at 19.0).
- Further numbers from 0401–0419 if 19.0 splits the decision (for example the pack format).

## Effort estimate
~6 weeks (range 4–10). The shader inventory (19.2) is the largest unknown; the rest reuses what exists (the DDC, the static script path, replays, the licence report).
