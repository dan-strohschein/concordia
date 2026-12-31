# M24b: Worlds (terrain, world partition)
Status: Planned (author decision, 2026-12-30; ADR-0560 Proposed) · Depends on: M1 (Jolt), M2 (navigation), M4 (meshlets, virtual shadow maps, path tracer), M9 (Photon), M15 (automatic UVs), M19 (the cook and the pack), M21 (`HeightField` colliders, level streaming), M22 (what a server owns); M24a only for ragdolls that press the snow · Detail level: **24b.1 and 24b.2 refined 2026-12-30; 24b.0 and 24b.3 outline** · Estimated effort: ~16–21 weeks of work (rough until 24b.0)

> Added on 2026-12-30 by the author's decision, and split into three parts the same day, each with its own plan and gate: [M24a characters](M24a-characters.md), **M24b worlds** (this file) and [M24c splats](M24c-splats.md). ADR block 0560–0579.

## Goal & context
Ground that an AI can shape in words, and worlds larger than memory with no loading screens. The engine is for any kind of 3D game, so how a world loads and what shows far away are settings.

| Feature | What exists today | What is missing |
|---|---|---|
| Terrain | `HeightField` colliders; imported landscapes become fixed chunks with up to four paint layers | A terrain asset an AI can edit as text, levels of detail, holes, dents and footprints |
| World partition | Scripts stream whole scenes in and out (ADR-0450), loaded in one step | Cells, automatic loading by distance, background loading, budgets, a far view |

## Scope / Non-goals
**In scope:** the features above, their Engine API methods and MCP tools, importer mappings where a source engine has the same thing, packaging, and a sample.

**Not in scope**
- Foliage and water (backlog §12).
- Terrain brushes in the editor (backlog §12), voxel ground, and ground that changes shape during play.
- Data layers, and worlds past 16 km with 64-bit positions (backlog §1).
- Any API-keyed service (rule zero).

## Crates & directories
**New** (names confirmed at 24b.0)
- `crates/concordia-terrain`: the terrain asset, tiles, levels of detail and edits.
- `crates/concordia-partition`: cells, streaming sources, budgets, what is left behind and the far view.

**Touched**
- `concordia-render`, `concordia-pathtrace`, `concordia-photon`: terrain, and pictures loaded within a budget.
- `jolt-sys`, `concordia-physics`: height fields, and bodies added in batches.
- `recast-sys`, `concordia-nav`: navmesh tiles that load with cells.
- `concordia-scene`, `concordia-api`, `concordia-mcp`, `concordia-package`: cells, tools and the cook.
- `concordia-interchange` and the Godot and Unreal importers: terrain and partitioned worlds.

**Elsewhere:** `tests/gates/m24b.rs`, `examples/m24-valley/` (the sample).

## How M24b is built and tested
The author's loop (2026-12-11, and 2026-12-30 for the parts): build each stream, add its new tests, run them, fix what fails, and re-run only the failed ones. **This part has no full test run.** All of M24 gets one, at the very end ([M24c](M24c-splats.md)'s 24c.3).

**Streams.** Terrain, and world partition. 24b.2a, 24b.2b and 24b.2e can run beside terrain; 24b.2c joins the two.

## Phases
### Phase 24b.0: Refinement and ADRs
- **Deliverables:** the steps re-checked against the code as it is by then, the open questions answered, the ADRs confirmed, and a budget for each feature on both reference machines.
- **Done criteria:** the author approves the refined plan.

### Phase 24b.1: Terrain
Detail level: **Refined 2026-12-30** · ADR-0565 · Estimate: 6–8 weeks

**Objective.** Real ground, up to 4 km across, that an AI can shape in words, that looks right from far and near, and that shows footprints and dents during play.

#### The author's decisions (2026-12-30)
| # | Decision |
|---|---|
| T1 | One terrain is **up to 4 km** across. 24b.2 places several side by side. |
| T2 | **A sheet with holes.** Caves are models placed in an opening. No voxels. |
| T3 | **The ground's shape is fixed during play. Dents, footprints and trails are looks only.** |
| T4 | Ground is made by **AI tools, generation and import**. Editor brushes go to the backlog. |

