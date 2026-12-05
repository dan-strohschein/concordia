# ADR-0321: Where unwrapping runs: settings, the uv0/uv1 policy, caching and the report
- Status: Proposed (stub, M15 15.0 refinement, 2026-12-05; completed in 15.2b)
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
7. **Unreal:** "Generate Lightmap UVs" writes channel 1, as we do. Unreal turns it on by default at import with a minimum resolution of 64. We differ on both, by design: lightmaps aren't a goal, and turning generation on by default would change existing artifacts.

## Consequences
To be completed in 15.2b.
