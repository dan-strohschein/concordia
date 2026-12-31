# concordia-package: agent guide

## Purpose
Packaging a game (M19, ADR-0400): the cook (19.3) gathers exactly the derived data a game loads, and the chunked pack (19.4) holds it behind a text `package.ron`. A packaged game reads its assets through `concordia_assets::PackSource` over a `PackSet`, and never imports.

## Public entry points
- `Program::{Player, Server}` (M22 22.4b): `concordia package --server` and `package.build {"server": true}` ship `concordia-server` in a Linux folder (`<game>-<version>-server-linux-<arch>.tar.gz`) with `server.toml` to edit, no shaders, and the backend `none`. A server binary that links the renderer is refused: build it alone, `cargo build --release -p concordia-server --bin concordia-server`.
- Feature `cook` (default): making packages. Without it (a server) only reading them: `open_package`, `PackSet`, `PackedCode`, `unpack_files`.
- `cook(root, &mut AssetDb, &[&dyn CookContributor])` → `Cooked { entries, reach, game, entry_scene }` (`bytes()`); `Reach { files, assets: PackedAssets, stripped, warnings }`. The database must be opened with the project's importers (the tools' `concordia_app::Project`'s `[assets]` module); stale DDC entries are imported again through `AssetDb::artifact_list`.
- `CookContributor` (`name`, `contribute(&Reach, &mut AssetDb) -> Result<Entries, ContributeError>`): adds entries the asset walk can't find. `ShaderContributor` (19.2) is the shaders': it compiles every request `concordia_runtime::shader_requests` lists for the reached materials and effects into `shader/<digest>` entries (`shader_entry`, `SHADER_PREFIX`). Names starting `file/` or `asset/`, `assets.index` and clashes are refused.
- `Reach::script_effects` (19.5, D16): the effects constants in a module's sources and in shipped text describe (`cook/effects.rs`, found by shape in any language, or `include_str!`ed from the project), as effect artifacts; `ShaderContributor` compiles their kernels. A description that doesn't read is a warning.
- Code (19.5, `code.rs`): `PackedCode::read(&PackSet)` → `{ index: CodeIndex, scripts, plugins }`: `script/<module path>` and `plugin/<id>` hold precompiled WASM, `code.index` the native modules (with fingerprints) and plugins the player must link.
- `NativeCode::{Build(PlayerBuild), Linked(descriptions)}` (`native.rs`): a game with native code gets its own player, built by the user's cargo from a generated crate in `<project>/.concordia/player` against the engine checkout (`PlayerBuild::engine`, `$CONCORDIA_ENGINE_SRC`, or the one the packager was built from). `Linked` is for a caller whose player links the code already (in-process tests).
- `plugins.rs` decides which plugins ship: enabled, with a run-time native or WASM module.
- Packs: `pack_bytes`, `write_pack`, `PackFile::open` (memory-mapped), `write_loose`, `LoosePack::open`, the `Pack` trait (`get`, `names`), `PackSet` (`new`, `with`, `open_pack`, `get`, `names`; implements `concordia_assets::PackEntries`), `check_name`, `hash`.
- `package_project(root, &mut AssetDb, out, &PackageOptions { player, native, backend, version, layout, compiler })` → `Packaged`: the whole path for the host (cook, shaders, `package.ron`, the pack, the player binary). The player may be a hard link to the build's own binary: don't edit it. `Packaged::player` is the binary used: the stock one, or the game's own.
- `bundle_project(root, &mut AssetDb, out, &BundleOptions { package, icon, identifier })` → `Bundle { root, executable, archive, packaged, licences, warnings }`: `package_project` laid out for this machine's platform (`src/ship`: macOS `.app` signed ad hoc, Linux folder, Windows folder), with its own copy of the player named after the game, the notices, the licence report and the archive. `Packager` calls it.
- `generate_notices(manifest, package)` (`src/notices`): the third-party notices of what `package` links on this host, from `cargo metadata`, `notices/notices.toml` and the toolchain's standard-library copyright page. `write_player_notices(player, text)` puts them beside a player as `<player>.notices.txt`; `player_notices(player)` reads that file, else generates them from the checkout the player was built in. Whoever builds a player to hand out must write them; building a game's own player (`native.rs`) does.
- `AssetLicences` / `AssetLicence`: the licence of each shipped asset and file (`ASSET-LICENSES.md`), from `LICENSE.md` tables, licence files, sidecar provenance and imports' `license-report.ron`.
- **`Packager`** (19.9, `packager.rs`): the one path behind `concordia package`, `package.build` and the editor's Export; `concordia_app::packager(root)` makes it with the project's importers. `build(&PackageRequest { out, version, dev, loose, warnings })` → `PackageReport`, written to `<out>/package-report.ron` whether or not the build succeeded (`ok`, `error`). `dev` adds `+dev` to the version. It reads `[package]` (`version`, `icon`, `identifier`), which doesn't ship.
- `PackageReport` (`report.rs`): the bundle, executable and archive (relative to `out`), `sizes` by kind (`KindSize`; bytes shared by entries count once), `missing_variants`, `warnings`, `unstated_licences`, `native_code`.
- `StockPlayer::{Given(path), Checked { path, dev }}` (`stock.rs`): resolved only when the game has no native code. `Checked` without a path looks in `$CONCORDIA_PLAYER_DIR`, beside the running program, then in the engine checkout's `target/release`, for `concordia-player` or `concordia-player-dev`, and asks the binary (`--describe-build` → `PlayerInfo`) that it is this version and serves the Engine API exactly for dev builds.
- `PackageModule` (`engine.rs`): `package.build` (`MUTATES`, one worker thread, one build at a time, events on the `package` topic) and `package.report`. Its `out` stays in the project, links followed, and out of hidden folders.
- `PackSet` implements `concordia_shaders::ShaderStore`; `unpack_files(&PackSet, dir)` writes the `file/` entries to the per-user cache a player's engine reads and removes stale ones (`.concordia` stays).
- `PackageManifest` (`package.ron`: `format`, `game`, `version`, `engine_version`, `backend`, `entry_scene`, `packs`; `read`, `write`, `validate`), `write_package(dir, manifest, entries, Layout)` (one base pack: `base.cpak`, or the folder `base` with `Layout::Loose`), `write_pack_as`, `open_package(dir)` → (manifest, `PackSet`). `ENGINE_VERSION`, `PACKAGE_FILE`, `BASE_PACK`.

