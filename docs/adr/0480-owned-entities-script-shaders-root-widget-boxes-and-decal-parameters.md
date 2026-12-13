# ADR-0480: Owned entities, script-preloaded shaders, root widgets' own boxes and decal material parameters
- Status: Proposed (M21 21.45, 2026-12-13)
- Date: 2026-12-13
- Builds on: ADR-0456 (prefab spawns by path), ADR-0457 (assets named only by path), ADR-0455 (named material parameters), ADR-0441 (decals, 21.18), the Godot importer's body hoisting (M5), the UI layout (M2 2.7)

## Context
Translating the reference port hit four gaps.

- **Gap 44.** The Godot importer lifts physics bodies out of their parents, because engine bodies are roots. It tags each one `concordia.hoisted`, and a scene spawned as a prefab keeps them as further top-level entities. Despawning the spawned instance's root left them behind: two leaked entities per loot pickup. In Unreal, destroying an actor destroys its components.
- **Gap 47.** A `.gdshader` that only a script names (`preload`/`load` for a `ShaderMaterial` it builds) was never translated. The script then had no material to instance. In Unreal, a soft object reference cooks its asset.
- **Gap 46b.** A scene-root `Control` took the whole canvas as its box, whatever its anchors said, so it swallowed every click. In Unreal, a widget is hit only inside its own geometry.
- **Gap 48.** Godot's `Decal` takes textures directly (`texture_albedo`, `texture_normal`, `texture_orm`, `texture_emission`). The engine's `Decal` projects a Decal-domain material, and `ctx.create_material` can only instance an existing material. Decal materials have no graph or Slang, so they had no named parameters, and `builtin:material/decal` is a dark default. In Unreal, the engine's decal material has texture parameters and is instanced with `CreateDynamicMaterialInstance`.

## Decision
1. **Ownership is a core component.** `OwnedBy(EntityId)` (concordia-scene) marks an entity that is despawned with the entity it names, without being its child.
   - **Every despawn takes owned entities.**
     - A subtree despawn: `subtree` follows ownership links as if they were parent links, so `ctx.despawn_tree` and Sparx's finish take owned entities.
     - A plain despawn: `owned_by` returns the owned entities and their subtrees. A script's `ctx.despawn` runs it in the same phase. The Engine API's `entity.despawn` (recursive or not) despawns them in the same undo step.
     - Any other despawn (network, level unload, native systems): the `scene.owned` system runs first in `PrePhysics` and despawns entities whose owner is gone, with their subtrees, before the tick simulates them.
   - **`entity.duplicate`** copies owned entities with their owner, remapped to the copy.
   - **The lowering writes it.** The interchange lowering gives each hoisted body `OwnedBy(<the parent it was lifted from>)`, so a scene loaded whole loses the body when that parent goes at run time.
   - **Older imports fall back to the root.** `PrefabDoc::from_scene` gives a hoisted body that names no owner (imported before 21.45) `OwnedBy(<the prefab's root>)`. Prefab instancing remaps the ids like any other entity reference.
   - Ownership doesn't carry `Inactive` or `Hidden`; those follow `Parent` only.
2. **Script-preloaded shaders become materials under their own path.** The referenced-asset step's scanner (21.42's `project_literals`, no second scanner) lists `.gdshader` files that scripts name in exact `"res://…"` literals.
   - Each one is mapped as the `ShaderMaterial` Godot builds with `ShaderMaterial.new()` and `shader = preload(path)`: a resource naming the shader with no values set. It goes through 21.14b's path (`Materials::shader`), translated to Slang once, under the shader's own id `godot:res://….gdshader`.
   - So it registers as a `Material` under the shader's source path, and `asset_ref("res://….gdshader")` resolves it.
   - The referenced-asset report names the script (Info).
   - The godot-api map's `ShaderMaterial.new`/`shader` rules point at `ctx.create_material(&ctx.asset_ref(path)?.to_string(), params)`.
3. **A root node's box honours its own position.** When the root is `Anchored`, the layout places it at its anchored rect in the canvas, and its in-flow children lay out inside that rect. Roots in flow still fill the canvas, so existing scenes and goldens are unchanged. Hit tests read the laid-out rects, so a root is hit only inside its own box.
4. **Decal materials have named parameters.**
   - **Parameter names.** Every plain Decal-domain material takes the texture parameters `texture_albedo`, `texture_normal`, `texture_orm` (metallic-roughness and occlusion) and `texture_emission`, as Godot's `Decal` names them, plus `albedo` (the base colour). This covers the built-ins, the importer's scene decal materials and `.material.ron` files.
   - **What they set.** Each parameter sets the root slab's slots through `Material::set_parameter`, so instances and `set_params` reach them. An empty reference clears a slot.
   - **Emission.** An emission texture on a slab with no emissive colour turns it white, because Godot's decal emission is the texture itself.
   - **The textured built-in.** A new built-in, `builtin:material/decal_textured`, is white with metallic and roughness factors of 1, so textures show as they are. `builtin:material/decal` stays the dark default a bare `Decal` uses.
   - **The godot-api map.** The `Decal.texture_*` entries instance it by these names.

## Consequences
- The leak, the missing material, the swallowed clicks and the missing decal textures are fixed generically, and none of them needs an interchange change (the interchange version stays 1.34).
- New core component: `OwnedBy`. New default system: `scene.owned`. New built-in: `builtin:material/decal_textured`.
- Open:
  - Ownership has no editor UI beyond the component.
  - Shader paths that scripts build from strings (`"res://" + name`) are not followed. Name them in a literal or in `[import.godot] always_import`.
  - A script-preloaded shader's material has the uniforms' defaults. The values a script sets come with its instance.
  - Imported decal materials without an emission texture rely on the emission rule above when a script adds one.
  - Ownership isn't applied on the native tier or in graph scripts beyond what `scene.owned` sweeps at the next tick.
