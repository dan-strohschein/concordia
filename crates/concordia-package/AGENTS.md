# concordia-package: agent guide

## Purpose
Packaging a game (M19, ADR-0400): the cook (19.3) gathers exactly the derived data a game loads, and the chunked pack (19.4) holds it behind a text `package.ron`. A packaged game reads its assets through `concordia_assets::PackSource` over a `PackSet`, and never imports.

## Public entry points
- `cook(root, &mut AssetDb, &[&dyn CookContributor])` → `Cooked { entries, reach, game, entry_scene }` (`bytes()`); `Reach { files, assets: PackedAssets, stripped, warnings }`. The database must be opened with the project's importers (the tools' `concordia_app::Project`'s `[assets]` module); stale DDC entries are imported again through `AssetDb::artifact_list`.
- `CookContributor` (`name`, `contribute(&Reach, &mut AssetDb) -> Entries`): adds entries the asset walk can't find. **19.2's shader enumerator plugs in here** (entries under `shader/`); names starting `file/` or `asset/`, `assets.index` and clashes are refused.
- Packs: `pack_bytes`, `write_pack`, `PackFile::open` (memory-mapped), `write_loose`, `LoosePack::open`, the `Pack` trait (`get`, `names`), `PackSet` (`new`, `with`, `open_pack`, `get`, `names`; implements `concordia_assets::PackEntries`), `check_name`, `hash`.
- `PackageManifest` (`package.ron`: `format`, `game`, `version`, `engine_version`, `backend`, `entry_scene`, `packs`; `read`, `write`, `validate`), `write_package(dir, manifest, entries, Layout)` (one base pack: `base.cpak`, or the folder `base` with `Layout::Loose`), `write_pack_as`, `open_package(dir)` → (manifest, `PackSet`). `ENGINE_VERSION`, `PACKAGE_FILE`, `BASE_PACK`.

## The pack format
- **Packed (`.cpak`):** `CPAK\0\0\0\x01`, the unique blobs sorted by blake3 hash (each deflated at level 6, or stored when that doesn't shrink it), a postcard index (names → hash, sorted; blobs → offset, stored and raw length, codec), then a footer: the index's offset and length (u64 LE), its blake3 hash and `CPAKEND1`.
- **Loose:** `pack-index.ron` (names → blake3 hex) and `objects/<hex>` uncompressed.
- **Entry names:** `file/<project path>` (scenes, templates, graphs, input maps, the stripped `concordia.toml`), `asset/<uuid>` and `asset/<uuid>#<sub>` (DDC artifacts), `assets.index` (`PackedAssets`: per asset its path, artifact kinds and sub-asset ids), contributors' own (`shader/…`).

## Invariants
- The same entries always give the same pack bytes: sorted names and blobs, a fixed deflate level, no timestamps. Two cooks of one project are byte-identical.
- Every read checks the entry's blake3 hash (`PackageError::Corrupt` names the entry); a bad header, footer or index hash is `PackageError::Format` at open.
- Later packs overlay earlier ones by entry name; `package.ron` lists plain, distinct pack names, base first.
- No source of an imported asset, no sidecar, nothing under a hidden folder (`.claude`, `.concordia`), the Studio folder (`[studio] dir`), `target` or `node_modules`, and none of the manifest's `[studio]`, `[gen]`, `[import]` or module `source`s ships.
- Reach: `[scene] main`, the manifest's file names, each `[[scripts.module]] source`'s string literals, every asset registry and the files it and data documents' `source`s name; then each file's string literals (`asset:` references, project paths, `res://` sources, template names) and each artifact's `asset:` references, transitively.

## How to test
`cargo nextest run -p concordia-package` (`tests/pack.rs` for 19.4, `tests/cook.rs` for 19.3; Lamplight's reach test opens it with `concordia-app`'s importers and imports it into a scratch copy).

## Don'ts
- Don't read a project's sources from a packaged game: go through `PackSource`.
- Don't add a timestamp, an absolute path or a hash-map order to anything packed.

## References
- BLAKE3 specification; RFC 1951 (deflate) through `flate2`'s pure-Rust backend; `memmap2`'s documentation. Pack layout designed from the general idea of content-addressed archives (Git's object store). No engine source read.

## Status
M19 19.3 and 19.4 built 2026-12-26 (wave 2). The player's use of the pack (`player_reads_assets_only_through_the_pack`), the shader contributor and `concordia package` come in the integration pass, 19.5 and 19.9.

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
