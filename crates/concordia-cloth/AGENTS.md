# concordia-cloth: agent guide

## Purpose
Garments (M8 8.7–8.10): a skinned render mesh worn as cloth. This crate owns the garment asset (`.garment.ron`), its derived simulation mesh, embedding and tethers, and (from 8.8) the solver and its collision.

## Public entry points
- Feature `gpu` (default): `GpuSolver`, `Backend::Gpu` and `ClothModule::new`'s device. Without it (a server) use `ClothModule::on_cpu`.
- `Garment { source, simulation: SimSpec { triangles, max_error }, maps: Maps, tethers: TetherMode, solver: SolverSettings }` (`.garment.ron`, `EXTENSION`); `Garment::validate(vertices)`
- `Maps { max_distance, backstop_distance, backstop_radius, stiffness, mass, damping }`, each a `Map::{Uniform(f32), PerVertex(Vec<f32>)}` over the simulation mesh's vertices; `Map::resolve`, `Maps::check`, `Maps::resolve -> VertexMaps` (one value per vertex each; `VertexMaps::check` holds every map's range)
- `sim_mesh(&MeshData, &SimSpec) -> MeshData`: the render mesh welded (`concordia_assets::weld_positions`) and simplified (meshopt), with positions, triangles, joints and weights
- `embed(render, sim) -> Embedding`, `Embedding::apply(sim_positions, indices)` (the types live in `concordia-assets` since 8.10a and are re-exported): each render vertex as barycentric weights on a simulation triangle plus an offset along its normal
- `tethers(sim, max_distance, TetherMode::{Geodesic, Euclidean}) -> Vec<Tether { vertex, anchor, length }>`
- `project_max_distance(positions, skinned, max_distance)`
- The CPU reference solver (8.8a, ADR-0182): `Cloth::from_sim(sim, &VertexMaps, &SolverSettings, Option<TetherMode>)` or `Cloth::from_sheet(positions, faces, inv_masses, ..)`; `Cloth::rest_state() -> ClothState { positions, velocities, skinned }`; `Cloth::step(&mut state, skinned, dt, &settings)`; `SolverSettings { substeps, gravity, stretch_compliance, bend_compliance: Option, loose_compliance, damping, max_speed, .. }`
- Colouring (8.8b): `colour(vertex_count, &[[u32; K]]) -> Vec<u32>` (greedy, in order: each constraint takes the lowest colour none of its moved vertices has); `Cloth::batches() -> Vec<Batch { kind: ConstraintKind::{Stretch, Bend, Tether}, moved }>` in solve order; `Cloth::max_distance()`
- The GPU solver (8.8b, ADR-0183): `GpuSolver::new(Arc<dyn Device>, &dyn ShaderCompiler)` (needs bindless buffers; compiles `shaders/cloth.slang`, `gpu::shader_dir()`), `GpuSolver::upload(Cloth) -> GpuCloth`, `GpuCloth::step` (same signature as `Cloth::step`)
- Backends (8.8b, like the path tracer's): `Backend::{Cpu, Gpu(Arc<GpuSolver>)}`, `Backend::auto(Option<(device, compiler)>)` (the GPU when it builds, else the CPU), `Backend::prepare(Cloth) -> Simulation`; `Simulation::{step, cloth, on_gpu}`
- `derived(garment, &mut AssetDb, &Ddc) -> Stored { derived: Derived { sim, embedding }, key, cached }` (`derived_key`, `CLOTH_VERSION`): the simulation mesh and embedding in the DDC, keyed by the `SimSpec`, the render mesh's bytes and the version; maps don't change it
- Collision and forces (8.9):
  - `Cloth::step_in(&mut state, skinned, dt, &settings, &Surroundings { colliders, wind: Wind { velocity, drag }, pushes: Vec<Push { force, impulse }>, viewer })` (`step` is `step_in` with nothing around); `Simulation::step_in` and `GpuCloth::step_in` the same; `Surroundings::validate`
  - `SolverSettings` gained `thickness` (0.01 m), `friction` (0.3), `self_collision: Option<f32>` (none: off), `teleport_distance` (1 m) and `lod_distance: Option<f32>` (none: always solved)
  - `Primitive::{sphere, capsule, tapered_capsule, convex(Vec<Plane>), half_space}`, `Primitive::distance`; `Plane::{new, through, normal, offset}`
  - `ColliderSource::colliders_near(min, max)` and `ForceSource::push_at(p)` (small traits the solver's callers fill it from); `pushes(&[&dyn ForceSource], positions)`
  - The Jolt adapter: `world::WorldColliders { physics: &PhysicsRuntime, layers }` (a `ColliderSource`, over `PhysicsRuntime::bodies_in_box`) and `world::primitives(&NearbyBody)`
  - Body proxies: `BodyProxies { proxies: Vec<BodyProxy { joint, shape: ProxyShape::{Sphere, Capsule, TaperedCapsule} }> }` (`.proxies.ron`, `PROXIES_EXTENSION`), `BodyProxies::generate(&Skeleton, &MeshData)`, `validate(joints)`, `pose(palette) -> Vec<Primitive>`; `ProxyShape::round`
  - 8.4's fields reach cloth through `concordia_destruction::ClothPushes` (a `ForceSource`), so cloth never depends on destruction
- Garments in play (8.10a): `WornGarment { garment, proxies }` (component: the entity's skinned mesh is the garment's source), `ClothWind { velocity, drag }` (component; the first in entity order), `ClothStatus { backend, vertices, anchors, ticks, colliders, max_speed, max_from_skin, error, gpu_ms }` (presentation-only; for agents; `gpu_ms` is the last GPU step's time from `Device::submit_timed`, 8.11c: `GpuCloth::gpu_ms`, `Simulation::gpu_ms`, none on the CPU). `ClothModule::new(ClothSettings { backend: BackendChoice::{auto, cpu, gpu}, simulate }, Option<DeviceFactory>)` (`[cloth] backend`, `simulate`), `.with_shader_compiler(Arc<dyn ShaderCompiler>)` (M19 19.2: injected; without one cloth solves on the CPU). A kernel a packaged game's shaders lack (`ShaderError::MissingVariant`) is `ClothError::MissingShader` and fails play start, never a quiet CPU fallback (D3); `shader_requests(target)` lists the solver's 4 kernels for the cook. It writes `concordia_assets::ClothRenderer` for the renderer.
- `cloth.proxies {skin, meshes, path, actor}`: `BodyProxies::generate` over a body's meshes on one skin (skeleton from `concordia_anim::load_skeleton`), written as one undoable edit.
- Painting (8.10c):
  - The brush's pure math (`brush.rs`): `Brush { mode: BrushMode::{Paint, Erase, Smooth}, value, radius, falloff: BrushFalloff::{Smooth, Linear, Constant} }`, `BrushFalloff::weight`, `neighbours(n, indices)`, `mirror_x(point, frame)`, `dab`, `stroke` and `hit` (the nearest triangle under a ray, `concordia_bvh::Triangle::intersect`).
  - `cloth.vertices {entity, world, map}` → `{garment, positions, skinned, indices, values}`: a wearer's simulation vertices in the world (simulated in play, skinned in the edit world), so agents can aim a `PerVertex` map at a region.
  - `cloth.paint {entity, map, at, mode, value, radius, falloff, mirror, actor}` → `{path, changed, anchors}`: dabs around world points on the edit world's skinned pose, written PerVertex as `cloth.set_map` writes (one undoable edit; the editor groups a stroke in a transaction).
  - `cloth.brush {entity, world, map, origin, direction, radius, mirror}` (editor audience) → `{hit, normal, legend: MapLegend}`: the `garment_paint` layer's state (engine state `EngineState.brush`); no entity turns it off.
  - `BodyProxies::posed(palette)` (the ends and radii `pose` builds its primitives from).
- The painted maps (8.16): a link's stiffness is the lower of its vertices' s; it stores looseness k = (1 − s) / s (below 0 at s = 0: skipped), and its compliance over h² is the solver's plus `loose_compliance` / h² × k, so at s = 1 it is the old arithmetic bit for bit. Damping is per vertex for garments (`Cloth::keep`: 1 − rate × h, at least 0, uploaded to the GPU per step); plain sheets use `SolverSettings::damping`. The backstop pushes a free vertex out to the sphere of radius r centred d + r behind its substep skin along the end-of-step skin's normals (`Cloth::skin_normals`, area-weighted, computed once a step and uploaded to the GPU), after the tethers and before max distance.
- Debug layers (8.10c): `garment_paint` (each simulation triangle tinted by its corners' mean value on the legend's ramp, and the brush ring, mirrored when asked); in play `cloth_mesh`, `cloth_tethers`, `cloth_max_distance` (a circle of each free vertex's max distance around its skinned place), `cloth_backstop` (8.16: two circles of each free vertex's backstop sphere) and `cloth_proxies`, from the play state `PlayGarments` (the session's `Library`).
- `ClothModule` (`[cloth]`, needs `[assets]`): `cloth.create {mesh, path, triangles, max_error, tethers, actor}` (every vertex skinned until freed), `cloth.inspect {path}` and `cloth.set_map {path, map, value, actor}` (checked against the simulation mesh), each → `{path, vertices, triangles, anchors, tethers, cache_key, cached}`; garments are written with `Engine::write_text` (one undoable edit)
- M21 21.41 (ADR-0456): `ColliderShape::HeightField` is not a cloth collider (as `TriMesh`).

## Invariants
- GPU dispatches fold their group counts with `concordia_rhi::dispatch_rows`; `cloth.slang`'s kernels read `dispatch_index` (M5 fix: no axis past 65,535 groups).
- The simulation mesh is derived: the same render mesh and `SimSpec` give the same vertices in the same order (first use), so per-vertex maps stay attached to the right vertices. Each welded vertex keeps the skin of its first original.
- Maps: max distance, backstop radius and damping 0 or more, stiffness from 0 to 1, mass more than 0, all finite; a per-vertex map has exactly one value per simulation vertex. Errors name the map.
- Anchors are the vertices with max distance 0; they follow the skinned pose exactly (`project_max_distance`). Every free vertex gets one tether to its nearest anchor (ties: the lower index). Geodesic runs along edges; a vertex no path reaches falls back to a straight line. No anchors, no tethers.
- The solver (ADR-0182): XPBD with small steps. Each substep: free vertices get gravity, damping (per second) and a speed clamp; skinned vertices (inverse mass 0, max distance 0) move to the skinned pose, interpolated across the substeps; then one pass, in a fixed order, over stretch (every triangle edge), bending (the vertices opposite each interior edge), tethers (one-sided, to the anchor's skinned position), the backstop (8.16) and max distance (last). The same inputs give the same bits (ADR-0183's CPU reference).
- Each constraint group is stored and solved colour by colour (8.8b): no two constraints of a colour move the same vertex (a tether moves only its vertex; a link both ends, pinned or not). The CPU runs the colours in sequence; the GPU dispatches one per colour, so both do the same arithmetic in the same order. Colouring is greedy over the build order (a `BTreeMap` of edges), so the same mesh gives the same colours.
- The GPU solver (8.8b) is always ADR-0183's deterministic mode: colours in a fixed order, dispatch sizes fixed by the mesh (64 threads per group), a barrier after every dispatch, no atomics; each thread writes only the vertices it owns. It repeats bit for bit on one device. Against the CPU it differs by rounding only (Metal compiles with fast math), which moving cloth amplifies like any one-ulp change: the test bound is 1 mm, or 4× the CPU's own drift from a one-ulp nudge when that is larger. The kernels never compare with infinity: max-distance kinds (skinned, bounded, free) are decided on the CPU.
- Collision and forces (8.9):
  - **The solver knows no Jolt and no fields.** It sees `Primitive`s (round: the convex hull of two spheres, which covers spheres, capsules and tapered capsules; convex: planes) and per-vertex `Push`es. Adapters fill them: `world` (Jolt, here, since cloth → physics is a clean direction) and `concordia_destruction::ClothPushes` (fields, there, so cloth never depends on destruction).
  - Order in a substep: predict (gravity plus forces × inverse mass, then the wind: velocity moves `min(drag·h, 1)` of the way to the wind's; damping; the speed clamp), stretch, bending, tethers, self-collision (when on), the backstop, max distance, then colliders (last, so cloth ends each substep outside them). With nothing around, the arithmetic is 8.8's, bit for bit.
  - Colliders push each free vertex out to `thickness` in turn, then friction takes `min(friction · depth / slide, 1)` of its sliding off (position-based Coulomb). Colliders are taken as still within a step (their velocity isn't known).
  - Before solving, every backend runs `Cloth::begin`: input checks; beyond `lod_distance` from the viewer (to the skin's centre) the cloth is snapped to the skin, still, and not solved; a skinned vertex moving more than `teleport_distance` in one step snaps it the same way, then it is solved; impulses are added to velocities; forces become accelerations.
  - Self-collision (opt-in per garment, CPU only for now): vertex–triangle pairs from a spatial hash (cells the mean edge long, at least twice the gap), one Gauss–Seidel pass in vertex then triangle order; each vertex stays `gap` in front of a triangle on the side it was on when the substep began, when near it or after crossing it inside its edges; pairs closer than the gap at rest are skipped. The GPU refuses a step that asks for it.
  - Body proxies are in the bind mesh's space and posed by the skinning palette (radii scaled by the matrix's mean axis length). Generation: each vertex belongs to its heaviest joint; a joint with children gets a segment to its children's mean, radii fitted by least squares (distance from the segment against how far along it), a capsule when the two agree within 0.1%; a leaf gets a sphere at its vertices' centroid with their mean distance. They are a sidecar (`.proxies.ron`), not part of the garment: a body is shared by every garment it wears.
- Each GPU step uploads the state and reads it back (fine for tests and a few garments); keeping it resident is 8.10/8.11 work.
- The brush (8.10c): a dab's weight is the falloff at the distance to the vertex's skinned place (edit world); `Paint` and `Erase` land exactly on their target at weight 1; `Smooth` reads the values from before the dab (order-independent). `Erase` returns a map to a new garment's value (`Maps::default`). Mirroring reflects each dab through the pose owner's x = 0 plane. The painted garment is validated before it is written, so a bad stroke writes nothing.
- Garments in play (8.10a, `play.rs`):
  - At play start, `[cloth]` loads every garment and proxies file a `WornGarment` names (derived data through the DDC); one that fails is logged and its wearer stays skinned. With `simulate = false` nothing is scheduled.
  - `cloth.step` is an exclusive system in the **Presentation phase** (after animation has posed the tick). It writes only presentation-only components (`ClothRenderer`, `ClothStatus`), so cloth never changes the world hash, and nothing in simulation reads them (ADR-0183).
  - Being exclusive, it skips inactive wearers itself (`Without<InactiveInHierarchy>`, ADR-0442): their live cloth is kept, unsolved, and carries on when active again (`cloth_an_inactive_wearer_is_not_solved_until_active_again` in `tests/integration/cloth.rs`).
  - The wearer is the pose owner: the entity or its nearest ancestor on the same skin with a `Pose`, else the topmost on that skin at its rest pose. The simulation mesh is skinned by the palette moved into the world (`world · K_j`), so the cloth is solved in the world: gravity, teleports and Jolt bodies are world-space, and body proxies pose with the same palette.
  - Constraints are built on a wearer's first tick from its skinned pose, not from the simulation mesh's bind-space positions: a bind mesh's space may be scaled from the world's (the fixture mannequin's is 1:100).
  - Colliders: posed body proxies, then the bodies (triangle-mesh colliders, M5 5.4b, give no primitives: cloth collides with round and convex shapes only) `PhysicsQueries::bodies_in_box` finds within 0.5 m of the skin's box. Wind: the first `ClothWind`. No force-field pushes yet (they live in `concordia-destruction`).
  - `ClothRenderer.positions` are in the wearer's space (`space`), so between ticks the draw follows its interpolated matrix.
  - The backend: the GPU solver is built once per engine from the module's device factory (its own device on the engine thread, like the path tracer's); the renderer has another on its thread, so positions cross as CPU data. The GPU step still reads its state back every tick (8.8b).
- At rest, the embedding reproduces the render mesh (to float precision where the render surface lies on the simulation mesh; off it, along the triangle's normal).

## How to test
`cargo nextest run -p concordia-cloth` (the brush math is `tests/brush.rs`). The paint methods and layers are cross-crate, on the caped mannequin: `concordia-tests` `cloth_paint::*`. Garments in play and the cape golden are cross-crate: `concordia-tests` `cloth::*` and `cloth_golden::*`, on the fixture mannequin (`tests/src/caped.rs`). The 8.9 tests are `tests/proxies.rs`, `collision.rs` (with Jolt), `forces.rs` and `robustness.rs`. The GPU tests (`tests/gpu.rs`) skip without a Metal device unless `CONCORDIA_REQUIRE_GPU=1`.

- The GPU kernels repeat the collision arithmetic of `collide.rs` from the numbers it precomputes (axis, length, `k`, `c`, the across direction), uploaded per step as five rows per collider plus a plane buffer; never comparing with infinity (the convex search starts from the first plane). GPU parity for colliders, wind, pushes, LOD and teleports is tested on Metal (`tests/gpu.rs`), within 8.8b's bound.

## Common tasks
- **A new per-vertex map:** add it to `Maps` and `VertexMaps`, give it a range in `VertexMaps::check`, then use it in the solver (8.8) and the GPU kernels.

- **A new collider shape:** convert it to `Primitive`s in its adapter (round or convex); only add a `Shape` kind if neither fits, in `collide.rs` and `cloth.slang`'s `contact` together.

## Don'ts
- Don't reorder or re-derive the simulation mesh in a way that changes vertex order without a version bump: painted maps would land on other vertices.
- Don't treat the embedding search as a runtime operation; it is exhaustive, for authoring.
- Don't let the CPU and GPU orders drift apart: a new constraint group is coloured in `Cloth::build`, solved colour by colour in `Cloth::solve`, and dispatched in the same place in `GpuCloth::commands`.
- Don't add float atomics or reductions to the kernels: they break the deterministic mode.
- Don't make the solver depend on Jolt or on 8.4's fields: extend `ColliderSource`, `ForceSource` or their adapters.
- Don't claim GPU self-collision: it is CPU only until its follow-up.
- Don't write simulation components from `cloth.step` or read `ClothRenderer` / `ClothStatus` in simulation: cloth is presentation (ADR-0183).

## References
- Ericson, *Real-Time Collision Detection* (2005), 5.1.5: the closest point on a triangle.
- Kim, Chentanez and Müller, "Long Range Attachments: A Method to Simulate Inextensible Clothing in Computer Games" (SCA 2012): tethers.
- Macklin, Storey, Lu, Terdiman, Chentanez, Jeschke and Müller, "Small Steps in Physics Simulation" (SCA 2019): substeps with one iteration each.
- Macklin, Müller and Chentanez, "XPBD: Position-Based Simulation of Compliant Constrained Dynamics" (MIG 2016), and NVIDIA's public cloth talks: max-distance and backstop constraints.
- meshoptimizer (MIT, vendored as `meshopt-sys`): simplification.
- Fratarcangeli, Tibaldo and Pellacini, "Vivace: a Practical Gauss-Seidel Method for Stable Soft Body Dynamics" (SIGGRAPH Asia 2016): graph colouring so Gauss–Seidel runs in parallel.
- Greedy (first-fit) graph colouring, the textbook algorithm.
- Macklin, Müller, Chentanez and Kim, "Unified Particle Physics for Real-Time Applications" (SIGGRAPH 2014): position-based friction.
- Bridson, Fedkiw and Anderson, "Robust Treatment of Collisions, Contact and Friction for Cloth Animation" (SIGGRAPH 2002): vertex–triangle proximity and thickness.
- Teschner, Heidelberger, Müller, Pomeranets and Gross, "Optimized Spatial Hashing for Collision Detection of Deformable Objects" (VMV 2003): the spatial hash.
- The convex hull of two spheres (a "round cone") and its distance: derived here (the hull is the union of the spheres between them); support-function planes for convex hulls, textbook convex geometry.
- Least-squares line fitting, the textbook method: proxy radii.
- Area-weighted vertex normals and barycentric embedding of a render mesh in a simulation mesh: textbook (Botsch, Kobbelt, Pauly, Alliez and Lévy, *Polygon Mesh Processing*, 2010); the renderer's GPU deform mirrors them.
- Apple, `MTLCompileOptions` documentation (fast math is on by default) and the *Metal Shading Language Specification* (its precision).

## Status
M8 8.7a: the garment recipe, simulation mesh, embedding, maps and tethers. 8.7b: derived data in the DDC, `[cloth]` and `cloth.create` / `inspect` / `set_map`. 8.8a: the CPU reference solver (ADR-0182, ADR-0183), the garment's `solver` settings. 8.8b: the GPU solver, graph colouring and the CPU/GPU backend choice. 8.9: collision primitives, body proxies, Jolt's world, friction, self-collision (CPU), wind and pushes, teleport reset and simulation LOD; all but self-collision on the GPU too. 8.10a: garments worn in play (`WornGarment`, `cloth.step`, `ClothStatus`), `cloth.proxies`, `[cloth] backend` / `simulate`; the embedding moved to `concordia-assets` for the renderer. 8.10c: the paint brush (`cloth.vertices`, `cloth.paint`, `cloth.brush`) and the debug layers. 8.16: the solver reads every map: per-link stiffness (`loose_compliance`), per-vertex damping and the backstop, on the CPU and GPU; the `cloth_backstop` layer.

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
