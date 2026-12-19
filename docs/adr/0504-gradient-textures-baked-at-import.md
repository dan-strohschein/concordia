# ADR-0504: Gradient textures baked at import
- Status: Proposed (M21 21.70, 2026-12-18)
- Date: 2026-12-18
- Builds on: ADR-0494 (noise textures baked to textures), ADR-0500 (VisualShader graphs generate shader code)

## Context
The reference port's VisualShaders sample `VisualShaderNodeTexture`s whose texture is an embedded `GradientTexture2D` (a sub-resource, not an image file). The importer could only bind image files, so the sampler read its default and the import kept a NeedsAgent entry. Unreal has no gradient texture resource; its answer is a texture rendered from a gradient (or a curve atlas row). Baked textures (21.59) were grey levels only.

## Decision
1. **Interchange (1.50).** `IxBakedTexture.rgba: Option<IxTextureUsage>`: when set, `levels` holds RGBA (four bytes a texel), written as a PNG decoded for that usage (sRGB for `Color`). Omitted, it stays grey levels. Lowering binds a material texture slot whose texture's asset is a baked texture to the baked PNG's asset (`Assets::baked_of`), decoded as it was baked.
2. **Godot import.** `GradientTexture1D` and `GradientTexture2D` (`map/world/gradient_texture.rs`) are baked from Godot's class reference: the `Gradient`'s points (sorted by offset), sampled at each texel centre along the fill (`fill` linear, radial or square from `fill_from` to `fill_to`; `repeat` none, repeat or mirror; a 1D texture is a linear row), interpolated by `interpolation_mode` (linear, constant, cubic as Catmull-Rom) in `interpolation_color_space` (sRGB, linear sRGB, Oklab). They are baked where a Slang material binds them: a VisualShader node's own texture and a `ShaderMaterial` texture parameter, with the uniform's hint as the usage. The first bake of a resource is kept.
3. **Reuse.** The gradient points are read by the particle importer's `stops` (its colour ramps convert the same points to linear stops); `IxTextureUsage::decode` replaces the two hand-written usage mappings in lowering.

## Consequences
- A gradient a `StandardMaterial3D` slot names is still reported as not an image file (no slot there takes a baked texture yet).
- `use_hdr` gradients are clamped to 8 bits.
- Interchange 1.50; no WIT, codec or Engine API change.
