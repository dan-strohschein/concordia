# concordia-sdf: agent guide

## Purpose
Mesh signed distance fields (M9 9.1, ADR-0201): building a mesh's sparse narrow-band field offline, deterministically and cached in the DDC, and reading it on the CPU (distance, sphere tracing); plus the analytic distances `concordia-gen` meshes (P9). It doesn't depend on the renderer: the path tracer, VFX and physics may use it.

## Public entry points
- `MeshSdf::build(positions, indices, &SdfSettings)`, `MeshSdf::build_cached(&Ddc, ..)` (→ `(field, cached)`), `MeshSdf::cache_key`
- `MeshSdf::{distance, distance_at(level, p), trace(&Ray), open, bounds, levels, level, voxel, band_width}`; `MeshSdf::{encode, decode}`
- `SdfSettings { resolution, band, mips }` (`MAX_RESOLUTION`, `MAX_MIPS`); `SdfLevel { voxel, bricks, table, data }`, `BRICK`, `BRICK_SAMPLES`, `EMPTY_INSIDE`, `EMPTY_OUTSIDE`
- `analytic::{sphere, cuboid, torus, smooth_min}`; `SdfError`

## Invariants
- **Layout:** each level covers the mesh bounds grown by the coarsest level's band plus a voxel; voxels are the bounds' longest side over `resolution`, doubling per level. Bricks are 7 cells (8 samples, borders shared with neighbours) per side, x fastest; a table entry is a brick index or `EMPTY_INSIDE` / `EMPTY_OUTSIDE` for bricks wholly beyond the band (read as ∓ the band). Samples are metres.
- **Distances** are exact to the nearest triangle (`concordia_bvh::Bvh::closest`), clamped to the band. **Signs** come from generalized winding numbers (|w| > ½ is inside, either orientation), evaluated fast (Barill et al.: far BVH nodes as dipoles, β = 2). Open meshes (an edge, welded by exact position, not shared by exactly two triangles) are reported by `open()`, never guessed closed: inside is w > ½ or behind the nearest surface by its angle-weighted pseudo-normal, never past the rim (`src/sides.rs`).
- **Minimum thickness:** a ray hits where it comes within half a voxel of the surface, so walls thinner than a voxel stop rays; a ray passing that close to a surface stops there (a graze).
- **Determinism:** bricks are built in parallel and collected in order; the encoding is little-endian and versioned (`VERSION`, part of the cache key with the settings and the mesh's bytes). Change `VERSION` whenever the build or layout changes.
- Inputs are validated: whole triangles, indices in range, finite positions, non-empty bounds, settings in range. Nothing panics on bad input.

## How to test
`cargo nextest run -p concordia-sdf`: CPU only (`tests/field.rs`: exact distances to analytic shapes within half a voxel, signs and open meshes, determinism and the cache, sphere tracing against `Bvh::intersect`, thin walls, mips, validation).

## Common tasks
- **Change the build or the layout:** bump `cache::VERSION`, update ADR-0201, and keep `sdf_build_is_deterministic_and_cached` green.
- **Add an analytic shape:** a function in `analytic` with an exactness test; `concordia-gen`'s `SdfShape` arm calls it.

## Don'ts
- Don't take the sign from the nearest face's plain normal: it fails at edges and corners; use the winding number, or on open meshes `Sides`' pseudo-normals.
- Don't depend on the renderer or the RHI; GPU upload lives with its consumer.

## References
- Jacobson, Kavan & Sorkine-Hornung, "Robust Inside-Outside Segmentation using Generalized Winding Numbers" (SIGGRAPH 2013); Barill, Dickson, Schmidt, Levin & Jacobson, "Fast Winding Numbers for Soups and Clouds" (SIGGRAPH 2018); Van Oosterom & Strackee, "The Solid Angle of a Plane Triangle" (1983).
- Bærentzen & Aanæs, "Signed Distance Computation Using the Angle Weighted Pseudonormal" (IEEE TVCG, 2005); Hart, "Sphere Tracing" (The Visual Computer, 1996); Daniel Wright, "Dynamic Occlusion with Signed Distance Fields" (SIGGRAPH 2015 Advances; the minimum-thickness idea, from the public talk); Aaltonen, Claybook (GDC 2018; sparse bricks).
- Ericson, *Real-Time Collision Detection* (closest point on a triangle, in `concordia-bvh`); Quílez's distance functions (`analytic`).
- No Unreal or other source-available engine code was consulted.

## Status
M9 9.1a: the CPU field (build, cache, queries, sphere tracing) and the analytic shapes moved from `concordia-gen`. Next: the GPU upload (bricks in a 3D atlas, 9.0b3's textures) and the per-asset build step.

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
