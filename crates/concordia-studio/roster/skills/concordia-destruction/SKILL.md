---
name: concordia-destruction
description: "Makes things breakable: cuts a mesh into pieces with fracture_generate (five patterns, a structure of bonds), puts a Breakable on an entity, places fields, breaks it in play with destruction_crumble and destruction_apply_strain, records and plays collapses (destruction_record, destruction_play, destruction_rebuild, destruction_export), and checks the result with query_run and screenshots."
when_to_use: "Use when a task asks for something that breaks: a wall, a pillar, a crate, a set-piece collapse, or a recorded destruction that must play the same way every time."
user-invocable: false
---
# Destruction

A breakable has two halves:
- **The recipe** (`breakables/<name>.breakable.ron`, the tech artist's): which mesh, how it is cut, and how strongly its pieces hold together. The pieces themselves are derived data in `.concordia/ddc`, rebuilt from the recipe when missing, so only the recipe is committed.
- **The `Breakable` component** on an entity in a scene: which recipe, which cells are held in place, and how far an impact spreads.

In play, the breakable is one compound body until enough of its bonds break; then it splits into parts, each a body of its own.

## Cut a recipe
1. Find a **closed** mesh: `mcp__concordia__asset_list {}` lists each asset's sub-assets (`mesh/...`). An open mesh (a plane, a mesh with holes) is refused at `/mesh`.
2. Cut it: `mcp__concordia__fracture_generate {"mesh": "asset:0190a2b4-0000-7000-8000-0000000000f1#mesh/Mesh/0", "pattern": {"Uniform": {"cells": 12}}, "seed": 1, "path": "breakables/wall.breakable.ron"}`. The result lists every piece (its cell, triangles, the triangles on a cut, its volume) and the pieces' cache key. Writing the recipe is one undoable edit.
3. Pick the pattern for the material:
   - even Voronoi chunks (stone, concrete): `{"Uniform": {"cells": 12}}`;
   - chunks gathered around a few centres (a wall hit in several places): `{"Clustered": {"clusters": 3, "per_cluster": 6, "spread": 0.2}}` (`spread` is a fraction of the mesh's size, more than 0 and at most 1);
   - small pieces near an impact and large ones far from it (a shot, a blast): `{"Radial": {"impact": [0.0, 1.0, 0.2], "cells": 24, "falloff": 2.0}}` (`impact` in the mesh's space; `falloff` 1 is even, higher crowds the impact);
   - planks or floors in layers: `{"Slices": {"normal": [0.0, 1.0, 0.0], "count": 4}}`;
   - masonry: `{"Bricks": {"size": [0.5, 0.25, 0.4]}}` (a running bond: every other row is offset by half a brick).
   The three Voronoi patterns make at most 1,024 cells; `Slices` and `Bricks` up to 4,096.
4. Say how it holds together with `structure`: `mcp__concordia__fracture_generate {"mesh": "asset:0190a2b4-0000-7000-8000-0000000000f1#mesh/Mesh/0", "pattern": {"Bricks": {"size": [0.5, 0.25, 0.4]}}, "path": "breakables/wall.breakable.ron", "interior_material": "asset:0190a2b4-0000-7000-8000-0000000000e2", "metres_per_tile": 0.5, "structure": {"density": 2000.0, "strength": 100000.0, "levels": [], "edges": [{"a": 0, "b": 1, "strength": 1000.0}]}}`.
   - A **bond** joins two pieces that touch face to face. Its strength is the contact area (m²) times `strength`; an entry in `edges` replaces one bond's strength (a weak joint, a reinforced one).
   - `density` (kg/m³) gives each piece its mass (stone is about 2400).
   - The cut faces use `interior_material` (default: the mesh's own), with UVs at `metres_per_tile` metres per texture repeat.
   - Without `structure`, the recipe is stone: 2400 kg/m³ and 100,000 per m².
5. Read a recipe back: `mcp__concordia__fracture_inspect {"path": "breakables/wall.breakable.ron"}` gives the recipe, its pieces, and whether they came from the cache (`cached`) or were cut again.

Cutting the same recipe again keeps its recorded collapses, but they become **stale** (below).

## Put it in a scene
The entity needs a `Transform`, a `RigidBody` and the source mesh's `MeshRenderer`; the pieces make its collider, so it needs no `Collider`. Add the breakable: `mcp__concordia__component_set {"entity": "0190a2b4-0000-7000-8000-00000000000a", "component": "Breakable", "value": {"recipe": "breakables/wall.breakable.ron", "anchors": [0, 1, 2, 3], "impact_radius": 0.2}}`.
- `anchors` are cells held in place: a part holding one stays static (a wall's bottom row, a bridge's ends). `fracture_inspect` lists the cells.
- `impact_radius` (m): how far from a contact the bonds take damage, falling off linearly. Hard hits break bonds near where they land.

## Fields
A `Field` acts on breakables in play from its entity's `Transform`: `mcp__concordia__component_set {"entity": "0190a2b4-0000-7000-8000-00000000000b", "component": "Field", "value": {"shape": {"Sphere": {"radius": 1.5}}, "falloff": "Linear", "effect": "Strain", "magnitude": 50000.0, "duration": 2.0}}`.
- Shapes: `{"Sphere": {"radius": r}}`, `{"Box": {"half_extents": [x, y, z]}}`, `{"Plane": {"normal": [x, y, z]}}` (everything behind it), `"Everywhere"`.
- Falloffs: `"None"`, `"Linear"` (to nothing at the sphere's radius or the box's half diagonal), `"InverseSquare"`.
- Effects: `Strain` (damage per second, `magnitude`), `Crumble` (breaks every bond it touches), `Anchor` (pins what it covers), `Kill` (removes debris inside it), `Force` (newtons each tick, away from its centre or along a plane's normal), `Impulse` (N·s once, on its first tick), `Sleep`, `Disable` (out of physics while it lasts).
- `duration` is seconds in play (0: for ever). Fields are ordinary components: edits undo, and they act only in play.
- A push from a field: `mcp__concordia__component_set {"entity": "0190a2b4-0000-7000-8000-00000000000c", "component": "Field", "value": {"shape": {"Box": {"half_extents": [2.0, 1.0, 0.5]}}, "falloff": "None", "effect": "Impulse", "magnitude": 800.0, "duration": 0.1}}`.

## Break it in play
Step once to start play (`sim_step`): on its first tick each breakable gets a `Fragment` (its pieces, the damage on each bond, the bonds broken). Then:
- crumble one completely: `mcp__concordia__destruction_crumble {"entity": "0190a2b4-0000-7000-8000-00000000000a"}`;
- strain everything within a radius: `mcp__concordia__destruction_apply_strain {"center": [0.0, 1.0, 0.0], "radius": 1.0, "amount": 50000.0}`. `amount` is damage at the centre, falling to nothing at `radius`. A bond breaks once its damage passes its strength, so straining a 0.1 m² face of the default stone takes more than 10,000.

Both answer how many bonds they reached; the bonds break on the next tick, at most `[destruction] breaks_per_tick` a tick, and debris past `max_debris` is removed oldest first. Both work only in play ("nothing is playing" otherwise) and never change the scene.

## Record a collapse
A collapse can be recorded once and played back exactly, with no simulation (a set piece that must look the same every time):
1. Start play, then start recording: `mcp__concordia__destruction_record {"entity": "0190a2b4-0000-7000-8000-00000000000a", "name": "collapse", "checkpoint_every": 60}`. Every part is followed through every split.
2. Break it (a field, a strain or a hit) and step until it has settled.
3. Stop: `mcp__concordia__destruction_record {"action": "stop", "entity": "0190a2b4-0000-7000-8000-00000000000a"}`. The cache goes into `.concordia/ddc` and the recipe names it under `caches` (one undoable edit), with its DDC key and length.
4. Play it in a later play session: `mcp__concordia__destruction_play {"entity": "0190a2b4-0000-7000-8000-00000000000a", "name": "collapse", "live_at": 120}`. Its parts follow the recording without bodies (each carries a `Played` marker) and hold the last pose; with `live_at` (a cache tick, exact at a keyframe: a multiple of `checkpoint_every`) they become simulated again from there, with the recorded velocities.
- A cache is **stale** once its recipe changes: playing it is refused, and it must be recorded again.
- The DDC isn't committed. To keep a cache with the project, export it: `mcp__concordia__destruction_export {"recipe": "breakables/wall.breakable.ron", "name": "collapse", "path": "caches/wall_collapse.dcache"}`; play reads the file when the DDC lacks the cache.
- A collapse recorded while a replay was being recorded (`replay_record`, a QA or gameplay tool; pass its path as `"replay"` when starting) can be rebuilt from that replay instead: `mcp__concordia__destruction_rebuild {"recipe": "breakables/wall.breakable.ron", "name": "collapse"}`. The rebuilt cache must match the recorded one; if the simulation changed since, record it again.

## Check it
- Parts: `mcp__concordia__query_run {"with": ["Fragment"], "select": ["Fragment", "Transform"], "world": "play"}` lists every part, its pieces, the damage on its bonds and the bonds broken. One row is a whole breakable; more rows mean it split. Debris (parts that split off) has a `Fragment` and no `Breakable`.
- Played parts: `mcp__concordia__query_run {"with": ["Played"], "world": "play"}` shows each one's cache and tick.
- Look: `mcp__concordia__capture_screenshot {"world": "play", "view": {"eye": [4.0, 2.0, 5.0], "target": [0.0, 1.0, 0.0], "projection": {"Perspective": {"fov_y": 0.9, "near": 0.1, "far": 100.0}}}}` mid-collapse and after it settles; `"view_mode": "wireframe"` shows the cuts. However many parts, a breakable draws as two instanced draws (its surface and its cut faces), which `render_stats` confirms.
- There is no debug layer yet for bonds, strain or fields: read them from `Fragment` as above.
