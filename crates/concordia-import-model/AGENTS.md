# concordia-import-model: agent guide

## Purpose
Format-neutral model import shared by the glTF, FBX and OBJ importers: stable sub-asset names, the prefab from a node tree, mesh finishing, texture color spaces, simple materials and skin weight reduction, so every model format produces the same artifacts.

## Public entry points
- `ModelTree` / `ModelNode` / `MeshPart` and `write_prefab` (→ each node's `EntityId`)
- `OutlineReader` / `ModelOutline` (M5 5.4a): a model's node tree, joints and clips without decoding meshes, for scene importers that instance models (Godot's `.glb`); each model importer implements it
- `load_prefab` → `PrefabSummary` / `EntitySummary`, and `load_prefab_doc` (the full `PrefabDoc`)
- `finish_mesh` (bounds, smooth normals, zero UVs, tangents, validation), `generate_tangents` (MikkTSpace, glTF's V-down convention)
- `ModelSettings` (2.4.4): the sidecar `settings` for models: `from_json` (unknown keys refused), `apply(&mut ClipData)` (events by clip name, sorted by time, ties in authored order, validated), `check_clips` (a named clip the file lacks is an error listing its clips)
- `MaterialValues` / `TextureFile` with `import_textures` and `import_materials` (M15 15.2a, moved from the FBX importer): simple PBR values sanitized into one `Slab` per material (`material/<name>`), texture files decoded by first use (`texture/<file stem>`; a missing file warns and the material keeps its factor); FBX and OBJ use them
- `unique_names`, `TextureUsage` (`settings()` for `decode_image`), `reduce_influences`, `MAX_INFLUENCES`, `insert_artifact`
- UV generation (M15 15.2b, ADR-0321): `ModelSettings::{uvs, uv1, uv_resolution}` (`UvsMode`: `keep` | `generate_if_missing` | `regenerate`; `Uv1Mode`: `keep` | `generate`, serialised by `Uv1Mode::name` (15.2c, for interchange lowering); `UvResolution` 16..=16384, default 1024; errors name the field; left out of `defaults()`; defined in `concordia-assets` since 15.4c and re-exported here), `ModelSettings::uv_settings` → `UvSettings`, `UV_PADDING_TEXELS` (2), `UvContext { settings, jobs, cache }`, `generate_uvs(&mut MeshData, &UvContext)` → `Option<UvProvenance>`, and `finish_part(mesh, sub, ctx, out)` (generate, record the notes and provenance, `finish_mesh`), which every importer's part builder calls
- `MeshletMode` (`ModelSettings::meshlets`: `"auto"`, `true`, `false`), `AUTO_MIN_TRIANGLES` (8,192, from `concordia-cluster`), `MeshletContext` and `attach_meshlets(parts, ctx)` (M4 4.2)
- `ModelSettings::lods` (M21 21.89, ADR-0525; off by default, so default sidecars and artifacts keep their keys): `attach_lods` gives every part left without meshlets `MeshData.lods` (`concordia_cluster::build_lods`); the glTF, FBX and OBJ importers call it after `attach_meshlets` (`MeshletContext::lods`).

## Invariants
- A `MeshPart` with a `skin` (`skin/<index>`) gives its renderer entity `Skinned` beside `MeshRenderer` (2.4.1).
- Prefab entity ids are UUIDv5(asset id, `entity/node/<name>`); extra mesh parts are child entities `entity/node/<name>/primitive/<p>`. The prefab is canonical `.prefab.ron` text at sub-path `""`. A node reached twice, or a child index out of range, is an error.
- Names: the source name, or the index when missing; duplicates get `#<index>`; `/` becomes `_`.
- Influences: the four largest finite, positive weights, normalized; ties keep the lower joint; none → joint 0 fully.
- The glTF importer's artifacts were byte-identical before and after moving this code here (2.3d), and the FBX importer's after the material mapping moved (M15 15.2a).
- UV generation runs per material part before `finish_mesh` (so before the zero-fill, MikkTSpace and meshlets). `generate_if_missing` acts when `uv0.len() != positions.len()`; `regenerate` always acts and clears the tangents; `uv1: generate` leaves `uv0` as it was; both share one unwrap. Every stream goes through `concordia_unwrap::remap`, triangles keep their order, unreferenced vertices are dropped. The unwrap is cached in the `DerivedCache` under a key of positions, indices, resolution, padding, `ALGORITHM_VERSION` and a format version (platform-independent); an entry that doesn't decode or fit is rebuilt. `DoesNotFit` asks for a larger `uv_resolution`.
- Meshlets are decided per mesh, over all its material parts: `auto` builds for static meshes with more than 8,192 triangles; `true` is an error on a skinned mesh; each part's blob comes from the `DerivedCache` when it decodes, else is built with the default settings and cached (M4 4.2, ADR-0100).

## How to test
`cargo nextest run -p concordia-import-model` (`tests/uvs.rs`: UV generation); the glTF, FBX and OBJ importer tests cover it end to end.

## Common tasks
- **A new model importer:** read the format into a `ModelTree` and `MeshData` streams (UVs V-down), then call `write_prefab`, `finish_mesh` and `reduce_influences`.

## Don'ts
- Don't change id derivation or names: they keep imported ids stable across re-imports.

## References
- M21 21.102 (ADR-0537): `sample_rate` bakes every clip through `concordia_anim::bake_clip`. Epic's public docs (FBX import options, Custom Sample Rate) and Godot's class reference (`ResourceImporterScene` `animation/fps`); the bake's grid measured on Godot 4.6.3. No engine source was read.
- The UV unwrap itself is `concordia-unwrap` (its references: Lévy et al. 2002, Sander et al. 2001/2003, Jylänki 2010); this crate only calls it. Unreal's public "Generate Lightmap UVs" documentation for the destination channel (ADR-0321).
- Morten Mikkelsen, MikkTSpace (`bevy_mikktspace`, Zlib/MIT/Apache); Khronos glTF 2.0 specification (UV convention, skins).

## Status
M2 phase 2.3d (moved out of `concordia-import-gltf`); `MeshPart::skin` and `Skinned` in 2.4.1; `load_prefab_doc` reads through `AssetDb::load_prefab_doc`; `ModelSettings` (sidecar `clip_events`, validated and sorted, unknown clips refused) in 2.4.4. M5 5.1: prefab ids through `concordia_core::id::name_based`. M5 5.4a: `OutlineReader`/`ModelOutline`.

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
