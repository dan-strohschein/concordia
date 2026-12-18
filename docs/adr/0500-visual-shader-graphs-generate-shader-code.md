# ADR-0500: VisualShader node graphs generate shader code
- Status: Proposed (M21 21.65, 2026-12-18)
- Date: 2026-12-18
- Builds on: ADR-0441 (Slang materials from Godot shaders), ADR-0386 (the material graph)

## Context
A Godot `ShaderMaterial` may draw with a `VisualShader`: a node graph saved as `nodes/<stage>/<id>/node` sub-resources and `nodes/<stage>/connections` quadruples (`from, from_port, to, to_port`), with no `code`. The importer read only `code`, so every such material fell back to a stand-in guessed from its uniform names ("a VisualShader node graph: not translated"), and the textures those graphs name were never imported. The reference port has ten such materials.

Godot itself treats a VisualShader as a code generator: each node class writes a piece of its shading language, and the result is compiled like any `.gdshader`. The engine already translates that language to a Slang material and a material-graph stand-in (ADR-0441), including uniforms, textures, render modes, the vertex and light stages and the scene reads.

## Decision
1. **Generate, then translate.** `concordia-import-godot::shader::visual::generate` reads a VisualShader's graphs (vertex, fragment and light; spatial and canvas_item modes) and writes shading-language code; `ShaderSource::of` uses it when the resource has no `code`. The existing translator then lowers it. There is no second lowering path to the material graph: the translator's stand-in is the material graph, as for hand-written shaders.
2. **Nodes the output reaches**, in dependency order. Each output port becomes a local, unless it is a plain name or literal. Expanded output ports (`expanded_output_ports`) add one float port per component right after the vector port, as Godot numbers them. A connection converts between port types as Godot does (truncate, pad with zeros, splat a scalar, `float()`/`bool` casts).
3. **Mapped node classes** (from Godot's public class docs): `Input`, every scalar/vector/colour/bool/transform constant, float/int/uint/bool/colour/vec2/vec3/vec4 parameters (hints, defaults, `instance`/`global` qualifiers), `Texture2DParameter` (type, default colour, filter, repeat and screen/depth/normal-roughness sources), `Texture` (its own texture, screen, depth, normal-roughness, canvas textures, a sampler port; `textureLod` when the LOD is connected), `FloatOp`, `IntOp`, `VectorOp`, `FloatFunc`, `VectorFunc`, `ColorOp` (screen, difference, darken, lighten), `UVFunc`, `Clamp`, `Step`, `SmoothStep`, `Mix`, `DotProduct`, `VectorLen`, `VectorDistance`, `VectorCompose`, `VectorDecompose`, `Compare`, `If`, `Switch`, `Remap`, `Fresnel`, `Billboard`, `ProximityFade`, `LinearSceneDepth`, `Expression`, `GlobalExpression`, `Reroute`, plus `Comment`/`Frame` (ignored).
4. **One unknown node never drops the material.** A node class that isn't mapped, an unknown enum value, a cycle or an unknown port stands in as the zero of each input it feeds. Each is a `NeedsAgent` report entry (`visual_shader_node`) naming the node class and its `nodes/<stage>/<id>`, with zeros as the fallback. A mode other than spatial or canvas_item (particles, sky, fog) isn't generated; the material keeps its stand-in and the reason names the mode.
5. **Node textures are imported.** A `Texture` node's own texture becomes the default of its generated sampler uniform (`tex_<stage>_<id>`); a material's `shader_parameter/*` still overrides it. An embedded texture (a `GradientTexture2D`, a `CurveTexture`) isn't an image file and is reported.
6. Render modes come from `modes/<group>` (an index into Godot's mode list) and `flags/<name>`.

## Consequences
- VisualShader materials import as Slang materials with real stand-ins, and their textures come along.
- The output-port order is Godot 4.5's (with `bent_normal_map`); a graph saved by an older Godot that writes fragment outputs past `normal_map_depth` lands one port off. The reference port is Godot 4.6.
- Reports on the translated code cite lines of the generated code, not graph nodes; graph-level problems cite nodes.
- No interchange, WIT, codec or Engine API change.
