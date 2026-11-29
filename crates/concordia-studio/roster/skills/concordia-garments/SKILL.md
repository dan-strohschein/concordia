---
name: concordia-garments
description: "Makes cloth garments for skinned characters: cloth_create builds a .garment.ron from a skinned mesh, cloth_set_map frees the parts that should move (every vertex starts skinned), cloth_proxies fits the body the cloth collides with, WornGarment and ClothWind put it in play, and ClothStatus, render_stats and screenshots check it."
when_to_use: "Use when a task asks for a cape, a skirt, a coat tail, a flag on a character or any skinned mesh that should move like cloth, or for tuning how a garment hangs, swings or collides."
user-invocable: false
---
# Garments

A garment is a skinned render mesh that moves like cloth in play. It has three files and one component:
- **The garment** (`garments/<name>.garment.ron`): the source mesh, how coarse its simulation mesh is, its per-vertex maps, its tethers and its solver settings. The simulation mesh and the binding from it to the render mesh are derived data in `.concordia/ddc`, rebuilt when missing; the same source and settings always give the same vertices in the same order.
- **Body proxies** (`garments/<body>.proxies.ron`): spheres and tapered capsules on the wearer's joints, which the cloth collides with. One body's proxies serve every garment it wears.
- **`WornGarment`** on the entity whose skinned mesh is the garment's source.

The cloth is cosmetic: it never changes the simulation or the world hash, so a garment can't affect gameplay.

