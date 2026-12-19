# ADR-0505: Pixel Depth Offset and clip-space positions
- Status: Proposed (M21 21.71, 2026-12-19)
- Date: 2026-12-19
- Builds on: ADR-0441 (material stages, World Position Offset), ADR-0386 (shader graphs in every pass), ADR-0496 (post-process materials)

## Context
Godot shaders may write `DEPTH` in `fragment()` (impostors: a sphere ray-marched on a box writes the hit's depth) and a clip-space `POSITION` in `vertex()` (a pixel-wide inverted-hull outline; a full-screen quad). The translator kept the surface's own depth and position and reported NeedsAgent. Unreal has no depth or clip-space output; its forms are the material's Pixel Depth Offset (pushes a pixel's depth away from the camera by world units, held at 0 or more) and World Position Offset (a world-space vertex offset).

## Decision
1. **Material output.** `pixel.depth_offset` (`PIXEL_DEPTH_OFFSET`), a 1-wide pixel-stage drive every surface material may drive beside `vertex.world_position_offset`. `ShaderProgram::depth_drive`, `Material::offsets_depth`, and the CPU oracle `MaterialProgram::pixel_depth_offset` (negative held at 0).
2. **Rendering.** A shape with the drive defines `SHAPE_PDO` (the drive's index). Its fragment entries that write depth (`fs`, the prepass's normals and lobes entries, `shadow_cutout_fs`) output `SV_DepthLessEqual`: the device depth of the pixel's world point moved the offset along the view's forward axis (`view_forward`: where clip w grows, else where reverse-Z clip z falls), never nearer than the rasterizer's. Virtual-shadow-map page casters push along their page's depth view (`vsm_depth_view`). Such materials draw their camera depth and shadows through the cut-out passes (as a World Position Offset does) and stay off the meshlet path. The surface cache's capture keeps the rasterized depth.
3. **Godot translation.** `DEPTH = e` lowers to `pixel.depth_offset = max(view depth of device depth e on the pixel's ray − the surface's view depth, 0)` through the camera's inverse projection (`gd_depth_offset`); DEPTH starts as the surface's own device depth. An Info entry says nearer depths are held at the surface's. `POSITION = p` lowers to `vertex.world_position_offset = world(p) − the vertex's world position`, with `world(p)` the inverse projection and view of p divided by w (`gd_clip_world`; exact where w > 0; at or behind the eye the vertex keeps its own place) and the material's bound at its maximum (1000 m), so the mesh is culled as if it could move that far. An Info entry says so.
4. **Full-screen quads.** The PostProcess domain (21.61) carries the Ui inputs and the scene colour, not scene depth or the view transforms; a full-screen quad reading them takes the generic path (a translucent mesh at the near plane, reading the scene depth as translucent surfaces do), noted.

## Consequences
- The NeedsAgent entries for `DEPTH` and `POSITION` are gone; both lower exactly where Godot's own results are in front of the camera.
- Materials with a depth offset lose full early depth testing (conservative depth keeps the "farther only" part) and the meshlet path.
- `PrepassImage.depth` reads the prepass's depth back for tests.
- No interchange, WIT, codec or Engine API change.

## References
Epic's public docs: Material inputs (Pixel Depth Offset, World Position Offset), Post Process Materials. Godot's shading-language docs: spatial `fragment()` `DEPTH`, `vertex()` `POSITION`, `PROJECTION_MATRIX`/`INV_PROJECTION_MATRIX`. Vulkan's `DepthReplacing`/`DepthLess` execution modes and HLSL's `SV_DepthLessEqual` (conservative depth).