#### What the code does today
- `ColliderShape::HeightField` (up to 4,096 samples a side) becomes a triangle mesh in Jolt, although Jolt has its own `HeightFieldShape` with holes and up to 16 bits a sample.
- Imported landscapes turn into 32-quad chunk models, a triangle collider and a material of at most four layers.
- `EditOp::Document` edits text files with undo. Materials with world position offset already specialise the vertex stage in every pass, so terrain can use the same route.
- `concordia-gen` has seeded noise that avoids platform maths, so its results are the same on macOS and Linux.
- No raycast says what kind of surface it hit.

#### Decisions
| # | Decision | Why |
|---|---|---|
| D1 | **The source is a text list of steps**, `.terrain.ron`. Heights, weights and holes are built from it into the DDC. | It fits "text is the source of truth". An AI can read it, change one line and see a small diff. Moving a road doesn't undo the hill under it. |
| D2 | **Imported heights stay as image files**, used by an `Image` step. | They are source art, as textures are. |
| D3 | **Heights live in texture pages; tiles share one grid mesh.** 24b.2 loads and drops the pages. The vertex stage reads the height and blends between levels (CDLOD, Strugar 2009). | A 4 km terrain at 0.5 m has 67 million points. As ordinary meshes that would take gigabytes. |
| D4 | **Collision uses Jolt's height field, one per tile.** | Smaller and faster than triangles, with holes built in. |
| D5 | **Light bounces and the path tracer use a coarser mesh of each tile**, made from the same heights. | Photon and the path tracer need triangles. |
| D6 | **Snow and mud are drawn above the collider** by their layer's depth, and dents press down to it. | Feet stand on the collider, so they look sunk into the snow and never float over a dent. |

#### The file
```ron
// highlands.terrain.ron
(
    version: 1,
    size: (2048.0, 2048.0),     // metres, up to 4096
    spacing: 0.5,               // metres between points: 0.5, 1 or 2
    height: (-50.0, 450.0),     // stored as 16 bits over this range
    layers: [
        (name: "grass", material: "asset:<id>"),
        (name: "rock",  material: "asset:<id>", triplanar: true),
        (name: "snow",  material: "asset:<id>", soft_depth: 0.25, recover_seconds: 120.0),
    ],
    steps: [
        (id: "land", do: Mountains(seed: 7, scale: 900.0, height: 320.0)),
        (id: "rain", do: Erode(seed: 7, amount: 0.6)),
        (id: "camp", do: Flatten(at: (310.0, 140.0), radius: 35.0, edge: 15.0, height: None)),
        (id: "road", do: Road(points: [(300.0, 150.0), (420.0, 260.0)], width: 4.0, edge: 3.0)),
        (id: "rocky", do: Paint(layer: "rock", where: Slope(from_deg: 35.0, to_deg: 45.0))),
        (id: "mine", do: Hole(at: (512.0, 88.0), radius: 3.0)),
    ],
)
```
**Steps:** `Mountains`, `Hills`, `Noise`, `Erode`, `Terrace`, `Raise`, `Flatten`, `Smooth`, `Road`, `River` (a channel, no water), `Image`, `Paint`, `PaintImage`, `Hole`. Any step can be limited by a mask: slope, height, a circle, a box, a line or an earlier step.

- **Components:** `Terrain { asset }`, `TerrainMarker { radius, depth, strength }` (presents dents under an entity), and the signal `TerrainDent { at, radius, depth }`.
- **Tools:** `terrain.create`, `terrain.edit` (add, change, move or remove steps; one undo step), `terrain.at { points }` (height, slope, layers), `terrain.preview` (a shaded overhead picture with contour lines and coordinates), `terrain.import`, `terrain.check`.
- **Scripts:** `ctx.terrain_at(x, z)` → height, normal and strongest layer, for footstep sounds and spawning.

#### Steps
**24b.1a: The asset and the builder (6–8 days)**
1. `crates/concordia-terrain`: the format, canonical text, checks, and limits (at most 8,193 points a side, 16 layers, 1,000 steps).
2. The builder evaluates steps in order over 128-quad tiles. Each step reports the area it touches, so a change rebuilds only the tiles from that step on. Noise is shared with `concordia-gen`.
3. **`Erode` touches everything**, so its result is cached by the hash of the steps before it. Steps after it stay quick to change.
4. Only `+ − × ÷`, `sqrt` and `floor` are used, so every platform builds the same bytes.
5. **Tests:** `the_same_file_builds_the_same_bytes_at_any_thread_count`, `an_edit_rebuilds_only_its_tiles`, `moving_a_road_restores_the_hill_under_it`, `neighbouring_tiles_share_their_edge_exactly`, `bad_steps_name_their_id`.

