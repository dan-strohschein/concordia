# ADR-0501: Shader translation fidelity: written normals, light() inputs, HDR colours and separate roughness maps
- Status: Proposed (M21 21.66, 2026-12-18)
- Date: 2026-12-18
- Builds on: ADR-0441 (Slang materials from Godot shaders), ADR-0386 (the material graph), ADR-0440 (script assets)

## Context
The reference port's import still approximated six things the engine could do faithfully:
- A `NORMAL` written in `fragment()` was dropped (the mesh's normal shaded the surface), because the slab's normal input is tangent-space and the shader context had no tangent frame.
- A `vertex()` that moves vertices and writes `NORMAL` lost the normal: the World Position Offset moves positions only.
- A `light()` reading a varying (five materials read `direct_gain`, set in `fragment()`) or sampling a texture (directly or through a function) was left out, so those surfaces fell back to standard lighting.
- An unlit material's base colour above 1 was clamped.
- A script-built material could take only glTF's packed metallic-roughness texture (port gap 96).
- An exported `Color` field never lowered (`{"godot": "Color(...)"} has no engine value`).

## Decision
1. **Written normals, Unreal's model.** Unreal's Normal input with Tangent Space Normal off takes a world-space normal; beside World Position Offset a material outputs the matching Normal. The shader context (`ShaderIn`) gains `tangent` (world xyz, bitangent sign w; zero where a pass has none), filled from the vertex tangent in the forward pass (`UvPoint.tangent`). The translator projects a written view-space `NORMAL` into the exact vertex frame the forward pass reads the normal input in (`gd_frame_normal`, the same Gram-Schmidt frame as `tangent_normal`) and drives the slab normal; a `NORMAL_MAP` written too perturbs it as Godot applies one over a written normal. A `NORMAL` written in `vertex()` (model space, or world with `world_vertex_coords`) becomes `fragment()`'s view-space `NORMAL` in the pixel entry, which runs `vertex()` per pixel, and drives the surface the same way.
2. **light() inputs.** The engine already has the hook: the material's light function (ADR-0441, Unreal's nearest equivalent being a custom shading model). Varyings are passed to it: the pixel entry keeps its varyings in a module static (`gd_light_vy`) after `fragment()`, and `material_light` hands them to `light()` read-only; the forward pass runs the light function after the pixel entry in the same invocation. Textures: the light stage has no derivatives, so `texture()` in `light()` reads the full-size level (`sample_level` 0, as the engine's own ramp textures are read per light; reported Approximated); a function `light()` calls samples at that level while a module flag (`gd_light_pass`) is set by `material_light`, and as before otherwise. Derivatives and scene reads in `light()` still keep it out.
3. **Unlit HDR base colours.** An unlit material draws base plus emission (Unreal: an Unlit material's Emissive Color takes HDR). Its base colour above 1 is clamped to 1 and the excess becomes its emission, read through the base texture, so the drawn colour is exact; reported Info. A lit material (the base colour is a reflectance) or one that already emits keeps the clamp report.
4. **Separate roughness and metallic maps for scripts** (gap 96; Unreal's separate Roughness and Metallic texture parameters). `material::pack_metallic_roughness` packs two images, each read through a `TextureChannel` (Godot's `TextureChannel`, gray the mean), into the slab's metallic (B) roughness (G) image; `RunCtx::create_metallic_roughness_texture` does it for imported textures and creates a transient texture for `material::metallic_roughness_texture`. No slab, GPU or host change: the importer already packs StandardMaterial3D's maps this way.
5. **Exported colours** lower as their four components, as Godot holds them (unclamped; an HDR colour keeps its values above 1), matching the translator's `Color` = `[f32; 4]`.

## Consequences
- Written normals, toon/cel `light()` functions with varyings and ramp textures, unlit HDR colours and exported tints import without NeedsAgent entries.
- `vertex()`'s normal is evaluated per pixel at the interpolated vertex inputs: exact where it is affine in them, smoother otherwise.
- A function sampling a texture costs a branch when the shader has a `light()`.
- `ShaderIn` and `UvPoint` gain a field (every constructor fills it). No interchange (1.48 stays), WIT, codec or Engine API change.
