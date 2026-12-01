# Destruction (`concordia-fracture`, `concordia-destruction`)

Breakable objects, authored once and broken at runtime on Jolt. Fracture is an authoring step: it cuts a mesh into pieces, which are derived data. Destruction runs in play only. It is deterministic, replayable and part of the world hash; the edit world is never broken.

## Fracturing a mesh
- Add `[fracture]` to `concordia.toml`; it needs `[assets]`.
- Call `fracture.generate { mesh, pattern, seed, path, metres_per_tile, interior_material, structure }`. The mesh is a closed `asset:<id>#mesh/…`. It writes a `.breakable.ron` recipe as one undoable edit and returns each piece's cell, triangles and volume.
- **Patterns:**
  - `Uniform { cells }` and `Clustered { clusters, per_cluster, spread }` (Voronoi);
  - `Radial { impact, cells, falloff }`, denser near an impact point;
  - `Slices { normal, count }`;
  - `Bricks { size }`, a running bond.

  At most 1,024 cells for the Voronoi patterns (`Uniform`, `Clustered`, `Radial`), whose cells are clipped against every other site, and 4,096 for `Slices` and `Bricks`, which are linear. The same mesh, pattern and seed always give the same pieces.
- **The recipe is the source of truth.** The pieces live in `.concordia/ddc`, keyed by the recipe, the source mesh's bytes and the cutter's version, and are rebuilt when missing. `fracture.inspect { path }` reports them, and whether they came from the cache.
- **Cut faces** get `interior_material` (default: the source's), with UVs at `metres_per_tile`.
- **`structure`** sets what holds the pieces together:
  - `density` (default 2,400 kg/m³) and `strength` per square metre of contact (default 1e5);
  - edge overrides by cell pair;
  - optional cluster `levels` (k-means or manual groups, each with a damage threshold).

  Bonds join pieces whose cut faces touch; a bond's strength is its contact area × `strength`.

## Breaking in play
- Add `[destruction]`; it needs `[physics]`. Its settings are `breaks_per_tick` (64), `max_debris` (512), `debris_lifetime` (0: for ever) and `min_debris_volume`.
- Give an entity a `Transform`, a `RigidBody` and a `Breakable { recipe, anchors, impact_radius }`. On its first play tick it becomes one body: a compound of its pieces' hulls, carrying a `Fragment` with each bond's damage.
- **Impacts strain bonds.** A contact adds its strength to every unbroken bond within `impact_radius`, fading linearly with distance. Bonds whose damage reaches their strength break, at most `breaks_per_tick` a tick.
- **A fragment whose bonds no longer connect splits into its parts:**
  - each part's id derives from its parent and its lowest piece, so runs match at any thread count;
  - each part keeps its share of the momentum;
  - a part holding an `anchors` cell is static.
- **Debris** is a part split off a breakable:
  - it ages in `DebrisAge`;
  - past `max_debris`, the oldest goes first;
  - below `min_debris_volume`, it loses its collision;
  - or, with `[vfx]` and `[destruction.debris_burst]` (`effect = "asset:<id>"` of a `.vfx.ron`, `emitter`, `particles_per_piece` (4), `max_particles` (4096), `lifetime` (2 s), `inherit_motion` (false)), an unanchored part below `min_debris_volume` never becomes a fragment: a split's small parts raise one particle burst at their centre of mass, with no body. Bursts' particles stay under `max_particles` (the oldest burst goes first).
- **Break bursts** (`[destruction.break_burst]`, with `[vfx]`: `effect`, `emitter`, `particles_per_square_metre` (100), `max_particles` (4096), `lifetime` (2 s), `inherit_motion` (false)) add chips at every break, on top of the pieces, as Chaos feeds Niagara its break events. Each tick a fragment breaks bonds, one burst rises at their area-weighted centre with `particles_per_square_metre` × their contact area (at least one). It changes no fragment: the same parts, poses and bodies as without it. `BrokenBondBurst` records it; break bursts have their own `max_particles` (the oldest goes first) and lifetime.
- **What bursts inherit.** Both kinds carry the motion of what they break from, as a part does: `velocity` (the parent's `v + ω × r` at the freed pieces' centre of mass; for a break that frees nothing, at the break), `thrown` (their share of blows an anchored parent absorbed, as velocity), `angular` and the `blow`'s push (the absorbed blows', else this tick's impacts'; zero for none). With `inherit_motion = true` they reach the effect as its `Float3` parameters `linear` (`velocity + thrown`), `angular` and `blow`, which it must declare. Bind the built-in module `inherit_motion`'s `linear` and `angular` to the first two (each particle gets the body's velocity at its spawn point) and `init_velocity_cone`'s `direction` to `blow`, so chips fly the way the break throws them. A burst's entity is never turned, so its emitter space is the world's.
- **The quarry** (`examples/m8-quarry`, `vfx/small_debris.vfx.ron`) turns on break bursts (80 a m²) and small-debris bursts below 0.001 m³: only sub-unit chips would convert, so every masonry unit (a half brick, 0.0039 m³, or a brick) stays a body and, in this wall, it never fires.