**24b.1b: Drawing it (8–10 days)**
1. Tiles are chosen from a quadtree by distance and size on screen, and culled by the frustum. One index buffer is shared, with blending near each level's edge so there are no cracks or pops.
2. The vertex stage is a variant of every pass that uses vertices: forward, prepass, shadows, motion vectors and card capture. Holes discard their quads.
3. **Layers:** each point stores its four strongest layers of the sixteen. Pixels blend by weight and by the layer materials' height, so stones poke through sand. `triplanar` stops stretching on cliffs, and a second scale hides tiling far away.
4. Decals, fog, view modes and picking work on it.
5. **Tests:** a golden per feature; `no_cracks_at_any_level_boundary` (a bright backdrop must never show through); `drawn_ground_stays_within_5_cm_of_the_collider_near_the_camera`; `a_hole_shows_what_is_below`.

**24b.1c: Standing on it (4–5 days)**
1. The shim gains Jolt's height field. Tiles are padded to the sizes Jolt wants, and triangles split the same way as the drawn ones.
2. The navmesh reads terrain tiles as triangles, holes included, for each volume that touches them. Blocking and cost areas work as today.
3. Existing `ColliderShape::HeightField` uses the new shape where the grid allows, else the triangle mesh as now. If simulation hashes of existing scenes change, the goldens are updated on purpose, in their own commit.
4. **Tests:** `a_character_walks_over_a_tile_seam_without_a_bump`, `a_body_falls_through_a_hole`, `paths_go_around_a_hole`, `hashes_match_at_every_thread_count`.

**24b.1d: Light (3–4 days)**
1. Coarse tile meshes feed Photon's distance fields and cards, and the path tracer. Level by distance, rebuilt with their tile.
2. **Test:** the ground's shading agrees with the path tracer within the usual bounds.

**24b.1e: Dents and footprints (5–7 days)**
1. A texture centred on the camera (1,024² over 64 m, about 6 cm a texel) holds how pressed the ground is. It scrolls with the camera. It is presentation only: each client makes its own, and nothing is sent or hashed.
2. `TerrainMarker` on feet, wheels or bodies presses it while touching. `TerrainDent` presses it once, for spells. Ragdolls from 24a.4 press it too.
3. The vertex stage lowers the soft layer, and the pixel stage takes normals from the dents. Near tiles get up to two finer levels where dents are, about 12 cm between vertices.
4. Depth depends on the layer: snow is deep, mud shallow, rock none. Dents fill back in over `recover_seconds`.
5. **Limit:** dents more than 32 m from the camera are forgotten.
6. **Tests:** `dents_leave_the_world_hash_alone`, `feet_on_snow_never_float`, `a_trail_fades`, `rock_takes_no_dent`, a golden of footprints.

**24b.1f: Tools, import and the sample (6–8 days)**
1. The six tools, the script call, and scopes for the level-building roles. `terrain.preview` is how an AI checks its work.
2. **Unreal** landscapes import as an `Image` step with `PaintImage` steps, holes included. The old chunk path is removed.
3. **Height images** import from 16-bit PNG and raw files. That needs a 16-bit reader; textures stay 8-bit.
4. **Godot** has no terrain of its own. The two common add-ons, Terrain3D and HTerrain, are mapped from their documented files. Check their formats and licences first; one that can't be read is reported by name.
5. The editor lists the steps in the inspector and shows the chosen step's area in the viewport. No brushes.
6. A sample valley with a road, a river bed, a mine entrance and snow above a height. Guide: `docs/guides/terrain.md`.
7. **Tests:** `an_agent_makes_a_valley_over_mcp`, `an_unreal_landscape_imports_with_all_its_layers`, `undo_restores_the_ground_exactly`.

**Targets, first measured at the end of 24b.1b:** 4 km at 0.5 m draws in under 1.5 ms on the M3 Pro at 1440p; under 400 MB of GPU memory; a `Flatten` shows within half a second.

**Done when** an agent makes a valley over MCP, a character crosses it leaving footprints, and the author approves the pictures.

