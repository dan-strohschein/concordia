# ADR-0320: Automatic UV generation: the method and the determinism contract
- Status: Proposed (stub, M15 15.0 refinement, 2026-12-05; completed after the 15.0 spike and the author's decision)
- Date: 2026-12-05
- Builds on: M5 5.0 (UV sets), M4 4.2 (meshlets and the build cache), ADR-0180 (native libraries without threads)

## Context
Meshes reach the engine with `uv0` and `uv1`, but nothing generates UVs for a mesh that has none or whose UVs overlap. M15 adds an unwrapper (charts, flattening, packing). The 15.0 spike measures xatlas (MIT, behind a `-sys` crate) against our own implementation (LSCM and a skyline packer) on the reference corpus.

## Decision
To be completed from the spike:
- the method chosen and the numbers behind it;
- the determinism contract: bit-identical output at 1, 2 and 8 threads, and one pinned hash across platforms (fixed operation order, no FMA contraction, `libm` for platform maths);
- the quality bars (plan R4) and how they are measured (`concordia-unwrap::metrics`, Sander et al. 2001 stretch);
- why the existing packers (the UI glyph atlas, Photon's quadtree) are not reused: they pack integer rectangles online, not padded chart outlines.

## Consequences
To be completed.

## Alternatives considered
xatlas, or our own implementation; see the spike report in the M15 plan.
