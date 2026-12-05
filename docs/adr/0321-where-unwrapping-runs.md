# ADR-0321: Where unwrapping runs: settings, the uv0/uv1 policy, caching and the report
- Status: Proposed (stub, M15 15.0 refinement, 2026-12-05; completed in 15.2b, 2026-12-05; accepted at the M15 gate)
- Date: 2026-12-05
- Builds on: ADR-0320, M4 4.2's derived cache (`ImportInput::derived`), M4 4.10 document transactions

## Context
UVs have to be generated before `finish_mesh` zero-fills a missing `uv0` and before MikkTSpace and meshlets run. Unwrapping is expensive, so it has to be cached, and an agent needs to be able to ask for it and undo it.

## Decision (approved in outline at 15.0)
1. **At import, once per material part,** through a `UvContext` (like `MeshletContext`) that runs before `finish_mesh`.
2. **The settings** in `ModelSettings`:
   - `uvs: keep | generate_if_missing | regenerate`, for `uv0`; the default is `keep`, and the OBJ importer defaults to `generate_if_missing`;
   - `uv1: keep | generate`, with `keep` as the default;
   - `uv_resolution`, 1024 by default.
   
   With the defaults, every artifact is byte-identical to before.
3. **Generated UVs go to `uv1` unless asked otherwise.** Regenerating `uv0` drops the source's tangents.
4. **Caching:** the unwrap is cached under its own derived key. The key hashes what the unwrap reads, plus the algorithm and library versions, and doesn't depend on the platform. glTF goes to importer version 7 and FBX to 6.
5. **The report:** `ImportReport` gains notes that say which set was generated. `asset.uv_stats` reports the metrics.
6. **Agents:** `asset.unwrap` edits the sidecar through `Engine::write_text` with an actor. The sidecar re-import makes it one undoable step.
7. **Unreal:** "Generate Lightmap UVs" writes channel 1, as we do. Unreal turns it on by default at import with a minimum resolution of 64. We differ on both, by design: lightmaps aren't a goal, and turning generation on by default would change existing artifacts. Godot's Static Lightmaps (`meshes/light_baking = 2`) is the closest import option to Unreal's and maps to `uv1: generate` (15.2c); Godot's default, Static, generates nothing, and neither do we unless asked.

### As built (15.2b)
- **Settings** (`concordia-import-model::ModelSettings`): `uvs` (`UvsMode`), `uv1` (`Uv1Mode`) and `uv_resolution` (`UvResolution`, 16..=16384, the unwrapper's range; default 1024); padding is fixed at 2 texels (`UV_PADDING_TEXELS`). Bad values are refused with an error naming the field. **`ModelSettings::defaults()` doesn't list the three keys**: a fresh sidecar's settings, and so every import key's canonical settings, stay exactly as before. A missing key means its default.
- **OBJ's default** is an override in `ObjImporter`: its `default_settings()` adds `"uvs": "generate_if_missing"`, and its import fills a missing or null `uvs` with it, so sidecars written by OBJ version 1 get it too.
- **Where:** `finish_part(mesh, sub, &UvContext, out)` runs `generate_uvs` and then `finish_mesh` on each material part, in every importer's part builder (glTF primitives, FBX parts, OBJ parts), so it runs before the zero-fill, MikkTSpace and `attach_meshlets`.
- **What it does:** `generate_if_missing` acts when `uv0.len() != positions.len()`; `regenerate` always acts; `uv1: generate` writes `uv1` and leaves `uv0`. Both asked for: one unwrap, used for both sets. Every stream goes through `concordia_unwrap::remap`; the indices come from the unwrap, in the source's triangle order. Writing `uv0` clears the tangents, so MikkTSpace runs again. Streams `finish_mesh` fills anyway (normals, tangents, `uv0`) are dropped when partial; other partial streams are an error, as before. Unreferenced source vertices are dropped (the unwrap's output names only referenced ones).
- **Cache:** a postcard `CachedUnwrap { xref, indices, uvs, charts }` in the `DerivedCache`, keyed by `DdcKey::of("concordia-unwrap", format 1, ALGORITHM_VERSION, resolution, padding, positions, indices)` (little-endian bytes; no platform). An entry that doesn't decode or doesn't fit the mesh is rebuilt.
- **Report:** `ImportOutput` carries `notes` and `uv_provenance` (by sub-path, `concordia_assets::UvProvenance { uv0, uv1: Option<UvGeneration { Filled, Replaced }>, charts, source_vertices, vertices, resolution }`); the import index stores both, so a cache hit reports the same notes. `ImportReport::notes`, `asset.import`'s `notes` (omitted when empty) and `AssetDb::uv_provenance(&AssetRef)` read them. The index's encoding now starts with a magic (`concordia-index-2`): an older index is a miss, and the asset is imported again.
- **Versions:** glTF 7, FBX 6, OBJ 2. The import keys of glTF and FBX files move only by the version; their artifacts are byte-identical (pinned).

## Consequences
- Defaults change nothing: no glTF or FBX artifact or golden changes, and the canonical settings text of every sidecar is the same. One re-import per asset follows the version bumps.
- An OBJ without `vt` now gets a generated `uv0` (and real MikkTSpace tangents); an OBJ with `vt` everywhere is unchanged.
- Generated sets split vertices, so a mesh's meshlet key (positions and indices) changes only when generation is on.
- `DoesNotFit` becomes an import error naming the part and asking for a larger `uv_resolution`.
- The unwrap cache entry survives unrelated setting changes (it hashes only what the unwrap reads), as meshlets do.
- `asset.unwrap` (15.4c) only has to write `uvs`/`uv1` into the sidecar; `asset.uv_stats` (15.4b) reads `AssetDb::uv_provenance`.
