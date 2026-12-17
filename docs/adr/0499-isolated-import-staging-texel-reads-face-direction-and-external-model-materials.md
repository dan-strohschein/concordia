# ADR-0499: Isolated import staging, texel reads and face direction in translated shaders, and external model materials
- Status: Proposed (M21 21.64, 2026-12-17)
- Date: 2026-12-17
- Builds on: ADR-0441 (Slang materials), ADR-0386 (the material graph and `IShaderData`), M5's import staging

## Context
The reference port's import hit four gaps:
- Materials sharing one generated `.slang` were sometimes `Blocked` ("unexpected end of input", "a Slang material starts with a header block"). Every `import.run` on a project staged into the same `.concordia/import-staging/` folder, rewrote shared files in place, and removed the whole folder when it finished. A concurrent run could read another's half-written file, or lose its own staging.
- The Godot shader translator replaced `textureSize()` and `texelFetch()` with neutral values, and took every face as front-facing.
- A model's `.glb.import` can replace a glTF material with an external `.tres` (`_subresources.materials.<name>`, `use_external`). The import read the `.tres` but drew the surfaces with the default material.

## Decision
1. **Each run stages alone.** `apply` stages under `.concordia/import-staging/<pid>-<run>/` and removes only that folder, then the staging root if it is empty. Each staged file is written whole: a temporary file is renamed over it, and a file that already has the same bytes is left alone.
2. **Texel reads.** `IShaderData` gains `texture_size(k, lod)` (HLSL `GetDimensions`) and `load(k, texel, lod)` (HLSL `Load`, unfiltered), implemented by the forward pass, fog volumes, the path tracer (its texel table), the import check and the test harness. The translator maps 2D `textureSize`/`texelFetch` to them; texture arrays and volumes keep their current mapping.
3. **Face direction.** `IShaderData::front_facing()` (Unreal's TwoSidedSign, `SV_IsFrontFace`). In the forward pass the fragment entries set `g_front` from `SV_IsFrontFace`; passes without faces, and the path tracer, answer true. `FRONT_FACING` maps to it.
4. **External model materials** (Unreal's material slot remapping on import). `ModelSettings.external_materials` holds each enabled `use_external/path` by glTF material name. The model scene declares them as `ext_resource`s and writes `surface_material_override/<k>` on every surface whose part draws that glTF material (`material/<name>`), so the existing surface-override mapping binds them; there is no separate path. A name that no surface draws is reported `Dropped`. Model mesh surface overrides now fill any earlier, unoverridden surface with the default material rather than rejecting the later one.

## Consequences
- Concurrent imports into one project no longer interfere through staging.
- Translated shaders that read texel sizes, fetch texels or shade back faces differently now draw what their code says, with no stand-in note.
- Ported models keep their designer-chosen external materials.
- No interchange, WIT, codec or Engine API change.
