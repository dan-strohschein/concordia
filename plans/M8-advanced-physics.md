# M8: Advanced physics (destruction and GPU garments)
Status: **Done (the author, 2026-11-29).** Still planned: 8.15 (fragment UVs); M8's agent demo and perf budgets moved to M7 7.0c · ADR-0012 · History: Depends on: M1 (Jolt, physics module, RHI compute, Slang), M2 (skeletal animation and skinning, mesh import) · Destruction phases 8.1–8.6 may start right after M1; garment phases 8.7–8.10 need M2 · Detail level: **Refined after M4 (2026-11-27; Q1–Q8 approved)** · **Phase 8.0 done** (8.0a–d: hull and compound colliders, contact impacts, mid-play bodies, the soft-body reference) · **Phase 8.5 done** (8.5a debris budget; 8.5b pieces drawn as two instanced draws per breakable, the broken-wall golden, the bench; 8.5c one palette per breakable; distance LOD and the bench's numbers deferred) · **Phase 8.11 in progress** (8.11b done: the quarry, `examples/m8-quarry`, with linear patterns' 4,096-cell cap, generated garment panels skinned by joint name and `InputButton` for graphs; 8.11c done: the gate's items 1–4, `tests/gates/m8_destruction.rs` and `m8_garments.rs`, two goldens, Jolt on the engine's threads, `ClothStatus.gpu_ms`; 8.11c2 done: an impact's push goes to the parts it frees from an anchored breakable (`ContactImpact.normal`, `Absorbed`), so the gate's shot needs no force field; 8.11d's agent demo moved to M7 7.0c; 8.11f done on the RTX 3090: check full, vulkan, regression (the fracture blake3 matches across platforms) and the mutation sweep (all 142 killed), with the cache angle fix and cloth's GPU tests running on Vulkan; the author's decision summary next) · **Phase 8.10 done** (8.10a garments in play: `WornGarment`, `cloth.step` in the Presentation phase, `ClothStatus`, `cloth.proxies`, the render mesh deformed on the GPU, the cape golden; 8.10b Studio roles get the fracture, destruction and cloth tools, two skills; 8.10c the editor's Fracture and Garment paint panels, the engine-side paint brush (`cloth.vertices`, `cloth.paint`, `cloth.brush`), the explode preview and engine-drawn layers for bonds, clusters, strain, fields and garment constraints; garment views in the edit world deferred) · **Phase 8.9 done** (collision and forces: body proxies, Jolt's world through `bodies_in_box`, friction, wind and 8.4's fields, teleport reset, simulation LOD, on the CPU and GPU; self-collision on the CPU only, GPU self-collision deferred) · **Phase 8.8 done** (8.8a CPU reference solver, ADR-0182, ADR-0183; 8.8b the GPU solver: coloured Gauss–Seidel in Slang compute, its deterministic mode, the CPU/GPU backend choice) · **Phase 8.15 planned** (fractured pieces keep the source's UVs and normals) · **Phase 8.16 built** (the backstop, stiffness and damping maps in the solver, CPU and GPU; Q1–Q4 approved) · **Phase 8.14 built** (culling statistics tallied on the GPU: the canyon's frame 2.5–3.4× faster on the RTX 3090) · **Phase 8.13 built** (perf measurement that keeps the GPU busy, V7/V8: queued offscreen frames, readback apart, `stats.readback`; the Mac budgets await the author) · **Phase 8.12 in progress** (Vulkan on real hardware, added 2026-11-28: 8.12a done: device lifetime at exit, X11 test surfaces, the perf probe; 8.12b done: GI probe lookups fixed, NVIDIA miscomputes negative `OpSRem`; 8.12c the editor viewport, follow-ups and the real-GPU runner) · **Phase 8.7 done** (the garment asset: 8.7a simulation mesh, embedding, maps, tethers; 8.7b DDC store, `[cloth]`, `cloth.create` / `inspect` / `set_map`) · **Phase 8.6 done** (destruction caches, ADR-0181: 8.6a record, play, staleness, switching to live; 8.6b rebuilding from the replay, exported `.dcache` files) · **Phase 8.4 done** (fields: strain, crumble, anchor, kill, force, impulse, sleep, disable) · **8.3 done** (breaking on Jolt) · **8.2 done** (connection graph, cluster levels) · **Phase 8.1 done** (8.1a–c: Manifold cutter and five patterns; hulls and interior UVs; `.breakable.ron` and `fracture.generate`) · Estimated effort: ~20 weeks (range 16–26), author plus agents

> Outline plan with phase breakdowns and test lists. Refine when M2 lands: the skinning data layout (8.7, 8.10), the mesh import path for garments, and M3's replay format if caches build on it (8.6).

## Refinement after M4 (2026-11-27; Q1–Q8 approved by the author the same day)
The plan predates M2. Checked against `main` after M4; the phases below stand, with the changes and proposals here. Q1–Q8 were my recommendations; the author approved all eight as written.

### What exists (findings)
- **Physics.**
  - `jolt-sys` binds world create/step/save/restore, body add/remove/state/move-kinematic, contact events (who and whether a sensor, **no impulse**), raycasts (now skipping sensors, M4 4.13a) and characters.
  - `concordia-physics` colliders are box, sphere, capsule and cylinder only. **No convex hull, compound or soft-body shapes are bound,** though vendored Jolt v5.7 has `ConvexHullShape`, `StaticCompoundShape`, `MutableCompoundShape` and soft bodies.
  - Bodies are made by `sync_bodies` from components; nothing splits a body during play.
- **Rendering.**
  - GPU compute on Metal and Vulkan through the RHI, with Slang.
  - GPU skinning (`skinning.rs`, `skin.slang`).
  - Meshlets with GPU culling and instanced draws (M4 4.3–4.4); meshopt (simplification); `concordia-bvh`; per-pass GPU timing; FLIP goldens and the path tracer.
- **Everything else.**
  - Replay format 2 (M4 4.12d) with per-tick checkpoints and an external-output list.
  - Terra signals and observers.
  - The graph node library (get/set for any reflected component, so fields become graph-scriptable for free).
  - The editor's panel and engine-drawn overlay patterns (M2, M4 4.11), and MCP tool generation.
- **Out of date in this plan:**
  - Open question 1 (start destruction before M2) no longer applies.
  - The skinning layout and replay format it waited for exist.
  - M12's rigs don't exist yet, so garments follow the skinned pose as M2 draws it (8.7's note stands).

### Decisions (approved)
- **Q1: a physics groundwork phase, 8.0, before 8.1.** It binds and exposes:
  - convex hull and compound colliders (`ColliderShape::ConvexHull`, `::Compound`; mutable compound for splitting);
  - contact impulse and point in `ContactBegan`, and a per-contact strength signal;
  - adding and removing bodies mid-play deterministically (sorted, between steps);
  - Jolt soft bodies, test-only, as 8.8's oracle.

  Tests first; every existing physics replay and golden unchanged.
- **Q2: how meshes are cut (ADR-0180).** Run the planned spike in 8.1, leaning towards binding `manifold` (Apache-2.0) behind a new `manifold-sys` crate (the `jolt-sys` pattern, vendored under `third_party/`). Our own exact-predicate cutter is the fallback if the binding is too heavy or not deterministic across platforms.
- **Q3: where caches live (ADR-0181).** In the DDC, rebuilt from the `.breakable.ron` recipe plus a recorded replay of the collapse, since text stays the source of truth. A committed binary only by an explicit `destruction.export`. Caches reuse replay format 2's checkpoint machinery rather than a second recording system.
- **Q4: authority (ADR-0183).**
  - Gameplay destruction is CPU only, on Jolt: deterministic, replayable, hashed.
  - GPU cloth is cosmetic by default: not hashed, with a deterministic mode for tests.
  - GPU-only cosmetic debris goes to the backlog.
- **Q5: two tracks, like M4.** Destruction (8.0–8.6) first; garments (8.7–8.10) can start once 8.0 lands, since they need only the soft-body oracle and skinning; 8.11 joins them.
- **Q6: a proving ground.** A small original example, `examples/m8-quarry`: a stone wall on an anchored base, a projectile launcher and a caped character on an M2 walk clip. It is generated from seeds like the canyon (recipes committed, meshes in the DDC), so the gate needs no port content.
- **Q7: the agent demo** (gate item 5) runs scripted through the Engine API in CI, as M3's Studio loop did, plus a live run on the author's subscription recorded in the As built.
- **Q8: perf.** Destruction's 120 Hz bench and cloth's 1.5 ms per character are asserted on the reference machine, under P1's rule from M7 (perf runs alone, after the budgets are recalibrated). They are recorded, not gated, if M8 runs before M7's recalibration.

### As built
**8.0a** (`m8/8.0-physics-groundwork`, done): convex hull and compound colliders.
- **`jolt-sys`:** `CJ_SHAPE_CONVEX_HULL` and `CJ_SHAPE_COMPOUND` (Jolt `ConvexHullShape` with the default convex radius; `StaticCompoundShape` of hulls), plus `cj_convex_hull_triangles`.
- **`concordia-physics`:** `ColliderShape::ConvexHull { points }` and `::Compound { parts }`, validated (at least 4 finite points; a hull with no volume is rejected and reported). `hull_triangles` exposes the hull's faces.
- **`concordia-nav`:** hull and compound colliders are navmesh sources, through the physics hull.
- **Editor:** schemas and TypeScript types regenerated.
- **Bugs found on the way, each pinned by a test:**
  - Jolt builds a zero-volume hull from flat points (NaN mass), so the shim now checks volume.
  - Jolt keeps hulls around their centre of mass, so the triangles must be placed there; without that, an off-origin hull's triangles came back centred.
  - Navigation's `outward` orients triangles from the shape's origin, which flips the faces of a compound's off-centre parts, so hulls skip it.
- **Test log:**
  - The jolt-sys smoke tests failed first: link error, then rejection and recentring.
  - The physics `shapes` tests and the navmesh test failed first: no variants, then the wrong area, which led to the two navigation bugs above.
  - One fixture of mine needed hull faces mid-cell; a face on a cell boundary goes to one side only (the file's own rule).
  - Contract consumers: API, MCP, app, scene, crowds and reflect; editor schemas.
  - Checks: fmt, clippy (workspace).

**8.0b** (done): contact impacts.
- **Opt-in:** `ContactReports { min_strength }` gives `ContactImpact { other, strength, point }` signals. Existing scenes raise the same signals as before, so no replay or golden changed.
- **Strength:** the closing speed along the normal times the pair's reduced mass, taken in the shim's `OnContactAdded`. A 2 kg ball dropped 5 m measures 19.75 N·s against the expected 19.81.
- **Test log:** the `impacts` tests failed to compile first (no types), then passed. The measured value was printed to confirm it.

**8.0c** (done): bodies changing mid-play.
- `midplay` tests pin what M2 built: spawned pieces carry the whole body's momentum, and a mid-play split hashes the same at 1, 2 and 8 threads and on a rerun.
- **Test log:** these passed once my test was right; they prove, rather than drive, the existing mechanism. The first failure was mine: I forgot the bodies' default linear damping (one tick of 0.05/s).

**8.0d** (done; **Phase 8.0 done**): Jolt's soft body as the cloth reference.
- **`jolt-sys`:** `cj_soft_body_add` and `cj_soft_body_positions`.
- **`concordia-physics`:** `SoftReference` and `SoftSheet`, which own their own Jolt world.
- **What the tests show:** a sheet pinned along its top row hangs about 1 m below it, stays finite, and repeats exactly.
- **Rejected as errors:** no faces, an index out of range, a degenerate face, mismatched lengths, and NaN. Jolt only asserts against degenerate faces, and its asserts are compiled out, so the shim checks them itself.
- **Test log:** the smoke test failed to link first, and the physics test failed to compile first (no types); both then passed.

**8.1a** (done): the cutter and the patterns (ADR-0180).
- **`manifold-sys`:** Manifold v3.5.5's core (Apache-2.0), vendored under `third_party/manifold` and built with `cc`: sequential, no fused multiply-add, no cross sections. A C shim exposes one operation, `cm_clip_convex`, which clips a closed mesh by a convex cell and marks the cut faces. Hand-written bindings, checked by a header hash, and a checked wrapper, `safe::clip_convex`.
- **`concordia-fracture`:** `fracture(mesh, pattern, seed)`. The patterns are `Uniform`, `Clustered` and `Radial` (Voronoi cells from bisector planes), `Slices` and `Bricks` (running bond). Pieces come with a material slot per triangle (`Surface` or `Interior`); cells that miss the mesh make no piece. At most 1,024 cells.
- **What the tests show:**
  - on a box and a concave L-prism, the pieces' volumes sum to the source's within 1e-4;
  - no point is in two pieces (sampled with the generalised winding number);
  - every piece is closed and manifold;
  - cut faces, and only those, are interior;
  - the same seed gives the same bytes;
  - bad meshes and patterns are errors.
- **Moved to 8.1b:** `hull_contains_its_piece` (hulls per piece through `concordia-physics`), interior UVs, `fracture.generate` and `.breakable.ron`.
- **Test log:**
  - `manifold-sys`'s clip tests were first run after the shim existed, so they weren't seen failing first.
  - The fracture tests were written first and run against a stub that returns no pieces: 7 of 8 failed. `every_piece_is_closed_and_manifold` passed on the stub because it found no pieces to check. All 8 then passed with the cutter.
  - `pieces_are_the_same_bytes_on_every_platform` pins a blake3 of every pattern's output, taken on macOS (ARM). Linux CI (x86) only lints, so this pin is first checked on Linux at the next regression run.
  - Checks: fmt, clippy, cargo deny licenses.

**8.1b** (done): what a piece needs for play.
- `Piece::centre_of_mass` (uniform density).
- `Piece::collider`: a `ColliderShape::ConvexHull` of the piece's vertices, relative to its centre of mass. Concave pieces get their hull; convex decomposition (CoACD or V-HACD) moves to the backlog until a test needs it.
- `Piece::interior_uvs(metres_per_tile)`: a planar projection in world space, so both sides of a cut line up.
- **Not yet:** the source mesh's own UVs and normals carried through the cut. Surface faces get zeros until rendering needs them (8.5).
- **What the tests show:** every vertex is within Jolt's 1 mm hull tolerance of its hull, concave pieces included; the collider sits around the centre of mass; the UVs on both sides of a cut agree, scale with `metres_per_tile`, and a bad scale is an error.
- **Test log:** the four `pieces` tests were written first and failed against stubs, each for its own reason; they then passed.

**8.1c** (done; **Phase 8.1 done**): the recipe and the Engine API.
- **`.breakable.ron`** (`Breakable`) is the recipe:
  - its fields: source mesh reference, pattern, seed, metres per UV unit, optional interior material;
  - canonical text through `concordia-scene`;
  - cluster levels and strengths join it in 8.2.
- **The pieces are derived data in the DDC**, keyed by:
  - the recipe's canonical text;
  - a blake3 of the source mesh's data;
  - `FRACTURE_VERSION`.

  They are rebuilt from the recipe when the key is missing. ADR-0181 (8.6) is still owed for collapse caches.
- **`[fracture]`** adds `FractureModule`:
  - `fracture.generate` loads the mesh through the asset database, welds it and cuts it, caches the pieces, then writes the recipe as one undoable document edit;
  - `fracture.inspect` summarises the pieces and says whether they came from the cache.
- **Welding:** imported meshes split vertices along hard edges and seams, so their vertices are welded by position before cutting.
- **Studio roles** get the fracture tools with the rest of M8's MCP tooling, in 8.10.
- **What the tests show:**
  - a generated box fractures into pieces that keep its volume;
  - the recipe reads back canonically;
  - the pieces come from the DDC, and rebuild to the same pieces once it's deleted;
  - undo and redo remove and restore the recipe;
  - each bad field is named, and nothing is written.
- **Test log:**
  - **Not test-first:** I wrote the `generate` tests before the code, but first ran them after the module existed. Two of my test assumptions were then wrong: mutating methods need an open scene, and a missing actor is the engine's `ActorRequired`.
  - The `weld` tests were checked against an identity stub (both failed), then passed.
  - **Contract consumers:** app, MCP and Studio tests (346 passed). The editor schemas are unchanged, since their project has no `[fracture]`.
  - **Checks:** fmt, clippy.

**8.2** (done): cluster levels and the connection graph.
- **`structure(fracture, spec)`:**
  - **Bonds:** an edge per pair of pieces whose interior faces lie on one plane facing each other. The area is their overlap, by polygon clipping in the plane, so a brick touching two bricks above gets two edges. Strength is area × the spec's `strength`, unless an edge override replaces it.
  - **Mass** per piece and per cluster comes from `density`, with mass-weighted centres.
  - **Cluster levels:** each groups the level below by k-means, which starts from farthest points (no randomness), or by a hand-made grouping. Each level has a damage threshold. A level's bonds sum the piece bonds that cross between its clusters.
- **`.breakable.ron`** gains `structure: StructureSpec` (density, strength, levels, edge overrides). `fracture.generate` takes it as an optional `structure`, defaulting to stone with no levels.
- **What the tests show:**
  - slices form a chain, and a running bond has exactly its seven touching pairs;
  - strength scales with contact area, and an override replaces it (either order);
  - each cluster's mass is the sum of its pieces' (on the L, 6000 kg at 2000 kg/m³), and the top cluster's centre is the L's centroid;
  - a manual grouping's level edge joins its two halves;
  - the spec round-trips canonically;
  - bad specs are errors.
- **Test log:**
  - The tests were written first, and run against a stub before the code: 6 of 7 failed. The round-trip test doesn't use `structure`.
  - One expected value of mine was wrong: a cut across x is a 1 × 1 face whatever the slice thickness. I fixed the test, not the code.
  - **Checks:** fmt, clippy.

**8.3** (done): breaking at runtime (S1–S8 above).
- **New crate `concordia-destruction`:**
  - the components `Breakable` and `Fragment`;
  - the `destruction.break` system;
  - `BreakableSource` and `MemorySource`;
  - `[destruction] breaks_per_tick` (`DestructionModule`), which loads recipes when play starts through `concordia_fracture::load`. That loader is new, and `fracture.inspect` now uses it too.
- **What the tests show:**
  - an unstrained breakable stays one compound body, with the structure's mass;
  - a weak blow leaves damage but no break;
  - a blow on the middle cut splits exactly there, and a second blow finds nothing more to break;
  - each part moves as it did inside the whole (v + ω × r, same ω), and linear momentum is kept. Angular momentum follows from the parts moving rigidly with the same ω, so the test doesn't measure it separately;
  - anchored parts stay static while the loose half falls;
  - a budget of one break per tick spreads three breaks over three ticks;
  - poses and pieces are identical at 1, 2 and 8 threads and on a rerun;
  - through the Engine API, a fractured slab falls, breaks on the ground in play, and the edit world's slab is untouched.
- **Test log:**
  - **Not test-first:** I wrote the `breaking` tests before the code, but first ran them after the system existed, and all 7 passed. Run against a no-op system, all 7 failed.
  - The engine test also passed on its first run. With the system left out of the play schedule, it failed.
  - **Contract consumers:** app, API, MCP and Studio tests (471 passed, including the fracture crate's). The editor schemas are unchanged, since their project has no `[destruction]`.
  - **Checks:** fmt, clippy.

**8.4a** (done): fields, part one.
- **`Field`** is an ordinary component: undoable, edited like any other, placed by its entity's `Transform`.
  - Shapes: sphere, box, plane, everywhere.
  - Falloffs: none, linear (over a sphere's radius or a box's half diagonal), and 1 / (1 + d²).
  - Optional duration.
- **Effects:**
  - `Strain`: magnitude per second.
  - `Crumble`: breaks every bond of what it touches.
  - `Anchor`: pins the covered pieces, so their fragment becomes static.
  - `Kill`: removes debris; the intact breakable is never debris.
- **When they act:** at one fixed point of `destruction.break` (after setup, before impacts, in id order).
- **Methods:** `destruction.crumble {entity}` and `destruction.apply_strain {center, radius, amount}` for agents, play only. They answer "nothing is playing" otherwise.
- **Split into 8.4b:** `force`, `impulse`, `sleep` and `disable`. The physics runtime only reads `Velocity` when it creates a body, so these need a new shim call that sets velocity or adds an impulse on a live Jolt body. Cloth reading force fields stays with 8.9.
- **Test log:**
  - The six `fields` tests were written first and failed against an empty field pass, then passed.
  - The two engine tests were written before the methods but first run after they existed: fields as undoable components, and agents crumbling and straining a slab.
  - The breaking tests' harness moved to `tests/common` for reuse.
  - **Contract consumers:** app, API, MCP and Studio (453 passed with destruction).
  - **Checks:** fmt, clippy.

**8.4b** (done; **Phase 8.4 done**, apart from cloth reading force fields, which waits for 8.9): pushing live bodies.
- **`jolt-sys`:** `cj_body_add_impulse` and `cj_body_set_active`; bindings regenerated.
- **`concordia-physics`:** `Impulse` (one-shot, dynamic only), `Sleep` (one-shot) and `PhysicsDisabled` (body out of the world while present). They are applied in entity order after the body sync.
- **Field effects:**
  - `Force`: an impulse of magnitude × weight × dt each tick;
  - `Impulse`: magnitude × weight once, on the field's first tick;
  - `Sleep` and `Disable`.

  Pushes act at the fragment's centre of mass, away from the field's centre or along a plane's normal. Every field now ages in `FieldAge`, so a field knows its first tick.
- **What the tests show:**
  - an impulse changes velocity once by impulse / mass, and is consumed;
  - an angular impulse spins;
  - a sleep request stops a moving body;
  - a disabled body leaves the world and returns, falling;
  - a force field accelerates the slab steadily (1 m/s² on 2000 kg);
  - an impulse field kicks it once;
  - sleep and disable fields act on what they cover.
- **Test log:**
  - The physics `pushes` tests were written first and first run after the runtime code. With the runtime ignoring the components, all four failed.
  - The four new field tests failed against unhandled effects, then passed.
  - **Contract consumers:** editor schemas regenerated (`Impulse`, `Sleep`, `PhysicsDisabled`); editor UI 128 tests; jolt-sys, physics, destruction, nav, API, app, MCP, Studio and scene (607); the physics, replay and gate integration tests. At first 55 of 56 passed: the Lamplight showcase failed only because this worktree had never built Lamplight's modules (`just lamplight-build`), and it failed the same way on main. Once they were built, all 40 Lamplight tests passed.
  - **Checks:** fmt, clippy.

**8.5a** (done): debris.
- **Debris** is a fragment without a `Breakable`, meaning a part that split off.
- **`DestructionSettings`** (and `[destruction]`) gain `max_debris` (default 512), `debris_lifetime` (0: for ever) and `min_debris_volume`.
- **Each tick, after breaking:**
  - debris ages in `DebrisAge`;
  - debris past its lifetime is removed;
  - debris below the minimum volume drops its `Collider`, so it has no body;
  - past the budget, the oldest go first.
- **Small debris as particles** (done in M11 11.8b): with `[destruction.debris_burst]` set, unanchored debris below the minimum volume becomes one Sparx burst per split (`VfxBurst`, no body) instead of a fragment; without it, it keeps its fragment, without collision.
- **Chips at every break** (M11 11.8b's follow-up, 2026-12-01): with `[destruction.break_burst]` set, each tick a fragment breaks bonds raises one more Sparx burst at the broken bonds (`BrokenBondBurst`, particles by broken area), on top of the pieces: it changes no fragment, so every count above stands. Both kinds of burst inherit the motion of what they break from (`v + ω × r`, the absorbed blow's share, the blow's push) through the effect's parameters. The quarry turns on break bursts and converts only sub-unit chips (below 0.001 m³); every masonry unit, a half brick or a brick, stays a body, so the M8 gate runs unchanged.
- **Moved to 8.5b:** instanced rendering of pieces (one draw per breakable), distance LOD, the broken-wall golden and the bench. Sleeping is already covered by `Sleep`.
- **Test log:**
  - The three `debris` tests were written first. They failed against an empty debris pass, then passed.
  - **Contract consumers:** app, MCP and Studio (350 with destruction).
  - **Checks:** fmt, clippy.

**8.5b** (done; **Phase 8.5 done**, apart from distance LOD and the bench's numbers): drawing the pieces.
- **Baked meshes (`concordia-fracture`):** `piece_mesh` puts one slot's triangles of every piece into one mesh: flat normals, tangents along the interior UVs, interior UVs from `interior_uvs` (surface faces still zeros). Each vertex sits on joint = its piece, weight 1. `piece_mesh_ref` names it from the pieces' DDC key (`#mesh/surface`, `#mesh/interior`).
- **Derived meshes (`concordia-assets`):** `AssetDb::insert_derived_mesh` holds them; `load_mesh` returns them, so the renderer's existing asset path ships them. `[destruction]` bakes and registers both meshes per recipe at play start.
- **`PieceRenderer { meshes, pieces, shown }`** (`concordia-assets`, reflected): the render-facing component destruction maintains. A breakable's first tick swaps its `MeshRenderer` for one: the surface with that material, the interior with the recipe's `interior_material` (else the same). Each part split off copies it, showing its own pieces. Render never sees `Fragment`; simulation never reads `PieceRenderer`.
- **Rendering:** a `PieceRenderer` extracts as a skinned draw per mesh, with the entity's own palette: identity for shown pieces, zero for the rest. No `AnimLibrary` is needed (`SkinView::skeleton` is now optional). Bounds skip zero matrices. Every part of a breakable shares the two meshes, so it is **two instanced draws**, however many pieces and parts. Opaque draws now sort culled instances after visible ones in their group, so parts out of view don't split the run.
- **Fixed on the way:** `Crumble` and `destruction.crumble` set damage to the strength cast to `f32`. Where that rounded down, the bond never became due: the 2,000-brick wall crumbled into 114 parts, not 2,000. `breaking_damage` takes the least `f32` that reaches the strength.
- **The bench:** `cargo bench -p concordia-destruction --bench destruction`. A 50 × 40 brick wall (2,000 pieces, built by hand, since the cutter stops at 1,024 cells), bottom row anchored, crumbles at 120 Hz with 8 threads. `wall_breaks` times the 3 ticks in which it splits into 2,000 bodies; `debris_falls` times the next second. It was compiled and run once (`-- --test`); **the numbers are recorded later on a quiet reference machine** (Q8).
- **Not done:**
  - **Distance LOD** (far clusters break at a coarser level) needs cluster levels at runtime, which nothing uses yet. Not small, so it moves to the backlog with them.
  - **Palette cost:** each part uploads one matrix per piece of its breakable, so palettes grow with parts × pieces (2,000 single-brick parts would be 4 M matrices a frame; the debris budget caps parts at 512 by default). A follow-up worth taking before 8.11's perf targets: one palette per breakable (each piece's matrix = its part's transform), which would also make a breakable one instance.
  - Surface UVs and normals of the source mesh are still not carried through the cut.
- **What the tests show:**
  - baked meshes hold every triangle of their slot in piece order, on their piece's joint, with outward normals, in-face tangents and the pieces' interior UVs; one piece has no interior mesh; refs are stable per key;
  - derived meshes load by reference, must validate and never shadow built-ins;
  - a `PieceRenderer` draws each mesh skinned by a palette of its pieces;
  - 4 or 32 pieces, whole or split into one part per piece, are 2 draw calls, and parts out of view don't split them;
  - a split part draws only its own pieces (pixels);
  - fragments carry the right `PieceRenderer` through set-up and splits, and `[destruction]` bakes meshes the `AssetDb` loads;
  - **a broken-wall golden** (`tests/golden/destruction/broken_wall.png`, self-blessed under the M8 grant): a 3 × 2 m wall of 26 bricks strained open through the Engine API, a brief force field pushing the loose bricks out, drawn in 3 calls (ground, surface, interior).
- **Test log:**
  - The fracture `meshes` tests (4), the assets `derived_meshes` tests (3), the render `pieces` tests (first 3), the destruction `drawing` tests (3) and the module test were written first. Each failed against a stub or the missing wiring for its own reason (no mesh, nothing stored or registered, no draws, no `PieceRenderer`), then passed.
  - `parts_out_of_view_do_not_split_the_instanced_draw` was written after the golden showed 5 draw calls with culled parts. It failed against the old sort, then passed.
  - `breaking_damage_reaches_the_strength_however_it_rounds` failed against the old cast (`20000.000000004` became `20000`), then passed.
  - **The golden came after the code.** Its first run failed only because no golden existed. The first blessed image looked whole: the loose bricks rest in their sockets, so a force field now pushes them out. Then it differed between runs: entity ids came from the clock, so Jolt created bodies in a different order. Deterministic ids fixed that, and it passes repeatedly.
  - **Contract consumers:** editor schemas regenerated (`PieceRenderer`), editor UI 128 tests; render, assets, destruction, fracture, app, API, MCP and Studio (1,011; the glTF goldens first failed only because this worktree lacked `just gltf-assets`); `concordia-tests` filtered to render, golden, Lamplight, showcase and M4 (67). `editor/src-tauri/Cargo.lock` was already missing `concordia-fracture`, `concordia-destruction` and `manifold-sys` on main; it is refreshed here, and `cargo deny` passes for both locks.
  - **Checks:** fmt, clippy.

**8.5c** (`m8/8.5c-palette`, done): one palette per breakable.
- **The problem it fixes:** each part uploaded a matrix for every piece of its breakable (zero for the ones it doesn't hold), so palettes grew with parts × pieces: about 1 M matrices a frame at the 512-debris default.
- **`PieceRenderer.group`** (optional; reflected, `#[serde(default)]`): the breakable whose palette a part joins. Destruction sets it to the breakable's id on its first tick, and every part split off copies it. The id stays a key after the split despawns the breakable. Without a group, a part keeps a palette of its own (as in 8.5b).
- **Rendering (`concordia-render`, new `pieces` module):** each part is still extracted alone (`PieceItems`: group, world matrix, shown pieces, draws), so the incremental scene cache and its interpolation are untouched. `RenderWorld::assemble` joins the parts of each group:
  - one palette of exactly the breakable's piece count, in the space of its first part (lowest id): each piece's matrix takes it from there to the part that shows it, and pieces no part shows are zero;
  - one draw per mesh, as the group's entity, so a breakable is **one instance per mesh**, however many parts.
- **Effects:** palette rows per frame = pieces, not parts × pieces. A breakable is culled as one (its bounds hold every shown piece), so far-flung debris no longer counts as culled instances. Motion vectors now span a split, since the group's palette keeps its length from frame to frame. A part whose meshes or piece count differ from its group's first part is skipped (logged; destruction never makes one). Shadows are unchanged: skinned casters were already dynamic.
- **What the tests show:**
  - with 1, 2 or 7 parts, a breakable has one palette of its 8 pieces, each piece placed with its own part (moved and turned), the unheld piece zero, and two draws;
  - two breakables sharing meshes keep separate palettes;
  - with 4 or 32 pieces, one part per piece, half of them far out of view, a grouped breakable is 2 instances and 2 draw calls with nothing culled;
  - a grouped part draws its pieces where it is (pixels);
  - destruction gives the whole breakable and every part the breakable's group.
- **Test log:**
  - The four new render tests and the two destruction assertions were written first, on a stub field that nothing read. Five failed for the right reasons: no group set, one palette per part, and one instance per part. `a_grouped_part_draws_its_pieces_where_it_is` **passed on the stub** (per-part palettes already drew correctly), so it is a regression guard, not test-first.
  - The 8.5b tests (ungrouped parts) pass unchanged.
  - **Contract consumers:** editor schemas regenerated (`PieceRenderer`); render, destruction and assets suites; `concordia-tests` filtered to destruction, golden, render, Lamplight, showcase and M4. **The broken-wall golden passes unchanged.**
  - **Checks:** fmt, clippy.

**8.5c fix** (`m9/fracture-lighting-pop`, 2026-12-01): a breakable's group is placed by its largest part (the quarry's dark pop).
- **The bug:** when the gate wall split (ticks 42–43), its back face went almost black from about tick 44 to 60, then came back over a second brighter (mean 42.8 → 0.0 → 77.5 of 255 in a crop of the back face) and grainy, with a pale band at the wall's foot (ticks 48–60) and an orange halo round the hole (tick 54). `pieces::joined` put a group's draws (and palette space) at its first part in entity order. Part ids are hashes, so after the split that was a flying brick. Photon never reads a skinned draw's palette: its distance-field clipmap, ray-tracing proxies, radiance-cache proxies and surface-cache cards all place the whole bind-pose mesh at the draw's world. So GI's copy of the whole intact wall rode on that brick, 0.4 m towards the camera and turning: the back face's cards no longer lay on it (the `cards` view showed none from tick 48, the `surface_cache` view magenta), the gather's rays hit the copy, whose recaptured cards were empty (black), and the copy shadowed the ground behind the wall in GI. The pale band and the orange halo were in the gather too (the `screen_gather` view), from the copy's misplaced lit faces; both are gone with the fix. The surface cache saw the instance move every frame, so it marked every card dirty and restarted the gather (`Gather::reset`) every tick, which is the crawling grain.
- **The fix:** a group is placed by the part showing the most pieces (the first on a tie), so a split that leaves most of the breakable standing doesn't move GI's instance at all. Rendering is unchanged (each piece's matrix still takes it to its own part).
- **Not fixed (a known gap, M7 7.0f):** GI still sees the whole mesh at that part, so pieces that move away light and shadow from their sockets (the hole is filled for GI) and debris has no GI where it is drawn. `fracture_gi_gaps.ron`'s `moved_pieces` holds it: 0.1715 with hardware RT, 0.1104 masked, against a 0.02 bar.
- **Evidence** (the quarry's gate shot, 1/60 s ticks, camera (3.2, 2.7, −5.8) → (−0.3, 1.4, −1.2), RTX 3090, Vulkan, Photon high): in a crop of the back face (640 × 360; the before frames downscaled from 1280 × 720), the mean holds 42.5–43.3 of 255 from tick 30 to 300 (before: 0.0 at ticks 46–50, 16.5 at 60, then 72–99, settling at 77.5), and its high-frequency noise (mean difference from a 2-pixel box blur) holds at 0.05–0.06 (before: 0.11–0.12 before the split, 0.27–0.29 from tick 100 to 300, so the crawling grain had the same cause and isn't a limit of the gather's sample count); the cards cover it throughout; no band, no halo. VSM was ruled out: the wall's back face is in the sun's shadow before and after (GI is its only light), and a skinned caster is always dynamic in the caster ledger, so the split changes no page's caching. The lighting volume only lights fog, translucent surfaces and particles, so it doesn't reach the wall.
- **The aftermath golden moved:** `tests/golden/m8/quarry_aftermath.png` captured the bug (main renders it exactly on Vulkan); with the fix it scores FLIP mean 0.1937, p99 0.7655 against Vulkan's 0.025 / 0.25: the back face loses the copy's light and shows its own gathered light, darker. Not re-blessed (goldens are blessed on the M3 Pro): `m8_destruction_golden_aftermath` now judges it through `tests/golden/m4_reference/m8_golden_gaps.ron` (a Vulkan known gap at those values, margin 0.001) until it is re-blessed there (pre-release testing list).
- **Tests (first):** `concordia-render` `gi::photon::fracture_tests::a_split_wall_keeps_its_gathered_light` (a 6 × 4-brick wall splits, its lowest-id part flying off: the standing part's gathered light stays within 90–110% of the whole wall's for 30 frames; before the fix it read 32–278%, after 99.8–100.9%); `tests/pieces.rs` `a_group_is_placed_by_the_part_holding_the_most_pieces` (failed against the old space); `a_split_group_in_place_gathers_as_plain_meshes_do` (0.0004 / 0.0005, the known gap's floor) and `moved_pieces_are_missing_from_gi_a_known_gap`.

**8.6 prep** (`m8/physics-pose`, done): a dynamic body's `Transform` is its physics pose.
- **The bug** (found by 8.6's switch-to-live test): `integrate_velocity` runs in `PostPhysics`, after the physics step, and moved every dynamic body by `velocity × dt` again. Physics ignores `Transform` for bodies it already has, so nothing compounded, but every dynamic body's `Transform` was a tick ahead of Jolt. Any body made mid-play from a `Transform` started a tick of motion ahead: every part a split spawns (8.3) and every part a cache hands back to simulation (8.6). `concordia-physics`' AGENTS.md claimed the opposite order.
- **The fix:** `concordia_scene::builtin::Driven`, a world resource (never hashed) that the physics runtime fills with its dynamic bodies each tick; `integrate_velocity` skips them. Kinematic bodies and characters are integrated as before.
- **What changed downstream:** the world hash of a play session with moving dynamic bodies (their `Transform`s), never Jolt's state.
  - `tests/replays/m1-physics.replay.ron` re-blessed: only `Transform` and world hashes differ. The Lamplight snuffer replay is unchanged.
  - `tests/golden/destruction/broken_wall.png` re-blessed (the author had approved the earlier one the same day): the wall is identical, and the three loose bricks land elsewhere, since split parts now start from their true pose. On the review page.
- **Test log:** `in_play_a_dynamic_bodys_transform_moves_only_by_physics` (physics, through the Engine) failed first at tick 1 (0.0999 m against physics' 0.0500 m), and `integrate_velocity_leaves_entities_a_simulation_drives` (scene) failed on the stub. Both pass. Whole workspace: 2,901 tests; the two failures were the replay and the golden above.
- **Checks:** fmt, clippy.

**8.6a** (`m8/8.6-caches`, done): destruction caches (ADR-0181).
- **The format (`concordia_destruction::cache`):** each part of one breakable's collapse, per tick, as a 1 mm quantized position and a smallest-three rotation (16 bits a component). A sample is kept only where linear interpolation between the kept ones would miss by more than 1 mm or 0.1°. Keyframes, every `checkpoint_every` ticks and on each part's first tick, hold its velocity and `Fragment`. Encoded with postcard and versioned; another version is refused.
- **The recipe (`concordia-fracture`):** `caches: { name: (key, recipe, ticks, rate_hz, checkpoint_every, replay) }`, written only when not empty, so existing recipes and their pieces' keys are unchanged. `recipe_hash` and the pieces' key leave caches out. `fracture.generate` keeps a recipe's caches (changing the recipe makes them stale, not lost). `read_recipe` and `write_recipe` became public so destruction reuses them.
- **`destruction.record`** (`start | stop`, `checkpoint_every`): a play-world recorder (never hashed) samples the breakable's parts after each tick, following splits by the parts' derived ids. Stop stores the cache in the DDC and names it in the recipe as one undoable edit.
- **`destruction.play`** (`live_at`): the breakable gives up its body and fragment. Its parts appear as recorded with no body and a `Played { cache, tick }` marker, follow the cache each tick, and hold the last pose. At `live_at` they become fragments again through the same `attach` a split uses, with the latest keyframe's velocity and fragment state. Stale or missing caches are `InvalidParams` errors suggesting a new recording.
- **Measured:** linear interpolation keeps most ticks of a free fall at 1 mm, so the saving there is the 19-byte sample. Resting and steady parts shrink to their keyframes. A switch to live at a keyframe stays within 2 mm of the recording five ticks on.
- **Found on the way:** the integrator moved dynamic bodies a tick ahead of physics; fixed first in its own PR (8.6 prep, above).
- **Moved to 8.6b:** rebuilding a missing cache from its replay (`replay` in the entry, filled then) and `destruction.export`.
- **What the tests show:**
  - every recorded tick plays back within the step and the angle;
  - samples are kept only where interpolation misses;
  - keyframes hold velocity and fragment at each checkpoint and at each part's first tick;
  - caches round-trip and refuse other versions;
  - bad specs are errors;
  - in the recipe: no caches means the old text, caches round-trip canonically, and the hash and pieces' key ignore them; generating again keeps them;
  - **through the Engine API:**
    - `playback_matches_the_recorded_simulation_within_quantization`: 150 ticks of a slab falling and breaking; the same parts every tick; no bodies while played; the last pose held;
    - `cache_is_invalidated_when_the_recipe_changes`: stale after a re-cut, missing without the DDC;
    - `switch_to_live_sim_continues_with_the_cached_velocities`: the exact velocity at keyframe 20, within 2 mm five ticks on, and it breaks live on the ground;
    - bad record and play calls are errors.
- **Test log:**
  - The format tests failed against a stub that did nothing (5 of 5). One bound was corrected before any implementation: a fall keeps most ticks at 1 mm, not under 250 of 350.
  - The recipe-hash test failed against a hash that included caches. The two recipe-format tests passed on the stub, since the stub carried the serde attributes: **not test-first**.
  - The generate test failed (caches dropped).
  - The four Engine API tests failed against stub methods.
  - The live-switch test then failed twice:
    - first by my own off-by-one in the test;
    - then by a whole tick of motion, which was the integrator bug.
  - **Contract consumers:** fracture, destruction, app, API, MCP, Studio, replay and scene suites. Both lockfiles; `cargo deny` passes. The editor schemas don't include destruction types (they come from the M1 physics example).
  - **Checks:** fmt, clippy.

**8.6b** (`m8/8.6b-rebuild`, done; **Phase 8.6 done**): caches back from text.
- **`CacheEntry.replay`** became `CacheReplay { path, entity, tick }`: the replay recorded alongside (`destruction.record`'s new `replay` param, during `replay.record`), the breakable, and the play clock's tick at the first sample. **`CacheEntry.file`**: an exported copy.
- **`destruction.rebuild {recipe, name}`:**
  - leaves a recorder armed at that tick, for that many ticks, as engine state that `[destruction]` hands to the next play world;
  - runs the replay through `replay.run` (a method calling a method);
  - keeps the result only if its key equals the entry's.
  - A cache recorded without a replay is an error saying to record it again. A missing cache that names a replay now suggests `destruction.rebuild`.
- **`destruction.export {recipe, name, path}`:** the cache's bytes go to a project `.dcache` file, named in the entry. Playback reads it when the DDC lacks the cache, and only when its content key matches.
- **What the tests show:**
  - a cache recorded alongside a replay rebuilds identically from it, after the DDC is deleted (same key), and then plays;
  - rebuilding a cache recorded without a replay is an error;
  - an exported cache plays without the DDC, and an export path outside the project is refused.
- **Test log:**
  - All three tests failed against stub methods: not yet implemented, and no replay in the entry.
  - The rig's project gained `[replay]`.
  - **Contract consumers:** destruction and fracture (74); app, API, MCP, Studio and replay (478). `editor/src-tauri/Cargo.lock` refreshed (`serde_json` is now a destruction dependency); `cargo deny` passes.
  - **Checks:** fmt, clippy.

**8.7a** (`m8/8.7-garment`, done): the garment asset's core, in the new crate `concordia-cloth`.
- **`Garment`** (`.garment.ron`): source mesh, `SimSpec { triangles, max_error }`, `Maps` and `TetherMode`. **The simulation mesh is derived, not stored as text:** the same render mesh and spec give the same vertices in the same order, so painted maps stay put. 8.7b stores it through the DDC.
- **The simulation mesh (`sim_mesh`):** the render mesh welded at seams, then simplified with meshopt toward `triangles`. Vertices are in order of first use, and each keeps its first original's joints and weights, so `concordia_anim::skin_vertices` poses it unchanged.
  - Welding moved to `concordia_assets::weld_positions`, so fracture's `weld` and garments share one implementation.
- **The embedding (`embed`, `Embedding::apply`):** each render vertex sits at the closest point of the closest simulation triangle (barycentric weights) plus an offset along that triangle's normal. The search is exhaustive, an authoring-time cost.
- **Maps:** `Map::{Uniform, PerVertex}` for max distance, backstop distance and radius, stiffness, mass and damping. `Maps::check` enforces each range and length, and errors name the map. `project_max_distance` pulls vertices within their max distance of the skinned pose; with 0 they are skinned exactly.
- **Tethers (`tethers`):** every free vertex gets one tether to its nearest anchor (max distance 0). Geodesic tethers use a multi-source Dijkstra along edges, falling back to a straight line where no path reaches; Euclidean ones use a straight line.
- **What the tests show:** the plan's five, plus one:
  - the simulation mesh is welded, coarser, deterministic, spans the cape and keeps its skin;
  - the embedding reproduces the render mesh at rest and follows a moved simulation mesh;
  - zero-max-distance vertices are skinned exactly, and the rest stay within their distance;
  - tethers go to the nearest anchor (Euclidean against brute force; geodesic against an independent Dijkstra in the test);
  - `.garment.ron` round-trips canonically;
  - invalid maps are errors (wrong length, NaN, negative distance, zero mass, zero triangles).
- **Test log:**
  - The weld test failed against a stub that welded nothing.
  - Four garment tests failed against stubs.
  - **Not test-first:**
    - the round-trip test passed on the stub, which already had the whole types;
    - the simulation-mesh test first passed on an empty mesh. It was strengthened before implementing (triangles, extent) and then failed.
  - **Contract consumers:** fracture's weld tests pass through the shared weld; fracture, assets and cloth suites. `cargo deny` passes.
  - **Checks:** fmt, clippy.

**8.7b** (`m8/8.7b-create`, done; **Phase 8.7 done**): garments through the Engine API.
- **The derived data (`derived`):** the simulation mesh and the embedding go into the DDC, keyed by the `SimSpec`, the render mesh's bytes and `CLOTH_VERSION`, and are rebuilt when missing. Maps aren't part of the key: painting never rebuilds the mesh.
- **`[cloth]` (`ClothModule`):**
  - `cloth.create {mesh, path, triangles = 400, max_error = 0.01, tethers}` writes the garment with every vertex skinned (max distance 0).
  - `cloth.inspect {path}` reports vertices, triangles, anchors, tethers and the key.
  - `cloth.set_map {path, map, value}` sets one map, checked against the simulation mesh. **Agents shape a garment with it until 8.10's brush.**
  - Garment edits are one undoable edit each. The quarry example's cape will use these.
- **Shared on the way:** `Engine::read_text` and `Engine::write_text` write a project text file as one undoable edit, and make none when the text is unchanged. Fracture's recipe writing and `graph.apply` now use them too, replacing their two copies.
- **What the tests show:**
  - create writes a canonical garment and caches its simulation mesh;
  - the mesh rebuilds when the DDC is gone, with the same key and mesh;
  - `set_map` changes anchors and tethers, not the derived key; it is undoable; a wrong length or unknown map is refused and changes nothing;
  - bad requests name their field (an unskinned mesh, the wrong extension, zero triangles);
  - `write_text` makes one edit and none for the same text, stays inside the project, and keeps to its extension.
- **Test log:** the four Engine API tests failed against stub methods, and the `documents` test against stub helpers. **Contract consumers:** cloth, app, API, MCP, Studio, fracture, scripting and CLI (570); `editor/src-tauri/Cargo.lock` gained `concordia-cloth`; `cargo deny` passes. **Checks:** fmt, clippy.

**8.8a** (`m8/8.8a-solver`, done): the CPU reference solver (ADR-0182, ADR-0183).
- **XPBD with small steps** (`Cloth`, `ClothState`, `SolverSettings`):
  - each substep integrates gravity, per-second damping and a speed clamp;
  - skinned vertices move to the skinned pose, interpolated across the substeps;
  - then one fixed-order pass over stretch (every triangle edge), bending (opposite vertices of interior edges), tethers (one-sided, to the anchor's skinned place) and max distance (last).
- `Cloth::from_sim` builds it from a garment's simulation mesh and maps; `Cloth::from_sheet` from raw positions (the Jolt comparison).
- The garment gained `solver` (`SolverSettings`, with defaults).
- **ADR-0182, the solver:** XPBD small steps. **The plan's two-week VBD spike was scoped down:** XPBD was measured; VBD wasn't built. It stays the fallback if 8.11's perf or stiffness targets fail.
- **ADR-0183, determinism:** cloth is cosmetic, never hashed. The CPU solver is the bitwise reference. The GPU's deterministic mode (8.8b) uses colouring and no float atomics, and matches the CPU within a tolerance.
- **What the tests show:** the plan's six, plus validation:
  - against Jolt's soft body, a level sheet swinging down stays within 5 cm at 0.25, 0.5 and 1 s;
  - energy never grows at rest (within one part in a million);
  - tethers hold every vertex within its rest distance of the pins, while untethered stretchy cloth sags past 1.2×;
  - max distance holds every tick while the skin turns and walks;
  - two runs are bitwise identical;
  - 1, 2, 4, 8 and 16 substeps are strictly stiffer in turn;
  - bad settings and inputs are errors.
- **Test log:**
  - Four tests failed against a do-nothing stub.
  - Three passed on it:
    - **The Jolt comparison:** the oracle's own fixture starts at rest, so doing nothing matched. It was changed to a level sheet swinging down, then failed, before implementing.
    - **Energy and determinism** hold trivially for a cloth that doesn't move: **not test-first**.
  - Two test edits before the first implemented run:
    - bending became optional to match Jolt;
    - the energy tolerance became relative.
  - **Checks:** fmt, clippy.

**8.8b** (`m8/8.8b-gpu`, done; **Phase 8.8 done**): the GPU solver (ADR-0183).
- **Graph colouring** (`colour`, `Cloth::batches`): stretch, bending and tethers are each coloured greedily in build order, so no two constraints of a colour move the same vertex. The same mesh gives the same colours.
  - `Cloth` now stores each group sorted by colour. **The CPU reference runs colour by colour too**, so the CPU and GPU do the same arithmetic in the same order. This changes the CPU's results (the order alone moves the swinging sheet up to 4–5 cm by 5 s; ADR-0182's fixed order is now this one). It is the only way to a tight GPU-vs-CPU test.
- **The GPU solver** (`GpuSolver`, `GpuCloth`, `shaders/cloth.slang`): `Cloth::step` operation for operation in four kernels: `predict`, `project_links` (stretch or bending, one dispatch per colour), `project_tethers` (one per colour) and `finish` (max distance and velocities). The constraints are uploaded once, from what `Cloth` built.
  - **It is always ADR-0183's deterministic mode:** fixed colour order, dispatch sizes fixed by the mesh, a barrier after every dispatch, and no atomics. Jacobi wasn't needed.
  - Each step uploads the state and reads it back; keeping it resident on the GPU is left for 8.10/8.11.
- **Backends** (`Backend::{Cpu, Gpu}`, `Backend::auto`, `Backend::prepare -> Simulation`), like the path tracer's.
- **Shared on the way:** `concordia_rhi::transfer` (upload, write, download, submit and wait, the compute barrier). The path tracer's private copies now use it; render's older copies remain.
- **What the tests show:**
  - colours never share a moved vertex, on the sheet and the cape; every edge and tether is coloured once; greedy colours are pinned on a small graph; building twice gives the same batches;
  - two GPU runs are bitwise identical (positions and velocities, every tick, 120 ticks of both cases);
  - **GPU vs CPU**, 300 ticks of the level sheet swinging down (with bending and tethers) and of the cape on a turning, walking wearer, run on Metal here:
    - the bound is 1 mm, or 4× how far the CPU drifts from itself after a one-ulp nudge, whichever is larger;
    - measured: the sheet is within 0.38 mm over the first second and 4.2 cm at worst (the nudged CPU drifts 3.1 cm); the cape is within 0.22 mm over the first second and 1.8 cm at worst (the nudged CPU drifts 1.6 cm). The worst use of the bound is 0.42;
    - a GPU without bending, or without tethers, fails within 20 ticks (checked by hand-made mutants).
- **Test log:**
  - All four new tests failed first, against stubs: a colouring that put everything in colour 0, and a GPU step that did nothing:
    - the colour tests on a vertex moved twice and on the pinned greedy colours;
    - the GPU tests on the tolerance (the sheet 1.97 m off) and on "the cloth moves" (the do-nothing step is trivially repeatable, so the determinism test also asserts movement).
  - **Two deliberate test changes, made on measured evidence:**
    - **GPU vs CPU:** the tolerance chosen first, 1 mm for all 300 ticks, can't be met by any correct solver. The difference starts at rounding (2–4 × 10⁻⁷ m at tick 0) and grows exponentially as the inextensible cloth moves; the CPU nudged by one ulp drifts from itself along the same curve (3.1 cm, sheet). The bound became 1 mm or 4× that drift. While the motion is predictable, it is still 1 mm.
    - **8.8a's energy test** failed once the CPU ran in colour order: a relative growth of 1.27 × 10⁻⁶ against its 1 × 10⁻⁶ bound (5.4 × 10⁻⁷ in the old order). At 300 ticks the kinetic energy is near zero (8 × 10⁻⁶ J), but the sheet's shape is still creeping (about 6 µm of height). The bound is unchanged; the sheet now settles 600 ticks first, after which both orders sit at 1–2 × 10⁻⁷. Counting the bending energy didn't change the result.
  - **Not test-first:** `concordia_rhi::transfer` is a refactor of the path tracer's helpers, covered by its GPU tests and cloth's.
  - Fixtures (the sheets, the cape cloth, the walking skin) moved into `tests/common`.
  - **Contract consumers:** cloth (21 tests), RHI, path tracer (106 in all; the GPU tests also pass five times in a row with `CONCORDIA_REQUIRE_GPU=1`); `concordia-app` builds. `editor/src-tauri/Cargo.lock` refreshed; `cargo deny` passes.
  - **Checks:** fmt, clippy.

**8.9** (`m8/8.9-collision`, done; **Phase 8.9 done**, GPU self-collision deferred): collision and forces.
- **The solver stays independent of Jolt and of 8.4's fields.** `Cloth::step_in(state, skinned, dt, settings, &Surroundings { colliders, wind, pushes, viewer })`; `step` is `step_in` with nothing around, and with nothing around the CPU arithmetic is 8.8's, bit for bit.
  - **Colliders** are a cloth-side data type, `Primitive`: round (the convex hull of two spheres, so a sphere, capsule or tapered capsule, with an exact distance) or convex (planes). Two small traits, `ColliderSource` and `ForceSource`, are what adapters implement.
  - **The Jolt adapter** (`concordia_cloth::world`, `WorldColliders`) lives in cloth: cloth → physics is a clean direction (physics never needs cloth). Boxes and cylinders (a 16-sided prism touching it) become planes, spheres and capsules round shapes, hulls their faces' planes pushed out to the furthest point (Jolt keeps hulls around their centre of mass), compounds one per part.
  - **The fields adapter** (`concordia_destruction::ClothPushes`) lives in destruction: destruction may later depend on cloth, never the reverse. It reuses `Field::weight` and a new `Field::away`, which the fragments' pushes now use too (one direction rule, not two).
- **A physics query, test-first:** `PhysicsRuntime::bodies_in_box(min, max, layers) -> Vec<NearbyBody { entity, collider, position, rotation }>`, over a new shim call `cj_overlap_box` (Jolt's broad-phase `CollideAABox`; no sensors or characters' inner bodies; sorted by entity). It only reads the world: no state, step or hash changes.
- **Body proxies** (`BodyProxies`, `.proxies.ron`, a sidecar): spheres, capsules and tapered capsules on joints, in the bind mesh's space, posed by the skinning palette. **A sidecar, not part of the garment,** because the body is shared by every garment it wears. `BodyProxies::generate(skeleton, mesh)`: each vertex belongs to its heaviest joint; a joint gets a segment to its children's mean, radii fitted by least squares; a leaf gets a sphere. Loading proxies into a running garment, and an Engine API method to generate them, are 8.10's runtime and tooling.
- **In a substep:** predict (gravity plus forces, then the wind, damping, the speed clamp), stretch, bending, tethers, self-collision, max distance, then colliders last (each pushes out to `thickness`, then position-based Coulomb friction). Colliders are taken as still within a step.
- **Robustness, before solving (`Cloth::begin`, shared by both backends):** beyond `lod_distance` from the viewer the cloth is skinned exactly and still; a skinned vertex jumping more than `teleport_distance` in one step snaps the cloth to the skin, still, then it is solved; impulses go into velocities. The existing speed clamp is unchanged.
- **Self-collision** (`self_collision: Some(gap)`, opt-in per garment): a spatial hash of triangles, vertex–triangle tests keeping the side each vertex was on at the substep's start, one Gauss–Seidel pass. **CPU only.** The GPU refuses a step that asks for it, with an error saying so. A GPU spatial hash (deterministic, no float atomics) is a follow-up; it needs building the hash without atomics and colouring vertex–triangle pairs on the fly, which didn't fit this phase with quality.
- **The GPU:** wind, forces, colliders and friction in the kernels (`predict`, `finish`), from the numbers the CPU precomputes; each step uploads its accelerations and colliders. LOD, teleports and impulses run on the CPU before the dispatches, the same code as the CPU solver's.
- The garment's `solver` gained `thickness` (1 cm), `friction` (0.3), `self_collision` (none), `teleport_distance` (1 m) and `lod_distance` (none). Old garments read unchanged.
- **What the tests show:** the plan's six, plus 19 more across the four crates.
  - **The plan's six:**
    - a free sheet dropped on the generated arm proxies, while the elbow waves and the shoulder sways, is never inside a proxy (checked against a brute-force distance), and rests on the arm for 30 or more ticks;
    - a sheet folded over itself onto a floor keeps its top layer at least half the gap above the bottom every tick;
    - a 100 m teleport leaves the cape below 1 m/s and on its skin, and under 5 m/s afterwards, while walking isn't a teleport;
    - a sheet dropped on a Jolt floor and post never goes through either, and reaches the floor;
    - wind blows a hanging sheet along +z, and along −z when it turns, not sideways;
    - beyond 10 m the cape is skinned exactly and still; within it, it is solved again and picks up calmly.
  - **More, on the CPU:**
    - generated proxies: tapered capsules from joint to joint, a sphere for the hand, every vertex within 2 mm of its proxy;
    - proxies follow a posed elbow; radii scale with the palette;
    - proxies round-trip canonically;
    - round primitives match a brute-force distance;
    - convex primitives;
    - every Jolt shape (box, sphere, offset sphere, capsule, cylinder, hull, compound, tilted) becomes primitives that Jolt's own raycasts land on within 5 mm;
    - friction stops a sliding sheet in under half the frictionless distance;
    - pushes from force sources sum and move cloth;
    - the speed clamp holds under a huge push;
    - bad primitives, planes, settings, surroundings, proxies and meshes are refused, changing nothing.
  - **On Metal:**
    - GPU vs CPU among colliders, wind and pushes (the level sheet onto a sphere, a tilted box and a floor; the cape on a walking tapered capsule), 300 ticks each, within 8.8b's bound (1 mm, or 4× the CPU's own one-ulp drift): sheet 4.2 cm at worst against a 6.8 cm drift (use of the bound 0.45), cape 4.5 cm against 4.5 cm (0.29); the surroundings move the cloth by more than 2 cm, so they are really tested;
    - LOD and a teleport on the GPU, within the same bound (0.4 mm, 0.40);
    - the GPU refuses self-collision.
  - **Elsewhere:**
    - physics: `bodies_overlapping_a_box_come_with_their_shape_and_pose`;
    - jolt-sys: `overlap_box_finds_bodies_by_their_bounds`;
    - destruction: force fields push away from their centre (and blow a sheet forward), impulse fields kick only on their first tick, `ClothPushes::of` reads the world's fields.
- **Test log:**
  - **The physics query** failed first against a stub returning nothing. The shim's smoke test was written with the shim, not before it.
  - **The cloth and destruction tests** failed first against compiling stubs (no collisions, no forces, no LOD or teleport, no validation, no proxies, no adapters), each on its own assertion.
  - **Not test-first:** `proxies_round_trip_canonically` passed on the stub, which already had the whole types (as 8.7a's round trip did).
  - **Four deliberate test changes, made before or while implementing:**
    - **Self-collision:** the fold first had a flat rest shape, so the stretch constraints yanked both layers at once (the bottom layer at 7 cm by tick 2). The fold became the rest shape, a flap that only gravity moves. It then passed on the stub, because without a floor both layers fell together. It now also asserts the floor holds the bottom layer, and with floor collisions in and self-collision switched off by hand, it failed on its own assertion (both layers at 1 cm).
    - **Proxies:** the first version asserted the sheet was still draped on the arm after 3 s. Implemented, the sheet rests on the arm for about a second and then slides off the waving arm (a free 1 m sheet on a 12 cm arm), never going inside it. The end-state assertion was a wrong expectation; it became "in contact for at least 30 ticks". The penetration assertion is unchanged.
    - **The Jolt sheet:** it asserted both bodies were found every tick, but the query box hugs the cloth, which starts 30 cm above the post. It now asserts at most two each tick, and both by the end.
    - **Pushes:** the blast moved the sheet 0.099 m against a 0.1 m bar. The blast became 6 N, not 3; the bar is unchanged.
  - **Existing tests, fixtures, replays and goldens:** none changed. `tests/gpu.rs`'s helpers were generalised (a run among surroundings; the tolerance check as a function) without changing the 8.8b tests' assertions. On this run the 8.8b GPU test measured the sheet at 4.2 cm (0.42 of the bound) and the cape at 1.4 cm (0.51), against 1.8 cm (0.42) in 8.8b, probably because the kernels' predict now adds a (zero) acceleration, which Metal's fast math may compile differently. The CPU is unchanged.
  - **Contract consumers:** cloth (41 tests), physics, jolt-sys and destruction (149 in all, with `CONCORDIA_REQUIRE_GPU=1`), and the Lamplight and physics-replay integration tests (44). `just editor-schemas` changed nothing (garments aren't components). `editor/src-tauri/Cargo.lock` refreshed (destruction now depends on cloth; cloth on physics); `cargo deny` passes.
  - **Checks:** fmt, clippy.
- **Deferred:**
  - GPU self-collision (above);
  - collider velocities for friction against moving bodies (colliders are still within a step);
  - wind that depends on the surface's facing (it is isotropic drag now);
  - the backstop maps (8.7's `backstop_distance` and `backstop_radius` are still unused by the solver);
  - loading proxies and querying the world each frame in a live garment, and `cloth.proxies` for agents (8.10).

**8.10a** (`m8/8.10a-garments`, done; the first of 8.10's three parts, with 8.10b Studio role tools and 8.10c editor panels, the paint brush and e2e): garments in play, and drawing them.
- **A garment in play (`concordia-cloth`, `play.rs`):**
  - `WornGarment { garment, proxies }` on an entity whose skinned mesh is the garment's source. At play start `[cloth]` loads each garment's derived data and proxies; one that fails is logged and its wearer stays skinned.
  - `cloth.step`, an exclusive system in the **Presentation phase** (after animation poses the tick), skins the simulation mesh with the wearer's palette moved into the world (the pose owner: itself or the nearest ancestor posed on the same skin, else the topmost on that skin at rest), and solves it among its posed body proxies, the Jolt bodies `PhysicsQueries::bodies_in_box` (new) finds around it, and a `ClothWind`.
  - It writes two **presentation-only** components: `ClothRenderer` (in `concordia-assets`, for the renderer) and `ClothStatus` (backend, vertices, anchors, ticks, colliders, fastest vertex, furthest from the skin, error), which agents read with `query.run` or `entity.get` in play. Nothing in simulation reads them, so cloth never changes the world hash (ADR-0183).
  - **Found on the way:** constraints are built at the size the garment is worn, from its first skinned pose. Built from the simulation mesh as stored, the fixture mannequin's cape had rest lengths 100 times too short (its bind mesh's space is 1:100 of the world's).
  - `[cloth] backend = "auto" | "cpu" | "gpu"` and `simulate` (false: drawn skinned, e.g. on a server). `ClothModule::new(settings, device factory)`; `DeviceFactory` moved to `concordia_rhi` (render and the path tracer re-export it).
  - `cloth.proxies {skin, meshes, path}`: body proxies fitted to a body through the Engine API (`concordia_anim::load_skeleton` is now public).
- **The play-world / render-thread split:** the play world and its systems run on the engine thread; the renderer owns its own device on the render thread. A GPU cloth solver gets a device of its own on the engine thread (as the path tracer does). Two devices can't share a buffer, so the simulated positions cross to the renderer as CPU data in the `ClothRenderer`.
- **Drawing (`concordia-render`, `cloth.rs`, `shaders/garment.slang`):** a `ClothRenderer` extracts as one unskinned draw in its wearer's space, instead of the skinned `MeshRenderer`. Each frame the renderer uploads only the simulation positions; a `cloth.deform` pass runs `garment_normals` (area-weighted, per simulation vertex) and `garment_deform` (each render vertex on its simulation triangle, its normal blended from its corners', its tangent made square). The draw reads the streams the GPU wrote. The embedding moved to `concordia-assets` so the renderer shares it; `Embedding::deform` is the kernels' CPU reference, and `vertex_normals` moved there from `concordia-import-model`. Batch keys and caster merging now include the position stream; the shadow-cache keys hash the positions; between ticks the positions are interpolated. `render.stats` gains `cloth { garments, simulated_vertices, deformed_vertices, uploaded_bytes, binding_bytes, refused }`.
- **What "without readback" means, exactly:** the render vertices are never on the CPU, and the renderer reads nothing back: it uploads the simulation positions (16 bytes a vertex) and the GPU writes every render vertex. **What remains:** the solver's output doesn't stay on the GPU. On the CPU backend there is nothing to read back; on the GPU backend each step still uploads and reads back its state (8.8b), because the solver's device (engine thread) and the renderer's (render thread) are different. Sharing one device and buffer between the play world and the renderer is a redesign of that split, left for 8.11 or a perf milestone.
- **What the tests show:**
  - `concordia-assets`: the embedded surface at rest faces its sheet; a folded sheet's render normals are its corners' area-weighted normals blended, with tangents square to them; area weighting by hand.
  - `concordia-render` (Metal): a `ClothRenderer` draws in its wearer's space and falls back to the skinned mesh when it doesn't fit; the GPU deform matches a CPU-deformed mesh (≤ 12 pixels differ, while the billow changes > 300); `simulated_vertices_reach_the_renderer_without_readback` (the exact counts above, the binding uploaded once, pixels where the cloth is and not where the skin is); garments sharing a mesh each draw their own cloth; a binding that doesn't fit is refused and drawn at its skin.
  - `concordia-tests`, on the fixture mannequin wearing a cape built through the Engine API (`tests/src/caped.rs`: `asset.import`, `prefab.instantiate`, `cloth.proxies`, `cloth.create`, `cloth.set_map`, `entity.spawn`; only the cape's render mesh goes in as a derived mesh, and the solver's damping is raised to 2/s by editing the garment's text):
    - `a_garment_on_a_posed_wearer_falls_and_drapes`: authored blown back 40°, in 4 s it falls more than 10 cm, comes to rest (under 0.2 m/s), never inside a body proxy, and more than three vertices rest within 3 cm of the back;
    - `a_garment_follows_its_wearer`: walked 1.2 m in a second, its anchors stay on the skin (1e-4 m), nothing leaves its max distance, it trails the walk and swings back behind;
    - `its_anchors_stay_on_the_skin_while_the_wearer_walks` (the Walk clip; against `skin_vertices` of the render mesh);
    - `the_world_hash_is_the_same_with_or_without_cloth` (120 walking ticks, `simulate` on and off, the same saved scene);
    - agents read `ClothStatus`; a garment that doesn't load is drawn skinned; the GPU backend drapes it like the CPU (means within 5 cm); the generated proxies lie near the body;
    - **a cape golden** (`tests/golden/cloth/cape_at_rest.png`, self-blessed under the M8 grant; destruction's tolerances): the mannequin seen from behind its left shoulder, a deep red cape hanging from its shoulders down its back to the knees, after 240 ticks on the GPU solver (deterministic mode); `render.stats` shows one garment, every render vertex deformed and only the simulation positions uploaded.
- **Test log:**
  - The three assets `deform` tests: two failed against a stub `deform`; `vertex_normals_weigh_each_triangle_by_its_area` passed on the stub (the function was moved, not written): **not test-first**.
  - The five render tests failed against compiling stubs (no cloth draw, no deformation, zero stats). The GPU-vs-CPU test first failed on its own bug (two meshes under one name, so the renderer reused the first); fixed, it then failed against a renderer that ignored the deformed streams, on its own assertion.
  - The play tests failed against a stub `cloth.step` (no `ClothRenderer`, no `ClothStatus`). `a_garment_that_does_not_load_is_drawn_skinned` and `proxies_fit_the_body` passed on the stub (a regression guard, and `cloth.proxies` was implemented first as the fixture's groundwork): **not test-first**.
  - **Fixture and test changes while implementing, on evidence:** the fixture first assumed the bind space was Y-up metres; it is Z-up at 1:100, so the cape is authored in the world and mapped back, and the tests measure in the world. A wearer without an animation player has no `Pose`, so `cloth.step` uses its rest pose (the first run solved nothing). The simulation mesh lacked the normals `skin_vertices` checks, so they are filled at load. The authored cape started inside the torso's proxies (box-fitted capsules bulge past the boxes), so the fixture places it clear of them; the "starts outside" check moved from a test into the fixture, and `proxies_fit_the_body` now checks the body is near its proxies (within 15 cm: box corners stand out of the capsules). The cape first hung from 2–4 anchors and still swung at 4 s with the default damping; it now anchors a 10 cm band and the fixture raises damping. Hung 10 cm behind the back it never touched it; the top band now sits just behind the back (its anchors may be inside the proxies, which only push free vertices).
  - **Existing tests, goldens and replays:** none changed. `skinning.rs`'s `differing` moved into the render tests' `common` module.
  - **Contract consumers:**
    - `CONCORDIA_REQUIRE_GPU=1` on render, assets, cloth, physics, anim, import-model and rhi: 744.
    - `concordia-tests` filtered to golden, render, Lamplight, showcase, M4, destruction and cloth: 76, the cape golden included.
    - App, API, MCP and Studio: 438.
    - Editor schemas regenerated (`ClothRenderer`, and `render.stats`' cloth counts); editor UI: 128.
    - `editor/src-tauri/Cargo.lock` refreshed; `cargo deny` passes.
  - **One unexplained failure:** an earlier run of the touched crates had one failure that wasn't identified, around the time the external build disk disconnected. It didn't recur in a complete rerun.
  - **The golden was approved by the author on sight (2026-11-28).**
  - **Checks:** fmt, clippy.
- **Deferred:**
  - keeping the solver's output on the GPU for the renderer (above);
  - force-field pushes on worn garments (the fields adapter lives in `concordia-destruction`, which cloth can't depend on; it needs a hook);
  - motion vectors from the cloth's own movement (only the draw's matrix moves them);
  - simulation LOD in play (`viewer` is none: no camera is known to the play world);
  - 8.10b (Studio role tools: `cloth.*` in roles, debug captures) and 8.10c (editor panels, the paint brush, e2e).

**8.10b** (`m8/8.10b-studio-tools`, done; the second of 8.10's three parts): Agent Studio's roles get M8's tools.
- **The tech artist** (42 tools, about 38.4k tokens; was 29, about 28.5k):
  - `fracture_generate`, `fracture_inspect`; `destruction_crumble`, `destruction_apply_strain`, `destruction_record`, `destruction_play`, `destruction_rebuild`, `destruction_export`; `cloth_create`, `cloth_inspect`, `cloth_set_map`, `cloth_proxies`;
  - **and `component_set`**, beyond the planned list: `component_patch` only edits a component that exists, so without it the tech artist couldn't put a `Breakable`, `WornGarment`, `ClothWind` or test `Field` on an entity, which both skills teach. Its "You never" says it adds only those, on entities others placed;
  - write paths `breakables/**`, `garments/**` (garments and their `.proxies.ron`, as the methods' examples and tests use) and `caches/**` (`.dcache`);
  - preloads the two new skills.
- **The level designer** (49 tools, about 38.6k tokens; was 44, about 34.4k): `fracture_inspect`, `destruction_crumble`, `destruction_apply_strain`, `destruction_record` and `destruction_play` for set pieces, in a new workflow step and check. It doesn't preload `concordia-destruction`, which tells the tech artist to use tools the level designer doesn't have (as `concordia-navigation` isn't preloaded for the gameplay programmer).
- **Two new skills:**
  - `concordia-destruction`: the five patterns, `structure` (bonds, density, edge overrides), `Breakable` (anchors, impact radius), `Field` (shapes, falloffs, effects), crumbling and strain in play, caches (record, play with `live_at`, staleness, export, rebuild from a replay), and checking through `Fragment`, `Played`, screenshots and wireframe.
  - `concordia-garments`: `cloth_proxies`, `cloth_create` (every vertex starts skinned), maps through `cloth_set_map` (only `max_distance` and `mass` are read by the solver yet, and it says so), the garment's `solver` text, `WornGarment`, `ClothWind`, and checking through `ClothStatus`, screenshots and `render_stats`.
- **Modules reach the roles:** a role's tools must exist in the project, so `concordia new` writes `[fracture]`, `[destruction]` and `[cloth]` and `concordia studio init` adds any that are missing. Since every new project now has `[cloth]`, **cloth makes no GPU device unless a garment is worn in play** (it used to build one at the first play of any project with the section).
- **Paths on the server:** `concordia mcp` holds `fracture.generate`, `cloth.create`, `cloth.set_map`, `cloth.proxies` and `destruction.export` (its `path` and its `recipe`) to the role's write paths, like scenes and materials.
- **Debug captures:** what exists is used (play-world screenshots, `wireframe` and `normals`, `render_stats`' cloth counts). No new capture method; the missing layers are 8.10c's (below).
- **What the tests show:**
  - Studio: both skills' example calls, every pattern, and the `Breakable`, `Field`, `WornGarment` and `ClothWind` values parse as the real types, with paths in the right folders and extensions; the two roles have their tools, skills and paths, and the level designer none of the tech artist's; the scope, prompt and budget rules hold for every role.
  - MCP: both roles are served the tools under the 50k budget; the tech artist's recipe, garment, proxies and cache writes outside its paths are refused (`NotPermitted`), inside them they reach the method; the level designer may inspect a recipe but not cut one.
  - CLI: new projects have the three sections; `studio init` adds them once each to a project without them.
  - Cloth: playing a scene with `[cloth]` and no garment never calls the device factory.
- **Test log:**
  - Every new or extended test failed first for its own reason: the skills missing, the tools missing (`NotPermitted` for calls inside the paths), the sections absent, the device made once. `new_minimal_has_no_modules` (extended: the sections stay out) passed on the stub: a regression guard, **not test-first**.
  - The destruction skill's test then failed on the written skill: the pattern list wasn't parsed. The test was strengthened to parse every pattern shown on its own as a real `Pattern`, and passes.
  - **Existing tests changed to enable the modules** (the roster wouldn't resolve otherwise, not weakened): the MCP `role_scope`, `role_tool_budget` and `shared_engine` projects, the M3 fixture's `concordia.toml` (its `studio/` re-copied from the default roster) and the Lamplight gate's Studio manifest.
  - **Snapshots, reviewed:** the tech artist's and level designer's agent files and the `CLAUDE.md` block (descriptions, tools, skills, paths, the new prompt lines); the M3 and M3s gates' agent outlines (only the two roles' tools lines, plus the two new skills) and `CLAUDE.md` blocks (only the two descriptions).
  - **Runs** (one crate at a time; the external build disk had dropped once, from heat): Studio 184, MCP 66, cloth 42, app 83, CLI 66 (4 skipped), all passing; `concordia-tests` filtered to M3 and Lamplight: 69. In that run, the two sync gates failed only on the reviewed snapshots, and `scripted_director_assigns_task_to_gameplay` timed out once at 600 s while its five siblings on the same fixture passed. In a rerun of the loop and sync gates it passed with all six loop tests; that rerun's three 120 s timeouts were the `concordia` binary relinking after the clippy fix. The six sync gates then passed.
  - **Budget** (`every_enabled_default_role_stays_under_its_tool_budget`): tech artist 42 tools, about 38.4k tokens; level designer 49, about 38.6k; the others unchanged.
  - **Checks:** fmt, clippy.
- **Follow-ups:**
  - `destruction.record` (stop) and `destruction.rebuild` edit a recipe the caller's role may not own: the recipe path isn't in their arguments (it comes from the fragment or the entry), so the server's path check can't see it. The level designer records into the tech artist's recipe, attributed to it, and asks the tech artist to export. A check through the play world's `Fragment` would close it.
  - Agents can't aim `PerVertex` maps at a region yet: nothing reports where the simulation vertices are (8.10c's brush, or a region-based `set_map`).
  - For 8.10c: debug layers for bonds and strain (the heat map), fields, body proxies, tethers and constraints; and the fracture, destruction and cloth methods in `docs/guides/agents-engine-api.md`.

**8.10c** (`m8/8.10c-editor`, done; **Phase 8.10 done**, the third of its three parts): the editor's fracture and garment tools, and engine-drawn debug layers for them.
- **Everything is engine-drawn** (ADR-0047): each view is a module's debug layer (`EngineModule::debug_layers`, 2.5a), named in `viewport.overlays` or `capture.screenshot`'s `debug`, so agents capture the same views the editor shows. `viewport.overlays` now returns `layers` (every layer the modules draw), and the viewport's View menu lists them. A layer's triangles are now drawn far to near (by the clip-space w of their centroids), so closed shapes read correctly without depth. `DebugGeometry::line` and `circle` build layers (audio's private circle now uses it).
- **Fracture preview with an explode slider:** `destruction.preview {explode}` (0 to 10) loads the edit world's recipes (pieces and structure through the DDC, not baked) into the module's engine state. `fracture_pieces` draws each piece's triangles moved `explode` × its offset from the whole's centre of mass, in its own colour, shaded by a fixed light.
- **Bonds and cluster levels:** `fracture_bonds` draws a line between piece centres for each bond, coloured by strength relative to the strongest (`strength_color`, blue to red). It draws in the edit world (following the explode factor) and in play (each fragment's unbroken bonds). `fracture_clusters` draws each level's spokes, from a cluster's centre to its members', and the bonds between its clusters, one colour per level.
- **The strain heat map:** `destruction_strain` (play) colours each fragment's unbroken bonds by damage over strength (`strain_color`: green, yellow, red at breaking).
- **Fields as gizmos:** `fields` (both worlds): a sphere as three great circles, a box as its edges, a plane as a 2 m square and its normal, everywhere as an axis cross. The falloff shows as rings where the weight is 3/4, 1/2 and 1/4. Each effect has its own colour.
- **Garment debug views** (play): `cloth_mesh` (each simulation edge once, at the simulated positions), `cloth_tethers` (free vertex to anchor), `cloth_max_distance` (a circle of each free vertex's max distance around its skinned place) and `cloth_proxies` (the posed body proxies; `BodyProxies::posed`, which `pose` now builds on). They read the play state `PlayGarments` (the session's garments; `Prepared` keeps its tethers).
- **The paint brush:**
  - **The math is in the engine** (ADR-0047: behaviour lives behind methods), as pure functions in `concordia-cloth` `brush.rs`:
    - `BrushFalloff::{Smooth, Linear, Constant}::weight`;
    - `BrushMode::{Paint, Erase, Smooth}`; `Erase` returns values to a new garment's, and `Smooth` averages each vertex with its mesh neighbours from the values before the dab;
    - `neighbours`, `mirror_x` (through the wearer's x = 0 plane), `dab`, `stroke`;
    - `hit` (the nearest simulation triangle under a ray, through `concordia_bvh::Triangle::intersect`).
  - **`cloth.vertices {entity, world, map}`:** a wearer's simulation vertices in the world (simulated in play, skinned in the edit world), with the triangles and a map's values. This closes 8.10b's follow-up: agents can aim a `PerVertex` map at a region.
  - **`cloth.paint {entity, map, at, mode, value, radius, falloff, mirror, actor}`:** dabs around world points on the edit world's skinned pose. It writes the map PerVertex as `cloth.set_map` does (one undoable edit), checked before writing.
  - **`cloth.brush`** (editor audience): the `garment_paint` layer's state. It tints each simulation triangle by its corners' mean on the map's legend (`MapLegend`: range, unit, labels, colours), and draws the ring where a ray meets the garment (mirrored when asked). It returns the hit and the legend; with no entity it is off.
  - **The panel** (`editor/ui/src/garment/`) has the author's layout: garment, map, mode, value, radius, falloff, mirror (X axis), the legend bar and labels, Undo and Fill all (`cloth.set_map` Uniform).
    - While it shows, the viewport's left button goes to a `PointerTool` (`PaintBrush`). Each move sends `viewport.pointer_ray` (existing), then `cloth.brush`, with the latest pointer only, one call in flight. During a stroke, each hit is a `cloth.paint`, all inside one `txn.begin`/`txn.commit`, so **one stroke is one undo**. A stroke that never meets the garment is aborted.
  - **The tech artist** gets `cloth_vertices` and `cloth_paint` (44 tools, about 39.9k tokens; was 42, about 38.4k); `cloth.brush` is editor-only. The garments skill shows both, and no longer says regions can't be aimed at.
- **The Fracture panel** (`editor/ui/src/fracture/`) shows for a selected mesh: a pattern (Uniform cells or Slices across x), a seed and **Fracture** (`fracture.generate` into `breakables/<name>.breakable.ron`, plus a `Breakable` when missing, in one transaction). For a breakable it has the Explode slider and toggles for the five layers.
- **What the tests show:**
  - **The brush math** (`concordia-cloth` `tests/brush.rs`, 10): the falloffs (1 at the centre, 0 at and past the rim, smoothstep half way, never rising); brushes refuse a non-finite value and a radius that isn't positive and finite; neighbours follow the triangles' edges and refuse bad indices; the mirror reflects through a turned, moved wearer's side plane; Paint, Erase (to the map's default, not the brush's value) and Smooth (each vertex takes its neighbours' mean from before the dab); a mirrored stroke paints both sides; mismatched inputs are refused; a ray's nearest hit, its normal facing the ray, and misses.
  - **On the caped mannequin** (`concordia-tests` `cloth_paint::*`, 9):
    - `cloth.vertices` gives the simulation vertices at the bind mesh's place in the world in the edit world, skinned, with the map's values; in play the free vertices move while the anchors stay on the skin (1e-4 m);
    - `cloth.paint` paints exactly the vertices within the radius, reports the anchors, and one undo restores the map; two dabs in one transaction are one undo; it mirrors across the wearer's sides; it refuses an unknown map (`/map`), a zero radius (`/radius`), an entity without a garment (`/entity`), a mass painted to 0 (`/value`) and a Paint without a value (`/value`);
    - **the painted region stays skinned in play** (120 ticks, 1e-4 m) while the rest moves;
    - `cloth.brush` finds the cape's middle under a ray from behind, returns the legend (0 to 0.25 m, skinned to free), tints one triangle per simulation triangle (anchored and free faces differ) and rings the hit at the radius; a miss keeps the tint without a ring; no entity turns it off; painting retints it;
    - the four play layers draw every simulation edge once, a tether per free vertex to an anchor, max-distance circles around the skinned places and the proxies on the mannequin, and nothing in the edit world;
    - on the GPU, the tint changes the cape's pixels in a capture.
  - **Destruction** (`tests/debug.rs`, 6): nothing before a preview; explode 0 draws the two halves within the slab and explode 1 moves each 0.5 m further out (−1 is refused at `/explode`); bonds join piece centres, the overridden bond in the strongest colour, and follow the explode; four slices in two then one cluster draw 4 + 1 + 2 lines in two colours, a cluster over its two pieces; the heat map is cold in play and `strain_color(0.5)` at half the strength; the colour ramps run cold to hot and clamp; a sphere's circles and Linear rings lie at 2, 1.5, 1 and 0.5 m, a box's 12 edges at its corners, a plane's lines in it except its normal, and fields draw in play.
  - **Render** (`tests/view.rs`): overlapping triangles listed near first draw the near one on top; `viewport.overlays` lists the modules' layers. **API**: `DebugGeometry::circle` is a closed loop in its plane.
  - **Studio and MCP:** the tech artist has `cloth_vertices` and `cloth_paint` and stays under budget; the garments skill's new examples parse as `ClothVerticesParams` and `ClothPaintParams`.
  - **Editor** (vitest, 14): legends as a gradient and values with units; the brush shows the tint, casts the pointer's ray through the engine, paints each hit inside one transaction and commits once, and aborts a stroke that never meets the garment; the panel has the author's layout, hands the viewport its brush, retints on a map change, fills all and undoes as `human:local`; Fracture names its recipe after the entity, cuts and makes it breakable in one transaction, previews on the slider and picks the layers.
  - **e2e** (Playwright, Chromium against `concordia headless --ws`):
    - `fracture_a_cube_and_preview_the_explode_view`: a stack cube fractured from the panel (one `fracture` edit by `human:local`); the pieces change the picture, and exploding them changes it again;
    - `paint_max_distance_and_play_the_painted_region_stays_skinned`: an agent wears the mannequin's tallest skinned part as a garment; the panel fills it free (0.25 m), one stroke paints a region to 0 (one committed `paint max_distance` edit); in play the painted vertices stay within 1 mm of the skin while the rest moves more than 1 cm.
- **Test log:**
  - **Test-first:** every new Rust test failed first. The 10 brush tests and 6 destruction tests failed on their own assertions against stubs. The render far-to-near test failed for real: the far triangle covered the near one. The nine `cloth_paint` tests were run against stubs restored after the implementation was written; they failed, but each at its first stubbed `cloth.vertices` call rather than its own assertion. The three Studio/MCP tests failed on the missing tools and skill examples. Of the 14 vitest tests, 12 failed against stubs; the two "no panel" cases passed on a stub that renders nothing (guards, **not test-first**).
  - **Test bugs fixed on evidence:**
    - `cloth_paint`: the capture test's project lacked `[render]`; a stroke's second dab was aimed 0.3 m straight down and missed the slanted cape (it is now on a cape vertex); the capture's pixel threshold was miscalculated (the camera moved from 2.5 m to 1.2 m).
    - The garment e2e: the smooth falloff reaches exactly 0 only at a dab's centre, so the spec paints with a constant one; it waits for the camera to settle after zooming; it polls for the stroke's commit; it tolerates the play world not existing yet; and it wears the tallest part (on the boots, painting anchored almost everything).
  - **Duplicate removed:** a `viewport.ray` written for the brush duplicated `viewport.pointer_ray` (M2 2.5b.2a); it and its test were deleted, and the brush uses `pointer_ray`.
  - **Existing tests and goldens:** no golden changed. The navmesh layer golden is unchanged by the triangle sorting. The audio layer is unchanged (its circle now uses the shared helper with the same arithmetic).
  - **Snapshots, reviewed:** the tech artist's agent file and the M3/M3s agents-and-skills outlines; only the tools line (`cloth_paint`, `cloth_vertices`) and the prompt line changed.
  - **The external build disk disconnected** during the first full render run (12 timeouts at 356/470). Rerun on the internal disk: no timeouts.
  - **Runs** (`CONCORDIA_REQUIRE_GPU=1` where GPU):
    - render 469 (3 skipped); cloth 52; API 112; audio 53 (1 skipped); destruction 49; app 83 (the navmesh golden included);
    - `concordia-tests` filtered to golden, render, Lamplight, M4, destruction and cloth: 85; the M3 and M3s gates (the fixture's roster changed): 29;
    - Studio 184; MCP 66;
    - `just editor-test`: lint, 142 vitest, 27 e2e; the two new specs passed 3 of 3 times each.
  - **Checks:** editor schemas regenerated (`viewport.overlays`' `layers`); `editor/src-tauri/Cargo.lock` refreshed (`concordia-bvh` for cloth); `just deny` and the shell's deny pass; fmt; clippy.
- **Follow-ups:**
  - the garment views draw in play only; the edit world has the paint tint;
  - the exploded preview is drawn over the intact mesh, which still shows in the gaps;
  - `cloth.paint` takes an entity, not a path, so `concordia mcp`'s write-path check can't see the garment (as with `destruction.record`); a check through the wearer's `WornGarment` would close it;
  - the fracture, destruction and cloth methods in `docs/guides/agents-engine-api.md` (8.10b's follow-up, still open);
  - the Fracture panel offers two patterns (Uniform, Slices) of the five;
  - the e2e tests run in the browser (streamed viewport); the native shell's pointer path to the brush is the same page code but untested end to end.

**8.11b** (`m8/8.11b-quarry`, done; the second of 8.11's parts): the proving ground, `examples/m8-quarry`.
- **Cell caps by pattern (`concordia-fracture`):** `MAX_CELLS` (1,024) now caps only the Voronoi patterns, whose cells are clipped by every other site (O(n²)). `Slices` and `Bricks` (at most six planes a cell) get `MAX_LINEAR_CELLS`, 4,096. The pinned cross-platform blake3 and the determinism tests are unchanged.
  - **Measured** (dev profile, M3 Pro): cutting the quarry's 2,025 bricks takes 0.25 s in the test and 0.27 s through `fracture.generate`. The first play tick with the pieces cached (structure with three k-means levels, baking the two meshes, the compound of 2,025 hulls) takes 2.2 s.
- **Garment panels (`concordia-gen`):** `MeshRequest::ClothPanel(ClothPanel { skin, joints, form, segments, offset })`, with `PanelForm::Cape { width, length, flare }` (a sheet down the back, facing away) and `Skirt { top, hem, length }` (an open cone, facing out).
  - **How it binds to the skin:** the request names the wearer's skin sub-asset (`asset:<id>#skin/<n>`) and its joints by bone name. Providers stay pure: `ContentProvider::skins(request)` (default none) says which skins a request needs, and `gen.run` and `gen.restore` resolve them first from the engine's `AssetDb` through `concordia_anim::load_skeleton` into `skin::WearerSkin` (joint names in skin order, each joint's bind matrix in model space, the bind mesh's model matrix). They arrive as `GenContext::skins` (`GenContext::new(project)` has none; `restore::skins_needed` and `restore_with` serve the restore). The panel looks its joints up by name (an unknown one is an error listing the skin's), lays itself out in model space from the joints' mean plus `offset`, maps itself into the bind mesh's space in `f64`, and gives each vertex those joints' skin indices weighted by inverse squared distance, summing to 1. The panel's entity is drawn with the wearer's `Skinned` skin, so no second skeleton exists.
  - **Deterministic:** no randomness (the seed is unused); circles use a Taylor series, not platform `sin`/`cos`. The model file (path and BLAKE3) is one of the recipe's inputs, so a changed wearer changes the inputs hash and `gen.restore` refuses it. It stays the mesh provider's version 1: every other mesh's bytes are unchanged (the canyon's pins pass).
  - **`write_glb`** writes JOINTS_0 and WEIGHTS_0 when a mesh has a skin; the glTF importer already read them.
- **`InputButton { action, pressed, just_pressed, just_released }` (`concordia-input`):** one action mirrored as plain fields by `input.actions`, by `InputActions`' rules. Event graphs read only numbers, bools and vectors, so they couldn't read `InputActions`' map: this is the smallest change that lets a graph see input. Editor schemas regenerated.
- **The example** (CC0), built by `just quarry-build` (`tests/tools/quarry_build.rs`, through the Engine API as `tool:quarry-builder`), its numbers in `tests/src/quarry.rs`:
  - a static 40 m ground slab;
  - **the gate wall:** a 10 × 6.25 × 0.25 m box cut into **2,025 bricks** (25 courses of 40 and 25 of 41) in three k-means levels (256, 32, 4), its bottom course's 40 cells anchored, bonds of 2 × 10⁴ N·s per m² (`breakables/gate_wall.breakable.ron`);
  - **the launcher:** a 0.3 m, 60 kg ball waiting weightless (`gravity_scale` 0, CCD on). Its Event graph (`graphs/launcher.graph.ron`, written with `graph.apply`) branches on `InputButton.just_pressed` and sets `Velocity.linear` and `RigidBody.gravity_scale`; physics makes a changed body again from its `Velocity`, so it flies;
  - **the mannequin** (`tests/fixtures/character`, copied in by the builder and the tests, not committed) walking its `Walk` clip, wearing a cape on its chest and a skirt on its pelvis and thighs (generated panels; `cloth.create`, the top 6 cm skinned and the rest freed to 1 m with `cloth.set_map`, damping 2/s in the garment's text as 8.10a's cape) among `cloth.proxies`' body;
  - a sun and a camera; `[sim] seed = 8`, the modules it needs.
  - The five `.glb` files stay out of git; their sidecars record recipe and hash, and `gen.restore` remakes them.
  - **Rebuilding changes nothing:** a second `just quarry-build` leaves every file byte for byte (deterministic entity ids; asset ids kept; the graph, once written, keeps its id and only has its values set again; the first version recreated it, so its id changed every run).
- **What the tests show:**
  - fracture: 2,025 bricks are accepted and cut, keeping the volume, and 2,000 slices; 4,097 slices or bricks that small are refused; Voronoi patterns accept 1,024 cells and refuse 1,025;
  - gen (`cloth_panel`, 6): a cape is its grid, its top row at the joints' mean plus the offset, its hem down and flared back, every face and normal away from the wearer; a skirt rings its joints at its radii, its seam on its first column, facing out; weights sum to 1 on the named joints only, nearer joints weigh more; joints bind by name (a skin in another order gives the same weights on the moved indices), and an unknown joint, a missing skin and each bad field are errors naming the field; the bytes are pinned and carry joints and weights; through the Engine API on the fixture mannequin, `gen.run` makes a cape on its `chest` index that `cloth.create` accepts, the recipe folds in the model, `gen.restore` remakes it byte for byte, and an unknown joint is refused at `/request`, writing nothing;
  - input: `InputButton` reads just pressed, held, just released and idle, and an unknown action reads released;
  - **the quarry** (`concordia-tests` `quarry::*`, 5, each on a clean copy): it restores the five meshes and loads; the wall is 2,025 bricks in three levels, its anchors exactly the pattern's lowest course, and stands as one static body; firing by injected input sends the ball into the wall (it bounces off), which splits into more than three parts with loose bricks while the anchored course stays put; the mannequin's pose changes as it walks, and both garments report solved ticks, anchors and free vertices off the skin within their 1 m, with no error; two restores make the same bytes, equal to the sidecars' hashes, and the recipes are the spec's.
- **Test log:**
  - **Fracture:** `bricks_and_slices_cut_up_to_4096_cells` failed first against the new constant left unused (refused: more than 1,024 cells). `voronoi_patterns_keep_1024_cells` **passed on that stub**: a regression guard, not test-first.
  - **Gen:** the five unit tests failed against a stub `cloth_panel` that returned an error, and the engine test at `gen.run` ("the wearer's skin isn't loaded"). The engine test then failed on my own bug (`cloth.create` needs an open scene). The two pinned hashes were taken from the first implemented run, as fracture's pin was.
  - **Input:** the test failed against a registered component nothing mirrored.
  - **The quarry tests are not test-first:** I ran the builder once before writing them, to read where the mannequin's joints sit. Their first run: four passed. The firing test failed twice, and both times the fault was elsewhere:
    - first, no bond broke: the ball tunnelled through the 25 cm wall at 0.5 m a tick. The builder now turns on CCD;
    - then on my expectation that the ball ends beyond the wall: it bounces off. The test now checks its nearest approach and that every brick is in one part.
  - **Contract consumers:** fracture 36, gen 55 (the canyon's pins), input 49; app, MCP, destruction and the rest of those six crates (338 in all); Studio 184 (the destruction skill now says Voronoi patterns stop at 1,024 and bricks and slices at 4,096; the M3 fixture's copy is changed alike); `concordia-tests` filtered to quarry, canyon, cloth, destruction, repo hygiene and the graph library: 73, and the M3 and M3s sync gates: 6. Editor schemas regenerated (`InputButton`), editor lint and 142 vitest. Both lockfiles refreshed (`concordia-gen` now depends on `concordia-anim`, `concordia-core` and `glam`); `just deny` and the shell's deny pass.
  - **Checks:** fmt; clippy `-D warnings` on fracture, gen, input and `concordia-tests`.
- **Follow-ups:**
  - **8.11c**, the gate's tests on the quarry (not written here).
  - The destruction guide (8.11a, PR #179) and ADR-0180 still say every pattern stops at 1,024 cells.
  - The panels' pinned bytes are checked on macOS only; the skin's matrices come from the import (glam), so Linux is checked at the next regression run.
  - The destruction bench still builds its 2,000-brick wall by hand; the cutter can now make it.

**8.11c** (`m8/8.11c-gate`, done; the gate's items 1–4): `tests/gates/m8_destruction.rs` (5 tests) and `m8_garments.rs` (3), each on a fresh copy of the quarry through the Engine API, counted in ticks (60 Hz). `just gate-tests M8` runs all eight in 24 s (53 s with the build check; debug test build, in parallel).
- **What each asserts** (runtime alone, debug):
  - **The shot** (`m8_destruction_the_projectile_breaks_the_wall`, 10.3 s): the launcher fires by injected input on tick 20; the wall first splits within 40 ticks (measured: 22, tick 42) and the ball came within reach of it; every tick, each anchored piece is in a static part exactly where the wall was placed; every tick the debris (every fragment but the breakable, as `[destruction]` counts it) is within `max_debris` (512); on the first split the parts weigh the whole's 31,250 kg (within 10⁻⁵) and carry its momentum within 10⁻³ kg·m/s; the loose parts settle (each under 0.05 m/s and 0.1 rad/s, or not dynamic) within 180 ticks of the first split and stay so for 30 more; every brick is in one part. Measured: 126 bonds broke into 31 parts (30 loose), the fastest debris flew at 8.8 m/s, settled 122 ticks after the first split, so 180 ticks is 1.5× the measurement.
  - **Hashes** (`…_hash_is_identical_at_1_2_and_8_threads_and_on_rerun`, 18.6 s): `sim.step`'s world hash after each of the shot's first 80 ticks (the press, the hit, the splits and about 40 ticks of the debris flying) is the same with the engine on 1, 2 and 8 threads and on a second 8-thread run; each run checks Jolt stepped on that many threads and that the window holds the break.
  - **The aftermath golden** (`…_golden_aftermath`, 11.5 s): `tests/golden/m8/quarry_aftermath.png`, two seconds after the press.
  - **Fields** (`m8_fields_a_strain_field_crumbles_only_the_region_it_covers`, 5.6 s): a `Strain` box (1.56 × 1.06 m, through the wall, no falloff, 10⁵ a second) and no shot: after 60 ticks every bond whose centre it covers (160, from the recipe's structure) is broken and no other; the rest stands as one static part, 44 loose parts inside. Its faces sit between the bond centres' 1/16 m grid (see the test log).
  - **Caches** (`m8_caches_a_recorded_collapse_plays_back_within_quantization`, 8.8 s): the shot recorded with `destruction.record` for 120 ticks (31 parts at the end), then `destruction.play` on a new play session: the same parts every tick, each within 1 mm and 0.1° (ADR-0181's quantization). Measured: worst 0.999 mm and 0.097°.
  - **Garments, limits** (`m8_garments_stay_within_max_distance_and_out_of_the_body_on_the_gpu`, 8.7 s): 300 frames of the walk on the GPU; every vertex within its max distance (+10⁻⁵ m) of its skinned place, every free vertex at most its garment's thickness (1 cm) inside the posed body proxies (posed with the wearer's palette, as the solver poses them), each garment solved on the GPU with no error. The quarry frees its garments to 1 m, which the walk never reaches (the cape's hem swings 0.3 m off its skin), so this test paints the free vertices' limit to 0.2 m with `cloth.set_map` first and asserts the limit acted (1,545 vertex-frames at it). Measured: worst 7.3 × 10⁻⁷ m past a limit; deepest 3.5 mm inside a proxy.
  - **Garments, GPU against CPU** (`…_on_the_gpu_match_the_cpu_reference_over_300_frames`, 21.0 s): the GPU, CPU and a CPU run with the wearer moved one ulp along x, 300 frames each; at every frame the GPU's worst gap so far is within 8.8b's bound (1 mm, or 4× the nudged CPU's worst drift so far), and the garments moved more than 0.1 m. Measured: GPU worst 7.0 cm; the one-ulp nudge alone drifts 5.3 cm (the walk is chaotic); 0.47 of the bound used.
  - **The garments golden** (`…_golden_walking_caped_mannequin`, 10.2 s): `tests/golden/m8/walking_caped_mannequin.png`, two seconds into the walk, solved on the GPU (ADR-0183's deterministic mode); `render.stats` draws two garments.
- **Goldens** (blessed on Metal, under the M8 grant; `tests/golden/m8/tolerances.ron` is the destruction suite's):
  - `quarry_aftermath`: the wall seen from in front and to the right, a round hole through it a little left of centre and about 2 m up, sky showing through, the bricks' terracotta cut faces at its rim, and about 25 loose bricks scattered on the ground in front, the ball at the frame's bottom right.
  - `walking_caped_mannequin`: the boxy fixture mannequin in profile from its sunlit side, mid-stride, a blue skirt flaring around its hips and thighs, and the dark red cape hanging from its shoulders behind it, mostly in its own shadow.
- **The blast, and a finding.** The anchored wall is one static body until it splits, so the ball's blow goes into the anchor: the ball bounces off, and the parts the impact frees start at rest (the whole's momentum is zero) and stay wedged in their courses. Measured without help: 122 bonds broke into 30 loose parts, none ever faster than 0.001 m/s over 900 ticks. Settling and playback would be trivial on that, so the shot's tests add a `Force` field behind the impact (a 1.4 m sphere 0.6 m behind it, 1,500 N fading linearly), as 8.5b's golden does: a static body takes no push, so it acts only once the parts are loose. **The engine doesn't carry an impactor's momentum into the parts it breaks off an anchored breakable** (each part keeps its share of the whole's, as specified, and a static whole's is zero). Fixing that is a design choice, not a bug fix, so it is a follow-up: give the parts freed on a tick the impulse the anchor absorbed (`ContactImpact` would need the contact normal), or break before the solver resolves the contact.
- **Engine changes, test-first:**
  - **Jolt steps on the engine's threads (`concordia-physics`).** The module used `available_parallelism` (at most 8), whatever the engine's `threads`, so an engine "on 1 thread" still stepped Jolt on 8 and the gate's thread comparison would have varied only the job system. The module now starts play through `start_play_in` with `Engine::threads` (at most 8); `PhysicsRuntime::threads` and `PhysicsQueries::threads` report it. `play_physics_uses_the_engines_thread_count_up_to_eight` failed first (8 against 1).
  - **The GPU solver's time (`concordia-cloth`).** Each GPU step submits through `Device::submit_timed`; `GpuCloth::gpu_ms`, `Simulation::gpu_ms` and `ClothStatus.gpu_ms` report the last step's GPU time (none on the CPU). `gpu_steps_report_their_gpu_time` failed first (no time), then the play test (`cloth_garments_are_solved_on_the_gpu_when_there_is_one`) against a status that left it empty.
  - **`concordia_tests::quarry`:** `Quarry::fresh_with(prepare, configure)` (edit the copy, configure the engine), `engine_with` and `set_section` (a manifest section's body).
- **Recorded, not gated (Q8): cloth's GPU time per character.** `ClothStatus.gpu_ms` summed over the cape (187 simulation vertices) and the skirt (216), over the 300 walking frames, alone on the author's M3 Pro (nothing else building): mean 2.19 ms, median 2.45 ms, max 3.86 ms (cape mean 1.04 ms, skirt 1.15 ms); an earlier run alone gave a 2.20 ms mean. That is over the 1.5 ms target; each garment is its own submission of 8 substeps of coloured dispatches, which is where to look first.
- **Test log** (each assertion shown able to fail; mutations applied one at a time, run, reverted):
  - **Not test-first:** gate tests are acceptance tests over built features. A probe (not committed) measured the shot, the settling and the garments first; the numbers above set the bounds.
  - **Anchored pieces:** moving each anchored part 1 mm at the split (`split`) failed at tick 42 ("anchored piece 0 moved"). Making `split` mark anchored parts dynamic did **not** fail: `attach` makes a part holding an anchor static again, so that mutation is caught by the engine itself.
  - **Momentum:** adding 1 m/s up to every split part's velocity failed at tick 42 (234 kg·m/s against 0).
  - **The wall breaks:** without the press, "the wall never split (40 ticks)".
  - **Settling:** a blast covering everything (`Everywhere`, no falloff) failed ("the debris settled"); a 60-tick allowance (half the measurement) failed the same way.
  - **Debris budget:** asserting a budget of 20 failed at tick 43 (31 debris). `[destruction]` enforces its own budget by removing the oldest, so only an engine without that check would exceed 512.
  - **Hashes:** firing one tick later on the 2-thread run failed ("differs … at tick 20").
  - **Fields:** the first version's box had its faces exactly on bond centres (y = 3.0 and 4.0, on the 1/16 m grid): 32 bonds on its faces broke, which the test counted outside. Moving the faces between grid lines fixed the scenario, not the assertion. Stepping one tick instead of 60 (64 breaks a tick) failed "bonds inside the field held".
  - **Caches:** a 4 mm position step in `CacheSpec::default` failed (1.2 mm off at tick 41); a 0.5° angle failed (0.0022 rad off at tick 96); comparing playback one tick late failed ("the same parts" at tick 39).
  - **Garments:** in `cloth.slang`, letting bounded vertices go 3× their limit failed (14 mm past at frame 12); moving skinned vertices 1 mm up failed (frame 1, an anchor 1 mm past its 0); skipping the colliders failed (18 mm inside the body at frame 1). Damping the GPU's velocities by 1% failed parity at frame 2 (2.3 mm, bound 1 mm); comparing against the GPU one frame late failed at frame 2 (2.1 cm).
  - **Goldens:** the walk 110 ticks instead of 120 failed the garments golden (FLIP mean 0.055, p99 0.96); a 1,400 N blast instead of 1,500 failed the aftermath (mean 0.0146, p99 0.34).
  - **Contract consumers:** `concordia-physics`, `-destruction`, `-cloth` and `-app` (238); the whole `concordia-tests` integration binary (190, the M1–M4 gates included; the M2 Lamplight gate's 1-thread run now steps Jolt on one thread too: 296 s in debug); `CONCORDIA_REQUIRE_GPU=1` throughout. No golden or snapshot changed.
  - **Checks:** fmt; clippy `-D warnings` on `concordia-physics`, `concordia-cloth` and `concordia-tests`.
- **Follow-ups:**
  - the impactor's momentum into the parts it frees (above);
  - cloth's GPU time over the 1.5 ms target (one submission per garment);
  - the M8 goldens have only Metal images; Vulkan compares against them at the next regression run, with the suite's Vulkan tolerance;
  - **8.11d**, the agent demo (item 5).

**8.11c2** (`m8/8.11c2-impact-push`, done; approved by the author as an engine fix): the parts an impact frees from an anchored breakable get the push the anchor absorbed (8.11c's finding).
- **The normal (`jolt-sys`, `concordia-physics`):** a started `CjContactEvent` carries the unit contact `normal` from its `a` to its `b` (Jolt's manifold normal points from body 1 to body 2; flipped when body 1 is `b`). `ContactImpact.normal` is the unit direction the contact pushes the entity that hears it (from `other` towards it), so the two sides hear opposite normals.
- **The push (`concordia-destruction`):** a static or kinematic fragment takes no push from a contact, so:
  - when a `ContactImpact` on one leaves bonds due, `damage` keeps an `AbsorbedBlow` in the play-only component `Absorbed`: the point and normal (mesh space), the pieces the blow frees (in no anchored part once every due bond breaks) and speed = strength / Σ mass × reach over those pieces, where reach = 1 − d / `impact_radius` (d to the piece's centre; 0 beyond);
  - at a split, each loose part gets an `Impulse` at its centre of mass of speed × Σ mass × reach over its pieces in the blow, along the normal. Nearer parts fly faster, the parts get at most the strength in all (exactly it once all are free), and pieces out of reach get nothing;
  - anchored parts carry the blows on, for breaks the budget defers; a fragment's blows go once no bond of it is due (`settle_absorbed`). Everything is in fragment and piece order.
  - The size is 8.0b's strength (closing speed × reduced mass, against a static body the impactor's mass), not Jolt's solved impulse, which the contact listener doesn't see; restitution's extra (the quarry's ball: 0.1) is left out, so it errs low.
  - Moving (dynamic) wholes never absorb: their parts inherit v + ω × r as before, with no push on top.
  - **A first sizing, rejected by measurement:** normalising over every piece in reach (the anchored ones too) gave the anchored remainder about 70 % of the blow; the quarry's freed bricks left at 1.2–2.3 m/s and stopped 0.06–0.34 m back, wedged by friction in their courses. The bonds broke, so the freed parts should carry the blow; the freed set is known when the blow lands (the due bonds), so it stays deterministic.
- **The gate** (`tests/gates/m8_destruction.rs`): the shot's tests drop 8.11c's force field. The projectile test also asserts the shot alone throws the bricks: at least 25 loose parts flew away from the shooter (−z) at 2 m/s or more and ended at least a brick's depth (0.25 m) behind the wall. Measured: 123 bonds broke into 31 parts (30 loose); all 30 thrown, at 2.26–4.14 m/s along −z, landing 0.38–4.5 m behind the wall; the fastest debris 6.8 m/s; settled 147 ticks after the first split (the 180-tick budget is now 1.2× the measurement, not 1.5×). The settling, momentum-at-the-split (the pushes act on the next step) and anchored checks are unchanged.
- **Golden re-blessed** (under the M8 grant): `quarry_aftermath` now looks from behind the wall, since the bricks land there: the wall's back in its own shadow (near black, with specks of sky between the pieces' hulls), the round hole a little left of centre with sky and the hole's terracotta cut faces at its rim, and the 30 bricks scattered on the sunlit ground behind it, in a band out to about 4.5 m. From the old camera (in front) the hole showed and no debris (FLIP mean 0.0117 against the old golden).
- **Hashes:** only scenes with `ContactReports` (breakables) raise `ContactImpact`, so its new field changes no other signal or hash; the physics replays and the M1–M4 gates are unchanged. The M8 gate's thread comparison passes with the push.
- **Editor schemas** regenerated (`ContactImpact.normal`); `Absorbed` isn't in the schema project (no `[destruction]` there).
- **Test log:**
  - `jolt-sys` `contact_events_carry_a_unit_normal_from_a_to_b` failed first to compile (no `normal`), then passed. Jolt numbered the lower body first in both orders tried, so the shim's flip branch isn't reached by it; inverting the flip's condition failed it ("floor first true: … normal [0, -1, 0]").
  - `concordia-physics` `impacts_report_the_unit_normal_that_pushes_each_side` failed first to compile, then passed. My first version tried only orders where entity order matched Jolt's, so dropping the runtime's flip survived it; a third case (a ground with a lower id whose body is made a tick later) now fails that mutation.
  - `concordia-destruction` `tests/impact_push.rs`: `a_ball_on_an_anchored_slab_throws_the_freed_parts_along_the_impact` (a real 20 kg ball at 20 m/s on a slab anchored at slice 0) and `parts_beyond_the_impact_radius_get_no_push` failed first against the old engine (parts at rest). The second's first version asserted the far part exactly still; contact with slice 1 as it leaves nudged it 6 × 10⁻⁷ m/s, so it asserts under 10⁻⁴ m/s, against slice 1's 2 m/s. With the freed-set sizing the ball test gained "the parts carry over 90 % of the blow" and the budget test's expected speeds changed; both failed on the first sizing, then passed. Measured on the slab: 0.299, 0.275 and 0.226 m/s for slices 1–3, 400 kg·m/s of the ball's 400.
  - `parts_freed_on_later_ticks_by_the_break_budget_still_get_their_share` and `a_moving_breakables_parts_keep_the_wholes_motion_and_no_push` were written after the code (no failing run first). Mutations: not carrying blows to anchored parts and never dropping blows each fail the budget test; pushing dynamic wholes too fails the moving test; doubling the speed, a flat (unweighted) reach and a reach floor of 0.1 each fail a test.
  - The gate's throw check, with the push off: "the shot threw 0 loose parts out behind the wall at 2 m/s or more (want 25)".
  - **Contract consumers:** `jolt-sys`, `concordia-physics`, `-destruction`, `-app`, `-api`, `-mcp`, `-scene`, `-cloth`, `-studio` and the whole `concordia-tests` integration binary (the M1–M4 gates, the physics and Lamplight replays, the `broken_wall` golden), `CONCORDIA_REQUIRE_GPU=1`: 854 passed. No replay, snapshot or other golden changed. `CONCORDIA_REQUIRE_GPU=1 just gate-tests M8`: all eight pass.
  - **Checks:** fmt; clippy `-D warnings` on `jolt-sys`, `concordia-physics`, `concordia-destruction` and `concordia-tests`; editor UI (tsc, 142 tests). `Cargo.lock` unchanged.
- **Merged `origin/main`** (8.11c squash-merged as #182, 8.14, M7 7.0b) before the final checks; the plan's Status line kept both sides' entries.

**8.11f, the end checks** (`m8/8.11f-end-checks`, done 2026-11-29 but for the author's decision summary): run on the author's Linux machine (RTX 3090, Vulkan, strict validation) on `main` at 800dae8 (M9 through 9.0c included).
- **`just check full`** on Vulkan (`CONCORDIA_BACKEND=vulkan CONCORDIA_REQUIRE_VULKAN=1 CONCORDIA_REQUIRE_GPU=0`; on Linux `CONCORDIA_REQUIRE_GPU=1` means Metal, and the first run's 138 failures were exactly that):
  - **Results:** the fixtures, build, lint, Tauri clippy, deny and doc tests passed. The workspace ran 3,160 tests: 3,152 passed, 1 failed and 7 timed out. Gates M0 2, M1 4, M2 5, M3 16 and M4 22 all passed; the editor's 142 unit tests passed.
  - **The failure** was the M8 cache gate (below).
  - **The timeouts** were the renderer's VSM tests under the full run's load. They take 70–101 s each alone (lavapipe profile) and all pass.
  - **The editor's Playwright e2e tests** (27) all time out on Linux before their tests run. Each copies a project without `.concordia`, so the first `capture.screenshot` compiles every shader cold: 11.1 s on Vulkan in a debug build (3.5 s warm), against the client's 10 s. They were written for the Mac. A follow-up below.
  - **Tools installed on this machine:** cargo-deny 0.22.2, pnpm 12.21.0 (npm; corepack's shim can't load pnpm 12) and Playwright's Chromium.
- **`vulkan`** (lavapipe) on `main`: green, run 46270200619.
- **`regression`** on `main` (run 46270202662):
  - **The fracture blake3** (`pieces_are_the_same_bytes_on_every_platform`) passes on Ubuntu and macOS, so the cross-platform check is done.
  - **Ubuntu** failed the M8 cache gate the same way as this machine, confirming the Linux finding.
  - **The rest are the hosted runners, not M8:**
    - the macOS runners have no GPU timer readbacks (13 perf tests);
    - offline fetches fail (`concordia-ai` deps, repo hygiene);
    - the workflow doesn't build the Lamplight fixture (the showcase, the graph library);
    - the Snuffer's WASM fingerprint differs by machine (the known reproducible-guest item).
  - All of these pass on the 3090.
- **The cache gate failed on Linux and passed on the Mac:** `m8_caches_a_recorded_collapse_plays_back_within_quantization` read a part 0.1047° off at tick 100, against 0.1°, every run. Measured in f64 it was 0.0933°.
  - **Cause:** glam's f32 `angle_between` (2·acos of the dot) is about 10⁻⁴ rad coarse near 0.1°. The recorder's thinning used it too, so it could keep interpolated ticks up to about 0.108° off. The Mac's simulation doesn't land on the edge.
  - **Fix:** `concordia_destruction::cache::turn_between`, 2·atan2 of the relative rotation's vector and scalar parts, is exact for small turns and the same for q and −q. The recorder, the crate's cache tests and the gate use it. The encoding is unchanged, so `CACHE_VERSION` stays.
  - **Tests:**
    - `turn_between_is_exact_for_the_small_turns_a_cache_is_judged_by` failed first to compile (no `turn_between`), then passed. It checks the gate's own pair against an f64 reference within 10⁻⁶, and turns from 0 to 3 rad.
    - `thinning_keeps_every_tick_within_the_angle_measured_exactly` sweeps 2,000 three-tick tracks whose interpolation misses by 0.100–0.108°. With the coarse recorder it failed ("1191 tracks past 0.1°"); with `turn_between` it passes. Before it, reverting the recorder alone failed no test.
    - The gate now measures a worst playback error of 0.0981°. The destruction crate and the M8 integration tests (63) pass; no replay, hash or golden changed.
- **The Tauri lockfile** on `main` lacked M9's crates; the Tauri clippy step refreshed it.
- **Cloth's GPU tests ran only on Metal:** `tests/common/mod.rs` opened a Metal device, so on Linux every GPU cloth test returned early and passed, the `vulkan-gpu` workflow included. They now take `CONCORDIA_BACKEND`'s device and require it by that backend's variable; all six pass on the 3090 under strict validation. `concordia-bvh` and `concordia-pathtrace`'s GPU tests (M4, M9) have the same pattern, recorded below.
- **The mutation sweep:** 142 hand-written mutants (`just mutants`, 4 workers, on Vulkan) over everything M8 built: fracture and manifold-sys 35, destruction 38, cloth 37, and physics and jolt-sys 13, render 11, perf 2, input 1, gen 3, assets 2. **130 were killed** on the first pass.
  - **Re-run after the cloth harness fix:** the six GPU cloth mutants were killed (link direction, max-distance compare, limit kinds, convex planes, substep skin, and the CPU-only bend compliance through parity).
  - **Five survivors, each now killed by a new test** (each fails with its mutant applied):
    - `cloth/push-force-sign`: the forces test's impulse hid the force's sign. Now `a_steady_force_alone_pushes_cloth_away_from_its_source`.
    - `physics/soft-gravity-wrong-field`: the reference sheet started hanging, at rest whatever gravity did. Now `the_gravity_factor_scales_how_a_level_sheet_falls`.
    - `destruction/kill-field-kills-intact-breakables`: no test put an intact breakable's centre in a kill field. Now `kill_field_spares_an_intact_breakable_whose_centre_it_covers`.
    - `destruction/rebuild-records-one-tick-too-many`: the replay always ended with the cache. Now `a_rebuild_records_only_the_caches_own_ticks_of_a_longer_replay`.
    - `destruction/child-id-from-highest-piece`: every cached part had one piece. Now `a_cache_follows_parts_of_several_pieces` (four slices with the outer bonds held, so two parts of two pieces each).
  - **Not run in the sweep:** `perf/warmup-frames-kept`'s tests fail unmutated in the sweep's worktrees (they need files outside `target/`, which is all the runner links). Run by hand in the main tree, it is killed by `runner_measures_each_pass_and_judges_on_the_reference`.
  - **So all 142 are killed.** The mutants are kept in `target/pending-mutants/M8.json` (untracked).
  - **M8 code no test reaches** (from writing the mutants; no mutants written, for later):
    - **fracture:** the pieces' `cache_key` inputs (only `recipe_hash` is checked to change); clustered `spread > 1`; brick-size checks; `Piece::collider`'s fewer-than-4-vertices error; `fracture.generate`'s defaults; Slices' normal normalisation; the 65,536-piece cap in `bake.rs`; the tangent's handedness; k-means seeding; `build_level`'s cluster order; `PLANE_EPS` and `AREA_EPS`.
    - **destruction:** a bond graph with a cycle (a break that leaves one part); `owed`'s rotation of the push into world space (every slab is unrotated); `absorb`'s short-normal guard; `destruction.record` with a bad name or zero ticks.
    - **cloth:** welded vertices' skins (`first_of`); `embed`'s normal-offset sign (the fixture is flat); impulses scaled by inverse mass (every fixture mass is 1); `collide`'s free-vertex filter; the brush rim; the predict damping's sign; validation of gravity, `bend_compliance`, `max_speed` and `max_error`.
    - **physics and render:** `bodies_in_box`'s sort; the compound checks behind Rust's own; `Embedding::reach` and `ClothDraw::bounds`; `BudgetFile::validate`'s transfer loop.
- **The cloth maps:** the sweep's reading found that the solver ignores the stiffness and per-vertex damping maps, unrecorded (backstop was deferred in 8.9). Phase 8.16 (planned and built the same day, its own PR) has them.
- **Follow-ups found here, not M8's own:**
  - `concordia-bvh` and `concordia-pathtrace` GPU tests open only Metal (as cloth's did), so they never run on Linux.
  - The editor's e2e on Linux needs a shader cache shared across projects, or a longer first-capture timeout.
  - `just mutants`' worktrees lack the files the perf runner tests need.
  - `regression.yml`: build the Lamplight fixture; mark the hosted macOS runners' perf tests as unsupported there.
- **Awaiting the author:** the full decision summary that closes M8.

**8.11e, the destruction bench** (`m8/8.11e-bench`, recorded): measured on the reference M3 Pro, with the machine quiet (nothing else building or simulating; the author's long-running background jobs stopped first).
- **Results** (`crates/concordia-destruction/benches/BASELINE.md`):
  - `wall_breaks` (the 2,000-brick wall splitting into 2,000 bodies over 3 ticks): 127.7 ms, about 42.6 ms a tick;
  - `debris_falls` (the next 120 ticks): 3.738 s, about 31.2 ms a tick.
- **About 4–5× over the 120 Hz budget (8.3 ms a tick)** in this every-piece-live worst case; the real-play debris budget (512) caps the falling part.
- **Recorded, not gated (Q8).** Profiling where the time goes is a follow-up, before 8.11c sets the gate's debris-settling budget.
- Cloth's per-character GPU time is still to be measured.

### Effort, revised
About **18 weeks (15–23)**, down from 20: rendering, instancing, compute and replay groundwork already exist, but 8.0 is new (about 1.5 weeks). The cutter (8.1), the solver (8.8) and weight painting (8.10, needs visual design) remain the large items.

## Goal & context
Bring Chaos-class physics to Concordia **on top of Jolt**, not instead of it:
1. **Destruction.** Fracture meshes into pieces, organized in cluster levels. A connection graph holds the pieces together with strength limits. At runtime, impacts and **fields** apply strain; connections break and pieces fly apart as Jolt bodies. Debris is budgeted, and destruction can be cached and played back.
2. **A GPU garment solver.** Characters wear simulated clothing (capes, skirts, coats, sleeves) that follows the animated body. It's solved on the GPU in our own RHI, with painted controls (max distance, backstop, stiffness), long-range tethers, body collision and self-collision.

**What Jolt already gives us** (pinned v5.7, MIT), reused rather than rewritten:
- rigid bodies, convex hull and compound shapes;
- contact listeners, which report impulses for strain;
- deterministic multithreaded stepping (ADR-0041);
- CPU soft bodies with skinning constraints (since v5.0);
- a GPU compute interface and strand hair (since v5.6, marked work-in-progress).

**What we build:**
- fracture authoring;
- the cluster and connection-graph runtime;
- fields, the debris budget and caching;
- the garment asset, a GPU solver on `concordia-rhi`, and collision;
- editor and agent tooling.

**Why our own GPU solver** rather than Jolt's compute interface:
- Garments feed the skinned-mesh render pipeline. Solving in our RHI keeps vertex data on the GPU with no copies, and uses our render graph, Slang toolchain and Metal/Vulkan backends.
- Jolt's CPU soft body becomes the **test oracle** for the solver's math.

**Clean room** (`docs/clean-room.md`): Unreal's Chaos is source-available, not open source, so no Chaos code may be read or ported. Epic's public documentation may be read to learn *which* features users expect (geometry collections, clustering, connection graphs, strain, fields, caches; cloth max distance and backstop). The *how* comes from published papers and permissively licensed code (see References).

## Scope / Non-goals
**In scope**
- Offline fracture:
  - patterns: Voronoi (uniform, clustered, radial), planar slices and bricks;
  - interior faces with their own material and UVs;
  - collision hulls for each piece;
  - several cluster levels;
  - deterministic output from a seed.
- Runtime destruction:
  - a connection graph with strength limits, and accumulated strain;
  - breaking a cluster into connected components, keeping momentum;
  - anchors;
  - deterministic results.
- Fields: strain, force or impulse, anchor, sleep, disable, kill and crumble, with shapes and falloff. They work for both destruction and cloth.
- A debris budget (lifetime, count, size culling) and GPU-instanced fragment rendering.
- Destruction caches: record, then play back without simulating.
- Garments:
  - simulation mesh vs render mesh (embedding);
  - painted maps for max distance, backstop, stiffness and mass;
  - long-range attachment tethers;
  - skinning to the animated body.
- The GPU solver:
  - XPBD with small steps;
  - constraints for stretch, shear, bending, tethers, max distance and backstop;
  - a CPU reference build of the same solver.
- Collision:
  - body proxies (capsules, spheres, convex shapes on bones);
  - nearby Jolt world shapes;
  - self-collision;
  - friction;
  - wind.
- Engine API, MCP tools and editor panels:
  - fracture preview;
  - cluster and connection-graph debug views;
  - weight painting ("needs visual design": Godot has no equivalent);
  - garment debug views.

**Non-goals (this milestone)**
- Networked or replicated destruction (with multiplayer, later).
- Jolt's GPU strand hair: wrapped later, once Jolt marks it stable (backlog).
- Flesh and muscle simulation (Chaos Flesh-style), and sewing garments from 2D panels as in Marvelous Designer (backlog).
- Fluids.

## Dependencies (what must already exist, from which milestone)
| Needed | From |
|---|---|
| `concordia-physics` over `jolt-sys`, deterministic stepping, contact events (Terra signals `ContactBegan`/`ContactEnded` since M2 2.0b) | M1, M2 |
| RHI compute pipelines, Slang compute shaders, GPU instancing, render graph | M1 |
| `EngineModule` seam, play world vs edit world (ADR-0032, ADR-0046) | M0, M1 |
| Skeletons, skinning, animation clips and the skinned-mesh render path | M2 (2.4) |
| Mesh and material import for garment and fracture source meshes | M1 (glTF), M2 (2.3, FBX) |
| Replay (if caches reuse its format) | M3 (optional) |

## Crates, modules & directories (created / touched)
- **`crates/concordia-fracture`:** fracture authoring, pure geometry with no physics dependency:
  - patterns and convex cells;
  - mesh cutting;
  - interior faces and hulls;
  - cluster levels and the connection graph.
- **`crates/concordia-destruction`:** the runtime engine module:
  - breakable bodies on Jolt;
  - strain and breaking;
  - fields;
  - debris;
  - caches;
  - `destruction.*` methods.
- **`crates/concordia-cloth`:** the garment asset, the CPU reference solver, the GPU solver (Slang shaders under `shaders/cloth/`), collision, and the `cloth.*` methods.
- Touched:
  - `concordia-physics` (contact impulse events, compound body splitting);
  - `concordia-render` (fragment instancing, simulated-vertex input to the skinned path, debug views);
  - `editor/ui` (fracture, graph and paint panels).
- **New formats:**
  - **`.breakable.ron`:** the fracture recipe (source mesh, pattern, seed, cluster levels, strength overrides). The pieces are derived data in the DDC.
  - **`.garment.ron`:** the garment (render mesh, simulation mesh, per-vertex maps, constraint settings).
  - **Destruction caches** are binary, so they live in the DDC, or in a referenced binary file, by ADR.

## Phases

### Phase 8.1: Fracture authoring (`concordia-fracture`)
- **Objective:** turn a mesh into pieces from a seeded pattern, deterministically.
- **Work:**
  - **Convex cells** by clipping the mesh bounds against half-spaces (Voronoi via its Delaunay dual, or direct cell clipping). Patterns: uniform, clustered, radial (impact point), planar slices, bricks.
  - **Robust mesh-against-cell intersection.** A spike first: bind `manifold` (Apache-2.0) vs our own exact-predicate cutter.
  - **Interior faces** get their own material slot and generated UVs.
  - **Collision per piece:** convex hulls (Jolt `ConvexHullShape`), with optional convex decomposition for concave pieces (CoACD, MIT, or V-HACD, BSD-3).
  - **`fracture.generate {mesh, pattern, seed}`** is an Engine API method (an MCP tool for agents) that writes a `.breakable.ron`.
- **Tests first:**
  - `same_seed_same_pieces_byte_for_byte`
  - `pieces_partition_the_volume` (summed piece volumes equal the source's within ε; no overlaps by sampling)
  - `every_piece_is_closed_and_manifold`
  - `interior_faces_use_the_interior_material`
  - `hull_contains_its_piece`
  - `degenerate_inputs_are_errors_not_panics` (an open mesh, zero cells, NaN)
  - proptest: random seeds and cell counts keep the volume invariant.

### Phase 8.2: Cluster levels and the connection graph
- **Objective:** the structure that holds pieces together.
- **Work:**
  - **Cluster levels:** pieces group into parent clusters by proximity, k-means over cell sites, or a user-defined grouping.
  - **The connection graph:** an edge per pair of pieces whose faces touch. Strength = contact area × material strength, overridable per level and per edge in `.breakable.ron`.
  - **Damage thresholds per level.**
  - **Mass properties** per piece and per cluster, from density.
- **Tests first:**
  - `touching_pieces_are_connected_and_separate_ones_are_not`
  - `edge_strength_scales_with_contact_area`
  - `cluster_mass_is_the_sum_of_its_pieces`
  - `graph_round_trips_through_breakable_ron_canonically`

### Phase 8.3: Breaking at runtime on Jolt (`concordia-destruction`)
- **Objective:** intact clusters are single cheap Jolt bodies that split when strained.
- **Work:**
  - **An intact cluster is one Jolt body** with a compound of its pieces' hulls.
  - **Contact impulses** (from Jolt's contact listener, through `concordia-physics` events) add strain to the edges near the contact.
  - **Breaking:** an edge whose strain passes its threshold breaks. Union-find over the remaining edges gives the connected components, and each becomes a new body. Linear and angular velocity are kept at each component's centre of mass.
  - **Anchors** keep components static.
  - **Determinism:**
    - break order sorted by piece id;
    - a cap on breaks per tick, with the excess carried to later ticks;
    - simulation only in the play world (ADR-0032).
- **Tests first:**
  - `an_unstrained_cluster_stays_one_body`
  - `impulse_above_threshold_splits_into_connected_components`
  - `momentum_is_conserved_across_a_split` (linear and angular, within ε)
  - `anchored_components_stay_static`
  - `destruction_hash_is_identical_at_1_2_and_8_threads`
  - `break_budget_defers_excess_breaks_to_later_ticks`
  - `edit_world_is_never_broken` (ADR-0032)
- **8.3 refinement (2026-11-28; my calls under the M8 autonomy grant):**
  - **S1:** a new crate, `concordia-destruction`, with a `[destruction]` module that runs only in play.
  - **S2:** `Breakable { recipe, anchors, impact_radius }` is authored on an entity that has a `Transform` and a `RigidBody`. When play starts, the entity becomes one body: a compound of its pieces' hulls, with its mass from the structure. It also gets a `Fragment { pieces, damage, broken }`, which lives in the world, so it is hashed and saved with play state.
  - **S3:** pieces and structure come through a `BreakableSource` trait. The project's source reads `.breakable.ron` and the DDC; tests use an in-memory one.
  - **S4: strain.** A `ContactImpact` on a fragment damages each of its internal edges by the impact's strength × (1 − d / `impact_radius`). Here d is the distance from the impact to the midpoint of the edge's two piece centres. An edge breaks when its damage reaches its strength.
  - **S5: splitting.** Union-find over the unbroken internal edges.
    - Each component becomes a new entity whose id is derived from its parent and its lowest cell, so ids don't depend on threads or order.
    - It keeps the parent's transform, so body space stays mesh space.
    - Its velocity is the parent's at the component's centre of mass (v + ω × r), so momentum is conserved.
  - **S6:** components holding an anchored cell are static; the rest become dynamic.
  - **S7:** at most `breaks_per_tick` edges break per tick (default 64), sorted by fragment then edge. The rest break on later ticks.
  - **S8:** cluster levels and their damage thresholds aren't used at runtime yet; fields (8.4) use them. In 8.3 the whole breakable starts as one cluster.

### Phase 8.4: Fields
- **Objective:** a region of space that applies an effect, for designers and agents.
- **Work:**
  - **Components:** `Field {shape: sphere | box | plane | everywhere, falloff: none | linear | inverse_square, effect, magnitude, duration}`.
  - **Effects:** external strain, force, impulse, anchor, sleep, disable, kill and crumble (break every edge of a cluster).
  - **Applied at a fixed point in the tick**, so they're deterministic.
  - **Cloth reads force fields** too, once 8.9 lands.
  - **`destruction.apply_strain`** and **`destruction.crumble`** methods for agents.
- **Tests first:**
  - `strain_field_breaks_only_inside_its_shape`
  - `falloff_scales_effect_with_distance`
  - `anchor_field_pins_pieces_it_covers`
  - `kill_field_despawns_debris_in_play_world_only`
  - `fields_are_ordinary_components_editable_and_undoable`

### Phase 8.5: Debris, rendering and performance
- **Objective:** big destruction stays within budget.
- **Work:**
  - **Rendering:** pieces render as GPU-instanced draws per breakable (one mesh buffer, one transform buffer), including interior faces.
  - **Sleeping:** resting debris sleeps.
  - **A debris budget:** maximum count, lifetime, and minimum size. Below the size cutoff, debris loses collision or turns into particles; past the budget, the oldest debris goes first.
  - **Distance-based LOD:** far clusters break at a coarser level.
  - **A perf bench:** `cargo bench --bench destruction` on the M3 Pro reference machine.
- **Tests first:**
  - `debris_over_budget_removes_the_oldest_first`
  - `small_debris_drops_collision`
  - `one_draw_per_breakable_regardless_of_piece_count` (stats)
  - a golden image of a broken wall;
  - the bench: a 2,000-piece wall breaking holds 120 Hz simulation at 60 fps (target refined in 8.11).

### Phase 8.6: Destruction caches
- **Objective:** author a collapse once, then play it back cheaply and identically (cinematics, heavy set pieces).
- **Work:**
  - `destruction.record` saves each piece's transform per tick, compressed (quantized and keyframed).
  - `destruction.play` drives the pieces from the cache, with no simulation, optionally switching to live simulation at a chosen tick.
  - Caches are binary, stored by an ADR-decided location; the `.breakable.ron` references them.
- **Tests first:**
  - `playback_matches_the_recorded_simulation_within_quantization`
  - `cache_is_invalidated_when_the_recipe_changes`
  - `switch_to_live_sim_continues_with_the_cached_velocities`

### Phase 8.7: Garment asset (`concordia-cloth`)
- **Objective:** turn an imported mesh into a garment description.
- **Work:**
  - **Two meshes:** a simulation mesh (coarse, welded) and the render mesh, which is embedded in it by barycentric mapping with a normal offset.
  - **Per-vertex maps:** max distance (0 = fully skinned), backstop distance and radius, stiffness scale, mass and damping.
  - **Long-range attachment tethers,** computed from the skinned vertices (geodesic or Euclidean).
  - **Binding** to the M2 skeleton by skin weights. *Note (2026-11-20, ADR-0016):* with M12's rigs, garments and body proxies follow the final presented pose, after both Simulation and Presentation rigs (M12 open question 16).
  - **`.garment.ron`,** in canonical text.
  - **`cloth.create {mesh, ...}`** for agents.
- **Tests first:**
  - `embedding_reproduces_the_render_mesh_at_rest`
  - `zero_max_distance_vertices_are_skinned_exactly`
  - `tethers_connect_every_free_vertex_to_its_nearest_anchor`
  - `garment_round_trips_canonically`
  - `invalid_maps_are_errors` (a wrong length, NaN, negative distance)

### Phase 8.8: The solver (CPU reference, then GPU)
- **Objective:** a stable, fast cloth solver, the same math on the CPU and GPU.
- **Work:**
  - **XPBD with small steps** (many substeps, one iteration each).
  - **Constraints:** stretch and shear (distance or triangle strain), bending (dihedral, or isometric bending for speed), LRA tethers, max distance and backstop, all against the skinned positions.
  - **Graph colouring** for parallel Gauss–Seidel on the GPU; Jacobi as a fallback.
  - **Slang compute kernels** on `concordia-rhi`.
  - **A deterministic mode:** fixed order, no atomics on floats.
  - **A two-week spike** comparing Vertex Block Descent (and its 2025 augmented variant) with XPBD for stiffness and speed. The result is recorded in an ADR.
- **Tests first:**
  - `cpu_solver_matches_jolt_soft_body_on_a_hanging_sheet` (Jolt as oracle, within tolerance)
  - `gpu_matches_cpu_reference_within_tolerance` (needs a GPU; skipped otherwise unless `CONCORDIA_REQUIRE_GPU=1`)
  - `energy_does_not_grow_on_a_resting_sheet`
  - `tethers_bound_stretch_under_gravity`
  - `max_distance_is_never_exceeded`
  - `deterministic_mode_is_bitwise_repeatable`
  - `substep_count_trades_stiffness_monotonically`

### Phase 8.9: Collision and forces
- **Objective:** garments that don't pass through the body or the world.
- **Work:**
  - **Body proxies:** capsules, spheres and tapered capsules attached to bones, generated automatically from the skeleton and skinned mesh, and editable.
  - **Nearby Jolt world shapes:** queried each frame (broad phase) and converted to primitives or convex shapes for the solver.
  - **Self-collision:** a GPU spatial hash, vertex–triangle tests, thickness. *As built (8.9):* on the CPU reference only, opt-in per garment; the GPU refuses it until a follow-up builds a deterministic GPU hash.
  - **Friction.**
  - **Wind,** plus force fields from 8.4.
  - **Robustness:** resetting on teleports (big jumps in the root's movement), a maximum velocity clamp, and per-garment simulation LOD (distance, then falling back to plain skinning).
- **Tests first:**
  - `cloth_never_penetrates_body_proxies_beyond_thickness`
  - `self_collision_prevents_pass_through_on_a_folded_sheet`
  - `teleport_resets_without_explosion`
  - `world_collider_from_jolt_stops_a_falling_sheet`
  - `wind_field_moves_cloth_in_its_direction`
  - `lod_falls_back_to_skinning_beyond_distance`

### Phase 8.10: Rendering, editor and agent tooling
- **Objective:** see it, tune it, and let agents drive it.
- **Work:**
  - **Rendering:** solver output feeds the skinned-mesh path straight from GPU buffers. Normals are recomputed on the GPU, and the render mesh is updated through the embedding.
  - **Editor:**
    - fracture preview with an explode slider;
    - cluster-level and connection-graph overlays (engine-drawn, ADR-0047);
    - a strain heat map;
    - fields drawn as gizmos;
    - garment weight painting (brush, falloff, mirror; "needs visual design");
    - constraint and collision-proxy debug views.
  - **MCP tools:** `fracture.generate`, `destruction.*`, `cloth.*`, and debug captures.
- **Tests first:**
  - `simulated_vertices_reach_the_renderer_without_readback` (render stats);
  - a golden image of a cape at rest;
  - unit tests for the paint brush math;
  - e2e:
    - paint max distance and play: the painted region stays skinned;
    - fracture a cube in the editor and preview the explode view.

### Phase 8.11: Gate assembly, performance baseline, docs
- Gate fixtures:
  - a fractured wall: about 2,000 pieces, 3 levels, an anchored base;
  - a walking character (an M2 clip) wearing a cape and a skirt.
- Performance baselines on the M3 Pro.
- `docs/guides/destruction.md` and `docs/guides/garments.md`.
- Crate `AGENTS.md` files with references.

### Phase 8.12: Vulkan on real hardware
- **Objective:** Vulkan works operationally on a real discrete GPU, not only on lavapipe. Added by
  the author on 2026-11-28, after the first run of every suite on an NVIDIA RTX 3090 (driver 580,
  Linux, Wayland with XWayland). That run had zero validation errors; it found two real bugs and
  three test gaps. This phase is independent of 8.1–8.11 and may land at any point.
- **Findings it fixes** (run of 2026-11-28; the full write-up stays outside the repository):
  - **V1:** every surface test, 7 conformance cases and 15 renderer tests, uses
    `SurfaceTarget::Headless` (`VK_EXT_headless_surface`, a Mesa feature). NVIDIA can't present to
    it, so the swapchain path has never run on real hardware.
  - **V2:** `clear_color_readback_is_exact` clears to 0.5 and expects 128, but 0.5 × 255 = 127.5 is
    a tie. The spec allows either neighbour, and NVIDIA returns 127. The test is wrong, and is
    changed deliberately.
  - **V3:** process exit races device teardown. A device kept in a `static` (the scan tests), or
    dropped on the render thread while `main` returns (the MCP screenshot test), calls
    `vkGetSemaphoreCounterValue` while `exit()` tears the driver down: SIGSEGV after the test
    passes, every time on NVIDIA (lavapipe tolerates it). Any binary has the same hazard.
  - **V4/V5:** GI probes come out under half as bright on NVIDIA as on lavapipe (thin-wall test:
    lit wall 0.188 against 0.404), which fails the leak bound and the Lamplight showcase golden.
  - **V6:** `concordia perf run` probes `concordia_rhi_metal` directly (`runner.rs`), so it can't
    run on Vulkan; its tests are Metal-only too.
- **Deferred by the author (2026-11-28): perf measurement** ("Vulkan needs to work operationally
  first"). The runner leaves a discrete GPU idle and downclocked (P8, about 400 MHz), so `perf run`
  numbers overstate frame times 4–7×; `pass_timer_overhead_under_2_percent` runs only on Metal.
  Not part of this phase.
- **8.12a: device lifetime, surfaces, the perf probe** (V1, V2, V3, V6).
  - **Work:**
    - **Exit safety (V3):** `concordia-rhi-vulkan` registers a process-exit hook once, after the
      first instance has loaded the driver (exit handlers run in reverse order of registration,
      so it runs before the driver's and the layers' own teardown). The hook sets a global
      shutdown flag, quiesces every live device under its state lock (waits for it to go idle),
      then waits, with a bound, for drops in progress on other threads. Once the flag is set, the
      retire thread and the device's entry points make no Vulkan calls, and `Drop` leaks instead of
      destroying.
    - **Window test surfaces (V1):** one helper in `concordia-testkit` (`rhi` feature) gives a
      Vulkan test surface. With `DISPLAY` set on Linux, it opens a mapped, override-redirect X11
      window through XCB (`x11rb`, already in the tree through winit) at the size the test asks
      for. Otherwise it
      falls back to `Headless`, so the lavapipe CI job is unchanged. `conformance::TestSurface`
      gains a resize hook the surface cases call before acquiring at a new size (a window
      surface's extent is its window's; headless targets and Metal layers ignore it). The
      backend's conformance harness and the renderer's `common::test_surface` both use it.
    - **Rounding (V2):** clear to 128/255 instead of 0.5, so every conformant driver returns
      exactly 128.
    - **Perf probe (V6):** the runner probes the project's backend through `concordia-rhi-select`
      (`Project::render_backend`: `CONCORDIA_BACKEND`, then `[render] backend`).
      `concordia-perf`'s tests become backend-neutral: a test host probe fills in the macOS-only
      fields, and the core and memory checks stay macOS-only.
  - **Tests first:**
    - `a_device_left_in_a_static_with_work_in_flight_exits_cleanly` and
      `a_device_dropped_on_another_thread_during_exit_exits_cleanly` (`concordia-rhi-vulkan`; each
      runs a child process and asserts a clean exit; they reproduce on NVIDIA, and lavapipe may
      tolerate the race)
    - the exit gate, in-crate: `a_shut_gate_refuses_new_drops`,
      `waiting_ends_when_the_drops_in_progress_finish`, `waiting_gives_up_after_its_bound`
    - the 7 surface conformance cases and the 15 renderer surface tests, on X11 on real hardware
    - `clear_color_readback_is_exact` (fixed value)
    - `runner_measures_each_pass_and_judges_on_the_reference` and the other runner and host tests,
      on the selected backend (fail on Linux today with "the Metal backend is only available on
      macOS")
  - **As built** (`m8/8.12a-vulkan-hardware`, 2026-11-28):
    - **Exit gate:** `concordia-rhi-vulkan`'s `exit` module (`ExitGate`, `Quiesce`, an `atexit` hook
      registered once after the first device's instance exists). A first version still crashed
      the thread case 5 times in 30: `Inner::drop` returned early, but its fields still dropped
      (`Instance` destroyed itself, the allocator freed memory), and the drop guard ended before
      the fields dropped, so the hook could let the driver go while the instance was being
      destroyed. `Inner` now owns its instance through `ManuallyDrop` and destroys it last, inside
      the gate; the leak path forgets the allocator. After that: 0 crashes in 40 runs of each mode.
    - **Test windows are mapped and visible** at the display's top-left: on NVIDIA, the first
      acquire on an unmapped window sometimes waited past the 1 s acquire timeout, and XWayland
      throttles a hidden (off-screen) window's presents to about one a second, which timed out
      the 12-frame cycle case. Under `xvfb-run` NVIDIA presents fine, and nothing shows.
    - **A latent drop-order bug in 15 renderer tests:** each said "the layer outlives the engine",
      but declared the layer after the renderer or engine, so it dropped first. A headless surface
      holds nothing and a Metal layer is reference-counted, so it never mattered. With a real
      X11 window it closed the XCB connection under a live surface: SIGSEGV inside NVIDIA's WSI and
      heap corruption (`double free or corruption`). The layer is now created first in each test.
    - **Results on the RTX 3090, strict validation:** `concordia-rhi-vulkan`, `concordia-perf`,
      `concordia-testkit` 186/186 (the backend was 117/125); `concordia-render` 461/462 (only
      `gi_light_leak_test_thin_wall`, 8.12b); the MCP `agent_surface` tests 6/6 (the screenshot
      test's exit crash is gone). On lavapipe: the same suites without a display (headless, as in
      CI) and the surface and exit cases with X11, all passing. The Metal-only `cfg` branches
      (the Metal surface test, the renderer's Metal test surface) were edited but can only compile
      on macOS.
    - **Test log:** the 4 runner tests failed first ("the Metal backend is only available on
      macOS"); both exit cases failed first with SIGSEGV, 3 of 3; the gate's unit tests failed
      first against stubs; `clear_color_readback_is_exact` failed on NVIDIA before its deliberate
      fix (127 against 128); the 7 surface cases and 15 renderer surface tests failed on NVIDIA
      before the window surfaces ("can't present to Headless").
- **8.12b: GI on NVIDIA** (V4, V5).
  - **Work:** find the first GI stage whose output differs between lavapipe and NVIDIA on the
    same machine (`VK_DRIVER_FILES` picks the driver): the rays after `gi_trace`, the atlas after
    each blend, after `gi_border`, then the sampled result. Fix the cause. Suspects: a subgroup-size
    or invocation-order assumption (NVIDIA runs 32 lanes), uninitialised probe or atlas memory,
    a missing barrier between dispatches, float edge cases around the `ray.w < 0` sentinel.
  - **Tests first:** `gi_light_leak_test_thin_wall` already fails on NVIDIA. Add a stage test
    (GPU trace against a CPU reference over the same BVH) if the cause can be caught on lavapipe.
    Then `lamplight_showcase_renders_with_every_m4_technique` passes without re-blessing.
  - **As built** (`m8/8.12b-gi-nvidia`, 2026-11-28):
    - **Cause: NVIDIA's driver (580.178.04) computes `OpSRem` with a negative dividend as if it
      were unsigned** (-512 mod 12 → 8, not 4). Slang's SPIR-V was right; lavapipe and Metal
      follow C. `gi_wrap`'s `((a % n) + n) % n` therefore sent `gi_irradiance`'s probe lookups to
      the wrong slots whenever origin cell + cell was negative (the thin-wall lattice's origin is
      at cell (-6, 0, -2)), so hits on surfaces got almost no multi-bounce light and the forward
      pass sampled the wrong probes: the lit wall at 0.188 against lavapipe's 0.404.
    - **How it was found:** the drivers agreed with GI off; `GiProbes` driven directly agreed
      after one update (rays and both atlases bit-identical) and diverged from the second, where
      the trace first samples the previous update's probes; probe states and the distance atlas
      still agreed, so the sampling was wrong; a constant `gi_irradiance` made the drivers agree;
      a slot round trip (`gi_world_cell(gi_slot(c)) == c`) failed on NVIDIA only.
    - **Fix:** `wrap.slang` in `concordia-shaders`' built-in modules: `wrap(a, n)` for `int`,
      `int2`, `int3`, taking only unsigned remainders. Every hand-written signed wrap now uses it:
      `gi.slang` (`gi_wrap` removed), `vsm.slang` (`vsm_slot_page`, `vsm_slot`; the clipmap's
      toroidal pages had the same latent bug) and `pathtrace.slang` (`texel_at`'s repeat). The rule
      ("never `%` a signed value that can be negative") is in `concordia-shaders`' AGENTS.md.
    - **Results:** the thin-wall test on NVIDIA: lit 0.4049, dark 0.0057 (lavapipe: 0.4042,
      0.0057, unchanged). The changed entry points compile to Metal with `slangc -target metal`.
    - **V5 is a different thing:** `lamplight_showcase_renders_with_every_m4_technique` measures
      the same before and after (`lamplight_town` FLIP mean 0.0125 on NVIDIA, 0.0138 on lavapipe,
      against the Metal golden's default 0.01). Its lattice never wraps a negative cell. CI's
      `vulkan` workflow never ran this test, so the showcase was never compared on Vulkan. Against
      the path-traced references the Vulkan renders are as close as Metal's approved baselines
      (town 0.0956 NVIDIA, 0.0984 lavapipe, baseline 0.102; street 0.0662 and 0.0661, baseline
      0.065), and the FLIP map puts the difference in GI's bounce pools. By M4's rule a `vulkan`
      entry of 0.02 (0.0138 × 1.25, rounded up to 0.005) follows the author's review: **approved
      2026-11-28**, added in 8.12c (`tests/golden/m4_showcase/tolerances.ron`, `lamplight_town`
      only; `lamplight_street` is within the default). The showcase then passes on NVIDIA and
      lavapipe.
    - **Also found, not changed:** `gi_origin_cell` rounds `origin / spacing` on the GPU (ties to
      even on both drivers), the CPU with Rust's `round` (ties away), so `GiProbes::probe_at` and
      the scroll's old-origin row disagree with the GPU when the origin lands on a half cell
      (the thin-wall lattice does: z = -2.5). `forward.slang`'s `t % int(VSM_PAGE_TEXELS)` would
      read the wrong texel if `t` went negative. Both are in `later-backlog.md`.
    - **Test log:** `signed_wrap_is_euclidean_on_the_gpu` (a test kernel, `wrap_check.slang`, over
      values the compiler can't fold, against `rem_euclid`) failed first on NVIDIA, 519 of 1024
      wrong, with `wrap.slang` holding the old formula, and passed on lavapipe (which can't catch
      this); `gi_light_leak_test_thin_wall` failed on NVIDIA before the fix.
- **8.12c: the editor's viewport, follow-ups, the real-GPU runner.**
  - **Work:**
    - The editor's native shell (Tauri on WebKitGTK, the Vulkan viewport in an X11 child window)
      on the real GPU: `just editor-shell-test` under Xvfb and on the desktop.
    - `concordia-cli`'s `cli_perf.rs` probes the selected backend (it probed Metal only); its
      budget half stays macOS-only, since only the reference Mac can pass (ADR-0089).
    - The RTX 3090's probe record as a fixture (`tests/fixtures/probes/nvidia-rtx3090.probe.json`)
      beside lavapipe's, turned into caps on every OS.
    - `tools/doctor.sh` checks Linux's build prerequisites (`cmake`, a C compiler, the ALSA
      headers) and reports the Vulkan loader, the validation layer and `xvfb-run`.
    - The `vulkan-gpu` workflow: every suite on a self-hosted runner labelled `vulkan-gpu`, by hand
      only; `docs/guides/vulkan-gpu-runner.md` sets the runner up under its own account and
      requires approval for outside contributors' runs (the repository is public).
  - **Tests first:** `vulkan_gpu_workflow_runs_on_the_self_hosted_gpu_only_on_demand` (no
    automatic triggers); `perf_run_writes_a_report_and_exits_by_its_verdict` on Vulkan; the
    NVIDIA record's caps test.
  - **As built so far** (`m8/8.12c-editor-runner`, 2026-11-28):
    - `rtx3090_meets_m1_with_mesh_shaders_and_discrete_memory` and
      `the_rtx3090_is_chosen_over_lavapipe` failed first (no fixture), then passed on the recorded
      `nvidia-rtx3090.probe.json`.
    - `vulkan_gpu_workflow_runs_on_the_self_hosted_gpu_only_on_demand` failed without the workflow
      and with a `pull_request` trigger added ("found \"pull_request\""), and passes on it.
    - `perf_run_writes_a_report_and_exits_by_its_verdict` now runs on Vulkan (it was skipped off
      Metal) and passes; nothing failed first, since V6 had already fixed the runner.
    - `tools/doctor.sh` on this machine reports the six new checks correctly. A first version
      read the Vulkan loader as missing: under `pipefail`, `grep -q` closing the pipe made
      `ldconfig` fail, so the output is captured first.
    - **The editor's viewport on the RTX 3090:** the shell's 33 tests pass, and the native viewport
      presents on the GPU on the desktop with `GDK_BACKEND=x11` and under `xvfb-run` (strict
      validation, no errors). Two bugs found and fixed:
      - **Under `xvfb-run` on a Wayland desktop the editor aborted at startup** ("the native
        viewport needs X11"): the shell judged the session X11 (no `WAYLAND_DISPLAY`), but GTK
        still tried Wayland's default socket and opened on the desktop's compositor. `main` now
        pins GDK to X11 whenever the shell chooses X11 (`gdk::set_allowed_backends`, before GTK
        starts). CI's runners have no Wayland socket, which is why it never showed.
      - **The smoke test failed on a Wayland session** ("the editor UI never reported its
        viewport"): it skipped only without `DISPLAY`, but under Wayland the page renders the
        viewport by design (ADR-0088), so there's no native one to wait for. It now skips
        whenever `x11_session` says the session isn't X11.
      - Test log: the smoke test failed first under `xvfb-run` on the desktop (the abort) and on
        the Wayland session (the false failure); both pass now, as do lavapipe under Xvfb and the
        desktop on X11. The UI's lint and 128 unit tests pass; its Playwright tests weren't run
        (their browsers aren't installed here).
    - **The runner:** `tools/gpu-runner/setup.sh` does the guide's steps in one command (it calls
      `sudo`), checking the runner's SHA-256 and refusing to run unless fork-PR runs need approval
      for all external contributors (already the repository's setting). Registering it is the
      author's step.

- **8.12d: the runner's first run.** The first `vulkan-gpu` run (2026-11-28, run 46200833533)
  passed every Vulkan test on the RTX 3090 (2,976 of 2,989 in the workspace, the gates included).
  Its 13 failures weren't Vulkan:
  - **`concordia-script-native`'s tests copied modules into a fixed `/tmp/concordia-native-tests`**,
    owned by whoever ran them first, so the runner's account couldn't write there ("Permission
    denied"). They now copy into the build's own scratch folder (`CARGO_TARGET_TMPDIR`).
  - **The dependency tests** (`concordia-ai::deps`, `repo_hygiene::wasm_guests_never_depend_on_sys_crates`)
    run `cargo metadata --offline`, which needs every platform's crates: the workflow now runs
    `cargo fetch` first (the hygiene test requires it; it failed first).
  - **`m4_graph_enemy::snuffer_graph_replay_assertions_pass`** fails on any Linux machine (N1: the
    committed replay was recorded on macOS, and Lamplight's WASM module hashes differently when
    built on Linux). The regression workflow's last run predates the test, so its Linux gate would
    fail too. The test now follows the repository's pattern for committed replays (exact on the
    recording platform, forced elsewhere, as `snuffer_graph_replay_verifies_tick_for_tick` and
    the M1 physics replay do). That needed `force` on `assert.eval` itself, which had none, though
    its mismatch error suggested it: `AssertEvalParams.force` now works as `replay.run`'s, for a
    replay and for a scenario's replay. `assert_eval_over_a_replay_from_another_platform_needs_force`
    failed first (refused without `force`, as it should; "unknown field" with it).
  - **Found, not changed:** Lamplight's WASM module embeds the build machine's absolute paths
    (panic locations under `~/.cargo/registry`), so its hash differs on every machine, not only
    across platforms. In `later-backlog.md`: build guests with `--remap-path-prefix`.

**Refined 2026-11-28** (decided under the author's M8 grant), against what 8.0–8.10 built:
- **8.11a, guides:** `docs/guides/destruction.md` and `docs/guides/garments.md`, naming only what exists. The 8.10c editor tools are added once 8.10c lands.
- **8.11b, the quarry's content** (`examples/m8-quarry`):
  - **Generated from fixed seeds** like the canyon: committed recipes and sidecars, meshes restored by `gen.restore`, and a `just quarry-build` recipe. CC0.
  - **Ground:** a static slab.
  - **The gate wall:** about 2,000 bricks (`Bricks`), three k-means cluster levels, its bottom course anchored.
  - **A projectile launcher:** a sphere fired by an input action through a small graph; the gate fires it by injected input.
  - **The fixture mannequin** (`tests/fixtures/character`) walking its `Walk` clip, wearing a cape and a skirt.
  - **Two gaps to close, test-first:**
    1. **The cutter stops at 1,024 cells** (`MAX_CELLS`), a limit set by Voronoi's O(n²) clipping. `Bricks` and `Slices` are linear, so they get their own cap of 4,096; Voronoi keeps 1,024.
    2. **Garment meshes can't be made through the Engine API** (8.10a's cape was built in test code). A `concordia-gen` mesh request for a skinned cloth panel (cape or skirt: size, segments, and the joints it hangs from by name) makes them generated assets bound to the wearer's skin.
- **8.11c, the gate's items 1–4** (`tests/gates/m8_destruction.rs`, `m8_garments.rs`), each through the Engine API on the quarry:
  - thread-count and rerun hashes; anchored pieces still; momentum at the first split; debris settling within budget;
  - the strain field's region; cache playback;
  - max distance, proxy penetration and GPU/CPU agreement over 300 frames;
  - two goldens (the wall's aftermath, the walking caped character).
- **8.11d, the agent demo (item 5): moved to M7's Phase 7.0c (the author, 2026-11-28).** Was: scripted through the Engine API in CI, as M3's Studio loop is (Q7), plus `just gate-live M8`: a real `claude -p` on the author's subscription, asserting outcomes and never transcripts. The live run is recorded in As built.
- **8.11e, perf baselines (Q8): the destruction bench is recorded (below); the rest (profiling, destruction and cloth budgets) moved to M7's Phase 7.0c (the author, 2026-11-28).** Was:
  - the destruction bench (the 2,000-brick wall at 120 Hz) and cloth's GPU time per character (target ≤ 1.5 ms);
  - measured on the reference M3 Pro with the machine quiet, nothing else building;
  - **recorded, not gated** while M7's budget recalibration is pending.
- **8.11c2, freed parts get the impact's push** (approved by the author 2026-11-28), finishes M8's work here. **The small cloth timing follow-ups moved to M7's Phase 7.0c** (the author, 2026-11-28).
- **8.11f, the milestone's end:** run by the author on another machine (2026-11-28).
  - `just check full`, the mutation sweep over M8's crates, and the on-demand `vulkan` workflow;
  - the fracture blake3 checked cross-platform at the next manual `regression` run;
  - the author's full decision summary.

### Phase 8.13: Perf measurement that keeps the GPU busy (V7, V8)
- **Status:** planned 2026-11-28; **Q1–Q6 approved by the author the same day** (every recommendation).
- **Objective:** `concordia perf run` measures the engine, not the host's power management. On a
  discrete GPU today it measures mostly idle time and a throttled PCIe link, so its frame times
  are meaningless there; on the reference Mac the same flaw is small but present.
- **Evidence** (RTX 3090, driver 580, 2026-11-28, `target/vk/perf-locked/` on the author's
  machine, core clock locked at 1695 MHz with `nvidia-smi -lgc`):
  - The runner draws each sample through `capture.screenshot`: two frames (temporal history
    restarts per capture), a readback, an image encode and a JSON reply, then it polls
    `render.stats` until that frame's times arrive. The GPU idles through all of that: 20–60 %
    busy, so the driver keeps the PCIe link at **Gen 1** (2.5 GT/s) and, unlocked, the core at P8
    (~400 MHz). Locking the core clock doesn't lock the link.
  - `readback` therefore costs 4.3–4.9 ms at 1280 × 720 and 16 ms at 2560 × 1440 (about 1 GB/s;
    the M3 Pro's unified memory: ~0.1 ms) and dominates every frame total: `m1-gate` 6.2 ms
    against a `forward` of 0.85 ms.
  - The canyon ground's passes sum to 10.8 ms of a 19.9 ms "frame": the rest is the GPU waiting
    between the runner's submissions.
  - The passes themselves are stable and fast: two passes agree within a few percent (except
    `lamplight-night`'s `forward`, 0.43 then 1.79 ms); against the M3 Pro, `forward` is 2–2.7×
    faster, `vsm.bin`/`vsm.cull` about 3×, `temporal.resolve` 6×.
- **Design (proposed):**
  - **D1 An offscreen output.** `Renderer` gains `Output::Offscreen`: a frame rendered into the
    renderer's own targets with no readback, retired like a window frame (`frames_in_flight − 1`
    kept, so the next frame records while the GPU runs the last). No RHI change: the renderer's
    pipelining already exists for `Output::Surface`; only the swapchain differs.
  - **D2 Queued perf frames.** A new Engine API method, `render.perf_frame {view, width, height,
    seq}`, queues an offscreen frame on the render thread, as `viewport.present` queues a window
    frame, and returns at once. It needs `[render] perf_mode` and refuses otherwise. Each frame's
    GPU and pass times land in a perf log keyed by `seq`, read (and drained) with
    `render.perf_results`. *Refined while building:* `render.stats` keeps only the last frame, and
    a pipelined frame's times arrive after the next frame is recorded, so they need a log of
    their own.
  - **D3 The runner keeps the queue full.** After the warm-up, it queues the measured frames
    back to back (never more than the renderer keeps in flight, so frames aren't dropped as
    the viewport's coalescing does), then collects every frame's times by `seq`. The camera path,
    sizes and settings are unchanged.
  - **D4 Readback is measured apart.** After the frames, the runner takes a few captures (Q3) and
    reports their readback as its own `transfer` entry, never inside `frame`. Budgets bound it
    there.
  - **D5 Temporal history carries over.** Pipelined frames keep their history as in play, instead
    of the two-frame restart per capture; temporal scenes then measure the steady state.
  - **D6 V8: the timer-overhead test runs on every backend.** `pass_timer_overhead_under_2_percent`
    compares two runs on one device (a ratio), so it holds anywhere timestamps exist; today it
    returns early off Metal.
- **What changes for the reference Mac:** `frame` loses the readback (~0.1 ms) and most of the
  inter-submission gaps, so its numbers fall and the approved budgets (`m1-gate`,
  `lamplight-night`, both with a `readback` pass line) no longer fit. ADR-0089 decision 6 is
  amended (the runner no longer draws through `capture.screenshot`), and the budgets are
  re-derived on the Mac by the existing rule (worst of three runs × 1.25, rounded up to 0.05 ms) in
  the author's review.
- **Tests first:**
  - `offscreen_frames_keep_frames_in_flight_and_never_read_back` (`concordia-render`): no
    `readback` pass, at most `frames_in_flight` unretired, every frame's GPU time reported
  - `offscreen_frame_draws_what_a_capture_of_the_same_view_draws` (`concordia-render`: the same
    draws, triangles and culling counts as a capture of the view; *refined while building*: the
    offscreen target is never read, so the check is on what is drawn, not on pixels)
  - `perf_frames_are_all_rendered_and_reported_by_seq` (none coalesced, each with its passes)
    and `perf_frame_needs_perf_mode` (`concordia-render`'s API tests)
  - `runner_queues_frames_without_waiting_on_each` and `readback_is_reported_apart_from_the_frame`
    (`concordia-perf`, on the selected backend)
  - `budget_files_bound_transfer_apart_from_passes`, and old budget files with a `readback` pass
    line rejected with a message that says where it moved (`concordia-perf`)
  - `pass_timer_overhead_under_2_percent` on Vulkan (V8)
- **Done when:** on the RTX 3090 with the clocks unlocked, a `just perf` run keeps the GPU busy
  (core above P5 and the PCIe link above Gen 1 while measuring, sampled with `nvidia-smi`, recorded
  in the As built), `frame` is within 15 % of the sum of its passes, and two runs agree within 5 %;
  on the Mac, the author's runs re-derive the two budget files.
- **Open questions (the author's):**
  - **Q1 A new method or the viewport's?** Recommended: `render.perf_frame` (D2). The alternative,
    an offscreen "surface" attached to the viewport so `viewport.present` drives it, reuses more
    but puts perf semantics (no coalescing, one record per frame) into the editor's path.
  - **Q2 Frames in flight while measuring:** the renderer's default (2), as a game window has.
    Recommended. A deeper queue would hide CPU cost that a game would pay.
  - **Q3 How readback is measured:** recommended, 30 captures after the frames, median and p95
    reported as `transfer.readback`; only `m1-gate`'s and `lamplight-night`'s budgets bound it.
  - **Q4 Temporal history (D5):** recommended, carry it over as in play.
  - **Q5 Re-deriving the Mac budgets:** recommended, in this phase's review, by the existing rule.
    The alternative keeps the old files until M7's perf work, with the two scenes reporting
    violations meanwhile.
  - **Q6 The GPU's clock in the report:** recommended, no. Vulkan exposes no clock query, and
    NVML would be an NVIDIA-only dependency. The perf guide documents locking clocks for
    comparisons across machines instead.
- **ADRs:** amend ADR-0089 (decision 6; the overhead test's scope in decision 2) once Q1–Q6 are
  answered. *Done: amended 2026-11-28.*
- **As built** (`m8/8.13-perf-plan`, 2026-11-28):
  - **Renderer:** `Output::Offscreen` and `Renderer::render_offscreen` share the window path's
    pipelined submit (timeline signal, retire later); `unretired_frames`. **Engine API:**
    `render.perf_frame` and `render.perf_results` (`perf_frames.rs`), a render-thread job handled
    in turn like a capture; the four generated editor types. **Runner:** queues every frame,
    collects by `seq`, then 30 captures for `transfer.readback`. **Reports and budgets:**
    `transfer` beside `passes`; `readback` under `passes` is rejected with where it moved; the two
    budget files' readback lines moved to `transfer` unchanged (the Mac re-derivation, Q5, is the
    author's). **V8:** the overhead test runs on every backend: 1.017 on the RTX 3090, 1.0125 on
    lavapipe (bound 1.02).
  - **Found while measuring, and changed:** the canyon's frame was still 3–4× the sum of its
    passes. Every frame ends with copies to the CPU for `render.stats` (the cluster overflow, the
    VSM's counts and cull codes, the meshlet cull codes the CPU tallies), outside every timed
    pass: megabytes on the canyon. They're now timed as `stats.readback`.
  - **Results** (RTX 3090, clocks unlocked, release, two runs; `target/vk/perf-813b/` on the
    author's machine), medians in ms:

    | Scene | Frame (runs) | Frame ÷ sum of passes | `stats.readback` | `forward` | `transfer.readback` |
    |---|---|---|---|---|---|
    | `lamplight-night` | 0.415 / 0.415 | 1.08 | 0.008 | 0.345 | 2.95 |
    | `m1-gate` | 0.430 / 0.443 | 1.15 | 0.012 | 0.238 | 4.67 |
    | `m4-canyon-ground` | 15.81 / 15.94 | 1.00 | **10.49** | 2.83 | 4.31 |
    | `m4-canyon-ground-taau` | 11.58 / 11.67 | 1.00 | 7.12 | 1.82 | 15.62 |
    | `m4-canyon-overhead` | 15.99 / 16.12 | 1.00 | **12.10** | 1.82 | 3.77 |
    | `m4-canyon-overhead-taau` | 10.82 / 10.81 | 1.00 | 7.12 | 1.38 | 15.01 |

    Before (idle clocks, the old runner): `m1-gate` 5.36 ms, `lamplight-night` 7.88 ms, the
    canyon 19.7–36.8 ms with unexplained gaps. The three courtyard and arena scenes still can't
    run off macOS (N4, `gen.restore`).
  - **Done criteria:** frame within 15 % of its passes, met (1.00–1.15); runs within 5 %, met
    (≤ 3.0 %); the core busy, met (P2 for 93 % of samples, ~1860 MHz). **The PCIe link above Gen 1:
    not met**: it stayed at Gen 1 × 8 throughout. With frames queued the GPU is still only ~47 %
    busy (the render thread records each frame on the CPU), and the driver keeps the link at Gen
    1 at that load. Only the copies across the link (`transfer.readback`, `stats.readback`) pay
    for it; the passes don't.
  - **The Mac budgets (Q5) move to M7** (author, 2026-11-28): re-derived in M7's performance runs;
    until then `m1-gate`'s and `lamplight-night`'s readback values sit under `transfer` unchanged.
  - **Next (not in this phase):** `stats.readback` is the canyon's largest cost on a discrete GPU,
    7–12 ms a frame, in window frames as much as in perf runs. Tallying the cull codes on the GPU
    and reading back counts (not every code) removes it; per-meshlet records stay behind
    `set_cull_readback`.
  - **Test log:** the offscreen renderer tests, the API tests, the budget, verdict and report
    tests and the runner test failed first (missing methods and fields; the runner's on the
    `readback` pass); the CLI test on the missing transfer line; the `stats.readback` tests on
    the pass list. Changed deliberately: the exact pass lists in `render_stats_reports_each_pass_in_perf_mode`
    and `perf_mode_times_every_frame_pass` gain `stats.readback`; my own "no readback" check
    became an exact match (`stats.readback` contains the word); the `m1_gate_budget` snapshot
    gains `transfer: {}`.

### Phase 8.14: Culling statistics tallied on the GPU
- **Status:** in progress (author, 2026-11-28: "go to number 3", after 8.13).
- **Objective:** `render.stats`' culling counts stop costing a copy of every cull code to the CPU
  each frame. On the RTX 3090 that copy (`stats.readback`, 8.13) is 7–12 ms of the canyon's frame,
  more than all its rendering, in window frames as much as in perf runs; on the Mac's unified
  memory it's nearly free, which is why it never showed.
- **Work:**
  - **A tally kernel** (`cull_tally.slang`): one thread per span of the frame's cull layout (an
    instance's meshlets in one view) counts its codes as `cull_stats::tally` does and adds them to
    a dozen counters with integer atomics (order-free, so deterministic). The span table is
    uploaded with the frame (4 words a span, against one word a meshlet before).
  - **A drawn-code count** for the VSM's cull codes (`shadow_meshlets`): one thread per code.
  - **Only the counters cross to the CPU**; the code buffers are copied only when
    `set_cull_readback` keeps the per-meshlet records (tests and agents).
  - `cull_stats::tally` stays as the CPU reference the kernel is tested against.
- **Tests first:**
  - `gpu_tally_matches_the_cpu_tally` (random layouts and codes, every view and unknown codes)
  - `gpu_drawn_count_matches_the_cpu_count`
  - `the_stats_copy_no_longer_scales_with_the_codes`: with records off, a frame's copies to the CPU
    are a fixed few words, whatever the meshlet count
  - the existing culling and VSM stats tests unchanged (`render.stats` reports the same numbers)
- **Done when:** the canyon's `stats.readback` on the RTX 3090 falls from 7–12 ms to well under
  0.1 ms, and every culling and VSM statistics test passes on both drivers.
- **As built** (`m8/8.14-gpu-cull-tally`, 2026-11-28):
  - `cull_tally.slang` (`cull_tally`, `count_drawn`) in `CullPipelines`; `cull_stats` gains the span
    table, the command builders, `from_words`, `counters` and `TallyJob`; the CPU `tally` is now the
    tests' reference only. Each frame uploads the span table and zeroes the counters with its
    uploads, dispatches the tally (and the VSM's drawn count) inside `stats.readback`, and copies
    back 11 words (and 1); the code buffers are copied only with `set_cull_readback` on.
  - **Results** (RTX 3090, clocks unlocked, release, one run, medians in ms):

    | Scene | Frame, 8.13 → now | `stats.readback`, 8.13 → now |
    |---|---|---|
    | `m4-canyon-ground` | 15.81 → **6.32** | 10.49 → 0.29 |
    | `m4-canyon-overhead` | 15.99 → **4.69** | 12.10 → 0.29 |
    | `m4-canyon-ground-taau` | 11.58 → **5.01** | 7.12 → 0.24 |
    | `m4-canyon-overhead-taau` | 10.82 → **3.99** | 7.12 → 0.24 |
    | `m1-gate` / `lamplight-night` | 0.43 / 0.42 → 0.40 / 0.42 | ~0.01 (unchanged) |

  - **Done criteria:** the statistics tests pass on both drivers (`concordia-render` 478/478 on
    the RTX 3090; the culling, meshlet, VSM and statistics tests 125/125 on lavapipe), so
    `render.stats` reports the same numbers. **`stats.readback` under 0.1 ms: not met**, 0.24–0.29
    ms, 30–40× less than before. What remains is the tally (one thread per span, so a large mesh's
    span is walked serially) and the other statistics copies; a thread per code with a span
    lookup would cut the first. Recorded, not tuned.
  - **Test log:** `gpu_tally_matches_the_cpu_tally` (40 random layouts, every view, unknown codes)
    and `gpu_drawn_count_matches_the_cpu_count` (20 cases) failed first only on the missing API
    (a compile failure, not a wrong count), then passed on both drivers. The planned
    `the_stats_copy_no_longer_scales_with_the_codes` would have needed a byte-counting hook; the
    measured `stats.readback` above shows the same thing, so it wasn't added.

### Phase 8.15: Fractured pieces keep the source mesh's UVs and normals
- **Status:** planned (author, 2026-11-28), a follow-up to 8.1 and 8.5; part of the UV work that
  M5 5.0 (materials) and M15 (automatic UVs) also take.
- **Objective:** a broken wall looks like the wall it was. Today `concordia-fracture`'s baker gives
  **surface faces zero UVs and flat normals** (`bake.rs`); only interior (cut) faces get UVs, from
  `metres_per_tile`. Textured sources lose their texturing on every piece, and smooth sources turn
  faceted; `docs/guides/destruction.md` lists the seams as a known gap.
- **Work:**
  - **Carry the source's vertex attributes through the cut:** `uv0`, `uv1` (when present), normals
    and tangents ride the cutter as per-vertex properties. Manifold (vendored v3.5.5) interpolates
    properties at the vertices a cut creates; `manifold-sys`' checked wrapper passes them in and out
    (`MeshGL`'s `numProp` and property arrays).
  - **Surface faces** keep the source's interpolated attributes; **interior faces** keep their
    generated UVs and the cut plane's normal, so the two meet with a hard edge where they should.
  - **Normals stay smooth** across a surface face's triangles where the source was smooth; tangents
    are re-derived where the source had none (`generate_tangents`).
  - `FRACTURE_VERSION` (or the DDC key's equivalent) bumps, so cached pieces rebuild.
- **Tests first:**
  - `surface_faces_keep_the_source_uvs` (a textured box: every surface vertex's UV matches the
    source's at that position, within float tolerance)
  - `cut_vertices_interpolate_the_source_attributes` (a vertex the cut creates on a surface edge lies
    between its edge's UVs and normals)
  - `interior_faces_keep_their_generated_uvs`
  - `smooth_sources_stay_smooth` (a sphere's pieces keep per-vertex normals)
  - `the_second_uv_set_survives_the_cut` (a source with `uv1`)
  - the broken-wall golden re-blessed once, after review, since its surfaces now show the texture
- **References:** the Manifold library's documentation on `MeshGL` properties (Apache-2.0, already
  vendored).

### Phase 8.16: The garment maps the solver doesn't read yet (backstop, stiffness, damping)
- **Status:** **built** (`m8/8.16-cloth-maps`, 2026-11-29). Planned the same day at the author's
  request, after 8.11f's mutation sweep; **Q1–Q4 approved by the author as recommended**.
- **Objective:** every painted garment map changes the simulation. 8.7 stores, validates and paints
  six maps (`Maps` in `maps.rs`; the brush and legends in `paint.rs`), but `play.rs` resolves only
  `max_distance` and `mass`:
  - **backstop distance and radius:** unused; deferred in 8.9 and named in
    `docs/guides/garments.md`'s Limits;
  - **stiffness:** unused, and its deferral was never recorded;
  - **damping:** unused, and its deferral was never recorded. The solver applies one global
    `SolverSettings::damping` (per second, 0 or more, default 0.1), while the map says "0 to 1" and
    defaults to 0.02. The two disagree on meaning as well as use.
  M8's goal names max distance, backstop and stiffness as painted controls, so this closes a gap in
  the goal rather than adding a feature.
- **Questions for the author** (each with my recommendation):
  - **Q1, what stiffness means.** XPBD stiffness lives in compliance α (ADR-0182).
    - **Recommended:** a per-link factor s, taken as the lower of its two vertices' values, so one
      loose vertex loosens its links. The range narrows to 0..=1, which the paint legend already
      uses. The link's compliance becomes α + α_loose · (1 − s) / s, with one new setting
      `SolverSettings::loose_compliance` (m/N; default to be measured on the cape). With s = 1 it
      is exactly today's solver; at s = 0 the link is skipped. It stays substep-independent, and
      it also works for inextensible stretch (α = 0), where a plain α / s would do nothing.
    - **Alternative:** scale each correction by s, as plain PBD's k does. It's simpler, but it
      depends on the substep count, which ADR-0182 chose XPBD to avoid.
  - **Q2, what damping means.**
    - **Recommended:** the map is each vertex's damping rate per second, so `keep` is
      (1 − d_v · h), and the range becomes "0 or more" to match the setting. `SolverSettings::damping`
      stays only for plain sheets (`ClothSolver::sheet`), where there are no maps. The default
      garment map becomes `Uniform(0.1)`, so worn garments keep today's look and the cape golden
      doesn't change.
    - **Alternative:** the map multiplies the global rate. With today's default of 0.02, every
      garment would become almost undamped unless the default changed too.
  - **Q3, the backstop's shape.**
    - **Recommended:** one sphere per vertex. Its centre is
      `c = skinned − n · (backstop_distance + backstop_radius)`, where n is the vertex's skinned
      normal, and the vertex is pushed out to `c + r · (p − c) / |p − c|` whenever it is inside.
      A radius of 0 means no backstop, which is today's default. Each substep needs skinned
      normals: on the CPU from `concordia_anim::skin_vertices`, which already moves normals;
      `play.rs`'s `skin` returns only positions today. On the GPU, normals go up beside the
      positions.
    - **Alternative:** a plane through `skinned − n · d`. It's cheaper, but it isn't how the maps
      are documented (8.7: "the backstop sphere").
  - **Q4, where it lands.**
    - **Recommended:** as M8's last phase, before 8.11f's write-up closes the milestone.
    - **Alternative:** move it to M12 (rigging), next to the other character work.
- **Work** (assuming Q1–Q3 as recommended):
  - **Solver (CPU, `solver.rs`):**
    - `ClothSolver::garment` takes the three maps;
    - per-link stiffness factors are built once, beside the colouring;
    - `predict` damps per vertex;
    - `solve` projects the backstop after the tethers and before max distance, so max distance stays
      the final word.
  - **GPU (`gpu.rs`, `cloth.slang`):**
    - per-link compliances go into the link buffer (one float each, in place of the push constant's
      single compliance);
    - per-vertex damping goes beside `limits`;
    - the backstop rows `[distance, radius]` and the skinned normals are uploaded each step;
    - `finish` gains the backstop before its max-distance case;
    - deterministic mode is unchanged (ADR-0183: no atomics, the same colour order).
  - **Play (`play.rs`):** resolves all six maps, and skins normals as well as positions.
  - **Settings:** add `loose_compliance` and validate it (finite, 0 or more). The damping map's range
    changes in `Maps::check` and the paint legend; the default maps change as in Q2.
  - **Debug:** a `cloth_backstop` layer that draws each vertex's sphere, as `cloth_max_distance`
    draws its circle.
  - **Docs:** `docs/guides/garments.md` describes what each map does and drops "Backstop maps aren't
    used by the solver yet"; ADR-0182 gains a note on the per-link compliance.
- **Tests first:**
  - `backstop_keeps_vertices_outside_their_sphere` (a sheet pushed against its skin stays at least
    the radius from each centre)
  - `a_zero_backstop_radius_changes_nothing` (bitwise equal to today's solver)
  - `backstop_follows_the_skinned_normal` (a rotated skin moves the spheres with it)
  - `lower_stiffness_stretches_more_under_gravity` (a sheet with s = 0.25 sags more than s = 1, and
    the sag is monotonic in s)
  - `stiffness_one_is_exactly_todays_solver` (bitwise, over every existing solver fixture)
  - `zero_stiffness_links_are_skipped`
  - `per_vertex_damping_slows_only_its_vertices` (two halves of one sheet with different rates)
  - `a_uniform_damping_map_matches_the_old_global_rate` (bitwise)
  - **GPU parity:** `gpu_matches_cpu_with_painted_backstop_stiffness_and_damping`, and the existing
    parity and determinism tests unchanged
  - **Maps:** `maps_check_rejects_a_damping_rate_below_zero`, and the new setting's validation
  - **Integration (`concordia-tests`):** a painted cape's backstop keeps it off the mannequin's back
    while walking, measured against the body proxies; the cape golden stays unchanged under the Q2
    default
  - **Editor e2e:** painting stiffness changes the played drape (Mac; see 8.11f's note on Linux e2e)
- **As built** (2026-11-29, on the RTX 3090, Vulkan, strict validation):
  - **Q1, stiffness:** `Link.looseness` holds k = (1 − s) / s for the lower of a link's two s
    values (−1 at s = 0, when the link is skipped). Its compliance over h² is the solver's plus
    `loose_compliance` / h² × k, which is Q1's formula rearranged so that at s = 1 it is the old
    arithmetic bit for bit, on the GPU as well (k rides in the link row's spare word).
    `loose_compliance` defaults to 1e-3 m/N and is not yet tuned on the cape.
  - **Q2, damping:** `Cloth::keep` is 1 − rate × h per vertex, at least 0. The GPU gets those
    factors uploaded each step rather than computing them itself, so a uniform map is bitwise the
    old global rate on both backends. The default map is `Uniform(0.1)`.
    - The quarry's cape and skirt ran at their solver setting of 2.0 per second, while their maps
      said 0.02 (unused). Their maps are now `Uniform(2.0)`, and the caped test fixture sets its
      damping with `cloth.set_map`.
    - Every golden is unchanged: the cape at rest, the walking caped mannequin, the quarry.
  - **Q3, backstop:** as planned. The normals are the end-of-step skin's, area-weighted
    (`Cloth::skin_normals`), computed once a step and only when some radius is above 0; the GPU
    gets them as a per-step input. The limit row's two spare words hold distance and radius.
  - **Maps:** `Maps::resolve -> VertexMaps` (new), and `Cloth::from_sim(sim, &VertexMaps, ..)`
    replaces the max-distance and mass slices. The range rules live once, in `VertexMaps::check`,
    which `Maps::check` and `from_sim` both use. `Maps::default` replaces `methods.rs`'s
    `default_maps`. The damping legend is 0–4 per second.
  - **Debug:** `cloth_backstop` draws two circles of each free vertex's sphere.
  - **Docs:** the garments guide, the Studio skill (and its M3 fixture copy), the cloth
    `AGENTS.md`, and ADR-0182 point 6.
  - **Test log:**
    - `tests/painted.rs` (10 tests) failed first to compile (no `VertexMaps`, `Maps::resolve` or
      `loose_compliance`).
    - `zero_stiffness_links_are_skipped` then failed on its own expectation: it asked for bitwise
      equal velocities across vertices, which differ by rounding (velocities come from each
      vertex's move: about 1e-3 m/s over 240 substeps). It now allows 1e-2 m/s, against the m/s a
      working link would hold back. It fails when zero-stiffness links aren't skipped.
    - Before the change, a temporary digest test hashed 120 ticks of the sheet and the walking
      cape on the CPU and the GPU; all four hashes are unchanged after it.
    - The GPU parity test `gpu_matches_cpu_with_painted_backstop_stiffness_and_damping` was written
      after the kernels (worst 1.2 mm, 49 % of its bound). It fails with the shader's backstop off,
      its looseness ignored, or its per-vertex damping replaced by one factor.
    - `cloth_a_painted_backstop_holds_the_cape_off_the_back`, measured on the mannequin: unbacked
      the cape falls 0.111 m onto the back (0.010 m off it, the thickness); with 5 cm spheres it
      holds its pose (falls 0.0001 m), 0.026 m off the body. So the skin's normals face away from
      the body. The test fails with the solver's backstop off.
    - `cloth_paint_backstop_layer_draws_each_sphere_behind_the_skin` failed first (no layer). Its
      unpainted case then expected empty geometry where the layer returns none; it accepts both.
    - The cloth crate, Studio, and the cloth, quarry, M8 garment and M3 Studio integration tests
      pass. In a full parallel run the three `m3s_studio_sync` tests timed out waiting on the
      build lock (they build the fixture's module); alone they take 1–2 s.
    - **Checks:** fmt; clippy `-D warnings` on concordia-cloth and concordia-tests;
      `just editor-schemas` changed nothing (garments aren't in the schema project).
  - **Deferred:**
    - tuning `loose_compliance` on the cape (it ships at 1e-3);
    - the editor e2e test for painting stiffness (Mac; Linux e2e times out on cold shaders, 8.11f).
- **References:** Macklin, Müller and Chentanez, "XPBD: Position-Based Simulation of Compliant
  Constrained Dynamics" (2016), for per-constraint compliance; NVIDIA NvCloth (BSD-3), for the idea
  of motion and separation constraints against a skinned pose. Unreal's Chaos cloth is
  source-available only and must not be read (`docs/clean-room.md`); its public documentation says
  which maps users expect, which 8.7 already followed.

## Milestone gate (the executable acceptance test: exact command and what it asserts)
`just gate M8` runs `tests/gates/m8_*.rs`, which asserts:
1. **Destruction:** a projectile hits the gate wall, and the wall breaks.
   - The destruction world hash is identical at 1, 2 and 8 threads, and on rerun.
   - Anchored pieces don't move.
   - Momentum is conserved within ε at the first split.
   - Debris settles within the budget within N seconds.
   - A golden image of the aftermath passes.
2. **Fields:** a strain field crumbles only the region it covers.
3. **Caches:** a recorded collapse plays back within quantization error.
4. **Garments:** the walking character's cape and skirt simulate on the GPU at 60 fps or better, with the solver under a budget set in 8.11 (target ≤ 1.5 ms per character on the M3 Pro).
   - No vertex exceeds its max distance.
   - No vertex penetrates a body proxy beyond the garment's thickness.
   - The GPU result matches the CPU reference within tolerance over 300 frames.
   - A golden image passes.
5. **The agent demo (moved to M7's Phase 7.0c on 2026-11-28; M8's gate is items 1–4):** Claude Code on the user's subscription, through MCP, fractures a mesh with `fracture.generate`, places it, breaks it with a strain field, steps the simulation, and describes what `capture_screenshot` shows.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Mesh booleans are numerically fragile (slivers, non-manifold pieces) | Spike `manifold` first; exact predicates; validity tests on every piece; proptests |
| Splitting Jolt compounds mid-step costs frame time, or breaks determinism | Break between steps only; a per-tick budget; sorted order; a thread-count hash test |
| GPU floating-point nondeterminism | A deterministic mode with no float atomics; gameplay-relevant destruction stays on the CPU (Jolt); cloth is cosmetic by default |
| Cloth instability (stiff materials, fast motion) | Small steps, tethers, velocity clamps, teleport reset; the VBD spike as a fallback |
| Self-collision cost | Spatial hash; self-collision per garment opt-in; LOD |
| Clean-room exposure from Chaos's docs | Docs for feature names and behaviour only; papers for algorithms; references recorded in each crate's `AGENTS.md` |
| Depends on M2 skinning for garments | Garment phases come after M2; destruction proceeds first |

## Open questions
1. **Schedule:** should destruction (8.1–8.6) start right after M1, ahead of M2, or does all of M8 follow M2?
2. **Gameplay authority for destruction:** CPU on Jolt only (proposed), with GPU-only cosmetic debris as a later option?
3. **Cache storage:** DDC (rebuildable) or a committed binary file next to `.breakable.ron`, which is authored data? This needs an ADR, because text formats are the source of truth.
4. **Solver default:** XPBD or VBD, decided by the 8.8 spike.
5. **Should garments also get a CPU path** for platforms without compute (the reference solver at reduced quality)?

## ADRs to write
- **ADR-0180:** fracture geometry backend (`manifold` bindings vs our own cutter).
- **ADR-0181:** where destruction caches live.
- **ADR-0182:** cloth solver choice (XPBD small steps vs VBD).
- **ADR-0183:** determinism contract for GPU cloth (cosmetic by default).

## References (clean room)
- **Cloth solving:**
  - Macklin, Müller, Chentanez, *XPBD: Position-Based Simulation of Compliant Constrained Dynamics* (MIG 2016).
  - Macklin et al., *Small Steps in Physics Simulation* (SCA 2019).
  - Kim, Chentanez, Müller, *Long Range Attachments: A Method to Simulate Inextensible Clothing in Computer Games* (SCA 2012).
  - Bergou et al., *A Quadratic Bending Model for Inextensible Surfaces* (SGP 2006).
  - Chen, Liu, Yang, Yuksel, *Vertex Block Descent* (SIGGRAPH 2024), and *Augmented VBD* (SIGGRAPH 2025, CC BY 4.0 paper).
- **Fracture:** Müller, Chentanez, Kim, *Real Time Dynamic Fracture with Volumetric Approximate Convex Decompositions* (SIGGRAPH 2013).
- **Libraries:**
  - Jolt Physics (MIT): rigid bodies, soft bodies as a test oracle, release notes for v5.0 and v5.6;
  - `manifold` (Apache-2.0);
  - CoACD (MIT);
  - V-HACD (BSD-3).
- **Feature expectations only (no code):** Epic's public Chaos Destruction, Chaos Fields and Chaos Cloth user documentation.

## Effort estimate
| Phases | Weeks |
|---|---|
| 8.1–8.2 fracture and graph | 4–5 |
| 8.3–8.4 runtime breaking and fields | 3–4 |
| 8.5–8.6 debris, rendering, caches | 2–3 |
| 8.7–8.8 garment asset and solver (incl. VBD spike) | 4–6 |
| 8.9 collision | 2–3 |
| 8.10–8.11 tooling and gate | 2–3 |
| **Total** | **~20 (16–26)** |
