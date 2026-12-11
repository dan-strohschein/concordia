# concordia-material-graph: agent guide

## Purpose
Material shader graphs (M18 18.27, ADR-0386): per-pixel expression nodes that drive a material's inputs (a slab's colour, finish, normal, emission and transmittance; a blend's `mix`; a coverage's `coverage`). It owns the format (`ShaderGraph`, the `shader` field of a `.material.ron`), the node library, the checker, the compiled `ShaderProgram`, the CPU evaluator (the oracle) and, from 18.27b, the Slang emitter. It never depends on `concordia-assets`: assets depends on it.

## Public entry points
- `ShaderGraph { nodes: BTreeMap<String, Node>, drives: BTreeMap<String, Input> }`, reusing `concordia-graph`'s `Node`, `Input` and `Literal`. Drive keys are `<material node>.<field>`.
- `ShaderProgram::compile(&graph, &targets)` (targets: drivable `<node>.<field>` → width, from `Material::shader_targets`) → `steps()`, `slots()` (every literal, as data), `textures()`, `drives()`, `shape()` (a hash of the code: everything but slot values and texture names), `per_frame(drive)` (whether a drive reaches the time, the camera or the view: the renderer redraws such shadows every frame). Errors are `Vec<ShaderError>`, each at `shader.nodes.<node>.<pin>` or `shader.drives.<target>`.
- `ShaderProgram::eval(&ShaderIn, sample)` → `Vec<Driven>`: each drive's value at the target's width.
- `material_library()` → a `concordia_graph::NodeLibrary` in `graph.list_nodes`'s JSON shape (`material.list_nodes`). `ops()` / `op(name)` give the `OpSpec`s: inputs with fallbacks, result width, outputs as selections of the result, CPU `eval` and the `slang` template.
- `noise`: `hash` (lowbias32), `value_noise`, `gradient_noise`, `fbm`, `voronoi`, `checker`.
- **The vertex stage (M21 21.13, ADR-0441):** `Stage::of(target)` (targets under `vertex.` run per vertex), `WORLD_POSITION_OFFSET` (`vertex.world_position_offset`, 3 wide, world space). `ShaderProgram::vertex_drive()`, `reached(roots)` (steps a set of arguments reaches; `per_frame` walks it), `eval_offset(&ShaderIn, bound)` (only the steps the offset reaches, its length clamped by `clamp_length` exactly as `sg_clamp_length`), `OpSpec::pixel_only()` (ops sampling a texture, `scene`-family ops, derivatives). The checker refuses a pixel-only op a vertex drive reaches, at its node, naming the stage. With a vertex drive `emit_slang` also writes `float3 shader_wpo<D>(ShaderCx<D>)` (the offset's steps, clamped by `cx.d.slot(SHADER_WPO_BOUND)`, the slot after the literals, which `concordia-material`'s rows fill with the material's bound) and `shader_run` computes only what the pixel drives reach (the offset's slot is written 0); a graph without one emits exactly as before.

- **Slang materials (M21 21.14a, ADR-0441), `slang` module:** a hand-written `.slang` file whose GPU code replaces the generated graph. Types: `SlangHeader { parameters, drives, per_frame, max_world_position_offset }` (the file's `/* concordia:material ( ... ) */` RON block; `HEADER_START`/`HEADER_END`, `header_block`), `SlangParam { default: ParamValue, label, docs, min, max }`, `ParamValue` (`Float`, `Vec2`, `Vec3`, `Vec4`, `Color`, `Texture`), `SlangModule { file, code, header }` (`per_frame()`: declared or reading `cx.i.time`/`camera`/`view`; `values(overrides)`), `StandIn` (`Matches { tolerance }` or `Approximate { reason }`; `tolerance()`), `SlangProblem { file, line, col, message }`, and the `SlangCompile` trait (the renderer implements it over `slangc`). `SlangModule::check(&targets)` refuses: drives missing from the drive table, declared twice or not a Slang field (`<node>_<field>`, `drive_field`); a missing or undeclared `material_pixel` / `material_vertex` (`PIXEL_SIGNATURE`, `VERTEX_SIGNATURE`); a pixel drive never written; texture samples or derivatives in `material_vertex`'s body (`pixel_only_code`, the 21.13 rule shared with `OpSpec::pixel_only`); imports other than `shader_lib` and `#include`; bad parameter names, non-finite defaults, ranges off a `Float`, a bound outside 0..=1000. Comments and strings are blanked first (offsets kept), so every problem has a real line. `ShaderProgram::with_slang(module, overrides)` binds a compiled stand-in graph: the parameters take the first slots (name order; textures the first texture indices), the stand-in's literals and textures shift after them, the stand-in must drive exactly the declared targets (`SlangBindError`), and `slang()` returns the `SlangPart` (file, code, `ParamSlot`s, per-frame). `ShaderGraph::with_parameters(values)` sets each `param.*` node named like a parameter, so the stand-in follows overrides. `emit_slang` of a Slang program writes the same module layout as a graph (`SHADER_DRIVES`, `SHADER_TEXTURES`, `shader_run`, `SHADER_WPO_BOUND`, `shader_wpo`) plus `MaterialParams`, `MaterialDrives` and `material_params`, with the source pasted under `#line 1 "<file>"`; `emit_stand_in_slang` emits the graph alone (the path tracer's kernels run it). `shape()` hashes the part's file, code and parameter kinds, never values. `shaders/shader_check.slang` is the import-time compile harness (`check_pixel`, and `check_vertex` under `SHAPE_WPO`).

