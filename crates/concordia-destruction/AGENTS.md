# concordia-destruction: agent guide

## Purpose
Destruction at runtime: a fractured breakable (`concordia-fracture`) is one Jolt body in play until impacts strain its bonds past their strength. Then it splits into its connected parts, deterministically. Play only; the edit world is never touched (ADR-0032).

## Public entry points
- Components: `Breakable { recipe, anchors, impact_radius }` (authored, with a `Transform` and a `RigidBody`), `Fragment { recipe, anchors, impact_radius, pieces, damage, broken }` (runtime), `Absorbed { blows: [AbsorbedBlow { point, push, speed, pieces }] }` (runtime, 8.11c2), `SmallDebrisBurst { seconds, particles }` (runtime, M11 11.8b)
- `destruction_system(Arc<dyn BreakableSource>, DestructionSettings { breaks_per_tick, max_debris, debris_lifetime, min_debris_volume, debris_burst: Option<DebrisBurst { effect, emitter, particles_per_piece, max_particles, lifetime, inherit_motion }>, break_burst: Option<BreakBurst { effect, emitter, particles_per_square_metre, max_particles, lifetime, inherit_motion }> })`: the `destruction.break` system for `PostPhysics`
- `BreakableSource` (`load(recipe) -> Arc<Loaded { fracture, structure, looks }>`), `MemorySource` (`with(recipe, loaded)`); `PieceLooks { surface, interior, interior_material }`: how the pieces are drawn (none: not drawn)
- `Field { shape: FieldShape { Sphere, Box, Plane, Everywhere }, falloff: Falloff { None, Linear, InverseSquare }, effect: FieldEffect { Strain, Crumble, Anchor, Kill, Force, Impulse, Sleep, Disable }, magnitude, duration }` (an ordinary component, placed by its `Transform`), `FieldAge` (play-only), `Field::weight`, `Field::away` (the way it pushes a point)
- `ClothPushes` (M8 8.9): force and impulse fields as a `concordia_cloth::ForceSource`; `ClothPushes::new(Vec<(Field, Transform, first)>)`, `ClothPushes::of(&World)`
- Methods (play only): `destruction.crumble {entity}` and `destruction.apply_strain {center, radius, amount}` → `{bonds}`
- The preview (8.10c): `destruction.preview {explode}` (0 to 10) → `{breakables, pieces}` loads the edit world's recipes (not baked) into engine state for the fracture layers. Debug layers: `fracture_pieces` (each piece's triangles, moved `explode` × its offset from the whole's centre of mass, in its own colour shaded by a fixed light), `fracture_bonds` (piece centre to piece centre by strength relative to the strongest, `strength_color`; in play too, each fragment's unbroken bonds), `fracture_clusters` (each level's spokes to its members and bonds between its clusters, one colour per level), `destruction_strain` (play: unbroken bonds by damage over strength, `strain_color`: green, yellow, red) and `fields` (sphere: three great circles; box: its edges; plane: a 2 m square and its normal; everywhere: an axis cross; falloff rings where the weight is 3/4, 1/2 and 1/4)
- Caches (8.6, ADR-0181): `destruction.record {action: start|stop, entity, name, checkpoint_every, actor}` (stop stores the cache in the DDC and names it in the recipe's `caches`, an undoable edit) and `destruction.play {entity, name, live_at}`; 8.6b: `record`'s `replay` (names the replay recorded alongside), `destruction.rebuild {recipe, name}` (runs that replay with a recorder armed at the first sample's clock tick; the result must have the recorded key) and `destruction.export {recipe, name, path}` (a `.dcache` project file, read when the DDC lacks the cache and its key matches); `cache::{Cache, Recorder, CacheSpec, PartState, Keyframe, CACHE_VERSION}` (the format); `Played { cache, tick }` marks parts driven by a cache
- `DestructionModule` (`[destruction] breaks_per_tick`): registers the components; at play start loads every recipe the play world's breakables name (`concordia_fracture::load`, then `structure`), bakes its pieces into a surface and an interior mesh (`concordia_fracture::piece_mesh`) held by the `AssetDb` (`insert_derived_mesh`, under `piece_mesh_ref`), and schedules the system
- Bench: `cargo bench -p concordia-destruction --bench destruction` (a 2,000-brick wall crumbling at 120 Hz: `wall_breaks`, `debris_falls`)

## Invariants
- A breakable becomes a fragment on its first play tick: a `ColliderShape::Compound` of its pieces' hulls (mesh space = body space), `RigidBody.mass` from the structure, `ContactReports { min_strength: 0 }`; static if it holds an anchored cell.
- Strain: each `ContactImpact` on a fragment adds strength × (1 − d / `impact_radius`) to each of its unbroken bonds, where d is the distance from the impact to the midpoint of the bond's two piece centres (mesh space).
- Breaks: bonds whose damage reaches their strength break, sorted by fragment id then bond, at most `breaks_per_tick` per tick; the rest stay due and break on later ticks.
- Splits: union-find over the unbroken internal bonds; parts are ordered by their lowest piece. Each part:
  - gets an id derived from its parent and its lowest piece (UUIDv5), so ids don't depend on thread count or order;
  - keeps the parent's transform;
  - moves as it did inside the whole (v + ω × r at its centre of mass, same ω), so momentum is kept;
  - is static if it holds an anchor, otherwise dynamic.
- The push an anchor absorbed (8.11c2): a static (or kinematic) fragment takes no push from a contact, so an impact's momentum would be lost to it.
  - When a `ContactImpact` on such a fragment leaves bonds due, `damage` keeps it as an `AbsorbedBlow`: the impact point and normal (mesh space), the pieces it frees (those in no anchored part once every due bond breaks) and speed = strength / Σ mass × reach over them, where reach = 1 − d / `impact_radius` (0 beyond) and d is the distance to the piece's centre.
  - At a split, each loose part gets an `Impulse` (at its centre of mass) of speed × Σ mass × reach over its pieces in the blow, along the normal; anchored parts carry the blows on, for breaks the budget deferred. So nearer parts fly faster, and the parts never get more than the strength in all.
  - `settle_absorbed` drops a fragment's blows once it has no bond due. Dynamic wholes never absorb: their parts inherit v + ω × r as before.
- Fragment state is a component, so it is hashed, saved and restored with the play world. Nothing iterates a hash map.
- Fields act at one point each tick: after setup, before impacts, fields in id order over fragments in id order.
  - `Strain` adds magnitude × weight × dt to each bond inside it.
  - `Crumble` makes every bond of a fragment due once any of its pieces is inside.
  - `Anchor` adds the covered cells to the fragment's anchors and makes it static.
  - `Kill` despawns debris (fragments without a `Breakable`) whose centre of mass is inside.

  - `Force` adds magnitude × weight × dt as an `Impulse` at the fragment's centre of mass, and `Impulse` adds magnitude × weight once, on the field's first tick. Both push away from the field's centre, or along its normal for a plane.
  - `Sleep` sends `Sleep`.
  - `Disable` holds `PhysicsDisabled` while the fragment is covered.

  Every field ages in `FieldAge`; one with a duration leaves the play world when it ends.
- Debris is every fragment without a `Breakable` (parts split off). After breaking, each tick:
  - it ages in `DebrisAge`;
  - past `debris_lifetime` (when that is set) it is removed;
  - below `min_debris_volume` it loses its `Collider`, so it has no body;
  - past `max_debris`, the oldest go first (ties: lower id).
- Small debris as particles (M11 11.8b): with `debris_burst` set, a split's unanchored parts below `min_debris_volume` never become fragments. Together they raise one burst: an entity (`burst_id`, derived like `child_id`) at their centre of mass in world space, with a `Transform`, a `VfxEffect` playing `effect` (`concordia-sparx`), a `SmallDebrisBurst` and no body, and a `VfxBurst` signal of `particles_per_piece` × pieces, capped at `max_particles`. Each tick bursts age; past `lifetime` they are removed, and while their particles are over `max_particles` the oldest go first. They never count as debris. Anchored small parts, and every small part without `debris_burst`, keep the collision drop above. Parts from a played cache are not converted.
- Break bursts (11.8b follow-up; Chaos plus Niagara's pattern): with `break_burst` set, each tick a fragment breaks bonds `split` raises one more burst entity (`derived_id(parent, "break-burst:", lowest bond)`) at the broken bonds' area-weighted centre, with `particles_per_square_metre` × their area (at least 1, capped), a `BrokenBondBurst` and no body. It is added on top of the pieces and changes no fragment. Break bursts age and keep their own budget by the same rule (`age_bursts`).
- Burst motion: both kinds record `velocity` (the parent's `v + ω × r` at the freed pieces' centre of mass, `motion_of`; at the break when it frees none, `motion_at`), `thrown` (the absorbed blows' share, `owed`, over their mass), `angular` and `blow` (the absorbed push, else this tick's `ContactImpact`s). With `inherit_motion` they set the effect's `Float3` parameters `BURST_MOTION_PARAMS` (`linear` = `velocity + thrown`, `angular`, `blow`), for Sparx's `inherit_motion` module.
- Fields and the methods only add damage; bonds break in `break_bonds`, under the budget. `Crumble` and `destruction.crumble` set damage to `breaking_damage(strength)`, the least `f32` that reaches the `f64` strength.
- Drawing (8.5b): when the recipe has `looks`, a breakable's first tick swaps its `MeshRenderer` for a `PieceRenderer` (`concordia-assets`) of the baked meshes: the surface with the `MeshRenderer`'s material (the default without one), the interior with the recipe's `interior_material` (else the same). Its `group` is the breakable's id, and every part split off copies it, showing its own pieces, so the renderer joins all parts into one palette and one instance per mesh (8.5c). The renderer never sees `Fragment`, and the simulation never reads `PieceRenderer`.
- Caches (8.6): recordings and playbacks are play-world resources (never hashed). Each tick the system plays caches first and records last. A recording follows the breakable's parts through splits by their derived ids (`child_id` of a part that went this tick). Playback takes the breakable's body and fragment away; parts have no body, show the cache's pose each tick (holding the last) and carry `Played`; at `live_at` they get the latest keyframe's velocity and fragment back through `attach`. A stale (recipe hash differs) or missing cache is an error, never played.
- Cluster levels and their damage thresholds aren't used at runtime yet.
- Fields on cloth (8.9): destruction depends on cloth, never the reverse. `ClothPushes::push_at` sums, per vertex, `magnitude` N (`Force`) or `magnitude` N·s on the first tick (`Impulse`) along `Field::away`, times `Field::weight`; the same direction and weight fragments get. `ClothPushes::of` reads the world's fields in id order; one with no `FieldAge` is on its first tick, so read it before the destruction system ages them.
- **Network sides** (M22 22.3-pre-a): `destruction.break` is `server_only`, its piece drawing and bursts included.

## How to test
The debug layers and the preview: `tests/debug.rs`.
`cargo nextest run -p concordia-destruction`

## Common tasks
- **A new strain source** (fields, 8.4): add damage to `Fragment::damage` before `break_bonds` runs; never break bonds directly.

## Don'ts
- Don't run destruction in the edit world or from a method; it is a play system only.
- Don't spawn parts with fresh random ids.

## References
- Müller, Chentanez and Kim, "Real Time Dynamic Fracture with Volumetric Approximate Convex Decompositions" (SIGGRAPH 2013); Jolt Physics documentation (compound shapes, contact listeners); Glenn Fiedler, "Snapshot Compression" (Gaffer On Games, 2015: smallest-three quaternions, quantized positions) for the cache's samples.

## Status
M8 8.3: breakables, strain, the break budget, splits with momentum, anchors, the `[destruction]` module. 8.4a: fields (strain, crumble, anchor, kill), `destruction.crumble` and `destruction.apply_strain`. 8.5a: the debris budget, lifetime and small-debris collision. 8.4b: force, impulse, sleep and disable through `concordia-physics`'s `Impulse`, `Sleep` and `PhysicsDisabled`. 8.5b: fragments drawn as rigid pieces of two shared meshes (2 instanced draws per breakable), the `destruction` bench, `breaking_damage` (crumble reached only bonds whose strength rounded up in `f32`). 8.5c: one palette per breakable (`PieceRenderer.group`). Distance LOD (coarser breaking far away) waits for cluster levels at runtime. 8.6a: destruction caches (record, play, staleness, switching to live). 8.6b: rebuilding from the replay, exported `.dcache` files. 8.9: `ClothPushes`, the fields' adapter for cloth; `Field::away` shared with the fragments' pushes. 8.11c2: `Absorbed`, the push an anchor absorbed, given to the parts an impact frees (`tests/impact_push.rs`). M11 11.8b: small debris as a Sparx burst (`debris_burst`, `SmallDebrisBurst`; `tests/debris.rs`).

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
