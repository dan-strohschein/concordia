# ADR-0565: Terrain
- Status: Proposed (M24 24.5, the author's decisions 2026-12-30)
- Date: 2026-12-30
- Builds on: ADR-0456 (height field colliders), ADR-0441 (vertex offsets in every pass), ADR-0560 (M24)

## Context
Ground today is a set of fixed chunk models with up to four layers, made only by import. Games need large ground that an AI can shape and a person can review. The author chose terrains up to 4 km, holes but no voxels, dents that are looks only, and AI tools, generation and import before brushes.

## Decision
1. **A terrain is a text list of steps** (`.terrain.ron`): generate, erode, flatten, carve a road, paint by slope, cut a hole. Heights and layer weights are built from it and kept in the DDC.
2. **Imported heights are image files** that a step reads.
3. **It is drawn from a height texture** with one shared grid and blended levels of detail, not as ordinary meshes.
4. **It collides as Jolt height fields**, one per tile, with holes.
5. **Photon and the path tracer see coarser meshes** built from the same heights.
6. **Dents and footprints are presentation.** They press down a soft layer drawn above the collider, near the camera only.

## Alternatives
- **Heights as the source, sculpted directly:** what most editors do. A change can't be read in a diff, and moving a road means repairing the hill.
- **Voxels:** caves anywhere, at several times the cost.
- **Changing the ground during play:** needs live collision, navigation and network updates. The tiles are built one by one, so it stays possible.

## Consequences
- Every platform must build the same bytes, so the builder avoids platform maths.
- Brushes, when they come, are one more kind of step that reads an image.
- The imported chunk meshes and their four-layer material go away.

## References
- Strugar, "Continuous Distance-Dependent Level of Detail for Rendering Heightmaps" (2010).
- Musgrave, Kolb and Mace, "The Synthesis and Rendering of Eroded Fractal Terrains" (SIGGRAPH 1989); Mei, Decaudin and Hu, "Fast Hydraulic Erosion Simulation and Visualization on GPU" (2007).
