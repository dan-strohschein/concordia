# M15: Automatic UV generation
Status: Planned · Depends on: M5 (5.0's UV sets and the `uv` and `texel_density` view modes; the importers), M3 (`concordia-gen`) · Runs before M14, which stays the last milestone · Detail level: **Outline; needs refinement when it starts** · Estimated effort: to be set at refinement

> Added on 2026-11-28 by the author's decision, while placing UV work across the plans: materials use UVs fully in M5 5.0, fractured pieces keep their source's UVs in M8 8.15, and generating UVs for meshes that have none (or need unique ones) is this milestone.

## Goal & context
Meshes reach the engine with two UV sets (`uv0`, `uv1`), but nothing makes UVs for a mesh that has none or whose UVs can't serve. That happens:
- **On import:** OBJ files often have no UVs; some FBX and glTF files have none, or have overlapping, tiled UVs (fine for tiling textures, useless for anything that needs one texel per surface point).
- **For generated content:** `concordia-gen`'s SDF meshes (surface nets) and other procedural shapes get only simple projections.
- **For anything that needs unique, non-overlapping UVs on a second set:** baking ambient occlusion or other detail into textures, texture painting, and agents generating a texture for a specific model.

Baked lightmaps are **not** a reason: M9 rejected them (Photon GI replaces them), so lightmap-grade packing isn't a goal.

## Scope (to be refined)
- **Unwrapping:** split a mesh into charts, flatten each with low stretch, and pack them into the unit square with a margin, deterministically (the same mesh gives the same UVs on every thread count and platform).
- **Where it runs:** import settings (`uvs: keep | generate_if_missing | regenerate`, and `uv1: generate` for a unique second set), `concordia-gen` mesh requests, and an Engine API method for an existing mesh asset. Results are derived data in the DDC, keyed by the mesh's content and the settings.
- **Seeing the result:** M5 5.0's `uv` and `texel_density` views, and statistics an agent can act on (stretch, chart count, packing utilisation, seams' total length).

**Non-goals (to be refined):** a UV editor (manual seam marking, chart moving) and baked lightmaps.

## Options to weigh at refinement
- **xatlas** (MIT): mature chart segmentation, parameterisation and packing in C++. It would be vendored behind a checked wrapper like `manifold-sys` and `meshopt-sys`. Its determinism across platforms needs checking.
- **An own implementation** from the public literature (chart segmentation, LSCM or ABF++ flattening, a skyline or shelf packer): more work, full control over determinism.
- The refinement starts with a spike measuring both on the reference meshes (stretch, seams, utilisation, time, bit-identical output across platforms).

## Phases (outline)
- **15.0 Refinement and spike:** the option above, quality metrics and their thresholds, the reference meshes (an OBJ without UVs, a generated SDF rock, a character, the canyon's meshes).
- **15.1 The unwrapper** (`concordia-unwrap`, plus its `-sys` crate if xatlas): charts, flattening, packing; deterministic; tested against the metrics.
- **15.2 Import integration:** the import settings, DDC caching, reports naming what was generated.
- **15.3 Generated content:** `concordia-gen` mesh requests ask for generated UVs; the canyon's meshes measured with them.
- **15.4 Engine API, agents and the editor:** a method to unwrap a mesh asset (undoable, with an actor), the statistics in its result, the views in the editor.
- **15.5 Gate assembly and docs.**

## Milestone gate (to be refined)
`just gate M15`:
- an OBJ without UVs imports with generated UVs that don't overlap, stay under the stretch bound and are bit-identical across thread counts and platforms;
- a generated mesh asks for, and gets, a unique second set;
- the `uv` view's golden shows the checker without visible distortion;
- an agent, over MCP, unwraps a mesh and reads its statistics.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Cross-platform float differences break determinism | Fixed operation order, no fused multiply-add where it changes results; the spike measures it first |
| Unwrapping large meshes is slow | Cached in the DDC; runs at import, never per frame |
| Packing wastes texture space | Utilisation reported; thresholds set in 15.0 |

## Open questions
- Which consumer needs unique UVs first: texture baking, texture painting, or agent-generated textures? It decides 15.4's order.
- Should generated UVs replace `uv0`, or always go to `uv1` unless asked?
- xatlas or an own implementation (15.0's spike decides, with the author)?

## ADRs to write
- Automatic UV generation: the method, determinism, where it runs and how it's cached (numbered at refinement).

## References (clean room)
- Lévy et al., *Least Squares Conformal Maps for Automatic Texture Atlas Generation* (SIGGRAPH 2002); Sheffer et al., *ABF++* (2005); Sander et al., *Multi-Chart Geometry Images* (2003).
- xatlas (MIT) and its documentation, if chosen.
- No Unreal or other source-available engine code.