## Make one
1. Find the meshes: `mcp__concordia__asset_list {}` lists a model's sub-assets: the garment's mesh (`mesh/...`), the body's meshes and the skin they share (`skin/...`). The garment's mesh must be skinned.
2. Fit the body: `mcp__concordia__cloth_proxies {"skin": "asset:0190a2b4-0000-7000-8000-0000000000f1#skin/Body", "meshes": ["asset:0190a2b4-0000-7000-8000-0000000000f1#mesh/Body", "asset:0190a2b4-0000-7000-8000-0000000000f1#mesh/Head"], "path": "garments/body.proxies.ron"}` gives one proxy per joint that holds vertices. List every body part on that skin in `meshes`.
3. Create the garment: `mcp__concordia__cloth_create {"mesh": "asset:0190a2b4-0000-7000-8000-0000000000f1#mesh/Cape", "path": "garments/cape.garment.ron", "triangles": 400}`. `triangles` is the simulation mesh's target (default 400; fewer is cheaper and stiffer-looking); `max_error` (default 0.01) is how far simplifying may move the surface, relative to the mesh's size. The result counts `vertices`, `triangles`, `anchors` and `tethers`.
4. **Every vertex starts skinned** (`max_distance` 0: it follows the skin exactly, so the garment doesn't move yet). Free what should move with `cloth_set_map` (next section).
5. Read it back at any time: `mcp__concordia__cloth_inspect {"path": "garments/cape.garment.ron"}`.

Each `cloth_create`, `cloth_set_map` and `cloth_proxies` is one undoable edit.

## Maps
`mcp__concordia__cloth_set_map {"path": "garments/cape.garment.ron", "map": "max_distance", "value": {"Uniform": 0.3}}` sets one map, either `{"Uniform": v}` for every vertex or `{"PerVertex": [v0, v1, ...]}` with exactly one value per simulation vertex (`cloth_inspect`'s `vertices`, in the simulation mesh's order).
- **`max_distance`** (metres, 0 or more) is how far a vertex may move from where the skin puts it. 0 is an **anchor**: skinned exactly. Each free vertex is tethered to its nearest anchor, so a cape anchored at the shoulders hangs from them. `Uniform` with more than 0 frees every vertex within that distance of the body (no anchors, no tethers): loose cloth that can't fall off.
- **`mass`** (more than 0, default 0.01 per vertex): heavier vertices swing less from light ones.
- The other maps: `stiffness` (0 to 1; lower loosens the links around a vertex), `damping` (per second; a garment's map, not the solver's `damping`, sets each vertex's rate) and the backstop, `backstop_radius` with `backstop_distance` (m): a sphere behind each vertex's skinned place, along the skin's normal, that keeps the cloth from sinking into the body behind it. Check a backstop in play with the `cloth_backstop` debug layer.
- A wrong length, an unknown map or a value out of range is refused and changes nothing.
- To aim a map at a region (the shoulders, the hem), find where the simulation vertices are on the wearer: `mcp__concordia__cloth_vertices {"entity": "0190a2b4-0000-7000-8000-00000000000c", "map": "max_distance"}` returns each vertex's world position (`positions`, skinned in the edit world, simulated in play with `"world": "play"`), the triangles and the map's values.
- Then paint around world points, as the editor's brush does: `mcp__concordia__cloth_paint {"entity": "0190a2b4-0000-7000-8000-00000000000c", "map": "max_distance", "at": [[0.0, 1.45, -0.12]], "mode": "Paint", "value": 0.0, "radius": 0.12, "falloff": "Smooth", "mirror": true}`. `Paint` moves values towards `value` (fully at the centre, fading to the radius), `Erase` back to a new garment's value, `Smooth` towards each vertex's neighbours; `mirror` also paints across the wearer's sides. It writes the map `PerVertex`: one undoable edit (group a stroke with `txn_begin`/`txn_commit`).
- `cloth_set_map {"path": "garments/cape.garment.ron", "map": "mass", "value": {"Uniform": 0.02}}` doesn't rebuild the simulation mesh: maps aren't part of its cache key.

## The solver
The garment's `solver` section is plain text in the `.garment.ron`: edit it in the file, then `cloth_inspect` it to check it still reads. Its settings: `substeps` (8; more is stiffer), `gravity`, `stretch_compliance` (0: inextensible), `bend_compliance` (none: no bending), `loose_compliance` (what a stiffness below 1 adds, 0.001 m/N), `damping` (per second, 0.1; plain sheets only, a garment damps by its map), `max_speed` (50 m/s), `thickness` (how far it keeps from colliders, 0.01 m), `friction` (0.3), `self_collision` (a gap in metres, or none; **CPU only**, a GPU solve refuses it), `teleport_distance` (a skin jump further than this snaps the cloth to the skin, 1 m) and `lod_distance` (none).

## Wear it
- On the entity whose `Skinned` mesh is the garment's source: `mcp__concordia__component_set {"entity": "0190a2b4-0000-7000-8000-00000000000a", "component": "WornGarment", "value": {"garment": "garments/cape.garment.ron", "proxies": "garments/body.proxies.ron"}}` (`"proxies": null` for none). It is posed by its own skinning or its nearest posed ancestor's on the same skin.
- Wind for every garment in play (the first `ClothWind` in entity order counts): `mcp__concordia__component_set {"entity": "0190a2b4-0000-7000-8000-00000000000b", "component": "ClothWind", "value": {"velocity": [3.0, 0.0, 0.0], "drag": 1.0}}`. `drag` (per second) is how quickly cloth takes up the air's velocity.
- The cloth also collides with the physics bodies around it. Destruction's force fields don't push worn garments yet.

## Check it
- Step play (`sim_step`, about 240 ticks for a garment to settle), then read each garment's status: `mcp__concordia__query_run {"with": ["WornGarment"], "select": ["ClothStatus"], "world": "play"}`. `ClothStatus` gives the `backend` (`cpu` or `gpu`), `vertices`, `anchors`, `ticks` solved, `colliders` met this tick, `max_speed` (settled cloth is under about 0.2 m/s), `max_from_skin` (about the largest `max_distance` at most; colliders may push a little past it) and an `error` if solving stopped.
- **No `ClothStatus` row** means the garment didn't load (a missing file, a mesh that doesn't match): the wearer is drawn skinned. `cloth_inspect` the garment to see why.
- Look: `mcp__concordia__capture_screenshot {"world": "play", "view": {"eye": [0.0, 1.6, -3.0], "target": [0.0, 1.0, 0.0], "projection": {"Perspective": {"fov_y": 0.8, "near": 0.1, "far": 50.0}}}}` from behind and the side; `"view_mode": "normals"` shows the deformed normals and `"wireframe"` the render mesh. Look for cloth inside the body (proxies too thin or missing), cloth that never moves (still anchored) and cloth that hangs too far (`max_distance` too large).
- Cost: `render_stats` reports `cloth` (garments, simulated and deformed vertices, bytes uploaded, and garments `refused` because their binding didn't fit, which are drawn skinned).
- There is no debug layer yet for the proxies, tethers or constraints: compare `max_from_skin` and screenshots instead.
