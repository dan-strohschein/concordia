# concordia-cloth: agent guide

## Purpose
Garments (M8 8.7–8.10): a skinned render mesh worn as cloth. This crate owns the garment asset (`.garment.ron`), its derived simulation mesh, embedding and tethers, and (from 8.8) the solver and its collision.

## Public entry points
- `Garment { source, simulation: SimSpec { triangles, max_error }, maps: Maps, tethers: TetherMode }` (`.garment.ron`, `EXTENSION`); `Garment::validate(vertices)`
- `Maps { max_distance, backstop_distance, backstop_radius, stiffness, mass, damping }`, each a `Map::{Uniform(f32), PerVertex(Vec<f32>)}` over the simulation mesh's vertices; `Map::resolve`, `Maps::check`
- `sim_mesh(&MeshData, &SimSpec) -> MeshData`: the render mesh welded (`concordia_assets::weld_positions`) and simplified (meshopt), with positions, triangles, joints and weights
- `embed(render, sim) -> Embedding`, `Embedding::apply(sim_positions, indices)`: each render vertex as barycentric weights on a simulation triangle plus an offset along its normal
- `tethers(sim, max_distance, TetherMode::{Geodesic, Euclidean}) -> Vec<Tether { vertex, anchor, length }>`
- `project_max_distance(positions, skinned, max_distance)`
- `derived(garment, &mut AssetDb, &Ddc) -> Stored { derived: Derived { sim, embedding }, key, cached }` (`derived_key`, `CLOTH_VERSION`): the simulation mesh and embedding in the DDC, keyed by the `SimSpec`, the render mesh's bytes and the version; maps don't change it
- `ClothModule` (`[cloth]`, needs `[assets]`): `cloth.create {mesh, path, triangles, max_error, tethers, actor}` (every vertex skinned until freed), `cloth.inspect {path}` and `cloth.set_map {path, map, value, actor}` (checked against the simulation mesh), each → `{path, vertices, triangles, anchors, tethers, cache_key, cached}`; garments are written with `Engine::write_text` (one undoable edit)

## Invariants
- The simulation mesh is derived: the same render mesh and `SimSpec` give the same vertices in the same order (first use), so per-vertex maps stay attached to the right vertices. Each welded vertex keeps the skin of its first original.
- Maps: max distance and backstop radius 0 or more, stiffness 0 or more, mass more than 0, damping from 0 to 1, all finite; a per-vertex map has exactly one value per simulation vertex. Errors name the map.
- Anchors are the vertices with max distance 0; they follow the skinned pose exactly (`project_max_distance`). Every free vertex gets one tether to its nearest anchor (ties: the lower index). Geodesic runs along edges; a vertex no path reaches falls back to a straight line. No anchors, no tethers.
- At rest, the embedding reproduces the render mesh (to float precision where the render surface lies on the simulation mesh; off it, along the triangle's normal).

## How to test
`cargo nextest run -p concordia-cloth`

## Common tasks
- **A new per-vertex map:** add it to `Maps`, give it a rule in `Maps::check`, then use it in the solver (8.8).

## Don'ts
- Don't reorder or re-derive the simulation mesh in a way that changes vertex order without a version bump: painted maps would land on other vertices.
- Don't treat the embedding search as a runtime operation; it is exhaustive, for authoring.

## References
- Ericson, *Real-Time Collision Detection* (2005), 5.1.5: the closest point on a triangle.
- Kim, Chentanez and Müller, "Long Range Attachments: A Method to Simulate Inextensible Clothing in Computer Games" (SCA 2012): tethers.
- Macklin, Müller and Chentanez, "XPBD: Position-Based Simulation of Compliant Constrained Dynamics" (MIG 2016), and NVIDIA's public cloth talks: max-distance and backstop constraints.
- meshoptimizer (MIT, vendored as `meshopt-sys`): simplification.

## Status
M8 8.7a: the garment recipe, simulation mesh, embedding, maps and tethers. 8.7b: derived data in the DDC, `[cloth]` and `cloth.create` / `inspect` / `set_map`. 8.8: the solver.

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
