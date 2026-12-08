# concordia-material-graph: agent guide

## Purpose
Material shader graphs (M18 18.27, ADR-0386): per-pixel expression nodes that drive a material's inputs (a slab's colour, finish, normal, emission and transmittance; a blend's `mix`; a coverage's `coverage`). It owns the format (`ShaderGraph`, the `shader` field of a `.material.ron`), the node library, the checker, the compiled `ShaderProgram`, the CPU evaluator (the oracle) and, from 18.27b, the Slang emitter. It never depends on `concordia-assets`: assets depends on it.

## Public entry points
- `ShaderGraph { nodes: BTreeMap<String, Node>, drives: BTreeMap<String, Input> }`, reusing `concordia-graph`'s `Node`, `Input` and `Literal`. Drive keys are `<material node>.<field>`.
- `ShaderProgram::compile(&graph, &targets)` (targets: drivable `<node>.<field>` → width, from `Material::shader_targets`) → `steps()`, `slots()` (every literal, as data), `textures()`, `drives()`, `shape()` (a hash of the code: everything but slot values and texture names). Errors are `Vec<ShaderError>`, each at `shader.nodes.<node>.<pin>` or `shader.drives.<target>`.
- `ShaderProgram::eval(&ShaderIn, sample)` → `Vec<Driven>`: each drive's value at the target's width.
- `material_library()` → a `concordia_graph::NodeLibrary` in `graph.list_nodes`'s JSON shape (`material.list_nodes`). `ops()` / `op(name)` give the `OpSpec`s: inputs with fallbacks, result width, outputs as selections of the result, CPU `eval` and the `slang` template.
- `noise`: `hash` (lowbias32), `value_noise`, `gradient_noise`, `fbm`, `voronoi`, `checker`.

## Invariants
- **Values** are float vectors of width 1–4. A generic (`Num`) op works at its widest generic input; a single number splats into any width; other widths must match. Fixed pins take their width or a single number. `Point` pins take any width (missing components are 0).
- **Drives** take their target's width, a single number (splat), or RGB for a 4-wide colour (alpha 1).
- Only nodes a drive reaches compile; each compiles once, in data order. Loops are refused with their path.
- **Values are data:** every literal is a slot, so editing a number never changes `shape()` (no recompile on the GPU). Wiring, ops and widths do.
- Every op computes the same thing in `eval` and in its `slang` template; templates name only the op's own inputs (`{pin}`) plus `{G}`/`{T}` (tested). Ops never produce NaN or infinity from finite inputs: division by 0 gives 0, roots and powers clamp their base at 0.
- Noise uses integer hashing so the CPU and GPU agree on the lattice.

## Clean-room sources
Formulas from public papers and textbooks only; node concepts are the common vocabulary of node-based material editors, never another engine's code.
- Hash: Chris Wellons, "Prospecting for Hash Functions" (2018, public domain), `lowbias32`.
- Gradient noise: Ken Perlin, "Improving Noise" (SIGGRAPH 2002): quintic fade, twelve edge gradients.
- Cellular noise: Steven Worley, "A Cellular Texture Basis Function" (SIGGRAPH 1996).
- fBm: Musgrave et al., *Texturing and Modeling: A Procedural Approach*.
- Fresnel: Christophe Schlick, "An Inexpensive BRDF Model for Physically-based Rendering" (1994).
- Normal blending (whiteout): Colin Barré-Brisebois and Stephen Hill, "Blending in Detail" (2012).
- Luma: ITU-R BT.709. Hue rotation: Rodrigues' rotation about the grey axis. Blend modes: the W3C Compositing and Blending spec (screen, overlay) and the "pegtop" soft light.
- Triplanar weights: the same |n|^k weighting as `concordia-material`'s `uv::triplanar_weights`.

## How to test
`cargo nextest run -p concordia-material-graph` (checker, evaluator, library and noise property tests). The material integration lives in `concordia-assets` (`tests/material_shader.rs`) and `concordia-material` (`tests/driven.rs`).

## Common tasks
- **Add a node:** add an `OpSpec` to the family's file in `src/ops/` (inputs with fallbacks, result, outputs, `eval`, `slang`), add any helper to the Slang prelude (18.27b) and to `noise.rs` or the family file, then a value test in `tests/eval.rs`. `tests/library.rs` checks names, docs and templates.
