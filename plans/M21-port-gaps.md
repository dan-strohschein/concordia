# M21: Port gaps, the Unreal way
Status: **In progress** (21.0 2026-12-09; built and merged by 2026-12-10: 21.1–21.10, 21.12, 21.13, 21.14a/b, 21.20, 21.5b; 21.21 built 2026-12-10; 21.15 merged 2026-12-11 (#527); 21.19 merged 2026-12-11 (#528); 21.18 built 2026-12-11; 21.16 built 2026-12-11; 21.11 moved to the end of the milestone by the author's decision of 2026-12-09). **Not test-first:** by the author's order (2026-12-08), each step is built first, then its tests (quality, acceptance and performance) are written and run at the end of that step, before its PR · Depends on: M5 (the Godot importer, interchange v1, `concordia-translate`), M4 (render, material graph ADR-0386), M11 (Sparx), M12 and M13 (animation), M19 (cooked shaders; M19 now runs after M21 by the author's decision of 2026-12-11, so M21 compiles shaders on the dev machine and M19's shader inventory covers M21's features), M20 (the clip format) · Detail level: **Refined (21.0)** · Estimated effort: ~70–85 agent-days, run as parallel streams

> Added on 2026-12-09 by the author's decision. ADR block 0440–0459.

## Goal & context
A whole-project Godot import of the reference port (2026-12-08; details in `private/`) found three bugs that stop an import outright and nine engine gaps (`plans/later-backlog.md`, "Urgent bugs" and §15). M21 fixes them, building every gap the Unreal way (clean room, from Epic's public documentation), so the port can reach modern AAA isometric-ARPG fidelity rather than its Godot look.

The author's decisions (2026-12-08 and 2026-12-09):
1. **One milestone, in waves**, with one gate at the end.
2. **M20 20.15** (the `m20_blueprint` gate and ADR-0422 Accepted) waits as a backlog TODO (§13).
3. **Enemy AI round two** (§14) follows M21.
4. **Not test-first.** Each step is built first; its tests come at the end of the step.
5. **DRY and SOLID are mandatory.** Before writing any function or type, search for existing code and extend or refactor it. Every PR says what it reused.
6. **Parallel streams.** Independent steps run as subagents in their own worktrees, with their own PRs. The lead merges them in wave order.

The order follows the port's own usage, counted over its source (the counts are kept in `private/`). Shader materials, inline meshes and content generated at run time dominate. Decals and billboards are rare.

## Scope / Non-goals
- **In scope:** the three import bugs; the nine §15 gaps; the importer mappings each gap unlocks.
- **Non-goals:**
  - an exact Godot look (Photon, physical units and the M16 post stack aim past it; a compatibility mode only if the author asks);
  - porting the port's editor-only tool scripts;
  - compiling shaders on the player's machine (shader source is extracted and precompiled, as in Unreal and M19).

## Phases
**Wave 0: the import completes and reports truthfully**
| Step | What |
|---|---|
| 21.0 | This plan, ADRs 0440–0443 (Proposed), README and backlog rows |
| 21.1 | A text `.gltf` with external buffers and images: a byte-aware external-references hook on `Importer`, implemented for glTF; the referenced files are planned and staged |
| 21.2 | `.gdignore` folders and nested `project.godot` folders are skipped and reported Info. A repeated output path becomes a Blocked entry naming both sources |
| 21.3 | One failing asset becomes a Blocked entry; the report is always written |

**Wave 1: the imported scenes draw, move and play**
| Step | What |
|---|---|
| 21.4 | Inline ArrayMesh surfaces become generated meshes; primitive meshes become parametric built-in meshes |
| 21.5 | Skinned meshes and AnimationPlayer / AnimationTree are wired for playback (`Skinned`, `AnimPlayer`, `AnimGraphPlayer`) |
| 21.6 | The inactive state (ADR-0442): hidden and tick-disabled entities. Godot's `visible` and `process_mode` map onto it |
| 21.7 | Gamepad input with Enhanced Input semantics (ADR-0442): buttons, axes, dead zones, remapping; joypad bindings are kept on import |

**Wave 2: content made at run time** (ADR-0440)
| Step | What |
|---|---|
| 21.8 | A transient asset registry owned by the play world, read through `AssetSource`, released with the world |
| 21.9 | Script commands for runtime meshes (Dynamic Mesh), lights and Dynamic Material Instances; the Godot API map gains them |
| 21.10 | Per-instance parameters (Per-Instance Custom Data); Godot's `instance uniform` and `INSTANCE_CUSTOM` map onto them |
| 21.11 | Instanced Static Mesh: an instance buffer scripts can write, culled per instance; MultiMesh maps onto it |

**Wave 3: materials, led by the gdshader path** (ADR-0441)
| Step | What |
|---|---|
| 21.12 | Additive and premultiplied blending; per-material cull and depth state |
| 21.13 | The vertex stage and World Position Offset; shadows, VSM, motion vectors, meshlet bounds and the BLAS follow it |
| 21.14 | The Slang material (a checked escape hatch) and translating `.gdshader` to Slang, mechanical where it maps, with `NeedsAgent` hints where it doesn't; constant shader strings in scripts are extracted and precompiled |
| 21.15 | SceneColor and SceneDepth |
| 21.16 | A toon / custom-lighting slab in Substrate (the answer to Godot's `light()`, beyond Unreal) |
| 21.17 | Sky and fog material domains |

**Wave 4: world-space extras**
| Step | What |
|---|---|
| 21.18 | Decals, clustered in the forward pass, with a Decal material domain |
| 21.19 | Billboard and Text Render components, depth-tested, using the UI glyph atlas |

**Wave 5: property animation and the importer's tail**
| Step | What |
|---|---|
| 21.20 | Property tracks (ADR-0443): one reflected-property curve evaluator, shared with M25a's cinematics; a property-track section in `.clip.ron`; Godot value and non-bone transform tracks map onto it |
| 21.21 | Particle scale and alpha curves and ring emission (`spawn_ring`); RichTextLabel; StyleBoxFlat `border_blend`; trail addons reviewed |
| 21.22 | Niagara-sourced effects: better mapping of their GPUParticles3D output, and, if the exports are provided, a Niagara-JSON → Sparx importer |
| 21.23 | The gate `tests/gates/m21_port_gaps.rs`; ADRs Accepted |

## Parallel streams
- **I, importer** (`concordia-import-godot`, `concordia-interchange`): 21.1 → 21.2 → 21.3 → 21.4 → 21.5 → 21.21. The importer half of 21.6 and of 21.14 also stays here, because these steps share `lower/entity.rs`.
- **E, engine runtime** (`concordia-input`, core, scripts and WIT, assets): 21.7 starts first; then 21.6; then 21.8 → 21.11.
- **R, render and materials**: 21.12 and 21.13 start during wave 1; then 21.14 → 21.19.
- **A, animation**: 21.20, alongside wave 2 or 3.
- **Limits:**
  - at most three implementation agents plus one check-runner at a time;
  - builds through `cgate`;
  - at most 55 GB of RAM and at least 100 GB of disk free;
  - two streams never edit the same file.

## Milestone gate
`just gate M21` runs `tests/gates/m21_port_gaps.rs`. A fixture Godot project uses every M21 feature:
- external-buffer glTF;
- a nested project;
- ArrayMesh and primitives;
- animation players;
- hidden nodes;
- gamepad bindings;
- a script that builds a mesh, a material and instanced scatter at run time;
- shaders with `vertex()`, additive blending, depth and screen reads, `light()`, and a sky;
- a decal, a Label3D, and a value track.

It must import with no Blocked entries and play headless, with golden checks on the materials. A re-import of the real port at each wave's end tracks its report counts in `private/`.

## Verification (each step)
- **Tests:** the step's own quality, acceptance and performance tests, written after the build and run green.
- **Code checks:** `cargo fmt` and `cargo clippy --workspace --all-targets --all-features -- -D warnings`; nextest on the affected crates.
- **Editor checks:** `pnpm lint` and vitest where the editor is touched.
- **Screenshots:** for each visual step, in `target/m21/<step>`.

## Risks & mitigations
- **The gdshader translator is the largest single risk.**
  - Translation stays mechanical only where the shading language maps directly; everything else is `NeedsAgent` with a precise hint.
  - The Slang material is the escape hatch for anything left.
- **World position offset touches every geometry pass.** It lands as its own step, before the scene reads, and is tested per pass (shadow, VSM, velocity, culling).
- **Runtime content must stay deterministic for replay.** Script commands are journaled like every other script output (ADR-0062); transient assets are keyed by world and command order.

## ADRs to write (block 0440–0459)
- **0440 content made at run time:** transient assets, the script commands, instancing and per-instance parameters.
- **0441 material model extensions:** blend and render state, the vertex stage, the Slang material and shader translation, scene reads, the custom-lighting slab, domains, and decals.
- **0442 entity active state and gamepad input.**
- **0443 property tracks**, with one evaluator shared with M25.
- **0444 billboards and 3D text** (Proposed, 21.19): sprites and text as ordinary draws facing the camera, text through the UI's glyph atlas.

## As built

- **21.9** (#509, finished in this PR):
  - Scripts make meshes, material instances and textures through the WIT `assets` interface; lights are spawned `PointLight`/`SpotLight` entities.
  - Finished afterwards: every stepping path (`Engine::step_play`, `step_play_observed`, so replays, AI and graph stepping) now runs the `after_sim` hooks, so queued script assets apply.
  - Made meshes without tangents get MikkTSpace tangents: `generate_tangents` moved from `concordia-import-model` to `concordia-assets` (one implementation) and errors instead of panicking on mismatched streams.
  - `MeshArrays::indexed` and `MeshBuilder::index` / `generate_tangents` complete SurfaceTool; Godot light energy converts at the importer's 1000 lm per unit. The map's `SurfaceTool.index`, `generate_tangents` and `Light3D.light_energy` are Mapped.
  - Multi-surface meshes (this follow-up): the SDK's `SurfaceMesh` keeps one transient mesh per surface, each with its own material, the importers' layout (glTF primitives, Godot surfaces); `show` draws surface 0 on the entity and surface i on a child `surface <i>`, so the host, registry and renderer are unchanged. Per-surface replace, patch and material, and `release` of every surface. The map's `Mesh.get_surface_count`, `surface_set_material` / `surface_get_material` and `MeshInstance3D.set_surface_override_material` (and its getters) are Mapped; `ArrayMesh.surface_update_vertex_region` is Partial (typed streams, not raw bytes). An instance spawned in the same run can't take surface children until a later run (its id isn't known yet).
  - `BaseMaterial3D.blend_mode` MUL maps onto Modulate (21.12b); SUB stays Partial.
- **Test-suite repairs found while checking 21.9:**
  - the nine MCP-session tests that "hung" were building the workspace binaries inside their time limit: a nextest setup script (`workspace-bins`) now builds them once first;
  - the M0 tool count and the M6 pins now include M18's `project.info`, `scene.close`, `file.read` and `file.write` (#450, #456);
  - the M3 fixture's `team.toml` follows #445's protected paths; the tech-artist tool budget fits again; `uv_sets`' tracer tolerance lives in `tolerances.ron`; the agent guide covers `asset.transient_*`;
  - setup the full suite needs: `just wasm`, `just native-fixtures`, `just lamplight-build`, `just gltf-assets`, and the Vulkan environment for GPU tests.
- **21.12b** (Modulate, #516): `AlphaMode::Modulate` (Unreal's Modulate, Godot's `blend_mul` / BLEND_MODE_MUL): the unlit colour faded by alpha multiplies what is behind (`lerp(1, colour, alpha)`, faded toward 1 by the fog in front), casts no shadow. The RHI gains `BlendMode::Multiply` and one backend-neutral factor table (`BlendMode::factors`) that Vulkan and Metal translate; both path tracers pass the surface and tint what is behind. Interchange 1.18 (`IxAlphaMode::Modulate`); Unreal's BLEND_MODULATE maps onto it. Godot's subtract stays Approximated: Unreal has no such mode and the path-tracer oracle can't represent negative light (the port uses it in one 3D shader).
- **21.5 follow-up** (auto exposure, #517): two bugs behind 21.5's black or drifting captures.
  - Unlit pixels (empty background) were metered as the darkest bin, so a small subject over a void pinned the exposure at `min_ev100` (blown out). Zero luminance is now not metered, in the CPU reference and `exposure.slang` alike; a frame with nothing lit keeps its exposure.
  - The renderer applied `target_ev100` (the calibration and clamp) twice, once on reading the meter and again each adaptation step. Priming landed on the target, then each frame drifted another `calibration_ev`, toward `min_ev100` when nothing was metered.
  - The keyframe preview test now uses a manual camera: it compares poses pixel for pixel, and it only passed before because the meter was pinned.
- **21.5b follow-up** (import keys, this PR): an importer whose output depends on its file's path or asset id says so (`Importer::keys_on_identity`), and both join its import key, so identical files never share output. The clip importer opts in (two scenes' identical sampled clips played the first's), and so do the glTF, FBX and OBJ importers (prefabs and materials name the stem and reference their own sub-assets), the VFX module importer (name from the path) and plugin importers (they see the path).
- **21.8 follow-up** (texture regions, #520): a transient texture's region update uploads only its rectangle. The registry remembers region updates as it does mesh ranges (`texture_changes_since` → the `TextureChanges` rectangle covering them; a whole replace still forces a whole re-send); the renderer ships a `Patch::Texture` holding just that rectangle's bytes (`TextureRegion::of`) and copies it with `CopyBufferToTexture`'s new `region: Option<Rect>` (`None`: the whole mip, as every earlier caller). One shared check, `check::buffer_texture_copy`, now validates both copy directions on Vulkan and Metal (the Metal encoder is written by analogy and compiles only on macOS). `render.stats` gains `frame.asset_upload_bytes`.
- **21.8 finished** (this PR): GI drops a released mesh (`Technique::forget_mesh`: the probe scene's proxy, Photon's distance field, cards and proxies, pending meshes; `GiScene::remove_mesh` keeps the other proxies' indices); `Renderer::forget` calls it. The leak report is returned too: `asset.transient_list.leaked` lists what the last stopped session never released (kept with `Engine::insert_state`). Recording: scripts turn it off for regenerated content (`RunCtx::set_recording`, 21.9); API callers stay recorded so replays reproduce them.
- **Importer cleanup of 21.1–21.3** (cleanup PR):
  - 21.1: OBJ names its companions: the `mtllib` files, and (through the new `Importer::nested_companions`, read lazily by `Importer::all_companions`) the textures each `.mtl` names, relative to the OBJ as its import reads them; absolute names and ones climbing out are left to the import's warning. They are keyed, watched and staged like a `.gltf`'s. The OBJ importer is now an `OutlineReader` too (`OutlineReader::outline_at` gives it the file's stem), so a Godot scene that instances an `.obj` imports it with its `.mtl` and textures (fixture `godot/external_obj`).
  - 21.2: the summary's `entities` follows the scenes and prefabs left after a clash (`PlanSummary::count_entities`).
  - 21.3: `concordia import <format>` prints one `  blocked: <where>: <why>` line per Blocked entry under its counts.
- **Multi-surface imported models** (cleanup PR): an instanced model's mesh with several surfaces is an `IxMeshGeometry::Model` naming them (interchange 1.19); lowering draws the first on the node and each further surface on a `<name>_surface_<k>` child (skinned children share the model's skin), as script meshes do (#519). MultiMesh instances still draw the first (21.11).
- **21.6 cleanup** (inactive-state leftovers of #503, cleanup PR):
  - Sparx's `vfx.triggers` and cloth's `cloth.step` are exclusive systems, so they now filter `Without<InactiveInHierarchy>` like `integrate_velocity` and tweens: an inactive effect keeps its `VfxRuntime` unadvanced and drops bursts sent to it, an inactive wearer keeps its live cloth unsolved, and both carry on (no restart) when active again.
  - `component.add` and `component.remove` take the optional `world` (`"play"`: the running simulation, unjournaled, logged), as `component.set` / `patch` do; one `write_play` serves all four. The M6 pins record it as a `DELIBERATE` change; the editor's generated params gain `world`. The audio test now checks an emitter is heard again once `Inactive` is removed. The MCP core tool hash is re-pinned and the role tool budget raised to 100k (ADR-0073 amendment; the tech artist reached 55.0k).
  - Unreal: a scene component hidden in game (`hidden_in_game`, or `visible` false) imports hidden (`IxNode.visible`, lowered to `Hidden`; a root component's hides its actor). Entities inherit hiding and Unreal components don't, so a hidden component with shown components or actors attached is `Approximated`. Bundle 1.3 carries no actor `bHidden` and no tick flags, so nothing maps to `Inactive` from Unreal yet: that needs exporter fields (a bundle 1.4). A tick-disabled actor that is still drawn should stay active (Unreal still draws it and it collides); only hidden and tick-disabled together is `Inactive`.
- **Courtyard golden is stale** (found in the cleanup PR): #517's exposure fix leaves the M5 Unreal courtyard uniformly a little darker (FLIP mean 0.081 against 0.01, on main too); the new frame is the correct one. Goldens bless only on Metal (D4), so it waits for a Metal re-bless.
- **21.20 follow-up** (tracks past the player's scene, interchange 1.20): measured on the reference port first (counts in `private/`): the dropped tracks were not paths into instanced models (those already resolve, since instanced scenes and models are flattened into the scene) but tracks naming nodes the scene lacks, and material colour tracks.
  - A track whose node the scene lacks is kept for the properties every node has (`position`, `scale`, `quaternion`, `visible` and the transform tracks), `Approximated`: it resolves by name when the clip plays, as Godot's does. Properties whose field depends on the node's type stay `Dropped`, naming why.
  - Material parameter tracks (`IxAnimProperty::MaterialParameter`) write the node's `MaterialParams` (21.10): `instance_shader_parameters/<name>` keys the node's value of an `instance uniform` its materials declare (sRGB colours made linear); `surface_material_override/<i>:albedo_color` and `material_override:albedo_color` (and one channel) become a per-instance base colour that the material declares (`IxMaterial.instance_parameters`, default the material's colour, `Approximated`: Godot changes the shared material). The node gets a `MaterialParams` holding the default (`map/animated_params.rs`). Other material properties, material swaps, and materials from models or translated Slang are reported `Dropped`.
- **21.13 follow-up** (vertex colour, #524): materials read the mesh's vertex colour through `input.vertex_color` (Unreal's VertexColor; `out`, `rgb`, `a`), white for a mesh without one. The renderer uploads a colour stream only for meshes that have one (`GpuMesh::colors`, else `NO_BUFFER`, read as white), carried by the draw, caster and VSM page pushes and the meshlet mesh row, so the forward pass (M1 and meshlet paths), the vertex stage (World Position Offset) and cut-out and blended casters see it; the CPU oracle and both path tracers interpolate the same corners (`Scene::colors`; the GPU tracer packs them only when some mesh has colours). Every importer already kept colours (glTF `COLOR_0`, OBJ, Godot ArrayMesh, script `SurfaceMesh`). The gdshader translator maps `COLOR` to it with no note (a `vertex()` write passes through to `fragment()`), and the stand-in follows it (`input.vertex_color`) unless `vertex()` writes `COLOR`.
- **Shader matrices follow-up** (model/view/projection, #525): shader graphs and Slang materials read the drawn instance's world matrix and normal matrix, the camera's view and projection and their inverses, and the viewport in pixels (`ShaderIn::model`, `model_normal`, `view_matrix`, `inv_view_matrix`, `projection`, `inv_projection`, `viewport`; identity and 1×1 by default). The renderer's `shader_cx` takes the `Instance` (casters carry its index), and the `Frame` block gains the projection, its inverse and the inverse view; the CPU tracer and the GPU tracer's header read the same (`ViewInputs`, `SceneBuilder::viewport`, `scene_from_world_at` with the capture's size). New nodes: `input.object_world_position` (ObjectPositionWS), `input.camera_direction`, `input.view_size` (ViewSize) and the `transform` family (`object_to_world`, `object_to_world_vector`, `world_to_view`, `world_to_view_vector`, `view_to_world_vector`); CameraVectorWS is `input.view`. The gdshader translator maps `MODEL_MATRIX`, `MODEL_NORMAL_MATRIX`, `NODE_POSITION_WORLD`/`VIEW`, `VIEW_MATRIX`, `INV_VIEW_MATRIX`, `PROJECTION_MATRIX`, `INV_PROJECTION_MATRIX`, `VIEWPORT_SIZE` and `CAMERA_DIRECTION_WORLD` exactly with no note; `fragment()`'s `VERTEX`, `NORMAL`, `TANGENT`, `BINORMAL`, `VIEW` and `LIGHT_VERTEX` are true view space and `MODELVIEW_MATRIX`/`MODELVIEW_NORMAL_MATRIX` are the real products; a model-space `VERTEX` change goes through the node's matrix. Writing `MODELVIEW_MATRIX` (billboards) stays `NeedsAgent`: the vertex stage only adds a world offset and can't take a replaced model-view (its normals and motion vectors would not follow), and screen positions (`FRAGCOORD`, `SCREEN_UV`) stay 21.15's.
- **21.21** (the importer's tail, interchange 1.21):
  - Particles: Sparx gains `spawn_ring` (24th built-in: uniform over an annulus around an axis, with a height; CPU mirror and GPU parity test) and template v6 (the prelude's `sparx_basis`, now shared by `init_velocity_cone`). Godot's ring emission, `emission_shape_scale`, `scale_curve` / `scale_amount_curve` (a `Curve`'s Hermite segments sampled through `concordia_anim::curve`) and `alpha_curve` (multiplied into the colour ramp) map; ramps and curves past two end keys lower to one Sparx `Curve` argument for both ends of `color_over_life` / `size_over_life` (reused: no new over-life module). Also `material_override`, `cast_shadow` (shared with meshes), `particle_flag_align_y` (velocity facing), `angle_min/max` (`init_rotation`) and turbulence (`curl_noise_force`, `Approximated`). Still `Dropped`, each with its reason: radial and orbit velocity, velocity limits, hue variation, collision, sub-emitters, attractors.
  - UI: `RichTextLabel` BBCode (`[b] [i] [u] [s] [color] [font_size] [url] [center] [lb] [rb]`) becomes styled runs; `TextRun::strikethrough` and `TextBlock::decorations` (was `underlines`) in `concordia-ui`; links draw as text (`Approximated`). `StyleBoxFlat.border_blend` is `Border::blend` (`ui.slang` flag 2: the border fades into the fill); a `StyleBoxTexture` panel is a nine-patch. `LabelSettings` size and colour, a fixed-size box's `scale` (footprint, `Approximated`), `TextureRect.expand_mode`, `Marker3D` and editor `metadata/_*` map.
  - The trail addon (`proton_trail`, MIT, one scene in the port): a script `Node3D` with two `Marker3D`s (top and bottom) that builds an `ImmediateMesh` strip from samples of their positions, each living `life_time` seconds, smoothed, its material's UVs running new to old. A mapping would be an interchange trail component lowered to a Sparx `Ribbon` emitter: `PerDistance` spawns at `resolution`, `init_lifetime` = `life_time`, width = the markers' distance, `RibbonFacing::Axis` along their direction (exact only while the node doesn't turn), `RibbonUv` stretched; its material is a `ShaderMaterial`, so it needs 21.14b's translation to be a ribbon material. Not small (a schema component, recognising an addon script by path, the facing gap); not built.
  - Port counts before and after are in `private/`.
- **21.15** (SceneColor and SceneDepth, #527):
  - Graphs: the pixel-only `scene` family (`ops/scene.rs`): `scene.screen_uv` (ScreenPosition, 0..1 from the top left), `scene.pixel_position`, `scene.color` (SceneColor at `uv`, default the pixel's own, + `offset`: exposed linear HDR), `scene.depth` (SceneDepth, linear view depth), `scene.pixel_depth` and `scene.depth_fade`. `ShaderIn` gains `pixel`; the CPU reads the scene through `SceneSource` (`eval_in`, `MaterialProgram::driven_in`; `NoScene` is black at the far plane), the GPU through `IShaderData::scene_color/scene_depth`. Slang materials call the same two methods; `ShaderProgram::scene_reads` finds them in graphs and code.
  - Only translucent materials (Blend, Additive, Premultiplied, Modulate) may read colour or depth: an opaque or masked reader is `MaterialError::SceneRead` at `alpha_mode`, as in Unreal.
  - Render-graph placement: the renderer folds the frustum-visible draws' reads. Depth reuses the prepass depth Sparx's soft particles read (a reader turns the prepass on). Colour is copied only when a visible material reads it: the forward pass's opaque part (`forward`, or `forward_late` when split around the HZB) ends without the translucent draws and keeps its targets, `forward.scene_color` copies the resolved HDR at internal size, and `forward.translucent` then draws the translucent draws, the grid and the overlay sampling it. Without a reader the frame is unchanged. The frame block's last row holds the two bindless indices; only blended forward fragments get them (shadows, prepasses and card captures read black and the far plane).
  - M1 and meshlet paths: meshlet draws are opaque by construction (blended meshes stay on M1), so the meshlet buckets are in the copy and the prepass depth exactly like M1 opaques; every reader is an M1 draw.
  - Oracle: the CPU path tracer reads the scene on the camera's own path: SceneColor is the radiance along the camera's ray through the read point from the surface's depth on; SceneDepth the first opaque (or passing cut-out) hit's device depth. The GPU tracer has no recursion, so `render` traces scenes with readers on the CPU. **By design the raster copy excludes other translucents** (as Unreal's); the oracle includes them, so they agree wherever only opaques are behind.
  - The gdshader translator maps `hint_screen_texture` and `hint_depth_texture` reads (`texture`, `textureLod`, `textureGrad`, `textureProj`, `texelFetch`, `textureSize`), Godot 3's `SCREEN_TEXTURE`/`DEPTH_TEXTURE` (noted), `SCREEN_UV` and `FRAGCOORD`; `PROJECTION_MATRIX`/`INV_PROJECTION_MATRIX` carry Godot's Vulkan y-flip so its NDC-to-linear depth idiom is exact. A scene reader is drawn Blend, as Godot draws it transparent. Approximated: `textureLod` above level 0 (the copy has no mips). NeedsAgent: `hint_normal_roughness_texture` (no such buffer), Godot 3's depth linearisation. `POINT_COORD` is Dropped. The `heat_haze` fixture now translates completely with a matching stand-in.
  - Not covered: Sparx sprite materials run no shader graphs, so particles can't read the scene; reading the copy at a coarser level (Godot's blurred screen mips).
- **21.19** (billboards and 3D text, interchange 1.23, ADR-0444 Proposed, #528):
  - `Billboard` (texture or material, region, size or `fixed_size`, pivot, offset, `Facing::{Camera, AxisY, Fixed}`, tint, `AlphaMode`, shaded, double-sided, depth test, shadows) and `TextRender` (text, em size, raster resolution, colour, alignment, the same drawing state), in `concordia-render-types`.
  - They are ordinary draws: extraction records `SpriteItem`s and each renderer places them for its camera with the shared `sprite::Sprites` (the GPU in `frame()`, so editor views work; the path tracer in `scene_from_world_with`), so culling, translucent sorting, shadows, fog and the tracers need nothing new. Derived materials, glyph meshes and atlas pages are content-keyed generated assets served by `GeneratedSource`; the GPU forgets generated meshes and pages unused for 120 frames.
  - Text is shaped and rasterized by the UI's own `shape` and `GlyphAtlas` (`concordia_ui::WorldText`, the `TextLayout` the app injects into the renderer and the path tracer), drawn as depth-tested glyph quads, not through the world-root UI pass (no scene depth, no sorting, invisible to the tracer). `GlyphAtlas::quad` now serves both the draw list and 3D text.
  - Godot: `Sprite3D` (size from the image's pixels × `pixel_size`, region and frames, `billboard`, `modulate`, `centered`/`offset`, `shaded`, `double_sided`, `no_depth_test`, `fixed_size`, `alpha_cut`, `cast_shadow`) → `Billboard`; `Label3D` (text, `uppercase`, `font_size`, `pixel_size`, `modulate`, alignment, the same state) → `TextRender`. Reported: the outline, fonts, autowrap, vertical alignment, flips, X/Y axes, opaque-prepass and hashed alpha cuts; a sprite without an image file draws nothing, as in Godot. The API map has `Sprite3D.new`, `Label3D.new` and their common properties.
- **21.18** (decals, interchange 1.24; 1.22 unused): Unreal's deferred decals applied as clustered forward decals (id's Doom 2016 talk).
  - `Decal` (render-types): a box from the entity's transform and `size`, projecting its material along the entity's −Y (U +X, V +Z), with `sort_order`, `albedo_mix`, `modulate` (alpha scales coverage), `emission_energy`, the angle fade (`normal_fade`, against the projection axis), the top and bottom fades and an optional distance fade; `NoDecals` keeps a mesh out. `DecalProjector` is the one CPU definition (box, UV, tangent frame, fades, shader rows).
  - The Decal material domain (ADR-0441 item 7): `Material.domain` (`Surface` default, or `Decal`: one slab, no graph or Slang); `builtin:material/decal`. A decal writes base colour (by coverage × albedo_mix), roughness and metallic (with a metallic-roughness texture), the normal (with a normal texture), occlusion (with an occlusion texture) and emission. `DecalLayer` / `MaterialProgram::decaled` (CPU) and `decal.slang` (GPU) are line-for-line twins.
  - Renderer: `decals::pack` sorts, caps (4096) and refuses bad decals once per entity; the light `ClusterCuller` bins them in a second dispatch (ascending indices = sort order; overflow joins the cluster warning). Both raster paths apply them in `load_closure` before lighting, skipping blended materials and `NoDecals` (lod bit 32). A frame without decals uploads, dispatches and loops nothing. `render.stats` reports `decals` / `dropped_decals`.
  - Path tracers: `SceneBuilder::decal`; the CPU applies them in `Shading::at`, the GPU in `load_slab` from the same `decal.slang` (header row 34), in a `PT_DECALS` kernel variant compiled only for scenes with decals (the code otherwise doubled every graph kernel's compile). Neither traces decal normals or occlusion, as for surfaces.
  - Import and scripts: `IxComponent::Decal` lowers to `Decal`, and a material a decal names lowers in the Decal domain (graphs, Slang and coats `Approximated`); the Godot importer maps the `Decal` node (its four textures become one shared material). The translate map maps `Decal.new` and its properties (`cull_mask` Partial: no decal layers); the procgen guest spawns one.
  - Tests: render (colour and fade against the oracle on M1 and both meshlet paths, sort order, angle fade, the normal map in the `normals` view, `NoDecals`, a refused surface material, a release-only perf bound with 128 decals over every pixel), path tracer (both backends against the oracle, sort order, `without_decals`, GPU following the CPU sample for sample on a lit textured decal, refusal), interchange and Godot mapping, translate, and the procgen guest's spawned decal drawn.
- **21.16** (a custom-lighting slab, ADR-0441 item 6; no interchange version change):
  - `Slab.light: Option<LightModel { diffuse, specular, rim }>` (concordia-assets `material_light.rs`): diffuse `Lambert`, `Wrap { wrap }`, `Toon { bands, smoothness }`, `Ramp { texture }`, `Function` or `None`; specular `Ggx`, `Toon { size, smoothness }`, `Function` or `None`; an optional `Rim { strength, power, tint }`. Per light: `diffuse × base × (1 − metallic) + specular + rim`. A custom-lit slab can't carry haze, fuzz, subsurface or thin film (its 11 light words reuse those rows, so `CLOSURE_ROWS` is unchanged); a `Function` term must be driven.
  - The light function: the graph targets `light.diffuse` / `light.specular` are `Stage::Light`, run once per light by `shader_light` over a `ShaderLight` (direction, colour, attenuation, directional flag, normal, albedo, roughness, metallic, specular) read through the `light.*` nodes, which are refused elsewhere; pixel-only nodes are refused there. Slang materials declare those drives and define `material_light(cx, p, li, o)`; the import compile checks it (`check_light`).
  - Contract: `light.color` is Godot's `LIGHT_COLOR` (a Lambert surface reflects N·L × colour × attenuation / π); attenuation is distance (inverse square included, not clamped), cone and shadow. Ambient, GI, the environment, emitters and bounces use the slab's BSDF by design; only scene lights go through the model.
  - Parity: `MaterialProgram::eval_light` is the oracle; `material.slang`'s `custom_light` mirrors it term for term. Forward: a shape with a custom-lit closure compiles with `SHAPE_LIGHT` (and `SHAPE_LIGHT_FN` with a light function), applying each light's colour and attenuation per closure; without them the shader is unchanged. Tracers: the CPU's direct light uses `eval_light` (a coloured shadow tints the light's colour); the GPU's `RUN_LIT` mode runs in a `PT_CUSTOM_LIGHT` kernel variant (the graph light function via `run_light`). Ramps are read clamped to their edge texels.
  - Godot: `light()` becomes `material_light`; `DIFFUSE_LIGHT +=` / `SPECULAR_LIGHT +=` drive the light targets, `LIGHT`/`NORMAL`/`VIEW` in view space as in `fragment()`, `LIGHT_COLOR`, `ATTENUATION`, `ALBEDO`, `ROUGHNESS`, `METALLIC`, `SPECULAR_AMOUNT`, `LIGHT_IS_DIRECTIONAL`, `UV`, `SCREEN_UV`, `FRAGCOORD`. Reading or overwriting an output and `BACKLIGHT` are Approximated; a `light()` that samples textures, reads varyings, discards or doesn't lower is NeedsAgent and the surface keeps standard lighting. Interchange makes the base slab `Function`-lit by the drives (`LightModel::by_function`). The stand-in follows Lambert, so the corpus's toon fixture is now Approximate.
  - Tests: CPU presets and validation (concordia-material `custom_light`), the light stage (material-graph `light`), GPU against the oracle for a toon ramp under the sun and a point light, rim + wrap, bands, a graph and a Slang light function (render `materials custom_light::*`; worst 0.77 of 1.2 sRGB steps), the import compile of a light function, no `SHAPE_LIGHT*` and no `shader_light` for plain and graph-only materials (`shape.rs`), both tracers against the oracle and a plain slab unchanged beside a custom-lit one (pathtrace `custom_light`), Godot translations (cel bands, rim, wrap, NeedsAgent texture, varying and discard, approximated reads) and interchange lowering.
- **Open, for their steps:** 21.13's meshlet WPO and undisplaced debug views; 21.4's blend shapes, `.res` and `.obj` Mesh resources; material tracks other than `albedo_color` and instance parameters (emission, shader-material uniforms, `modulate`); 21.21's proton-trail mapping (above), per-run fonts and outlines/shadows on text, UI rotation, the UI golden for a blended border (blesses on Metal); 21.19's text outline (the atlas holds coverage only; a dilated second raster is needed) and the material-channel option to read glyph pages as R8 coverage instead of RGBA8; 21.18's decal materials with a shader graph or Slang (refused; a CPU bake to textures would let them in), decal layers (`cull_mask`), decals on translucent surfaces. 21.16's light models on the meshlet path untested against the oracle (the same fragment shader), local lights' coloured (translucent) shadows applied after a custom light model rather than inside it, and a CPU stand-in that follows `light()` (the translator's is Lambert).

