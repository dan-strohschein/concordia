# ADR-0386: Material shader graphs
- Status: Accepted (the author's design, built in 18.27a/b, 2026-12-07)
- Date: 2026-12-07
- Builds on: ADR-0068 (the layered material model), ADR-0385 (the material editor), ADR-0073 (per-role tool budgets, amended to 55k for this change)

## Context
ADR-0068's materials are layers (slabs) stacked, blended and covered, with a factor or a texture per input. That is enough for most surfaces, but not for anything computed per pixel: noise-driven wear, a Fresnel rim, a pulsing emission, a tint that differs per object.

The author wants a per-pixel shader graph as part of the material editor (ADR-0385), not as a later milestone: expression nodes whose outputs drive a material's inputs. It must keep the layer model as the base, run the same on the CPU (the path tracer, tests) and the GPU, and never recompile a shader when a value changes.

## Decision
1. **The format.** A graph is the optional `shader` field of a `.material.ron`: `shader: (nodes: {...}, drives: {...})`.
   - `nodes` maps a name to a `Node` (an op from the material library and its inputs). It reuses the script graph's `Node`, `Input` and `Literal` from `concordia-graph`.
   - `drives` maps a material input to a node's output. Keys are `<node>.<field>`: a slab's `base_color` (4), `metallic`, `roughness`, `specular`, `occlusion` (1 each), `normal`, `emissive` (3 each), `emissive_strength` (1) and `transmittance` (3); a blend's `mix`; a coverage's `coverage`. `Material::shader_targets` lists them with their widths.
   - The field is left out of the text when absent, so existing files do not change. The material importer goes to version 4, because its derived data gains the field.
2. **Widths.** Values are float vectors of width 1 to 4.
   - A single number splats into any width. Other widths must match; the error says to split or combine.
   - A generic op works at its widest generic input. Fixed pins take their width or a single number. Point pins take any width, with missing components 0.
   - A drive takes its target's width, a single number, or RGB for a 4-wide colour (alpha 1).
3. **The node library.** 83 ops in 12 families: input, constant, parameter, math, vector, colour, noise, pattern, texture, normal, UV and view. Op names are `<family>.<name>`.
   - Each op is an `OpSpec`: inputs with fallbacks (an unconnected UV pin reads `uv0`, for example), the result width, outputs as selections of the result, a CPU `eval` and a Slang template.
   - **`material.list_nodes`** returns the library in `graph.list_nodes`'s JSON shape, with a slab's drivable fields and their widths, for the editor and agents.
4. **The checker** reports every problem, each at a field path: `shader.nodes.<node>.<pin>` or `shader.drives.<target>`. Refusals from the material API carry a `/material/shader/...` pointer.
   - Bad node names, unknown ops, unknown pins, links to missing nodes or outputs.
   - A required input left unconnected, a texture in a number pin or a number in a texture pin, a text value that is not a texture reference.
   - Mismatched widths, and drives of the wrong width.
   - Unknown drive targets, with the list of known ones.
   - Loops, with their path (`a → b → a`).
5. **`ShaderProgram`** is a checked graph compiled for one material.
   - Only nodes a drive reaches compile, each once, in data order. Every node is still checked.
   - **Values are data.** Every literal becomes a slot, so editing a number never changes the code.
   - `shape()` hashes ops, wiring, widths and fallbacks, but not slot values or texture names.
6. **The CPU evaluator is the oracle.** `ShaderProgram::eval` gives each drive's value. Every op computes the same thing in `eval` and in its Slang template, and a test runs every op on the GPU against the CPU (`every_op_on_the_gpu_matches_the_cpu`).
   - **No NaN or infinity** from finite inputs: division by 0 gives 0, and roots and powers clamp their base at 0.
   - **Noise uses integer hashing** (`lowbias32`) so the CPU and the GPU land on the same lattice: value, gradient, fBm, cellular, checker.
7. **Slang emission.** `emit_slang` writes one generic `shader_run` that fills each drive's value.
   - It imports `shader_lib.slang`, the GPU twin of the crate's helpers. Its functions are prefixed `sg_`, so they never clash with the renderer's.
   - Literals are read as `cx.d.slot(n)` and textures as `cx.d.sample(k, uv)`, through the `IShaderData` interface each caller implements.
   - The generated module is written to `<ddc>/material-shaders/<code hash>/shader_graph.slang`. It is named by a hash of the code itself, so a changed emitter or library never reuses an old file.
8. **CPU application.** `MaterialProgram::driven` applies drives after textures. A drive replaces the field it targets, clamped to that field's range (colours 0 to 1, emission at least 0; non-finite values read 0). A driven occlusion multiplies the occlusion texture's; a driven normal is tangent-space and replaces the normal map's.
9. **The renderer.** `ProgramShape` gains the graph: a shader-graph material always gets a shaped variant, with `SHAPE_SHADER` and the drive table as defines.
   - `forward.slang` runs the graph once per fragment after the mask test. The mask test runs it into a local array, so nothing static is written before `discard`.
   - Drives are applied in `load_closure` (colour and alpha, finish, emission and strength, occlusion, tangent normals, transmittance) and in `run` (mix, coverage), exactly as `MaterialProgram::driven` does.
   - Material rows gain a shader section: per closure its raw emission and strength, then the texture indices, then the slots.
   - **Time** is the world's `SimClock`, carried to the frame's `temporal.w`. The **object random** is `object_random(entity)`, a hash of the entity's id written in the instance's `motion.w`.
10. **The CPU path tracer** evaluates drives at every hit, with UVs, positions, normals, view, time, object random and the graph's textures. Driven normals and occlusion are not traced, just as their maps are not.
11. **Closure budgets.** `fit_budget` never merges a driven node, since its drives would lose their target.

## Consequences
- A material can be procedural without new engine code, and the same file renders the same on the CPU and the GPU.
- Dragging a value in the editor costs a row upload, not a shader compile. Only rewiring makes a new variant.
- Every op needs both halves, a CPU `eval` and a Slang template, plus a test. Adding a node touches the family file, `shader_lib.slang` and `noise.rs` when it needs a helper.
- The shader types raised the tech artist's tool definitions to about 51.4k tokens, so ADR-0073's per-role budget went to 55k. Slimming the definitions is the follow-up.

## Follow-ups
- **The GPU path tracer:** done (18.27c, #475). The kernel evaluates drives per hit as the CPU tracer does; a scene's distinct graphs (by code hash) are included in one dispatcher, `pt_graphs.slang`, compiled once per set of graphs. Its generated files go under the system's temporary folder, like the renderer's without a project DDC.
- **The depth prepass and shadow passes:** done (18.27c, #474). Each pass runs only the drives it reads: the mask (alpha, mix, coverage) in cut-out casters and the depth prepass, plus metallic and transmittance in blended casters, plus normal and roughness in the prepass's normals target. Casters whose drives read the time or the camera redraw every frame. Caster normals are faceted, so a mask that reads the normal can differ slightly from the forward pass.
- **Nodes in the graph tab (18.28):** not started. The editor's layer graph (ADR-0385) does not show shader nodes yet; graphs are written in text or through `material.set`.
- **Docs and the gate (18.29):** not started.
- **Without a project DDC** the renderer writes generated modules under the system's temporary folder instead.

## References (clean-room)
Formulas from public papers and textbooks only; node names are the common vocabulary of node-based material editors. The crate's `AGENTS.md` keeps the list.
- Chris Wellons, "Prospecting for Hash Functions" (2018), `lowbias32`.
- Ken Perlin, "Improving Noise" (SIGGRAPH 2002).
- Steven Worley, "A Cellular Texture Basis Function" (SIGGRAPH 1996).
- Musgrave et al., *Texturing and Modeling: A Procedural Approach* (fBm).
- Christophe Schlick, "An Inexpensive BRDF Model for Physically-based Rendering" (1994).
- Colin Barré-Brisebois and Stephen Hill, "Blending in Detail" (2012).
- ITU-R BT.709 (luma) and the W3C Compositing and Blending spec (screen, overlay).
