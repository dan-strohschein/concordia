# ADR-0561: Morph targets
- Status: Proposed (M24 24.1 planning, 2026-12-30)
- Date: 2026-12-30
- Builds on: ADR-0074 (animation runtime), ADR-0262 (`PresentedPose`), ADR-0282 (graph blending), ADR-0443 (property tracks), ADR-0560 (M24)

## Context
glTF weight channels import and are then skipped. No importer reads shape deltas, FBX's are not exposed by our shim, and Godot's are dropped. Skinning happens in the vertex shader, while garments write deformed vertex streams in a compute pass. The path tracer draws characters in their bind pose.

## Decision
1. **Shapes are named.** Meshes, clips, poses and scripts all refer to a shape by name. At run time a name is a stable 64-bit key, and two names with one key are a load error.
2. **Poses carry shape weights** beside bones, not as property tracks. A shape an input doesn't key counts as 0. In a masked blend, only the shapes the upper input keys change. Property tracks renormalize instead, which would hold a finished smile forever.
3. **A compute pass writes the morphed streams**, through the route garments use, moved to a shared module. The vertex shader then skins them as before.
4. **Deltas are sparse and grouped by vertex**, so each thread writes only its own vertex. Tangents are made perpendicular to the morphed normal instead of being stored.
5. **`MorphWeights`, set by scripts and scenes, adds** to the animated weight.
6. **The path tracer traces meshes as posed**, both shapes and skin.

## Alternatives
- **Deltas in the vertex shader:** needs more inputs in every vertex shader, and repeats the work in each shadow pass.
- **Dense delta textures:** simple, but they cost every vertex for every shape.
- **Shapes as property tracks:** no new blending code, but the wrong blending rule.

## Consequences
- Every mesh and clip re-imports once.
- A mesh with active shapes is its own draw batch and never uses meshlets.
- Reference images with skinned characters change and must be blessed again.