## Invariants
- **Values** are float vectors of width 1–4. A generic (`Num`) op works at its widest generic input; a single number splats into any width; other widths must match. Fixed pins take their width or a single number. `Point` pins take any width (missing components are 0).
- **Drives** take their target's width, a single number (splat), or RGB for a 4-wide colour (alpha 1).
- Only nodes a drive reaches compile; each compiles once, in data order. Loops are refused with their path.
- **Values are data:** every literal is a slot, so editing a number never changes `shape()` (no recompile on the GPU). Wiring, ops and widths do.
- Every op computes the same thing in `eval` and in its `slang` template; templates name only the op's own inputs (`{pin}`) plus `{G}`/`{T}` (tested). Ops never produce NaN or infinity from finite inputs: division by 0 gives 0, roots and powers clamp their base at 0.
- Noise uses integer hashing so the CPU and GPU agree on the lattice.
- **Per-instance data (M21 21.10, `instance.rs`):** `instance.float/vec2/vec3/color` nodes declare per-instance parameters (name = node name, default = the literal `value`, never a link; at most `MAX_INSTANCE_PARAMS`); `input.instance_custom` reads the custom data.
- **Matrices (M21):** `ShaderIn` carries the instance's `model` and `model_normal`, the camera's `view_matrix`, `inv_view_matrix`, `projection` and `inv_projection` (columns; in Slang a column per row, so `mul(v, m)` is m · v) and the `viewport` in pixels; defaults are the identity and 1×1. `input.object_world_position`, `input.camera_direction`, `input.view_size` and the `transform.*` ops (`ops/transform.rs`) read them; the camera's are per-frame inputs (`PER_FRAME_INPUTS`).
- **Vertex colour (M21 21.13 follow-up):** `input.vertex_color` (Unreal's VertexColor; outputs `out`, `rgb`, `a`) reads `ShaderIn::color` / `cx.i.color`, the mesh's linear RGBA vertex colour; `ShaderIn::default()` and every caller give white for a mesh without one. The block is row 0 custom data, then the parameters in compile order; `IShaderData::instance(k)` reads it on the GPU, `ShaderIn::instance` on the CPU. Defaults are not slots, and a graph with no instance op emits exactly the code it did before.
- **Scene reads (M21 21.15, `ops/scene.rs`):** the pixel-only `scene` family: `scene.screen_uv` (0..1 from the top left), `scene.pixel_position`, `scene.color` (exposed linear HDR behind the pixel at `uv` (default: the pixel's own) + `offset`), `scene.depth` (linear view depth of the opaque depth there), `scene.pixel_depth` and `scene.depth_fade`. The CPU reads them through `SceneSource` (`eval_in`; `eval` passes `NoScene`: black and device depth 0, which linearises to the far plane), the GPU through `IShaderData::scene_color/scene_depth` and `ShaderIn::pixel`. `ShaderProgram::scene_reads()` unions the steps' reads with hand-written Slang's `scene_color(`/`scene_depth(` calls; `stage::SCENE_SLANG` keeps them out of the vertex stage. Only translucent materials may read colour or depth (`concordia-assets` refuses the rest).

- A Slang material's values are data like a graph's: overriding a parameter never changes its generated code; editing the `.slang` does.

## References
- The Slang material (M21 21.14a): Epic's public "Custom Material Expressions" documentation (behaviour only: hand-written shader code inside a material) and the Slang language reference (generics, interfaces, `#line`). No engine code read.
- World Position Offset (M21 21.13): Epic's public "World Position Offset" and "Max World Position Offset Displacement" material documentation (https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-material-properties: behaviour only: an offset added to each vertex's world position after skinning, bounded for culling); Godot's public spatial shader reference (`vertex()`: `VERTEX`, `NORMAL`, `TIME`). No engine code read.
- Per-instance material parameters (M21 21.10): Godot's public shading-language reference (https://docs.godotengine.org/en/stable/tutorials/shaders/shader_reference/shading_language.html: `instance uniform`, `INSTANCE_CUSTOM`) and `GeometryInstance3D` class reference (`instance_shader_parameters/*`, `set_instance_shader_parameter`); Epic's public "Per-Instance Custom Data" and Material Instance documentation, concepts only. No engine code read.
- Shader matrices (M21, the model/view/projection follow-up): Epic's public material expression references for Transform, ObjectPositionWS, CameraVectorWS and ViewSize (behaviour only: spaces and what each reads); Godot's public spatial shader reference (`MODEL_MATRIX`, `MODEL_NORMAL_MATRIX`, `VIEW_MATRIX`, `INV_VIEW_MATRIX`, `PROJECTION_MATRIX`, `INV_PROJECTION_MATRIX`, `VIEWPORT_SIZE`, `CAMERA_DIRECTION_WORLD`, view-space `VERTEX`/`NORMAL`/`VIEW` in `fragment()`). No engine code read.
- Vertex colour (M21 21.13 follow-up): Epic's public material expression reference for VertexColor (https://dev.epicgames.com/documentation/en-us/unreal-engine/vertex-color-material-expression-in-unreal-engine: behaviour only: the mesh's per-vertex RGBA, white where a mesh has none); Godot's public spatial shader reference (`COLOR` in `vertex()` and `fragment()`); the glTF 2.0 specification's `COLOR_0`. No engine code read.
Formulas from public papers and textbooks only; node concepts are the common vocabulary of node-based material editors, never another engine's code.
- Hash: Chris Wellons, "Prospecting for Hash Functions" (2018, public domain), `lowbias32`.
- Gradient noise: Ken Perlin, "Improving Noise" (SIGGRAPH 2002): quintic fade, twelve edge gradients.
- Cellular noise: Steven Worley, "A Cellular Texture Basis Function" (SIGGRAPH 1996).
- fBm: Musgrave et al., *Texturing and Modeling: A Procedural Approach*.
- Fresnel: Christophe Schlick, "An Inexpensive BRDF Model for Physically-based Rendering" (1994).
- Normal blending (whiteout): Colin Barré-Brisebois and Stephen Hill, "Blending in Detail" (2012).
- Luma: ITU-R BT.709. Hue rotation: Rodrigues' rotation about the grey axis. Blend modes: the W3C Compositing and Blending spec (screen, overlay) and the "pegtop" soft light.
- Triplanar weights: the same |n|^k weighting as `concordia-material`'s `uv::triplanar_weights`.
- SceneColor and SceneDepth (M21 21.15): Epic's public material expression references for SceneColor, SceneDepth, PixelDepth, DepthFade, ScreenPosition and PixelPosition (https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-material-expressions-reference: behaviour only: the opaque scene behind a translucent surface, its depth, read with an offset; readable by translucent materials only); Godot's public spatial shader reference and "Screen-reading shaders" tutorial (https://docs.godotengine.org/en/stable/tutorials/shaders/screen-reading_shaders.html: `hint_screen_texture`, `hint_depth_texture`, `SCREEN_UV`, `FRAGCOORD`, the NDC to linear depth idiom through `INV_PROJECTION_MATRIX`) and the Godot 4.3 reverse-Z blog post. No engine code read.

## How to test
`cargo nextest run -p concordia-material-graph` (checker, evaluator, library and noise property tests). The material integration lives in `concordia-assets` (`tests/material_shader.rs`) and `concordia-material` (`tests/driven.rs`).

## Common tasks
- **Add a node:** add an `OpSpec` to the family's file in `src/ops/` (inputs with fallbacks, result, outputs, `eval`, `slang`), add any helper (prefixed `sg_`) to `shaders/shader_lib.slang` and to `noise.rs` or the family file, then a value test in `tests/eval.rs`. `tests/library.rs` checks names, docs and templates.

## Don'ts
- Don't bake a literal into generated code: literals are slots, so editing a value never recompiles (`the_code_depends_only_on_the_shape`).
- Don't add an op without both halves: its CPU `eval` is the oracle the GPU must match (`every_op_on_the_gpu_matches_the_cpu`).
- Don't name a `shader_lib.slang` function without the `sg_` prefix: it is imported beside `material.slang` and the renderer's shaders.
- Don't copy another engine's node code; record each formula's public source under References.

## Status
M18 18.27a: format, library, checker and CPU evaluator. 18.27b: the Slang emitter and `shader_lib.slang`, used by `concordia-render`'s forward shader and the CPU path tracer.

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
