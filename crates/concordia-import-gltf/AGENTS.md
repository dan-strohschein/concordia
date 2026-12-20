# concordia-import-gltf: agent guide

## Purpose
The glTF 2.0 importer (`.gltf` and `.glb`): meshes, metallic-roughness materials (each imported as a one-slab `Material`, ADR-0068) and textures, the node hierarchy as a prefab, skins and clips (for M2), lights and cameras (ADR-0044).

## Public entry points
- `GltfImporter` (an `concordia_assets::Importer`), `SUPPORTED_EXTENSIONS`
- `GltfImporter` as `concordia_import_model::OutlineReader` (M5 5.4a): the prefab's node tree (`prefab::tree`, shared with the import), skin joints and clip names
- Re-exported from `concordia-import-model` (where they live since 2.3d): `generate_tangents(&mut MeshData)` (MikkTSpace, glTF UV convention), `load_prefab(&mut AssetDb, &ImportReport)` → `PrefabSummary`

## Invariants
- Sub-asset paths: `mesh/<mesh>/<primitive>`, `material/<name>`, `texture/<image>`, `skin/<index>`, `clip/<name>`, `light/<name>`, `camera/<name>`. Names come from the file (`/` → `_`); missing names use the index and duplicates get `#<index>`.
- Prefab entity ids are UUIDv5(asset id, `entity/node/<name>`), so reordering nodes keeps them. Extra primitives become child entities. The main artifact (`""`) is canonical `.prefab.ron` text.
- Missing normals → area-weighted smooth normals. Missing UVs → zeros. Missing tangents → MikkTSpace with V flipped (glTF V points down); with no UVs, any perpendicular.
- An unsupported extension in `extensionsRequired` is an error naming it; only triangle primitives are imported.
- `companions` (M21 21.1) names every buffer and image URI that is a relative file (percent-decoded, each once, in order); `data:` URIs, URLs with a scheme and rooted paths are not companions. They are part of the import key, watched, and copied with the model by project imports.
- Imports are deterministic.
- Every primitive of a node with a skin gets `Skinned` (`skin/<index>`); clip channels carry their node's name (`target_name`) and clips have no `frame_rate` (glTF has none). Key times stay as authored (2.4.1).

- Format-neutral work (names, the prefab, mesh finishing, texture color spaces) is `concordia-import-model`'s, shared with `concordia-import-fbx`; this crate maps glTF into it.
- Version 5 (M4 4.2): meshes carry `MeshletBlob` v1 in `MeshData::meshlets` as the `meshlets` setting says (per glTF mesh, across its primitives).
- Version 7 (M15 15.2b): each primitive goes through `finish_part` (UVs as `uvs`/`uv1`/`uv_resolution` say, then `finish_mesh`). With default settings every artifact is byte-identical to version 6 (`tests/uvs.rs::default_settings_keep_artifacts_byte_identical` pins every fixture and sample).

## How to test
`just gltf-assets && cargo nextest run -p concordia-import-gltf` (Khronos samples from the pinned commit, plus hand-made fixtures in `tests/fixtures`).

## Common tasks
- **Support an extension:** enable the `gltf` feature, map it in `material.rs` / `mesh.rs`, add it to `SUPPORTED_EXTENSIONS`, and add a fixture test.
- **Add a sample model:** it must be CC0 or CC-BY-4.0 with no mark; add it to `tests/fixtures/gltf-sample-assets/manifest.ron` (with its SHA-256 and attribution) and run `just gltf-assets`.

## Don'ts
- Don't name sub-assets by index when the file has names (ids must survive re-exports).
- Don't commit sample models (they are fetched).

## References
- Khronos glTF 2.0 specification and extension specifications; Morten Mikkelsen, MikkTSpace (`bevy_mikktspace`, Zlib/MIT/Apache); `gltf` crate (MIT/Apache).
- `KHR_texture_transform` (Khronos extension specification): each texture info's offset, rotation, scale and `texCoord` override (M5 5.0).

## Status
M1 phase 1.4; materials as one `Slab` built directly from glTF's factors and textures since M2 2.3c (the artifacts are byte-identical to 2.3b's, so the importer stays at version 2). Its format-neutral code moved to `concordia-import-model` in 2.3d, again byte-identical (every artifact of every sample and fixture hashed before and after), so still version 2. Version 3 in 2.4.1 (ADR-0074): `Skinned` and channel bone names. Version 4 in 2.4.4: clip events from the sidecar's `clip_events` (`concordia_import_model::ModelSettings`). Version 5 in M4 4.2 (meshlets). Version 6 in M5 5.0: each texture slot's `texCoord` set and `KHR_texture_transform` (the extension's own `texCoord` wins; sets past 1 fall back to set 0). M5 5.4a: the outline reader (M21 21.90: it also carries each clip's channels with their source keys, `ModelOutline.clip_channels`, when the buffers are in the file, a data URI or, through `outline_at`, beside it; no artifact changes). Version 7 in M15 15.2b: UV generation at import (ADR-0321).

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