**Risks**
| Risk | Mitigation |
|---|---|
| Sixteen layers cost too much per pixel | Blend four; drop to two far away |
| Erosion on 67 million points is slow | Erode at a coarser grid, then add detail; cache |
| Long step lists get slow | Cache checkpoints every few steps; `terrain.check` warns |
| Many new shader variants | One terrain vertex part, reusing the world-position-offset route |
| Memory at the largest size | 16-bit heights; weights at half the resolution if needed |

**Order.** 24b.1a, then 24b.1b and 24b.1c side by side, then 24b.1d and 24b.1e. The tools in 24b.1f start after 24b.1a, since `terrain.preview` helps every later step.

### Phase 24b.2: World partition
Detail level: **Refined 2026-12-30** · ADR-0566 · Estimate: 9–12 weeks

**Objective.** Worlds larger than memory, up to 16 km across, with no loading screens. Each game sets how it behaves.

#### The author's decisions (2026-12-30)
| # | Decision |
|---|---|
| W1 | Worlds up to **16 km** across, with today's number format. Larger worlds stay in the backlog. |
| W2 | **The engine is for any kind of 3D game**, so the far view is a setting. Both ways are built: chosen landmarks, and automatic stand-ins for everything. |
| W3 | **An area left behind can reset or be remembered**, as the game chooses. The default is reset. |
| W4 | **An automatic grid, plus rooms marked by hand** that load whole. |

#### What the code does today
- `stream_in` and `stream_out` (ADR-0450) load a whole scene in one go, between ticks, on the simulation thread. Modules that set up at play start (spawners, authored subsystems) miss what streams in, and end-play processors don't run for what leaves.
- `AssetDb` loads need `&mut` access and happen when first drawn. Nothing evicts GPU data by budget.
- `sync_bodies` walks every entity each tick. Adding bodies has no batch path.
- The navmesh is made of tiles, but the Recast shim can only add them.
- The server knows which entities each player can see. A scene entity whose level isn't loaded on a client "arrives bare".
- `concordia-cluster` and meshoptimizer simplify meshes, and M15 can unwrap a merged one.

#### Decisions
| # | Decision | Why |
|---|---|---|
| D1 | **What is loaded is simulation state, decided by tick.** A cell is asked for at one tick and joins a fixed number of ticks later. If the disk is late, the game waits and logs it. | Replays, servers and thread counts must agree, whatever the disk speed. |
| D2 | **Budgets that change the simulation are counts, not milliseconds** (entities joined per tick). Drawing budgets can be in time and bytes. | Same reason. |
| D3 | **The source is one text file per cell**, plus one for what is always loaded. | Small diffs, and two people or agents can work in different places. |
| D4 | **A root entity takes its children along.** Big things go in a coarser grid. | A house never loses its door. A castle isn't cut in four. |
| D5 | **This extends ADR-0450's streaming.** Both use one way in and one way out. | No second path. |
| D6 | **Pictures may lag, never the simulation.** A mesh not yet uploaded shows its stand-in, or nothing. | A hitch is worse than a late texture. |

#### The file and the settings
```ron
// highlands.world.ron        next to highlands.cells/always.scene.ron, 3_-2.scene.ron, …
(
    version: 1,
    cell_size: 128.0,          // metres
    coarse_levels: 2,          // 512 m and 2,048 m, for big things
    load_distance: 256.0,
    unload_distance: 320.0,    // farther than loading, so an edge never flickers
    join_after_ticks: 60,
    joins_per_tick: 256,
    left_behind: Reset,        // or Remember
    far_view: Full,            // Land | Landmarks | StandIns | Full
)
```
- **Components:** `StreamingSource { distance_scale, look_ahead_seconds }` (players and cameras have it by default); `AlwaysLoaded`; `LoadRegion { name, shape, load: Near(f32) | Manual }` with `InRegion(name)`; `LeftBehind(Reset | Remember)`, which overrides the world's setting for an entity or a region; `Landmark { mesh, shown_from }`; `NoStandIn`.
- **Signals:** `CellLoaded`, `CellUnloading`, `RegionLoaded`.
- **Scripts:** `ctx.is_loaded(at)`, `ctx.load_region(name)`, `ctx.hold_loaded(at, radius)` (before a teleport or a cutscene).
- **Tools:** `partition.create { scene }`, `partition.open { area }`, `partition.status`, `partition.check`, `partition.assign`, `partition.build_far`, `partition.fly { path }`.

