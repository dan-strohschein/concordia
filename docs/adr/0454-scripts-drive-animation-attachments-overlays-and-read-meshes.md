# ADR-0454: Scripts drive animation, bone attachments and material overlays, and read model meshes
- Status: Proposed (M21 21.39, 2026-12-12)
- Date: 2026-12-12
- Builds on: ADR-0062 (the script protocol), ADR-0446 (reads through `queries`), ADR-0451 (the asset registry for scripts), ADR-0452 (one set of types; patches as commands), ADR-0432 (per-entity material parameters, M21 21.10)

## Context
Gameplay scripts in the reference port play clips and one-shots, set animation tree parameters, travel state machines, hang weapons on hands, flash characters when hit, draw overlay materials and read meshes' bounds and surfaces. They name assets by `res://` path. None of this had a script call. Unreal's answers: an asset's `FSoftObjectPath` resolved to a `TSoftObjectPtr`; `PlayAnimation`, AnimInstance variables and state machines, `Montage_Play`/`Montage_Stop`/`Montage_IsPlaying`/`Montage_GetPosition` and `OnMontageEnded`; `AttachToComponent` with a socket; UE 5.1's Overlay Material; a Dynamic Material Instance's parameters driven by a timeline; `UStaticMesh::GetBounds` and its sections.

## Decision
1. **Asset ids by path.** `queries.asset-ref` resolves a `res://` path (through the asset registry, to a file with an import sidecar) or a project path, with an optional `#sub-asset`, to `AssetRef::Asset`. References already written as `asset:`/`builtin:` pass through.
2. **The animation components move into the script protocol** (`AnimPlayer`, `AnimGraphPlayer`, `BoneAttachment`, signals), re-exported by `concordia-anim`, so scripts use the engine's own types. Scripts drive them with the existing commands (insert, remove, patch), applied before `anim.sample` the same tick; no animation-specific command.
3. **Clip players gain a queue and an end.** `AnimPlayer.queue` starts the next clip when a non-looping clip ends; `ended` marks the end; `AnimFinished` is raised.
4. **Graph players take requests.** `AnimGraphPlayer.start` enters a state at once (`travel` already walked transitions); the engine writes `states`, each machine's current state, after evaluation.
5. **Montages are a component.** `AnimMontage` (clip, slot, rate, blends, stop) on a skinned entity: `anim.montage` (after `anim.sample`, before `anim.attach`) samples it and blends it over the pose by its weight (blend in, blend out at its end, a stop's blend out); it raises the clip's events and `MontageEnded { interrupted }`, then removes itself. Full-body only for now.
6. **Clip libraries.** `ClipLibrary` maps names to clips (a Godot player's libraries, from the importer) so scripts play by name; the anim library preloads them, montage clips and queued clips at play start.
7. **Attachments name their character and offset.** `BoneAttachment` gains `offset` (a socket's relative transform) and `target` (the skinned entity whose pose it follows when that isn't its parent, as Godot's `BoneAttachment3D` under a `Skeleton3D` follows the mesh's pose). The Godot importer maps `BoneAttachment3D`.
8. **Overlays are a second draw.** `MaterialOverlay` on an entity extracts its mesh again with the overlay material, no shadow, no decals, the entity's `MaterialParams` feeding both. Hit flashes are a `MaterialParams` patch eased back by a property tween.
9. **Mesh reads are synchronous queries.** `queries.mesh` gives a model's, mesh's or surface's bounds and surfaces with their materials (from the model's prefab); `queries.mesh-streams` gives one surface's streams (`MeshService` in `QueryServices`, served by the assets module).
10. **Interchange 1.33** adds `IxComponent::BoneAttachment`, `IxComponent::MaterialOverlay` and `IxAnimatorRef.clips`.

## Consequences
- Translations of `AnimationPlayer.play/queue/seek/stop`, `AnimationTree.set`, playback `travel/start/get_current_node`, `animation_finished`, `BoneAttachment3D`, `material_overlay`, instance parameter flashes, `Mesh.get_aabb`/`surface_get_arrays`/`surface_get_material` and `load("res://…")` of assets have real targets (mapped in `godot-api.map.ron`).
- Reflection names are unchanged; the moved types change Rust paths only.
- Open: montage slots and bone masks (montages blend the whole body), unskinned montages, clips and skins of entities spawned in play that the library didn't preload, signalling a montage replaced by another, overlay depth (same depth as the base: use transparent or additive overlays), `AnimationTree` clip libraries, and these calls on the native tier and in graph scripts.
