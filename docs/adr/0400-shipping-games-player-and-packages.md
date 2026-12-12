# ADR-0400: Shipping games: a player runtime and cooked packages
- Status: Proposed (M19 19.0 decides it with the author; amended 2026-12-11 with the author's decisions D1–D13 in `plans/M19-ship-it.md`)
- Date: 2026-12-06
- Amends: `plans/later-backlog.md` §11 "Cooking and packaging" (moved into M19)
- Builds on: ADR-0044 (assets, sidecars and the DDC), ADR-0061 (native script modules), ADR-0066 (audio playback modes)

## Context
Concordia can make a game but can't hand one to a player. `concordia run` plays a project only on a machine that has the repository:
- **Shaders** compile while the game runs, through `slangc`, which `SlangToolchain::locate` finds under the repository's `target/toolchain/slang` (or `SLANG_DIR`).
- **Assets** are read from source files and their sidecars, with derived data in the project's `.concordia/ddc`.
- **Native gameplay modules** load as dynamic libraries built from the project's source.
- **The binary** is the whole developer CLI: MCP, importers, translation, Studio and file watching.

## Decision (proposed)
1. **A player runtime.** A new crate, `concordia-runtime`, holds the play-time module set and the shared game loop; `concordia-app` builds on it and adds the editor and agent tools. A separate binary, `concordia-player`, links only what a game needs at run time: the engine core, the renderer, physics, audio, input, UI, scripting hosts and replay. It has no MCP server, importers, translators, Studio or file watcher, and it never writes into its install folder.
2. **Cooking.** `concordia package` cooks a project: everything reachable from the manifest's scenes (and assets the manifest lists for loading by name) becomes derived data. Source files, sidecars' editor-only fields, Studio and agent files are left out. Two cooks of the same project are byte-identical.
3. **Precompiled shaders.** The cook compiles every shader variant the game can ask for, for the target's backend (Metal or SPIR-V). The player never runs `slangc`: a missing variant is an error that names it.
4. **Chunked packs.** The cooked data ships as read-only, content-addressed archives listed in a text manifest (`package.ron`): a base pack plus optional ones, so patches and downloadable content later need no new format. M19 writes one pack. It is a build output, not a source format, so it doesn't break the rule that text is the source of truth.
5. **Native code is linked in.** Native gameplay modules and enabled native plugins are statically linked into the game's player binary (the static path ADR-0061 already has), and WASM modules ship precompiled for the target.
6. **Platform bundles.** M19 builds a macOS `.app` (Apple silicon, ad-hoc signed), a Linux x86_64 folder and tarball, and a Windows x86_64 folder and zip (unsigned). Linux and Windows render with Vulkan; D3D12 stays in the later backlog. Packaging is host-only: a CI workflow builds each platform on its own runner. Windows is tested on CI only (software Vulkan) until the engine reaches Unreal parity. Notarization, signing, Steam, crash reporting and cross-compiling stay in the later backlog.
7. **Licences travel with the game.** Every bundle carries a third-party notices file covering the linked crates, vendored C/C++ libraries and bundled fonts, plus the project's asset licence report (M5).

8. **Player data.** Saves, settings and logs live in the platform's per-user folder, and the install folder stays read-only. A small save API (`save.write/read/list/delete`) goes through the Engine API and scripts as commands with an `Actor`. M21 21.26 built the folders, the store and the script side in `concordia-save` (ADR-0445).
9. **No Engine API in release builds.** A packaged game opens no API port. `concordia package --dev` builds one that answers on localhost only, so agents and replay tests can drive the real shipped game.

## Consequences
- A game plays from a double-click on a machine with no Rust, Node, `slangc` or engine source.
- Packaging a game with native modules needs the Rust toolchain on the packaging machine, not on the player's.
- Shader variants become a cook-time inventory; a variant the cook missed fails loudly in testing rather than compiling silently.
- The replay format becomes a cross-check: a packaged game must replay with the same world hashes as `concordia run`.
