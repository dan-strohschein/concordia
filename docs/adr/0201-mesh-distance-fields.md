# ADR-0201: Mesh distance fields
- Status: Accepted (M9 9.1a, 2026-11-29; the M9 refinement's P9, decided under the author's M9 rule)
- Date: 2026-11-29
- Builds on: ADR-0013 (M9, Photon), ADR-0200 (Photon's architecture; written with 9.5), ADR-0040 (3D textures, 9.0b3)

## Context
Photon traces its software rays through distance fields: per-mesh fields near the camera and a global clipmap composed from them (9.2). The fields must be built offline from any mesh (closed or not), cached like other derived data, exact enough that a traced hit agrees with a triangle ray cast to a voxel, and never let a ray through a wall thinner than a voxel.

## Decision
1. **A crate of its own, `concordia-sdf`,** independent of the renderer (the path tracer, VFX and physics may use it). It also owns the analytic distances `concordia-gen` meshes, so the meshing and the tests share one set.
2. **Sparse narrow-band bricks:** voxels are the mesh bounds' longest side over `resolution`; levels double the voxel (`mips`, up to 4). A level is a table of bricks (7 cells, 8 samples per side, borders shared) over the bounds grown by the coarsest band; bricks wholly beyond the band (`band` voxels, default 4) store nothing and read as ∓ the band, inside or outside by their centre.
3. **Distance:** exact to the nearest triangle through a closest-point query in `concordia-bvh`. **Sign:** generalized winding numbers (|w| > ½ inside, either orientation), fast through far nodes as dipoles. Open meshes are reported, never guessed closed. *Amended 2027-01-01 (M7 7.0d):* an open mesh is also inside behind its nearest surface (the angle-weighted pseudo-normal, Bærentzen & Aanæs 2005), except where that is its rim, and "either orientation" holds only for closed meshes: a canyon's sheet surrounds more than half of the air in it, so |w| > ½ called that air solid and it had no indirect light.
4. **Minimum thickness:** a ray hits within half a voxel of the surface, so walls thinner than a voxel stop rays; the cost is a hit up to half a voxel early, or a graze where a ray passes that close.
5. **Determinism and caching:** parallel per brick, collected in order; a versioned little-endian encoding in the DDC, keyed by the version, the settings and the mesh's bytes.

## Consequences
- Fields are exact to half a voxel against analytic shapes and agree with triangle ray casts to a voxel (grazes allowed and counted).
- The CPU form keeps samples as `f32`. The GPU form (9.1b) quantizes them to 8 bits over ± each level's band (a step of a sixteenth of a voxel at the default band) into one 3D `R8Unorm` atlas of 8³-texel brick slots; hardware trilinear filtering stays inside a brick because bricks share their border samples. GPU samples match the CPU field within one step.
- Building costs a closest-point query and a winding number per band sample; proxy meshes keep it small. A coarse sign grid or quantized storage can come later if builds are slow.

## Alternatives considered
- **Sign from the nearest face's normal (pseudo-normals):** cheaper, but wrong at edges and corners without angle-weighted normals. Used with them on open meshes only (the amendment above); closed ones keep the winding number, which overlapping parts don't confuse.
- **Ray-parity voting for the sign:** fails on open and self-intersecting meshes, which proxies often are.
- **Dense grids:** simple, but memory grows with the cube of the resolution where the band grows with its square.