#### Steps
**24b.2a: Files and editing (6–8 days)**
1. `crates/concordia-partition`: the format, sorting entities into cells, canonical text. `partition.create` splits any scene and loses nothing.
2. The edit world opens an area, not everything. Saving writes only the cells touched, and moving something across a line moves its text. One undo step covers both files.
3. **References:** inside a cell, a region or to what is always loaded, always fine. Across cells, a script sees "not loaded" until the other side is there. `partition.check` lists each one.
4. The editor draws the grid, with loaded cells and regions in colour.
5. **Tests:** `splitting_and_joining_a_scene_loses_nothing`, `moving_an_entity_moves_its_text`, `an_untouched_cell_file_is_never_rewritten`, `a_cross_cell_reference_is_reported`.

**24b.2b: Loading in play (8–10 days)**
1. A system picks cells from the sources' positions and speeds, in hashed state. A background thread reads and parses. Entities join in id order, still things first, up to the count per tick.
2. Modules get `cell_joined` and `cell_leaving` hooks. Spawners, authored subsystems and end-play processors work for them. This closes ADR-0450's known gaps.
3. Physics bodies are added and removed in batches, and `sync_bodies` visits only what changed.
4. **Teleports:** `hold_loaded` first, or the game waits at arrival.
5. **Regions** load near their door, or by hand.
6. **Tests:** `a_replay_hashes_the_same_on_a_slow_disk`, `loading_order_is_the_same_at_any_thread_count`, `walking_an_edge_never_flickers`, `a_room_loads_whole`, `spawners_in_a_cell_start_when_it_joins`, `a_late_cell_makes_the_game_wait_and_says_so`.

**24b.2c: Pictures, ground and paths (7–9 days)**
1. Meshes, textures and materials load in the background from the DDC or the packs, nearest and largest on screen first. GPU data is dropped, least recently used first, past a byte budget.
2. **Terrain:** the far levels stay loaded, and near height pages, colliders and dents come with their cell. Terrains side by side share their edge exactly.
3. **Navigation:** the shim gains `remove_tile`. Tiles are baked per cell, with borders, and join up when both sides are loaded. A path to somewhere unloaded goes as far as it can and says so.
4. Photon, shadows and distance fields let go of what leaves.
5. The cook lays out packs so that a cell's data is read together.
6. **Tests:** `gpu_memory_stays_under_its_budget`, `terrain_edges_meet_across_cells`, `a_path_crosses_a_cell_line`, `no_tick_does_file_reading_on_the_simulation_thread`.

**24b.2d: What is left behind (4–6 days)**
1. **Reset (default):** a cell that leaves is forgotten. It comes back as authored.
2. **Remember:** what changed is kept as a small difference from the authored cell: moved, changed, destroyed and newly spawned entities. It is hashed, and it can be given to and taken from a save game (`ctx.partition_memory()`).
3. **Wanderers:** an entity belongs to the cell it stands in. One that walked away is not made twice when its home cell loads. When its new cell leaves, it resets to its home or is remembered there.
4. Components that hold engine state are left out of the difference by the same list that saves use.
5. **Tests:** `a_reset_camp_is_whole_again`, `a_remembered_sword_is_where_it_fell`, `a_wanderer_is_never_doubled`, `memory_survives_a_save_and_load`, `one_remembered_chest_in_a_reset_world`.

**24b.2e: The far view (12–15 days)**
1. **Landmarks:** always loaded, and drawn with a simple mesh of their own or one made by simplifying. They swap for the real thing when its cell is ready, with a short dithered fade.
2. **Stand-ins:** for each coarse cell, the still meshes are merged, simplified and unwrapped, and their materials baked into one small set of textures. Results are cached by content, so only changed cells are rebuilt. The cook builds what is missing.
3. Up to two levels of stand-ins, for middle and far distances. They cast shadows into the far cascade and appear in fog, but light doesn't bounce from them.
4. **Settings:** `far_view` for the world, `NoStandIn` for one thing, and the size below which small things are left out. `Land` builds nothing.
5. **Tests:** `every_far_view_setting_shows_what_it_says`, `a_change_rebuilds_one_stand_in`, `a_swap_has_no_gap_or_double`, and a picture test of stand-ins against the real meshes at their swap distance.

