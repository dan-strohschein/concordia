# ADR-0487: Explicit texture levels and gradients, and billboards, in translated shaders
- Status: Proposed (M21 21.52, 2026-12-15)
- Date: 2026-12-15
- Builds on: ADR-0386 (material graphs), M21 21.13 (the material vertex stage, World Position Offset), M21 21.14b (the gdshader translator), M21 21.40 (texture arrays)

## Context
The reference port's import report still listed two shader gaps:

1. **`textureLod` and `textureGrad`** (18 uses each). The translation read them as plain `texture()` and noted that the hardware picks the level. A texture read in `vertex()` was refused outright, because the material context offered only an implicit-level sample, which needs pixel-stage derivatives. Unreal's Texture Sample node has a MipValueMode: MipLevel samples at a given level, and Derivative samples with explicit UV gradients. A sample at a given level is legal in the vertex stage.
2. **`MODELVIEW_MATRIX` written** (13). Godot shaders billboard a mesh by replacing the model-view matrix in `vertex()`, usually as `VIEW_MATRIX * mat4(INV_VIEW_MATRIX[0], INV_VIEW_MATRIX[1], INV_VIEW_MATRIX[2], MODEL_MATRIX[3])`. The translation dropped the write and placed the mesh as usual. Unreal billboards a mesh through World Position Offset (the camera-facing material functions).

## Decision
1. **`IShaderData` gains `sample_level(k, uv, lod)` and `sample_grad(k, uv, dx, dy)`.**
   - The forward pass implements them with `SampleLevel` / `SampleGrad` (no mip bias: the level is the shader's).
   - Fog volumes implement them in compute. The path tracer has one level per texture, so it reads that level. The import check and the material-graph test data implement them too.
   - `shader_lib` gains `sample_layer_level` and `sample_layer_grad` for packed texture arrays. Gradients are scaled into the packed texture's V. The gutters (21.44) keep layers apart up to the last mip.
   - The translator lowers `textureLod` and `textureProjLod` to `sample_level`, and `textureGrad` to `sample_grad`, with no note.
   - These reads don't mark the code pixel-only. The material graph's vertex-stage check (`TEXTURE_SLANG`) matches only implicit-level samples, so a `vertex()` displacing vertices by `textureLod` now runs as a World Position Offset.
2. **A replaced `MODELVIEW_MATRIX` places the mesh through the World Position Offset.**
   - When `vertex()` writes `MODELVIEW_MATRIX` (and not `world_vertex_coords`), the vertex entry returns `(INV_VIEW_MATRIX · MODELVIEW_MATRIX · VERTEX) − world`. This is Godot's own placement, brought back to the world. It is general: it is not limited to the usual billboard pattern.
   - Every pass that places vertices runs the offset (21.13), so shadows and motion vectors follow it.
   - The material's bound is `BILLBOARD_WPO_BOUND` (4 m): turning moves a vertex at most twice its distance from the pivot.
   - The write is noted as Approximated: normals aren't turned, and a quad over 2 m from its pivot is clamped.
   - With `world_vertex_coords`, the replaced matrix is noted as NeedsAgent and the mesh is placed as usual.

## Consequences
- The port's `textureLod` and `textureGrad` reads, and its billboards, translate without notes beyond the bound.
- Vertex shaders that read heightmaps at a level now move vertices instead of being refused.
- Open:
  - Shadow passes see the shadow view's matrices, so a billboard faces the light there, as Unreal's camera-facing offset does without a main-camera input. The previous frame's offset, used for motion vectors, uses the current view.
  - The CPU stand-in doesn't follow `textureLod` / `textureGrad`. It stays Approximate for shaders using them.
  - Particle death and collision events (Niagara's event handlers), Godot's `sub_emitter` and Nova's `follow_emitter` remain open. So do `CUSTOM1`–`CUSTOM3`.
