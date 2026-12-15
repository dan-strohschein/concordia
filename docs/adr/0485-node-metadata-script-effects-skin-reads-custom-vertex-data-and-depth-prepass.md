# ADR-0485: Node metadata, effects built by scripts, skin reads, a custom vertex stream, and translucent depth pre-passes
- Status: Proposed (M21 21.50, 2026-12-15)
- Date: 2026-12-15
- Builds on: ADR-0440 (content made at run time), ADR-0442 (script-made assets), ADR-0454 (scripts read meshes), ADR-0455 (script particles), ADR-0062 (runtime-described types), the Sparx effect format (M11), ADR-0386 (material graphs), M21 21.12 (material depth state), M21 21.37 (script component patches)

## Context
Five gaps the reference port hit, in its order of use:

1. **Node metadata.** Godot scenes carry `metadata/<name>` values on nodes, arrays of resources among them (an `Array[Material]` of skins), and scripts read and write them with `get_meta` / `set_meta` / `has_meta`. The importer reported them as unknown properties. Unreal keeps such values as `UAssetUserData` on an object, or as instance-editable Blueprint variables.
2. **Particle emitters set up in code.** Nine of the port's scripts build `GPUParticles3D.new()` with a `ParticleProcessMaterial` and a draw-pass mesh. Scripts could spawn and steer only imported `.vfx.ron` effects (ADR-0455). Unreal spawns a Niagara system and sets its user parameters (`SpawnSystemAttached`, `SetVariable*`).
3. **Mesh skin data.** `ctx.mesh_arrays` (21.39) left out a skinned mesh's joints and weights, and a script couldn't read a skin's binds. Unreal reads skin weights through `FSkinWeightVertexBuffer` (`GetSkinWeightBuffer`), the reference pose through `GetRefPoseMatrix`, and posed bones through `USkinnedMeshComponent::GetBoneTransform`. Godot has `Skin.get_bind_*` and `Skeleton3D.get_bone_global_pose`.
4. **A custom vertex channel.** Godot meshes built in code can carry `ARRAY_CUSTOM0`, four floats a vertex, that a spatial shader reads as `CUSTOM0`. The translation read zero. Unreal passes such data in extra UV channels, read with `TexCoord[n]`.
5. **Depth pre-pass for blended materials.** 24 of the port's materials use `render_mode depth_prepass_alpha`: the opaque-enough pixels of a translucent surface write depth first, so the surface sorts against itself. Unreal's translucent materials have "Output Depth and Velocity" (the closest documented setting): opaque-enough translucent pixels write depth.