## Fields
A `Field { shape, falloff, effect, magnitude, duration }` is an ordinary component placed by its `Transform`, so graphs and scripts can drive it.
- **Shapes:** `Sphere`, `Box`, `Plane`, `Everywhere`.
- **Falloffs:** `None`, `Linear`, `InverseSquare`.
- **Effects:**
  - `Strain` adds damage over time;
  - `Crumble` breaks every bond of a fragment it touches;
  - `Anchor` pins what it covers;
  - `Kill` removes debris;
  - `Force` pushes each tick, and `Impulse` once;
  - `Sleep` stops what it covers;
  - `Disable` takes it out of physics while covered.

From an agent in play, `destruction.crumble { entity }` and `destruction.apply_strain { center, radius, amount }` add damage; bonds break on the next tick.

## How it is drawn
When the recipe's pieces are baked, a breakable draws as one surface mesh and one interior mesh, each one instance. Its parts share one palette, with one matrix per piece. The breakable's `MeshRenderer` material is used for the surface, and `interior_material` for cut faces.

## Caches: a collapse recorded once
- `destruction.record { action: "start", entity, name, checkpoint_every, replay }` in play, then `stop`.
  - It stores the collapse in the DDC and names it in the recipe's `caches`, as an undoable edit.
  - Samples are 1 mm and 0.1° accurate, with keyframes of velocity and break state.
- `destruction.play { entity, name, live_at }` drives the parts from the cache, with no simulation. At `live_at` they become live again, with the keyframe's velocities.
- A cache whose recipe changed is **stale**, and playing it is an error, never wrong.
  - If it was recorded while `replay.record` ran (`replay` given), `destruction.rebuild` re-runs that replay and must reproduce the same bytes.
  - `destruction.export { recipe, name, path }` writes a `.dcache` file to commit.

See ADR-0181.

## Seeing it
- **The editor's Fracture panel** fractures a mesh into a breakable in one undo and has an **Explode** slider. That slider calls `destruction.preview { explode }` (0 to 10), which draws each piece pushed out from the centre.
- **Debug layers**, from the View menu or `viewport.overlays`:
  - `fracture_pieces`: the exploded preview;
  - `fracture_bonds`: bonds between piece centres, coloured by strength, in the edit world and in play;
  - `fracture_clusters`: one colour per cluster level;
  - `destruction_strain`: in play, each unbroken bond green to red by damage over strength;
  - `fields`: every field's shape, with falloff rings.

## Checking it
- `query_run` with `Fragment` lists the parts and their pieces in play; `Played` lists parts driven by a cache.
- `capture_screenshot` on the play world shows the break, with any of the layers above.

## Limits
- Cluster levels are computed but not used at runtime yet, and far breakables don't break coarser (distance LOD).
- The source mesh's UVs aren't carried through the cut, so faint seams can show where cut faces meet.
- Convex decomposition of concave pieces and faster Voronoi are in the backlog.
- GPU-only cosmetic debris is in the backlog; gameplay destruction stays on the CPU (ADR-0183).
