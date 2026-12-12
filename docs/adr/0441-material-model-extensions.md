# ADR-0441: Material model extensions
- Status: Proposed (M21 21.0, 2026-12-09). Kept Proposed at the M21 gate (21.23, 2026-12-12): items 1, 3, 5, 6 and 7 are built, but item 2's meshlet path does not follow the offset yet, and item 4's extraction of constant shader source from scripts is not built.
- Date: 2026-12-09
- Builds on: ADR-0386 (the material shader graph), Substrate, ADR-0162 (one pipeline registry), M19 (cooked shaders)

## Context
Real projects depend on material features our model lacks: additive blending, vertex animation, refraction and soft edges, per-instance values, stylised lighting and custom sky and fog. Godot projects express them in hand-written shaders. Unreal expresses most of them as material settings and nodes; custom lighting is the one it doesn't offer.

## Decision
1. **Blend and render state.** Additive and premultiplied blending join Opaque, Mask and Blend, with per-material cull and depth state. Each mode defines its shadow, depth-prepass and path-tracer treatment.
2. **A vertex stage.** Graphs and Slang materials can offset world position (World Position Offset). Shadows, VSM, motion vectors, meshlet bounds (by a declared padding) and ray-tracing geometry all follow the offset.
3. **The Slang material.** A material may point at a hand-written `.slang` file that implements the same `IShaderData` contract as generated graphs. It is checked against the drive table, and it declares a CPU stand-in for the evaluator.
4. **Shader translation on import.** Godot's `.gdshader` files are translated to Slang materials: mechanically where the language maps directly, otherwise as `NeedsAgent` with a hint. Constant shader source built in scripts is extracted and precompiled; the player never compiles shaders.
5. **Scene reads.** SceneColor (a copy after opaques) and SceneDepth nodes, for translucent materials.
6. **A custom-lighting slab.** A Substrate slab whose response to each light is a graph or Slang function: toon ramps and Godot's `light()`. This goes beyond Unreal.
7. **Domains.** Besides surfaces, materials can be Decal, Sky and Fog-volume materials.

## Consequences
- Imported projects keep their look through translation, not through hand-written stand-ins.
- Every new feature keeps ADR-0386's CPU/GPU parity; the CPU side may use a declared stand-in where exact parity is impossible, and must say so.