## Decision
1. **`NodeMeta` is a core component.** `NodeMeta(BTreeMap<String, Any>)` lives in the script protocol (so the guest SDK reads it typed) and is registered with the scene's built-ins. A resource value is `{"asset": "<AssetRef>", "path": "<source path>"}`; `asset` is left out for a scene or data file named by path. `NodeMeta::asset` / `assets` / `path` read them back.
   - Interchange 1.39 adds `IxComponent::Meta`, whose values have `IxScriptRef::field_values`' form. Lowering turns node references into entity ids and resource references into resource values (a material or copied asset where the id became one). A value with no engine form is reported and left out.
   - The Godot scene mapper moves every `metadata/<name>` property (except the editor's `_edit_*` state) into `Meta`, through the exported-value conversion scripts use.
   - Scripts call `ctx.get_meta` / `has_meta` / `meta_of` (a declared `looks_up::<NodeMeta>()`; a processor can read its own rows), `ctx.set_meta` and `ctx.remove_meta`. Setting `null` removes a value, as Godot does.
   - A merge patch of a map-shaped component an entity lacks starts from `{}`. So `set_meta` on an entity without metadata gives it a `NodeMeta`, as Godot's `set_meta` does.
2. **Effects built from a description are transient assets.** `AssetOp::CreateEffect(text)` (codec tag 11, WIT `assets.create-effect`, SDK `ctx.create_effect`) carries `.vfx.ron` text: the effect file format is the description, so there is no second schema.
   - The host builds it through `ScriptEffects`, a play-world resource the vfx module inserts. Sparx's `ScriptEffectBuilder` reads and checks the text as the effect importer checks a file (built-in modules), and encodes the same artifact.
   - The bytes become a `transient:effect/<n>` (`TransientKind::Effect`, `TransientAsset::Effect`). A `VfxEffect` plays it like an imported effect, and `set_effect_parameter` sets its user parameters.
   - `WithTransient::artifact` serves it. So the renderer's asset resolution, and `vfx.finish`'s `EffectLibrary` (which now loads through an `AssetSource`), read built effects and imported ones alike. Kernel hot reload ignores them: they have no file.
3. **Skin streams and binds are readable.**
   - `MeshArrays` gains `joints` and `weights`, filled from the import artifact. They are read only: `check` refuses them on a script mesh.
   - `MeshService::skin` / `WorldQuery::skin` (WIT `queries.mesh-skin`, SDK `ctx.mesh_skin`) return a skin's binds in joint order: `SkinBind { name, inverse_bind }`, with `bind_pose()` (Godot's) and `ref_pose()` (its inverse, Unreal's reference pose in component space).
   - `ctx.skin_pose(entity, &skin, space)` returns every bind's posed bone transform through the existing `bone_transform` query, in bind order. With the bind poses that is the skinning palette.
   - The guest SDK mirrors `Skinned` to read an entity's skin.
4. **`custom0`, a run-time vertex stream.**
   - `MeshArrays`, `MeshStreams` and `MeshData` gain `custom0` (four floats a vertex).
   - The renderer uploads it as a bindless stream (`GpuMesh::custom0`, `DrawPush::custom0`; `NO_STREAM` without one). The forward vertex stage reads it into `VsOut.custom0`, `UvPoint.custom0` and the material context's `ShaderIn.custom0`, in both the per-vertex (World Position Offset) and per-pixel runs of a material.
   - The gdshader translation reads `CUSTOM0` as `gd_cx.i.custom0`.
   - `MeshData::custom0` is `#[serde(skip)]`: import artifacts don't carry it, so their encoding (and every mesh importer's version) is unchanged. Only meshes made at run time have it.
5. **`DepthWrite::Prepass`.** On a translucent material, a pass of its own goes just before the blended draw, in the blended (back-to-front) sequence.
   - The pass is the forward fragment with `DrawPush::prepass = 1`, through a pipeline that is opaque, depth tested and written, with no colour writes (`SurfaceState::depth_prepass`). It writes the depth of pixels at least `PREPASS_ALPHA` (0.99) opaque: the material header's cutoff, set for such materials without the mask flag.
   - The blended draw then tests `GreaterEqual` (reverse Z): its pre-passed pixels meet equal depth, and its faces behind them fail.
   - On an opaque or masked material the mode writes as `Auto`.
   - The Godot importer maps the `depth_prepass_alpha` render mode and `BaseMaterial3D`'s depth pre-pass transparency (no longer reported as Approximated). The variant is new in the material's `depth_write` enum, so old material artifacts still decode.

## Consequences
- Imported metadata and scripts' `get_meta` / `set_meta` round-trip, arrays of material references included. The translate map's `Object.*_meta` entries are Mapped.
- Scripts build particle effects at run time in the format the effect editor and importer already use. A bad description is refused, logged, and plays nothing. Replays rebuild the same bytes.
- Scripts read skin weights, binds and posed bones, enough for CPU skinning or bone-driven gameplay.
- Script meshes carry custom data to translated shaders.
- Translucent surfaces with a depth pre-pass sort against themselves, at the cost of one extra draw each.
- Open:
  - Imported meshes don't carry `custom0`: the artifact format would change, and every mesh importer's version with it. Mesh range patches don't write `custom0`.
  - Shadow and VSM caster passes read `custom0` as zero (a World Position Offset driven by it casts unmoved). CPU paths (the path tracer and material stand-ins) read zero.
  - `CUSTOM1`–`CUSTOM3` still read zero.
  - Built effects resolve only built-in modules (`asset:` modules need the importer's dependency artifacts).
  - A typed builder over the description (beyond the text) is a follow-up.
  - The pre-pass draw doesn't join the opaque depth pre-pass, so soft particles and screen reads don't see it. The meshlet path never carries blended draws.
