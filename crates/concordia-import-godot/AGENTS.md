# concordia-import-godot: agent guide

## Purpose
Reads Godot 4 text formats into a typed document model: tscn and tres (`ResourceDocument`), `project.godot` (`ProjectSettings`), `.import` sidecars (`ImportFile`) and `uid://` references (`UidIndex`) (M5 5.2). The `map` module (5.4) maps that model onto interchange v1 as the `godot` import format (`GodotFormat`); interchange lowers it to the engine. Animation and world systems (5.5, 5.6) add mappers to its registry; 5.6's live in `map/world/` (navigation, UI, audio, particles, environment, plus project mappers for bus layouts, themes and data resources).

## Public entry points
- `text::parse_variant`, `text::emit_variant`, `text::GodotVariant`: one value literal, both ways.
- `text::parse_document` → `TextDocument`: the shared `[tag attr=...]` + `key = value` layer every file uses.
- `ResourceDocument::parse`: header, `ext_resource`, `sub_resource`, `node`, `connection`, `editable`, `resource`.
- `instance::flatten(path, scene, &SceneLibrary)`: expands instances and merges overrides (pure; 5.4 reuses it).
- `UidIndex::scan(root)` and `UidIndex::resolve(uid, path)`.
- `ProjectSettings::parse` with `input_actions`, `autoloads`, `display`, `layer_names`, `physics`, `audio`, `get("section/key")`.
- `ImportFile::parse`: `[remap]`, `[deps]`, `[params]`.
- `map::GodotFormat::new(outline_readers)`: the `IxFormat` named `godot` (registered in `concordia_app::import_formats()`); `with_mapper` and `with_entries` add types and mappers.
- `map::NodeTable` (`mappings/nodes.ron`: Godot type, base, mapper, components, target, property map, status, notes) and `map::NodeMapper`/`MapperRegistry`.
- `map::ProjectMapper`/`ProjectView`: mappers for files no node owns (the bus layout, `Theme` and script-class `.tres`), run after the scenes; `GodotFormat::with_project_mapper` adds one.
- `instance::SceneLibrary::resources`: every parsed `.tres`, so mappers follow `ExtResource`s into them (`MapContext::resolve`).
- `map::anim` (5.5): the `animation_player`, `animation_tree`, `skeleton_ik`, `look_at` and `skeleton_modifier` mappers; `parameter_name`/`parameter_action` (a Godot `parameters/...` path and value → the imported graph's parameter or trigger); `mirrored` (cross-fade curves turned to the engine's side); `map_expression`.

