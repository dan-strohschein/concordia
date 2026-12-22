# ADR-0535: Unbounded vertex offsets, rim over the surface's own diffuse, and baked navmeshes
- Status: Proposed (M21 21.100, 2026-12-21)
- Date: 2026-12-21
- Builds on: ADR-0441 (World Position Offset, custom lighting), ADR-0077 (navigation)

## Context
Review D left three groups of the reference port Approximated.
- **Moved vertices.** A `vertex()` whose offset the importer can't bound (uniforms a script drives, with no `hint_range`) took a fixed 10 m World Position Offset bound. The offset was clamped to it and every instance was culled as if it could move that far. Godot never clamps `VERTEX`, and it culls a mesh by its own AABB. A node's `GeometryInstance3D.extra_cull_margin` grows that AABB, and its `custom_aabb` replaces it (a zero AABB means the mesh's own). Godot's docs say to set these when a shader moves vertices. Unreal's Max World Position Offset Displacement 0 means no clamp and no bounds growth. A component's bounds scale or extension then sizes its culling.
- **Rim.** The `BaseMaterial3D` docs give `rim` (strength), `rim_tint` (0: the light's colour, 1: the albedo) and `rim_texture` (multiplies `rim`). The Standard Material 3D page says the rim takes light into account (no light means no rim) and that its size depends on roughness. Neither gives its curve. The engine added the rim per light, but it made the surface plain Lambert, not its own diffuse.
- **Navigation.** A `NavigationRegion3D`'s `NavigationMesh` holds its baked vertices and polygons, which Godot uses as they are. The importer dropped them, and Recast rebuilt the navmesh from the static colliders, keeping the agent's radius off every edge. Unreal can keep a static navmesh: with Runtime Generation Static, the data is saved with the level and never rebuilt.

## Decision
1. **A World Position Offset bound of 0 is none** (`Material.max_world_position_offset`, a Slang header's bound). The offset isn't clamped, and culling bounds don't grow by it (`MaterialProgram::offset_clamp`). A material's own derived bound replaces a declared 0. The Godot importer gives an offset it can't bound this bound (`UNBOUNDED_WPO`) and reports it as Info. Derived bounds (hint ranges, literals, switched-off branches) are unchanged.
2. **`CullBounds { margin, custom_min, custom_max }`** (render types, guest mirror, interchange `IxComponent::CullBounds` since 1.68) holds an entity's own culling bounds. The custom box replaces each mesh's bounds unless both corners are zero. The margin then grows the bounds on every side, in the mesh's units. The renderer applies it to each draw's placed bounds before culling. The Godot importer maps `extra_cull_margin` and `custom_aabb` on mesh nodes to it, and a translated script can set it, as the reference port's checkpoint does.
3. **`LightDiffuse::Standard`**: the slab's own diffuse, Lambert sharing energy with its specular lobe (`Closure.diffuse`, `bsdf::standard_diffuse`; light word kind 6). Lowering gives a rim on a standard surface this diffuse, and `diffuse_lambert` keeps Lambert. With the rim at 0 the custom-lit slab equals the plain slab exactly.
4. **`NavMeshVolume.baked: Option<NavBakedMesh { vertices, polygons }>`** (interchange `IxNavVolume.baked` since 1.68). The volume's transform places the polygons, which load as one static Detour tile (`recast_sys::static_tile`, the shim's `cr_static_tile`, built with `dtCreateNavMeshData`, with no Recast build). Polygons are joined where two share an edge, turned to Recast's winding and fanned past six vertices. Colliders and area marks aren't read, and the runtime never rebuilds the volume. The Godot importer writes the region's baked polygons, which Info reports. An unbaked region is still rebuilt by Recast in the engine's default box, reported Approximated.

## Consequences
- The port's three unbounded `VERTEX` shaders (gib crumble, checkpoint ribbon, storm-step genie) go from a 10 m bound to none, culled as Godot culls them. The ribbon's script sets its `custom_aabb`; its translation can set the same box as `CullBounds`.
- A 0 bound no longer clamps an offset to nothing. No material set one.
- The rim's falloff curve, (1 − N·V)^power with the power from roughness, stays Approximated: Godot documents no curve. Matching it needs a measurement on Godot itself.
- Godot's default `diffuse_burley` lowers to the engine's standard diffuse, as it does without a rim.
- A baked region's paths follow its own polygons: across an L around a hole, 14.142 m at the inner corner where the Recast rebuild gave 14.516 m. The port's region is unbaked: its script builds the polygons at run time, and a translated script can set them as `NavMeshVolume.baked`.
- Interchange 1.68 adds `IxComponent::CullBounds` and `IxNavVolume.baked`. Both are additive.
