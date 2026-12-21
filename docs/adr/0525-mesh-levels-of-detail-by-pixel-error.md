# ADR-0525: Meshes draw discrete levels of detail chosen by pixel error
- Status: Proposed (M21 21.89, 2026-12-20)
- Date: 2026-12-20
- Builds on: ADR-0100 (meshlets; "discrete per-meshlet LODs and HLODs come later", M4 4.5), ADR-0076 (representation LOD)

## Context
Review D kept `mesh/lods` (29 entries, the reference port's props and items) on the claim that "the engine builds its own cluster LODs". It didn't: M4 4.5 was deferred, and every mesh drew in full at any distance. Godot imports meshes with `generate_lods` on by default. It draws the coarsest level whose screen-space error stays within `rendering/mesh_lod/lod_change/threshold_pixels` (1 px by default; `Viewport.mesh_lod_threshold`), and `GeometryInstance3D.lod_bias` scales that: above 1 keeps detail farther, below 1 drops it sooner. The port sets `lod_bias` 0.25 on its floor trees and `visibility_range_end` on chunked scatter layers from its scripts.

Fidelity check (`concordia-render` `tests/mesh_lod.rs`): a 4096-triangle sphere seen at 3 to 96 m through a 60° camera 256 px tall. Before, the engine drew all 4096 triangles at every distance. By Godot's rule the drawn level's error never exceeds 1 px, so the picture matched within a pixel already. The gap was the triangles: Godot draws a coarser level as soon as its error falls below a pixel.

Unreal has discrete static mesh LODs chosen by screen size, with a per-component bias, and Nanite, whose cluster hierarchy targets about one pixel of error. A cluster DAG with streaming is out of scope (ADR-0100). Discrete levels chosen by projected error give the same result for props and items.

## Decision
1. `MeshData.lods: Vec<MeshLod { indices, error }>`: coarser triangle lists over the mesh's own vertices, finest first, each with its object-space error (never falling). `validate` checks them. The glTF, FBX and OBJ importers' versions are bumped (10, 9, 4): the artifact format changed.
2. `concordia_cluster::build_lods`: `meshopt_simplify` of the full mesh toward half the last level's triangles, with its relative error scaled by the mesh's largest bounding-box side. It stops when a level saves under 10 %, keeps under 4 triangles, strays over half the extent, or after 7 levels.
3. The model import setting `lods` (off by default, so default sidecars and artifacts keep their keys) builds levels for every part without meshlets. A meshlet mesh is culled by cluster and draws in full.
4. The renderer uploads the levels as extra index buffers. On the M1 path it draws each instance at the coarsest level whose error, scaled by the instance's largest axis scale and projected for the camera, stays within the threshold over the bias. In perspective the error is projected at the distance to the nearest point of the instance's world bounds; in orthographic it isn't divided by distance. Shadows draw the same level as the camera; cloth, the meshlet path, Sparx mesh particles and GI use the full mesh.
5. `[render] mesh_lod_threshold` (pixels, 1 by default; 0 draws every mesh in full) is Godot's `threshold_pixels`. The `LodBias { bias }` component is Godot's `lod_bias` (0 draws the coarsest level). Scripts get it through the guest mirror `scene::LodBias`. The translation map sends `lod_bias` to `LodBias`. `visibility_range_end` is the existing `Representation.hidden_from` (Unreal's max draw distance), which guests have no mirror of yet.
6. Interchange 1.61: `IxMeshSurface.generate_lods`. The Godot importer sets it on an `ArrayMesh` surface that holds Godot's `lods`, and lowering gives that surface's generated file `lods: true`. A model's `IxAsset.generate_lods` (Godot's `meshes/generate_lods`) lowers to `lods: true`. The engine builds its own levels rather than carrying Godot's index arrays: Godot doesn't document its error key, and the pixel rule needs a known error. `mesh/lods` is no longer reported.

## Consequences
- Measured after (the sphere at 3, 6, 12, 24, 48 and 96 m): levels 1, 3, 3, 4, 4, 4 with 0.70, 0.97, 0.44, 0.66, 0.32 and 0.16 px of error; 4096 triangles became 2047, 510, 510, 254, 254 and 254. Under bias 1, the level drawn shows at most 1 px of error and the silhouette stays within a pixel of the full mesh's. Bias 0.25 allows 4 px, as Godot does.
- Godot's own LOD indices are dropped. The engine's levels come from the same kind of simplifier, so they are close, but not identical.
- Levels swap without a cross-fade, as Godot's do.
- Meshes big enough for meshlets (over 8,192 triangles by default) still draw in full: cluster LODs (M4 4.5) remain open.
- The port's scripts compute `lod_bias` and `visibility_end` but don't apply them yet. Applying them needs `LodBias` and `Representation` in the port's scripts, which is port work.
