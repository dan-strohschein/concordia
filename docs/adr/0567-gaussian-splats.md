# ADR-0567: Gaussian splats
- Status: Proposed (M24 24.7, the author's decisions 2026-12-30)
- Date: 2026-12-30
- Builds on: ADR-0103 (temporal), ADR-0200 (Photon), ADR-0565 (steps as text), ADR-0560 (M24)

## Context
Captures of real places are quick to make and look real, but they are millions of soft dots with the day's light baked in. They have no surface to stand on or to light. The author wants places players can walk in, with tint, shadows and simple light, from PLY, SPZ and glTF files, and basic clean-up by AI tools.

## Decision
1. **A capture is imported through a text file of clean-up steps** (`.splat.ron`). The original is never changed or shipped.
2. **All captures in view are sorted together on the GPU** and drawn within a budget, with coarser levels made at import.
3. **They blend in their trained colour space**, in a target of their own, and are then laid over the scene.
4. **A proxy mesh, made by a tool, stands in for the surface:** collision, navigation, shadows, lamps and Photon.
5. **Captures keep their light.** Game objects shade them and lamps brighten them roughly. Each part can be turned off.
6. **Clean room:** the paper, format documents and permissive code only. The original authors' code is non-commercial and is not read.

## Alternatives
- **Full relighting:** still research, with uneven results.
- **Turning captures into textured meshes:** fits the renderer, but loses the soft detail that makes them look real.
- **Moving captures:** the formats are young. A later plan can add them.

## Consequences
- Glass and particles sort against a capture as a whole.
- The path tracer shows the proxy, so it is no reference for splats.
- A capture without a proxy still draws, but nothing can stand on it or shade it properly.
