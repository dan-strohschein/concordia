# Garments (`concordia-cloth`)

Capes, skirts and other cloth worn by skinned characters, simulated with XPBD on the GPU (or the CPU reference). Cloth is cosmetic: it never changes the world hash, and gameplay never reads it (ADR-0183).

## Making a garment
- Add `[cloth]` to `concordia.toml`. It needs `[assets]`, and `[physics]` for world collisions. Its settings are `backend = "auto" | "cpu" | "gpu"` and `simulate`.
- `cloth.create { mesh, path, triangles, max_error, tethers }` turns a skinned render mesh into a `.garment.ron`, as one undoable edit.
  - A coarse simulation mesh (welded and simplified toward `triangles`) and the render mesh's place on it are derived data in `.concordia/ddc`.
  - The same mesh and settings always give the same simulation vertices, in the same order.
- `cloth.inspect { path }` reports the simulation mesh's vertices and triangles, its anchors and tethers, and whether the derived data was cached.

## Maps: what moves
- Maps hold one value per simulation vertex, or one for all: `max_distance`, `backstop_distance`, `backstop_radius`, `stiffness`, `mass`, `damping`.
- **Every vertex starts skinned** (`max_distance` 0). Free the parts that should swing with `cloth.set_map { path, map, value }`, where `value` is `{"Uniform": v}` or `{"PerVertex": [...]}`; a per-vertex map needs one value per simulation vertex.
- Vertices with max distance 0 are anchors. They follow the skin exactly, and every free vertex is tethered to its nearest anchor (`Geodesic` or `Euclidean`), so cloth never stretches past its rest length from it.
- What each map does in the solver:
  - `max_distance` (m): how far a vertex may leave its skinned place; 0 makes it an anchor.
  - `mass` (kg, more than 0).
  - `stiffness` (0 to 1, default 1): each link takes the lower of its two vertices' values. At 1 a link is as stiff as the solver's compliance makes it; lower adds `loose_compliance` × (1 − s) / s to it; at 0 the link does nothing.
  - `damping` (per second, 0 or more, default 0.1): each vertex's own rate. A garment's map replaces the solver's `damping` setting, which only plain sheets use.
  - `backstop_radius` and `backstop_distance` (m): a sphere of that radius, `distance` + `radius` behind the vertex's skinned place along the skin's normal. The vertex is kept outside it, so the cloth can't sink into the body behind it. A radius of 0 means no backstop. The normal faces away from the body when the garment's triangles wind outward, as `cloth.create`'s do.
- **To paint a region:**
  - `cloth.vertices { entity, world, map }` reports where a wearer's simulation vertices are, and their map values.
  - `cloth.paint { entity, map, at, mode, value, radius, falloff, mirror }` dabs around world points: `Paint`, `Erase` or `Smooth`, with a `Smooth`, `Linear` or `Constant` falloff and an optional X mirror. It is written per vertex, as one undoable edit.
  - The editor's **Garment paint** panel does the same with a brush: pick the garment and map, set value, radius, falloff and mirror, and paint. The viewport tints the garment by value, and each stroke is one undo.

## Solver settings
A garment's `solver` section (edited in the file) sets:
- `substeps`: more is stiffer;
- `gravity`, the stretch and bend compliances, `loose_compliance` (what lowered stiffness adds), `damping` (plain sheets only; garments damp by their map) and `max_speed`;
- `thickness` and `friction` against colliders;
- `self_collision` (opt-in, CPU only);
- `teleport_distance`: a skin jump beyond it snaps the cloth back, still;
- `lod_distance`: beyond it, the garment is plain-skinned.

See ADR-0182.

## Bodies and the world
- `cloth.proxies` fits spheres, capsules and tapered capsules to a skeleton's joints from its skinned mesh, and writes a `.proxies.ron`. Edit them if they're off; one body file serves every garment its wearer has.
- In play, the cloth also collides with nearby physics bodies (boxes, spheres, capsules, cylinders, hulls, compounds) and is blown by `ClothWind`.

## Wearing it
- Give the character's entity `WornGarment { garment, proxies }`. At play start `[cloth]` loads it. Each tick, after animation, the simulation mesh is skinned by the wearer's pose and solved.
- The render mesh follows on the GPU: only the simulated positions are uploaded, and every visible vertex, normal and tangent is built there.
- A garment that fails to load is drawn skinned, and the failure is logged.
- `ClothStatus` (read with `query_run` in play) reports what the garment is doing, and on the GPU how long its last step took there (`gpu_ms`).
- **Debug layers** in play: `cloth_mesh` (the simulation mesh), `cloth_tethers`, `cloth_max_distance` (each free vertex's allowed circle around its skinned place), `cloth_backstop` (each free vertex's backstop sphere) and `cloth_proxies` (the body).

## CPU and GPU
- The GPU solver runs the CPU reference's constraints in the same colour order, with no atomics: on one machine it repeats bit for bit, and it matches the CPU within a tolerance (ADR-0183).
- Without a GPU, `backend = "auto"` runs on the CPU.

## Limits
- The garment debug layers draw in play only.
- Self-collision runs only on the CPU solver.
- Force fields push loose cloth sheets in tests, but not worn garments yet.
- Each GPU step reads its state back before the renderer gets it, since the two use different devices.
- Simulation LOD in play needs a camera position, which the play world doesn't have yet.