## The pack format
- **Packed (`.cpak`):** `CPAK\0\0\0\x01`, the unique blobs sorted by blake3 hash (each deflated at level 6, or stored when that doesn't shrink it), a postcard index (names → hash, sorted; blobs → offset, stored and raw length, codec), then a footer: the index's offset and length (u64 LE), its blake3 hash and `CPAKEND1`.
- **Loose:** `pack-index.ron` (names → blake3 hex) and `objects/<hex>` uncompressed.
- **Entry names:** `file/<project path>` (scenes, templates, graphs, input maps, the stripped `concordia.toml`), `asset/<uuid>` and `asset/<uuid>#<sub>` (DDC artifacts), `assets.index` (`PackedAssets`: per asset its path, artifact kinds and sub-asset ids), contributors' own (`shader/…`).

## Invariants
- The same entries always give the same pack bytes: sorted names and blobs, a fixed deflate level, no timestamps. Two cooks of one project are byte-identical.
- Every read checks the entry's blake3 hash (`PackageError::Corrupt` names the entry); a bad header, footer or index hash is `PackageError::Format` at open.
- Later packs overlay earlier ones by entry name; `package.ron` lists plain, distinct pack names, base first.
- No source of an imported asset, no sidecar, nothing under a hidden folder (`.claude`, `.concordia`), the Studio folder (`[studio] dir`), `target` or `node_modules`, and none of the manifest's `[studio]`, `[gen]`, `[import]` or module `source`s ships. Neither does a WASM or native module's build file, nor a plugin's code; a graph module ships as its file (the player compiles it).
- A plugin that doesn't ship stays in the manifest as disabled, so scenes holding its components still open. The shipped `evolve.lock` has only the shipped plugins, without who approved them; unapproved native code stops the packaging.
- The one `unsafe` (`PrecompiledWasm::from_trusted`) relies on `PackSet::get`'s hash check: never pass it bytes from elsewhere.
- Reach: `[scene] main`, the manifest's file names, each `[[scripts.module]] source`'s string literals, every asset registry and the files it and data documents' `source`s name; then each file's string literals (`asset:` references, project paths, `res://` sources, template names) and each artifact's `asset:` references, transitively.

- **Notices never skip:** a linked crate, `-sys` library, `third_party/` crate or font folder with no licence text is `PackageError::Notices`, which names every one.
- **Archives are reproducible:** sorted entries, one fixed time (1980-01-01), owner 0, mode 0755 for the player and 0644 for the rest, whatever the disk says.
- **Reports leak nothing of the author's:** a generator's request and an import report's evidence (it can quote order numbers) stay out of `ASSET-LICENSES.md`.

## How to test
`cargo nextest run -p concordia-package` (`tests/pack.rs` for 19.4, `tests/cook.rs` for 19.3; Lamplight's reach test opens it with `concordia-app`'s importers and imports it into a scratch copy).

The bundle that runs is tested in `concordia-player`'s `tests/bundle.rs` (per platform: Linux needs `xvfb-run` and lavapipe, macOS `codesign`); layouts, archives, the `.exe` icon and the licence sources are unit tests here, for every platform.

## Common tasks
- **A dependency has no licence text:** copy its project's text into `notices/texts/`, then list the crate, the licence it declares and the source in `notices/notices.toml` (and the text in `src/notices/table.rs`).
- **A new vendored library:** add a `[[vendored]]` entry; its version must match its `VENDOR.md`.
- **Ship something the asset walk can't find:** implement `CookContributor` and pass it to `cook` (`ShaderContributor` is the model); give its entries their own prefix.
- **Make a shader variant ship:** list it in `concordia_render::inventory` (or `concordia_runtime::shader_requests` for another crate's kernels), never here.
- **Package a project from a test or tool:** `package_project` with the project's own `AssetDb` (`concordia_app::Project::asset_db`).

## Don'ts
- Don't read a project's sources from a packaged game: go through `PackSource`.
- Don't add a timestamp, an absolute path or a hash-map order to anything packed.

## References
- Bundles: PKWARE's APPNOTE (zip); Microsoft's "PE Format" and icon resource documentation; Apple's Information Property List reference and `codesign(1)`. The default icon (`assets/icon.png`) is our own work, CC0.
- BLAKE3 specification; RFC 1951 (deflate) through `flate2`'s pure-Rust backend; `memmap2`'s documentation. Pack layout designed from the general idea of content-addressed archives (Git's object store). No engine source read.

## Status
M19 19.3 and 19.4 built 2026-12-26 (wave 2). The integration pass (2026-12-27) added the shader contributor, `package_project` and the player's use of the pack. 19.5 (2026-12-27) added game code, plugins and script effects; 19.8 (2026-12-27) platform bundles, notices and the licence report. The CLI and MCP are 19.9's.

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
