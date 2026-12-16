# ADR-0488: A model's nodes and surface slot names for scripts, and particle collision that kills on contact
- Status: Proposed (M21 21.53, 2026-12-15)
- Date: 2026-12-15
- Builds on: ADR-0454 (scripts read meshes), ADR-0243 (Sparx data interfaces: `scene_depth`, `scene_sdf`), ADR-0482 (Sparx Niagara parity), ADR-0485 (script-built effects), the model importers' sub-asset names (M2 2.3d, M15 15.2a)

## Context
The reference port hit two more gaps:

1. **Gap 66: a model's nodes and surface names.** `ctx.mesh_info` (21.39) gives each surface's mesh, material and bounds. It does not give the node a surface hangs from, that node's transform within the model, or the surface's name. The port's scripts walk an imported model's `MeshInstance3D` children by name, read their transforms, and find surfaces by name (`surface_get_name`, `surface_find_by_name`, then `get_surface_override_material`). Unreal's equivalents are a static mesh's material slots (`GetStaticMaterials()[i].MaterialSlotName`) and a component's `GetRelativeTransform`.
2. **Gap 65: particle collision placed for the camera, with kill on contact.** The port's emitters set `ParticleProcessMaterial.collision_mode` to `COLLISION_HIDE_ON_CONTACT` (or `COLLISION_RIGID`) and collide with a `GPUParticlesCollisionHeightField3D` that follows the camera. The importer reported collision as dropped. Sparx's `collide_plane`, `collide_depth` and `collide_sdf` only bounce. Niagara's Collision module collides against scene depth (the GPU default) or distance fields, and its collision response can kill the particle.

## Decision
1. **`MeshInfo` gains `nodes` and each `MeshSurface` gains `name`** (script protocol, WIT `mesh-info` and `mesh-surface`, guest SDK). This extends the existing query; there is no sibling query.
   - `MeshSurface.name` is the surface's slot name: the name of its imported material. The model importers (glTF, FBX, OBJ) already name each material sub-asset `material/<source name>`, so the slot name is that name. Nothing is added to the import artifacts or `MeshRenderer`. A surface drawn with the default material has an empty name.
   - `MeshNode { name, parent, local, model, surfaces }` is read from the model's prefab, where every source node is an entity with `Name`, `Transform` and `Parent`. `local` is the node's transform relative to its parent; `model` composes it up to the model's root; both are `BonePose`s (translation, rotation, scale). A node's extra primitives (child entities `<node> primitive <p>`) fold into its `surfaces`. Nodes come parents first.
   - A whole-model reference lists every node. A mesh or surface reference lists only the nodes that draw its surfaces.
   - `MeshInfo::surface_named` (Godot's `surface_find_by_name`) and `MeshInfo::node` find by name.
   - The translate map adds `Mesh.surface_get_name` and `ArrayMesh.surface_find_by_name`; with the index, `get_surface_override_material` / `set_surface_override_material` by name use their existing rules.
2. **Sparx colliders kill on contact.** `collide_plane`, `collide_depth` and `collide_sdf` take `kill: U32` (default 0). With it set, a particle that would be pushed out is killed instead (`alive = 0`), where it stands, and not moved or bounced. The GPU module and the CPU oracle share the contact test.
3. **Godot's camera-following heightfield is scene-depth collision.** Interchange 1.41 adds `IxParticleForce::SceneDepth { restitution, friction, thickness, kill }`, lowered to `collide_depth`, and `kill` on `IxParticleForce::Plane`.
   - Scene depth covers what the camera sees and moves with it, as a heightfield that follows the camera does. It is Niagara's default GPU collision mode, and it needs no extra GPU pass or interface.
   - The Godot importer maps a `ParticleProcessMaterial` with `collision_mode` rigid or hide-on-contact to `SceneDepth`, with `collision_bounce` as restitution and `collision_friction` as friction. Hide-on-contact sets `kill`. Both are reported as Approximated.
   - `GPUParticlesCollision3D` nodes (the heightfield among them) map to no component, with an Approximated note.
   - Scene depth is world-space, so a `SceneDepth` force does not force a World emitter to simulate Local, unlike forces placed relative to the node.
   - Scripts get the same collider through `ctx.create_effect` text: `collide_depth`, `collide_sdf` or `collide_plane` with `kill: Lit(U32(1))`. A plane's `origin` places it.

## Consequences
- Scripts read a model's node tree, transforms and surface names without spawning it. Imported surfaces are found by their material's name.
- The port's hide-on-contact effects (rain, sparks) die on the ground they hit instead of falling through it.
- Open:
  - Slot names are the importers' sanitised sub-asset names: `/` becomes `_`, and duplicates get `#<index>`. Godot's own surface names for meshes saved as `.tres`/`.res` (not imported models) are not read.
  - Scene-depth collision does not see off-screen surfaces or surfaces hidden behind others. A real heightfield collider (a top-down depth capture placed by a script) is not built. `collide_sdf` covers off-screen collision where the clipmap runs.
  - Godot's collider shapes (box, sphere, SDF) and their extents, `collision_base_size` and `collision_use_scale` are not modelled. A Local emitter that collides with scene depth tests its local positions as world positions.
  - Kill on contact raises no event. Collision events belong to Sparx's event work (M21 21.52).