**24b.2f: Many players (4–5 days)**
1. The server loads what every player's sources need. A client loads what its own need, with a little more distance than the server uses to send.
2. An entity that arrives before its cell waits for it, and is never shown bare.
3. **Reset** happens once no player is near.
4. **Tests:** `two_players_far_apart_load_two_areas`, `an_entity_never_arrives_bare`, `a_cell_stays_while_one_player_remains`.

**24b.2g: Import, sample and docs (4–5 days)**
1. Unreal: worlds with World Partition import with their grid size and always-loaded actors. Data layers and Unreal's own far meshes are reported, not mapped.
2. A sample world of 8 km with a town, a dungeon under a field and a landmark, seen from above and from the ground. `partition.fly` measures the crossing.
3. Guide: `docs/guides/world-partition.md`, with settings suggested for a top-down game, a first-person game and a driving game.

**Targets, first measured in 24b.2b:** no tick or frame over budget because of loading at 30 m/s on the M3 Pro; at most 1 ms a tick for joining; memory flat after ten minutes of flying.

**Done when** the sample is crossed on foot and at driving speed with no hitch, under both `Reset` and `Remember`, and the author approves the far view from the ground and from above.

**Risks**
| Risk | Mitigation |
|---|---|
| Hidden "everything is loaded" assumptions in modules | The two hooks, and a test that runs each sample scene partitioned |
| Waiting for a slow disk is itself a hitch | Look ahead by speed; longer `join_after_ticks` for fast games |
| Baked stand-ins look unlike the originals | Picture test at the swap distance; landmarks for what matters |
| Remembered differences grow without end | A size report and a limit, with the oldest reset first and logged |
| Accuracy at 8 km from the centre | A test walks, stacks boxes and animates there |

**Order.** 24b.2a → 24b.2b. Then 24b.2c, 24b.2d and 24b.2f side by side. 24b.2e can start after 24b.2a. Terrain paging in 24b.2c needs 24b.1b and 24b.1c.

### Phase 24b.3: Gate, docs and close-out
- **Deliverables:** the gate, the guides, Studio role scopes for the new tools (within ADR-0073's budgets), the README's comparison rows ticked. New tests only; no full regression.

## Milestone gate
`tests/gates/m24b.rs` (`just gate-tests M24b`, which runs only these tests), on `examples/m24-valley/`:
1. An agent makes a valley over MCP, and undo restores the ground exactly.
2. The player crosses the partitioned terrain on foot and at driving speed. Cells load and unload within budget, and footprints show in the snow.
3. Far landmarks and stand-ins swap without a gap, and every far-view setting shows what it says.
4. A reset area comes back as built, and a remembered one as it was left.
5. Two players far apart load two areas.
6. Golden stills at fixed points on Metal and Vulkan.
7. The replay gives the same hashes twice, also on a slowed disk, and the packaged build plays the same replay.

## Risks & mitigations
Each phase lists its own. For the whole part:
| Risk | Mitigation |
|---|---|
| Background loading breaks deterministic replay | Cells join the world on a recorded tick, never "when the disk is ready" |
| Large worlds lose position precision | 16 km at most (24b.2, W1), with a test 8 km from the centre |

## Open questions (for 24b.0)
1. **What M22 and M23 changed.** These steps were written before M22 and M23 finished. Check the network and actor parts of 24b.2 against them.

## ADRs (block 0560–0579, shared by M24)
- **0560:** the milestone and its parts. **0565:** terrain. **0566:** world partition. All written, Proposed.

## Effort estimate
| Phase | Estimate |
|---|---|
| 24b.0 Refinement | 1–2 days |
| 24b.1 Terrain | 6–8 weeks |
| 24b.2 World partition | 9–12 weeks |
| 24b.3 Gate and close-out | 2–3 days |

Nothing has been measured yet.

## As built
(Filled in as each step lands.)

## References (clean room)
- Losasso and Hoppe, "Geometry Clipmaps" (SIGGRAPH 2004); Strugar, "Continuous Distance-Dependent Level of Detail for Rendering Heightmaps" (2009).
- Epic's and Godot's public user documentation, for behaviour and vocabulary.