## Invariants
- Readers never panic: every failure is a `ParseError { kind, span }` whose span lies inside the input. Nesting is capped at `MAX_DEPTH` (128), so hostile input cannot overflow the stack.
- `emit_variant(parse_variant(t))` is `t` for text in Godot 4.7's own layout (`canonical_literals_reemit_identically`), and `parse_variant(emit_variant(v)) == v` for every variant (proptest). Floats use the shortest round-trip digits; exponents below 1e-5 and from 1e17 (`1e+20`, `1.5e-07`), as Godot writes them.
- `PackedByteArray` reads both spellings in any file; `emit_variant` writes inline for `Format::V3` and base64 for `Format::V4`.
- Sub-resources must be declared above their users and ext-resources before theirs; ids are unique per kind. A scene has exactly one root, first.
- Attributes and keys the model does not name are kept verbatim in `extra`; nothing is dropped.
- A known uid wins over a written `path`; an unknown uid falls back to the path (`ResolvedBy::UnknownUid`), as Godot does.
- `flatten`: properties merge in document order (base scene first, each override after; a key keeps its first position). Every `FlatProperty` carries the `SourceId` of the file whose `ExtResource`/`SubResource` ids it uses. Overrides of missing nodes go to `unresolved`, never an error.
- Format 2 (Godot 3) is rejected with `UnsupportedFormat`.
- Mapping never drops silently: an unmapped or unlisted type is an entity with an `Unknown` component (its properties as JSON, or `{"godot": text}`); properties no mapper reads go to an `Unknown` named `<Type>:properties`; a value a mapper can't use is a report entry plus that `Unknown`. On a scripted node the leftovers are the script's exported values instead.
- Node ids are flattened node paths (root `.`); scene and asset ids are `godot:res://<path>`, so re-import is stable and ids don't depend on uids.
- Instanced models (glb, gltf, fbx) are scenes synthesized from the importer's `ModelOutline` the way Godot's importer builds them (joints → one `Skeleton3D`, skinned meshes under it, clips → `AnimationPlayer`), so overrides into them flatten like any scene's.
- `project.godot` (5.4b, `map/settings.rs`): input actions keep their names and order (keys by physical keycode, else keycode, as UI Events `code`), autoload scripts become units with `singleton` (scene autoloads are `NeedsAgent`), display stretch becomes `IxUiScaling` with Godot's defaults (1152×648, disabled, keep), `3d_physics` layer names and the tick go to physics settings; other layer families are `Dropped`.
- Materials (5.4b, `map/material.rs`): every material the scenes use and every material `.tres`. Standard and ORM materials are PBR inputs (colours sRGB → linear, separate metallic and roughness images packed by swizzle, UV1/UV2 scale and offset as slot UV transforms, `uv1_triplanar` as the slab's projection with the UV1 scale moved onto it); every property not read is a `Dropped` entry. `ShaderMaterial` is a fallback guessed from uniform names, naming its shader and the uniforms it couldn't guess. Ids: `godot:res://file` or `godot:res://file::sub_id`; textures `<image id>#texture`.
- Shapes: every Godot 3D shape maps (`CylinderShape3D`, `ConvexPolygonShape3D`, `ConcavePolygonShape3D` with faces flipped to counter-clockwise, `HeightMapShape3D` as triangles) or is approximated and reported (`WorldBoundaryShape3D` as a 2 km box, `SeparationRayShape3D` as a thin capsule). Shapes saved as `.tres` load like sub-resources (`MapContext::load`); binary `.res` don't.
- A model's `.import` `[params]` (`map/import_params.rs`): `nodes/root_scale` is baked into the model's top nodes, `meshes/generate_lods` goes on the asset, a non-empty `_subresources` is `NeedsAgent`, and any other change from Godot 4.7's defaults is `Approximated`.
- The table's mapped types and its mappers stay in step: `node_table_parses_and_every_mapper_is_registered`.
- World mappers write Godot's defaults explicitly (measured with the prebuilt 4.7 binary) and report what has no engine equivalent: a resource's unread properties become `<prefix>/<key>` entries plus an `Unknown "<Type>:properties"` (`world::res::Res::keep_unread`).
- A `NavigationAgent3D` goes on its `CharacterBody3D` parent (the engine's agent drives that entity's controller), else on itself. `target_position` is NeedsAgent: Godot agents move only when a script follows the path.
- A `Control` whose parent is not a `Control` is a UI root sized by `[display]`; children of containers flow, others are anchored. Colours are converted sRGB → linear here.
- Animation (5.5): an `AnimationTree` becomes an `IxAnimGraph` (version 2) named `<scene>-<node path>`, its nodes named by their parameter paths joined with `-`. Godot's defaults that differ from the engine's are written explicitly (ADR-0282): `break_loop_at_end: false`, `max_transitions_per_tick` = the machine's state count, cross-fade curves mirrored (1 − c(1 − p)), `AtEnd` `trigger_time: Some(0.0)`, `TANGENT_LINEAR` resolved to slopes. A one-shot's `request` enum is three triggers (`-request`, `-abort`, `-fade_out`); an additive one-shot adds against the player's `RESET` clip. Nodes M13 left out (blend spaces, Add2/Add3/Sub2/Blend3, sync, End, nested and grouped machines, start/stop/next) are NeedsAgent entries naming what plays in their place. Clips: glTF/FBX clips stay in their model (by sub-path); resource clips are sampled for `.clip.ron`. Graph clip references are `builtin:animation/<n>` placeholders that lowering resolves.
- Skeleton modifiers (D10): `SkeletonIK3D` → one `TwoBoneIk` (a three-bone chain) or `FabrikIk` unit, `LookAtModifier3D` → one `LookAt` unit, each in an `IxRig` on the model's skin with a world-space `target` control; every other `SkeletonModifier3D` is a NeedsAgent entry.
- Post-processing (M16 16.7c, `map/world/post.rs`): a `WorldEnvironment` gives an `IxEnvironment.post` (lowering puts it on the scene's cameras). Glow off writes bloom intensity 0; Additive and Screen glow map onto bloom (`glow_intensity`·`glow_strength` = i → intensity i/(1+i), `glow_hdr_threshold` → threshold, `glow_hdr_scale`/(2·threshold) → knee, `glow_bloom` > 0 → threshold 0), `Approximated` (per-level weights, luminance cap and glow map aren't modelled); Softlight, Replace and Mix are `NeedsAgent` `environment/glow_blend_mode`. `tonemap_mode` maps to the nearest operator (Linear and AgX exact; Reinhard → PBR Neutral, Filmic → AgX, ACES → ACES fitted, `Approximated`), `tonemap_exposure` → compensation log2(x). Adjustments → global grading gain, contrast and saturation (the luminance channel), `Approximated` (Godot adjusts after its tonemapper); a `.cube` `adjustment_color_correction` is the LUT, an image one is `NeedsAgent`. `camera_attributes`: both kinds map `exposure_multiplier` (and Practical's `exposure_sensitivity`) to compensation and auto exposure to `Auto` (one speed for up and down, `auto_exposure_scale` as log2(scale/0.18) stops, `Approximated`); Practical's sensitivity range is EV100 on the unit camera, log2(100/ISO), and its distance-ramp blur a thin lens focused at the ramp (f/2.8, `max_coc` scaled by `dof_blur_amount`), `Approximated`; Physical's aperture, shutter and sensitivity are an `IxPhysicalCamera` (EV100 through `ev100_from_camera` at lowering) and its focus distance and aperture the depth of field (the focal length stays the camera's `fov_y`, `Approximated`). `ssao_`/`ssil_`/`ssr_`/`sdfgi_` point to M9's Photon (`*_enabled` `Approximated`, tuning `Dropped`). Since M16 16.8 the environment always writes exposure `Manual` (Godot has no auto-exposure unless `camera_attributes` enables it) and its compensation, even at 0, so the engine's auto default never changes an import; Godot auto-exposure writes the meter calibration `calibration_ev: 0`, since `auto_exposure_scale` is its whole target.
- Licence evidence (5.13, `map/license.rs`, `GodotFormat::license_evidence`) only reads: each `addons/<name>/` folder (Low), its licence files (Medium; the first line is quoted, never interpreted), `plugin.cfg` metadata (Low, `GodotAssetLibrary`) and `project.godot` settings naming credits or licences (Low). A file that can't be read or parsed is no evidence, never an error.

## How to test
`cargo nextest run -p concordia-import-godot`: binaries `godot_text` (readers; fixtures in `tests/fixtures/`, hand-written in Godot 4.7's layout) and `godot_map` (mapping; each test writes its own fixture project) and `godot_world` (5.6's world systems; each output is read back through its engine loader; `hud_scene` is an insta snapshot). The sample against Godot's captures: `cargo nextest run -p concordia-tests --test integration -E 'test(/^godot_import::/) | test(/^godot_anim::/)'`. Licence evidence: `cargo nextest run -p concordia-import-godot --test godot_map -E 'test(/^license::/)'` (`license_report_matches_snapshot` is an insta snapshot). `just corpus` parses the private reference port (needs `CONCORDIA_PORT_SRC`; fails without it).

## Common tasks
- **A new variant literal:** add the `GodotVariant` case, its parse arm in `text/parser.rs`, its emit arm in `text/emit.rs`, a line in `CANONICAL` and a case in the proptest strategy.
- **A new typed project setting:** add the field to its settings struct and read it with a `typed::*` helper so wrong types become spanned errors.
- **A new node type:** add its row to `mappings/nodes.ron` (or `with_entries` from another crate), and a `NodeMapper` if no existing one fits; add a fixture node to `standard_nodes_map_per_table`.

## Don'ts
- Don't map to engine types here: the readers produce the Godot model and `map` produces interchange; lowering to the engine is `concordia-interchange`'s.
- Don't copy Godot files into fixtures: write them by hand (you may check them with the prebuilt binary).
- Don't put the reference port's names or paths in tests or fixtures.

## References
- Godot docs (MIT, stable 4.7): "TSCN file format" and the class reference (`ProjectSettings`, `InputEventKey`, `ResourceUID`, `ResourceLoader`).
- Measured output of the prebuilt Godot 4.7.2 binary on a scratch project (float, string, dictionary, `Object(...)` and `binds=` layouts; format 4 base64 byte arrays; `.uid` and `.import` files). No Godot source was read.
- Mapping (5.4): the class reference for each mapped node (defaults: `Camera3D`, `Light3D`, `RigidBody3D` damp modes, `CollisionObject3D` layers), "Importing 3D scenes" for how a glb becomes a scene, and the sample's `scene_bounds` capture. 5.4b: the class reference for `ProjectSettings` (input, display, layer names), `InputEventKey`/`@GlobalScope` `Key` and `MouseButton`, `BaseMaterial3D`, `ORMMaterial3D`, `ShaderMaterial` and every `Shape3D`, and "Import configuration" for scene `.import` params. No Godot source was read.
- World systems (5.6): the class reference for `NavigationRegion3D`/`NavigationMesh`/`NavigationAgent3D`/`NavigationObstacle3D`, `Control` (anchors, offsets, grow, size flags, mouse filter), the containers, `Theme` and `StyleBoxFlat`, `AudioStreamPlayer(3D)` and `AudioBusLayout`, `GPUParticles3D`/`CPUParticles3D`/`ParticleProcessMaterial`, `Environment`/`PanoramaSkyMaterial`, and "Resources" (script classes). Defaults were measured with the prebuilt 4.7 binary (a headless script printing `new()` values). No Godot source was read.
- Animation (5.5): the class reference for `AnimationPlayer`, `AnimationLibrary`, `Animation` (track types, `InterpolationType`, `LoopMode`), `AnimationTree`, every `AnimationNode*` (OneShot `OneShotRequest` and `MixMode`, StateMachineTransition `SwitchMode`/`AdvanceMode`), `Curve` (`TangentMode`), `Expression`, `SkeletonIK3D`, `LookAtModifier3D` and `SkeletonModifier3D` (`BoneAxis`); ADR-0280/0282 for the engine side; the `anim_tree` capture of the sample; where the reference is silent (the 5.5 mutation sweep), defaults and behaviour measured with GDScript on the prebuilt Godot 4.7.2 binary (`ClassDB` defaults, a live tree's parameters, track interpolation, Start-transition choice, look-at limits, bone parent order). No Godot source was read.
- Post-processing (M16 16.7c): the class reference for `Environment` (glow, tonemap, adjustments; defaults from stable docs: glow off, Screen blend, intensity 0.3, linear tonemap), `CameraAttributes`, `CameraAttributesPractical` and `CameraAttributesPhysical`. No Godot source was read.
- Licence evidence (5.13): the Godot docs' "Making plugins" (`plugin.cfg` keys) and "Complying with licenses". No Godot source was read.

## Status
M5 5.2 (readers), 5.4a (nodes, physics, instancing, scripts), 5.4b (project settings, `.import` params, materials, every shape, the inventory `import.scan` counts), 5.6 (navigation, UI and themes, audio and buses, particles, environment, data resources), 5.5 (animation, skeleton modifiers), 5.13 (licence evidence). `NavigationLink3D`, rich text and bus effects stay unmapped and reported.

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
