# M24: Advanced Capabilities (morph targets, faces and lip sync, ragdolls, terrain, world partition, Gaussian splats)
Status: Planned (author decision, 2026-12-30; ADR-0560 Proposed) · Depends on: M1 (Jolt, glTF), M2 (animation, FBX, navigation), M4 (meshlets, virtual shadow maps, path tracer), M9 (Photon), M12 (rigs), M13 (animation graphs), M19 (the cook and the pack), M21 (`HeightField` colliders, level streaming), M22 (what a server owns) · Detail level: **24.1 and 24.2 refined 2026-12-30; the rest outline** · Estimated effort: ~21–29 weeks of work, less in calendar time because four streams run in parallel (rough until 24.0)

> Added on 2026-12-30 by the author's decision: six features the README's comparison table marks as planned, gathered into one milestone. ADR block 0560–0579. **Runs before M25** (author, 2026-12-30), because M25a needs its faces. Morph targets and lip sync moved here from M25a (its 25a.5 and 25a.6).

## Goal & context
Close six gaps between Concordia and the large engines, each usable by an agent over MCP and each shown in one sample scene.

| Feature | What exists today | What is missing |
|---|---|---|
| Morph targets | glTF weight channels import (`ChannelPath::Weights`) | Sampling skips them; no mesh deltas, no GPU pass |
| Faces and lip sync | Aim and look-at rig units (M12) | Visemes, expressions, a lip-sync track |
| Ragdolls | Jolt bodies, skeletons, kinematic attachment (M21) | Joints of any kind; the shim wraps none |
| Terrain | `HeightField` colliders; imported landscapes become fixed chunks with up to four paint layers | A terrain asset, levels of detail, sculpting, painting |
| World partition | Scripts stream whole scenes in and out (ADR-0450), loaded in one step | Cells, automatic loading by distance, background loading, budgets |
| Gaussian splats | Nothing | Import, sorting, drawing, depth and lighting rules |

## Scope / Non-goals
**In scope:** the six features, their Engine API methods and MCP tools, importer mappings where a source engine has the same thing, packaging, and a sample.

**Not in scope** (these stay where they are)
- Motion matching, full-body IK and muscle-driven animation (backlog §12).
- Vehicles. The joints built here are a base for them (backlog §12).
- Foliage and water (backlog §12).
- Data layers and merged far-field meshes, HLOD (backlog §1).
- Training splats from photos. Users bring trained files.
- Dialogue lines, subtitles and the cinematic timeline (M25a).
- Any API-keyed service (rule zero).

## Crates & directories
**New** (names confirmed at 24.0)
- `crates/concordia-face`: face maps, viseme tracks, the face in play and lip sync.
- `crates/concordia-terrain`: the terrain asset, tiles, levels of detail and edits.
- `crates/concordia-partition`: cells, streaming sources and budgets.
- `crates/concordia-splat`: splat import, compression and sorting.

**Touched**
- `concordia-anim`, `concordia-assets`, `concordia-import-gltf`, `concordia-import-fbx`: morph weights and deltas.
- `concordia-render`, `concordia-pathtrace`, `concordia-photon`: morphs, terrain and splats.
- `jolt-sys`, `concordia-physics`: joints and ragdolls.
- `concordia-nav`: navmesh tiles that load with cells.
- `concordia-scene`, `concordia-api`, `concordia-mcp`, `concordia-package`: cells, tools and the cook.
- `concordia-interchange` and the Godot and Unreal importers: skeleton joints and terrain.

**Elsewhere:** `tests/gates/m24.rs`, `examples/m24-valley/` (the sample).

## How M24 is built and tested
The author's standing loop (2026-12-11): build each stream, then write its new tests and run them suite by suite, re-running only what failed. The full regression runs once, at the milestone's end.

**Streams.** Morphs → faces (A), ragdolls (B), terrain → world partition (C), splats (D). A, B, C and D can run at the same time in their own worktrees. A and D both touch the renderer, so the lead merges them in turn.

## Phases
### Phase 24.0: Refinement and ADRs
- **Deliverables:** refined steps, answers to the open questions, ADR-0560 confirmed, budgets for each feature on both reference machines.
- **Done criteria:** the author approves the refined plan.

### Phase 24.1: Morph targets (was 25a.5)
Detail level: **Refined 2026-12-30** · ADR-0561 · Estimate: 7–9 days

**Objective.** Shape keys import, animate, blend, render with correct motion, and path-trace. A script or an agent can set one by name.

#### What the code does today
- `concordia-import-gltf/src/anim.rs` reads weight channels as `ChannelPath::Weights`. `BoundClip::bind` counts them in `skipped`. No importer reads the deltas, and the channels don't say which shape is which.
- `cu_*` in `crates/ufbx-sys/shim` exposes no blend shapes, though the vendored ufbx reads them (`ufbx_blend_deformer`, `ufbx_blend_channel`, `ufbx_blend_shape`).
- The Godot importer drops `blend_shapes` surfaces (`map/array_mesh.rs`) and `blend_shape` tracks (`map/anim/track.rs`), with a report line for each.
- Skinning runs in the vertex shader (`shaders/skin.slang`). Garments already take another route: a compute pass writes a draw's position, normal and tangent streams, and the draw reads them (`cloth.rs`: `Deformed`, `streams`, `place`).
- The path tracer draws every skinned mesh in its bind pose (its `AGENTS.md`, "Known differences"). A face could not match its reference today.

#### Decisions
| # | Decision | Why |
|---|---|---|
| T1 | **Shapes are known by name**, never by index. | One clip then drives the head, teeth and lashes, and plays on another model with the same names, as bones already do. |
| T2 | **A shape an input doesn't key counts as 0** in a full-body blend. In a masked blend, only the shapes the upper input keys change. | A smile fades out when its clip does. An upper-body attack doesn't wipe the face. Property tracks do neither: they renormalize, so they can't carry shapes. |
| T3 | **A compute pass writes morphed streams, then the vertex shader skins them**, through the garment route. | One deformation route. The four vertex shaders that skin need no new vertex input. |
| T4 | **Deltas are stored sparse, and grouped by vertex on the GPU.** Each thread writes its own vertex. | Most shapes move few vertices, and no atomics are needed, so the result is the same on every GPU. |
| T5 | **Tangent deltas are not stored.** The tangent is made perpendicular to the morphed normal. | Saves a third of the data. FBX has no tangent deltas anyway. |
| T6 | **A mesh with shapes never takes the meshlet path.** | Meshlet bounds would be wrong. Skinned meshes already follow this rule. |
| T7 | **A script's weight adds to the animated one.** | A character's fixed nose shape and an animated smile must both work. |

#### Public API
```rust
// concordia-assets
pub struct MorphTarget {
    pub name: String,
    pub vertices: Vec<u32>,        // ascending, unique
    pub positions: Vec<[f32; 3]>,  // one per entry in `vertices`
    pub normals: Vec<[f32; 3]>,    // the same length, or empty
}
// MeshData gains `morphs: Vec<MorphTarget>`.
// ClipData gains `morphs: Vec<MorphTrack>`, replacing `ChannelPath::Weights`.
pub struct MorphTrack { pub name: String, pub interpolation: Interpolation, pub times: Vec<f32>, pub values: Vec<f32> }

// concordia-script-protocol::anim (component, simulation state)
pub struct MorphWeights { pub weights: BTreeMap<String, f32> }

// concordia-anim
pub struct MorphKey(u64);                         // a name's stable hash; a clash is a load error naming both
pub struct MorphSample { pub key: MorphKey, pub weight: f32 }
// Pose gains `morphs: Vec<MorphSample>`, sorted by key, left out of the text form when empty.
pub fn morph_vertices(mesh: &MeshData, weights: &[f32]) -> Result<MorphedVertices, AnimError>;  // the CPU reference
```
- `.clip.ron` gains `morphs: { "<shape>": [Key] }`. It is left out when empty, so existing files keep their bytes and `CLIP_VERSION` stays 1.
- `anim.morphs { entity | mesh }` lists each shape's name, animated weight, script weight, total and largest movement in metres. Setting one is `component.patch` on `MorphWeights`.
- `anim.inspect` reports the pose's shapes. `render.stats` gains `morphs { draws, vertices, entries, skipped_far }`.

#### Step 24.1a: Data and importers (2 days)
1. `MorphTarget` in `concordia-assets/src/data.rs`. `MeshData::validate` checks ascending vertices in range, matching lengths, finite values and unique names.
2. **glTF:** `primitive.reader().read_morph_targets()`. Names come from `mesh.extras.targetNames`, else `target_<i>`. Entries that move nothing are dropped.
   - Weight channels split into one `MorphTrack` per shape. Cubic keys keep their tangents.
   - Non-zero `mesh.weights` or `node.weights` become a `MorphWeights` component in the prefab.
   - Tangent deltas are ignored, with an import note.
3. **FBX:** shim functions `cu_mesh_shape_count`, `cu_shape_get` and `cu_shape_offsets`, and shape channels in the bake. FBX's 0–100 becomes 0–1. In-between shapes on one channel are refused with a note naming the channel. Welding needs no change: its key already holds the logical vertex.
4. **UV generation splits vertices**, so `split` in `concordia-import-model/src/uvs.rs` must carry the shapes through `xref` too. Without this, a generated-UV face tears.
5. **Levels of detail** need nothing: they index the same vertices.
6. `concordia-gen`'s GLB writer writes shapes and their clips, so fixtures and agents can make them.
7. Artifacts are postcard, so the layout change bumps the glTF and FBX importers, every other importer that writes `MeshData` or `ClipData`, and the text clip importer.

**Tests:** `gltf_shapes_import_by_name`, `gltf_weight_channels_split_per_shape`, `fbx_shapes_match_the_same_model_as_gltf`, `generated_uvs_carry_shapes_through_the_split`, `a_shape_out_of_range_is_refused`, `glb_shapes_round_trip`.

#### Step 24.1b: Clips, poses and graphs (1–2 days)
1. `BoundClip` samples morph tracks into `Pose.morphs` with the shared samplers. `skipped()` goes, and so do its uses.
2. `Pose::{lerp, nlerp_toward, add_offset}` and `PoseBlend` follow T2. Additive blends add `weight × value`, since a shape's rest is 0.
3. Montages, fades and blend spaces need no code of their own if they only call those functions. A test per node kind proves it.
4. Text clips: read, write, validate and sample `morphs`. `anim.clip_apply` gains edits to set and delete shape keys. Create Editable Copy keeps shapes.
5. `PresentedPose` carries shapes as `Pose` does.
6. Only portable maths here: the hygiene test covers `concordia-anim`.

**Tests:** `a_shape_fades_with_its_clip`, `a_masked_layer_keeps_the_face`, `an_additive_clip_adds_its_shapes`, `every_graph_node_blends_shapes`, `old_clip_files_keep_their_bytes`, `shape_hashes_match_at_every_thread_count`.

#### Step 24.1c: The renderer (2–3 days)
1. **Upload:** `GpuMesh` gains two buffers: `starts` (one per vertex, plus one) and `entries` (32 bytes: shape index, position delta, normal delta), plus the mesh's `MorphKey`s and each shape's largest movement.
2. **Shared route:** move `Deformed`, `streams`, the kept previous positions and the barrier from `cloth.rs` into a new `deform.rs`. Garments and morphs both use it.
3. **Kernel:** `shaders/morph.slang`, 64 threads a group, one dispatch per morphed draw. Weights are one buffer a frame, like the palettes.
4. **Which weights:** the pose owner's shapes plus the nearest `MorphWeights` up the same chain `pose_owner` walks. A mesh with no skin takes its own.
5. **Skinned and morphed:** the vertex shader needs last frame's morphed positions as well as last frame's palette. `Instance.motion.x` holds the palette, so the positions' index + 1 goes in `motion.y`, the meshlet visibility base that skinned draws never use. Confirm that no other shader reads it for them.
6. **All vertex shaders:** `vs`, `shadow_vs`, the material shadow shader and the shadow-page shader read positions through the push block, so `streams` covers them.
7. **Bounds** grow by the sum of |weight| × largest movement, with `skinning.rs`'s `padded`.
8. **Caches:** shape weights join the shadow-cache hash and the "did it move" check that garments use. A talking face must redraw its shadow and must not smear under TAA.
9. **Cost control:** a draw whose weights are all 0 takes the ordinary instanced route. So does one smaller on screen than `[render.morphs] min_pixels` (default 48). A morphed draw is a batch of its own.
10. Edit-world views draw `MorphWeights` too, so a slider shows at once.

**Tests:** `gpu_morphs_match_the_cpu` (1e-4), `a_morphed_skinned_vertex_matches_the_cpu`, `a_moving_shape_has_motion_vectors`, `a_still_face_has_none`, `a_shape_past_the_bounds_is_not_culled`, `a_changing_shape_redraws_its_shadow`, `zero_weights_stay_instanced`, `garments_draw_as_before` (their goldens unchanged). Metal and Vulkan.

**Targets, first measured here:** one face of 5,000 vertices and 52 shapes under 0.1 ms on the M3 Pro; ten under 0.5 ms.

#### Step 24.1d: The path tracer (1 day)
1. `scene_from_world_with` gives the tracer each mesh as posed: `morph_vertices`, then `skin_vertices`. One built mesh per posed draw, shared when nothing deforms it.
2. This also fixes skinned characters, which trace in their bind pose today. References with characters change, so re-record them on purpose and list each in the PR.

**Tests:** `a_posed_character_traces_as_it_draws`, `a_morphed_face_traces_as_it_draws`, `undeformed_scenes_trace_the_same_image`.

#### Step 24.1e: Tools, scripts and the other importers (1 day)
1. `anim.morphs`, the inspector's sliders for `MorphWeights` (from that method, so the editor holds no logic), and the Animator role's scope.
2. **Scripts** patch `MorphWeights` as they patch any component. Add a guest mirror and its drift check.
3. **Godot:** `blend_shapes` surfaces and `blend_shape` tracks map instead of dropping. Read both of Godot's modes, relative and normalized.
4. **Unreal:** the exporter writes meshes through its glTF exporter. Turn on morph targets there. The check against a real project goes on the pre-release list.
5. **Packages:** shapes sit inside the mesh and clip artifacts, so the cook needs no change. A test proves it.
6. Docs: `agents-engine-api.md`, the porting guides, and the `AGENTS.md` of each crate touched.

**Tests:** `anim_morphs_lists_every_shape`, `a_script_sets_a_shape`, `godot_blend_shapes_import`, `a_packaged_face_draws_the_same`.

**Fixtures.** Khronos sample models with morph targets, pinned by hash in `gltf-sample-assets/manifest.ron` after checking each licence, and a small face from `concordia-gen`. No model file is committed.

**Done when** a glTF face with shape keys animates in the viewport and in a reference render, and the author has approved golden stills at three weights.

### Phase 24.2: Faces and lip sync (was 25a.6)
Detail level: **Refined 2026-12-30** · ADR-0562 · Estimate: 8–11 days · Needs 24.1a–24.1c

**Objective.** A character speaks a line, blinks, looks at things and shows a mood, in play and in cinematics, with no service and no trained model.

#### What the code does today
- `AudioPlayback` (M21 21.38) is simulation state. It gives the playing sound's `position` in seconds, with pitch and loops already handled.
- `decode_wav` and `decode_ogg` give samples without an audio device.
- `concordia_rig::solve::orient` has `aim` and `look_at` with a cone limit.
- `PresentedPose` is drawn instead of `Pose` and is never hashed. `Previews` poses edit-world characters.

#### Decisions
| # | Decision | Why |
|---|---|---|
| F1 | **15 mouth shapes: MPEG-4's 14 visemes plus rest.** | A published standard. Common character tools export a matching set of 15. |
| F2 | **What a character says and feels is simulation state. The resulting face is presentation only.** | A server never computes faces, replays stay the same, and distant faces can be skipped freely. |
| F3 | **The mouth follows `AudioPlayback.position`.** | Pitch, pause and time scale then work with no second clock. |
| F4 | **A track is a text file** (`.viseme.ron`) that people and agents can edit. | Text is the source of truth. No automatic result is final. |
| F5 | **Lip sync is made ahead of time, by rules**: letter-to-sound rules plus alignment to the sound. | Rule zero. Better aligners are opt-in plugins that write the same file. |
| F6 | **English first.** Another language is a rules file and a lexicon, not code. | Keeps the first version honest about what it can do. |
| F7 | **Faces move by shape keys, and eyes by bones or shape keys.** Bone-only mouths are not supported. | One route to test. Bone-only faces can come later through rigs. |

#### Files and API
```ron
// hero.face.ron: which of a model's shapes make each viseme and expression
(
    version: 1,
    visemes: { "PP": { "mouthClose": 1.0 }, "AA": { "jawOpen": 0.7, "mouthFunnel": 0.1 } },
    expressions: { "joy": (shapes: { "mouthSmile_L": 0.8, "mouthSmile_R": 0.8 }, mouth: 0.4) },
    blink: { "eyeBlink_L": 1.0, "eyeBlink_R": 1.0 },
    eyes: Bones(left: "eye.L", right: "eye.R", limit_deg: 25.0),
)
```
```ron
// greeting.viseme.ron: a spoken line
(
    version: 1,
    language: "en",
    text: "Good evening.",
    sound: "asset:<id>",
    source: (tool: "concordia-lipsync 1", sound_hash: "…"),
    keys: [(time: 0.00, viseme: "sil"), (time: 0.08, viseme: "kk", strength: 0.8)],
)
```
- `mouth` is how much of an expression's mouth shapes remain while speaking, so a smile doesn't fight the words.
- **Components** (`concordia-script-protocol`): `Face { map, expression, intensity, look_at: Option<LookTarget>, blink }` and `Speaking { track, started_tick }`. **Signals:** `Speak { entity, track }`, `StopSpeaking` and `SpeechFinished`.
- **Presentation component:** `PresentedFace { morphs }`. Extraction adds it to the pose's shapes and `MorphWeights`.
- **Tools:** three, to stay within the role budgets.
  - `face.map { model, path?, write }` drafts or checks a map against a model's shapes. It recognises the 15-viseme names and the 52 ARKit names, and says what is missing.
  - `face.lipsync { sound?, text?, language, out }` writes a track and returns how sure it is of each word.
  - `face.preview { model, map, track?, expression?, times | strip }` renders stills without playing.

#### Step 24.2a: `concordia-face`, formats and maps (2 days)
1. A new crate: `format/` (both files: canonical text, validation with JSON pointers, nearest-name hints), `viseme.rs`, `solve.rs`, `engine/`, `lipsync/`.
2. Importers register `.face.ron` and `.viseme.ron`. The cook reaches both, and the sound through the track.
3. `face.map`, with its two presets held as data files.
4. `face` joins the crates the portable-maths test covers. The lip-sync part must pass too, so a track comes out the same on every machine.

**Tests:** round trips and canonical form for both; `a_map_naming_a_missing_shape_suggests_the_nearest`; `the_two_presets_map_their_own_names`.

#### Step 24.2b: The face in play (2–3 days)
1. `face.speak` (FrameEnd, simulation): handles the signals. `Speak` starts the track's sound on the entity's `AudioEmitter`, or one it adds. A track with no sound runs on ticks from `started_tick`.
2. `face.present` (Presentation, after `rig.present`, parallel in chunks): builds the face.
   - **Mouth:** neighbouring visemes cross-fade. `PP` and `FF` must reach at least 0.9 at their key, because a mouth that never closes on "m" is what people notice first.
   - **Expression:** fades over 0.2 s, with its mouth part scaled as above.
   - **Blinks:** every 2–6 s, from `SimRng` keyed by the entity and the blink's number, so every client and replay blinks alike.
   - **Eyes:** `look_at` within the limit, with small darts between fixes. Bones are written to `PresentedPose`.
3. Faces beyond the 24.1 `min_pixels` size, and characters whose LOD isn't due, are skipped.
4. Multiplayer: `Face` and `Speaking` can be replicated. Each client builds its own faces.
5. Scripts: a guest API to speak, set a mood and look at something. `SpeechFinished` returns to the script.

**Tests:** `the_mouth_follows_the_sound_at_any_pitch`, `lips_close_on_m`, `a_smile_gives_way_while_speaking`, `eyes_stay_inside_their_limit`, `faces_leave_the_world_hash_alone`, `two_runs_blink_together`, `a_server_builds_no_faces`.

#### Step 24.2c: Lip sync from text and sound (3–4 days)
1. **Text to sounds:** our own implementation of the letter-to-sound rules published in NRL Report 7948 (1976), kept as a data file. A project `.lexicon.ron` overrides words, which game names will need. Numbers are spelled out.
2. **Sound features:** every 10 ms, loudness, zero crossings and energy in three bands, from an own small FFT over `math::portable`.
3. **Alignment:** each speech sound belongs to a class (silence, vowel, hiss, stop, nasal) with an expected length. Dynamic programming finds the order-keeping fit with the least total mismatch.
4. **To visemes:** map through the F1 table, join repeats, drop holds under 40 ms, and lead the sound by 40 ms (a setting).
5. **With only text:** lengths scaled to a speaking rate. **With only sound:** mouth opening from loudness, plus hisses and silences. The result says which method was used.
6. A word that fits badly gets a low confidence, so an agent knows where to look.
7. A hand-edited track is never overwritten without `force: true`.

**Tests:** `known_words_give_known_sounds` (a table of 60), `a_lexicon_word_wins`, `silence_stays_closed`, `the_same_line_gives_the_same_file` (every platform), `a_pause_lands_on_the_silence`, `an_edited_track_is_kept`. Timing: on three hand-marked lines, the median error at word starts is under 60 ms.

#### Step 24.2d: Preview, the fixture head and approval (1–2 days)
1. `face.preview` through `Previews`, and the still strip: one frame per viseme, with its name and time.
2. **The fixture head:** an original simple head with the 15 visemes, five expressions, a blink and eye bones, made by a script through the headless Blender bridge (ADR-0085). The recipe is committed, and `gen.restore` rebuilds the model.
3. **The fixture lines:** three short lines the author records, about 10 seconds in all. Until then, tests use synthetic sounds.
4. `docs/guides/faces.md`, the agent docs, and a Studio skill for the Animator role.

**Done when** the author judges the three lines readable on the strip and in play. This is a look check, so it waits for the author.

**Risks for 24.1 and 24.2**
| Risk | Mitigation |
|---|---|
| Moving garment code into a shared route breaks garments | Move it first, in a PR of its own, with garment goldens unchanged |
| Rule-based lip sync looks mechanical | Judge it at 24.2d. If it fails, try a bundled pronouncing dictionary before anything trained |
| Skinned characters in the tracer change old references | List each one; bless them on purpose |
| Every model re-imports once | Expected after a version bump; say so in the PR |

**Order and PRs.** The shared route first, then 24.1a → 24.1b, with 24.1c starting as soon as 24.1a merges. 24.1d and 24.1e run in parallel after 24.1c. 24.2a and 24.2c need only 24.1a, so they can start early. 24.2b needs 24.1c. One PR per step.

### Phase 24.3: Joints
- **Objective:** connect two bodies.
- **Deliverables:**
  - Fixed, point, hinge, cone, swing-twist and six-axis joints through `jolt-sys`, with limits, motors and an optional breaking force.
  - A `Joint` component, debug drawing, and script access.
  - Godot's 3D joints and Unreal's physics constraints mapped.
- **Tests:** each joint holds its limits under load; a motor reaches its target; a breaking joint breaks once and raises a signal; two runs give the same hashes.
- **Done criteria:** a hinged door and a hanging chain work in play.

### Phase 24.4: Ragdolls
- **Objective:** a character goes limp and can get up again.
- **Deliverables:**
  - A `.ragdoll.ron` asset (bodies, joints and limits per bone), and `ragdoll.generate`, which drafts one from a skinned mesh.
  - Three states: animated, limp, and **powered** (motors pull toward the animation). Any bone chain can be in its own state, for hit reactions.
  - Going limp keeps the pose and speed of the moment. Getting up blends from the ragdoll's pose into a clip.
  - Sleep and a cap on how many are active, for crowds of dead enemies.
  - Multiplayer: ragdolls are cosmetic on each client; the server owns only the character's position.
  - Godot's physical bones and Unreal's physics assets mapped.
- **Tests:** no jump on the first limp tick; limits hold after a hard hit; the same run gives the same hashes; the cap holds.
- **Done criteria:** a character in the sample is knocked down, settles and gets up.

### Phase 24.5: Terrain
- **Objective:** large sculpted ground.
- **Deliverables:**
  - A tiled terrain asset: small text settings, with heights and layer weights as source images. A canonical text heightmap would be too large to diff.
  - Levels of detail by distance with no cracks between tiles.
  - Paint layers through the existing material system, more than today's four.
  - Colliders and navmesh from the same data, tile by tile; holes for caves.
  - Shadows, Photon, decals and the path tracer all see it.
  - `terrain.*` tools (create, sculpt, paint, import a heightmap), each stroke one undo step with its `Actor`. Editor brushes are clients of those tools.
  - Imported Unreal landscapes and raw heightmaps become this asset.
- **Tests:** no cracks at any level boundary; collider and drawn ground agree within a bound; an edit rebuilds only the tiles it touched; undo restores them exactly.
- **Done criteria:** an agent makes a valley over MCP, and a character walks across it.

### Phase 24.6: World partition
- **Objective:** worlds larger than memory, with no loading screens.
- **Deliverables:**
  - A partitioned scene: entities sorted into grid cells by position, one text file per cell, with always-loaded entities apart.
  - **Streaming sources** (players, cameras, scripts) that load cells by distance. Memory and per-frame time budgets decide the order.
  - Loading in the background, with cells added over several ticks. This extends today's level streaming (ADR-0450), and does not add a second path.
  - Terrain tiles, physics bodies and navmesh tiles that arrive with their cell.
  - Rules for references across cells, for changed or spawned entities in an unloaded cell, and for save games.
  - The server loads the cells every player needs; a client loads its own.
  - `partition.*` tools and an editor view of the cells. The cook lays out packs by cell.
- **Tests:** a scripted flight loads and unloads the expected cells; budgets hold; a changed entity survives an unload; a replay gives the same hashes whatever the disk speed.
- **Done criteria:** the sample is crossed end to end with no hitch above the budget set at 24.0.

### Phase 24.7: Gaussian splats
- **Objective:** captured real-world scenery beside ordinary meshes.
- **Deliverables:**
  - Import of trained `.ply` files, and of a compressed format chosen at 24.0, into a chunked artifact.
  - A GPU sort and draw on Metal and Vulkan, reusing Sparx's sorting where it fits.
  - Correct hiding between splats and meshes, and a stable image under temporal anti-aliasing.
  - A `SplatCloud` component with a crop box, tint and exposure.
  - A stated lighting rule: splats carry their captured light. They are not relit. Optional simple proxy geometry gives them collision, shadows and a place in Photon.
  - `splat.*` tools: import, crop and stats.
- **Tests:** the sort matches a CPU reference; a small cloud matches a CPU-drawn image; a mesh passes in front of and behind a cloud correctly.
- **Done criteria:** a captured backdrop sits in the sample at the budget set at 24.0.

### Phase 24.8: Gate, docs and close-out
- **Deliverables:** the gate, guides for each feature, Studio role scopes for the new tools (within ADR-0073's budgets), the README's comparison rows ticked, the full regression.

## Milestone gate
`tests/gates/m24.rs` (`just gate M24`), on `examples/m24-valley/`:
1. The player crosses a partitioned terrain; cells load and unload within budget.
2. A character's face plays a spoken line through morph targets.
3. A character is knocked into a ragdoll, settles, and gets up.
4. A splat backdrop draws with meshes in front of it and behind it.
5. Golden stills at fixed points on Metal and Vulkan.
6. The replay gives the same hashes twice, and the packaged build plays the same replay.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Six features make a long milestone | Independent streams, each merged when ready; M25 needs only 24.1 and 24.2 |
| Background loading breaks deterministic replay | Cells join the world on a recorded tick, never "when the disk is ready" |
| Large worlds lose position precision | Decide the supported size at 24.0 (open question 2) |
| Splats cost too much on the dev Mac | A splat budget with levels of detail; measure early in 24.7 |
| Splat reference code has a non-commercial licence | Work from the papers only, and record it in the crate's `AGENTS.md` (clean-room rule) |
| Lip sync without a trained aligner looks poor | Tracks stay editable; opt-in aligner plugins; judged on still strips |

## Open questions (for 24.0)
1. **One milestone or lettered parts?** Splitting M24 as M23 and M25 are gives each part its own gate. I recommend M24a characters (24.1–24.4), M24b worlds (24.5–24.6) and M24c splats (24.7).
2. **How large a world?** Up to a few kilometres works with today's positions. Beyond that needs large-world coordinates (backlog §1), which touch every crate. I recommend a few kilometres first.
3. **HLOD:** without it, unloaded cells are simply absent in the distance. I recommend terrain's far levels only, then deciding from the sample.
4. **Which compressed splat format?** Survey licences and the state of the glTF extension at 24.0.

## ADRs to write (block 0560–0579)
- **0560:** the milestone and its boundaries (written, Proposed).
- **0561:** morph targets (written, Proposed). **0562:** faces and lip sync (written, Proposed).
- **0563:** joints and ragdolls. **0564:** terrain. **0565:** world partition. **0566:** Gaussian splats.

## Effort estimate
| Phase | Estimate |
|---|---|
| 24.0 Refinement | 2–3 days |
| 24.1 Morph targets | 7–9 days |
| 24.2 Faces and lip sync | 8–11 days |
| 24.3 Joints | 1–2 weeks |
| 24.4 Ragdolls | 2–3 weeks |
| 24.5 Terrain | 5–7 weeks |
| 24.6 World partition | 5–7 weeks |
| 24.7 Gaussian splats | 3–4 weeks |
| 24.8 Gate and close-out | 1–2 weeks |

24.1 and 24.2 were 3–4 and 4–6 days in M25a's outline. Refining them added the path tracer's posed meshes, the Godot import, eyes and blinks, and playing in games as well as cinematics. The rest are first guesses.

## As built
(Filled in as each step lands.)

## References (clean room)
- glTF 2.0 specification: morph targets.
- ISO/IEC 14496-2 (MPEG-4) facial animation: the viseme set.
- Elovitz et al., "Automatic Translation of English Text to Phonetics by Means of Letter-to-Sound Rules", NRL Report 7948 (1976).
- Jolt Physics documentation (MIT): constraints and ragdolls.
- Losasso and Hoppe, "Geometry Clipmaps" (SIGGRAPH 2004); Strugar, "Continuous Distance-Dependent Level of Detail for Rendering Heightmaps" (2009).
- Kerbl et al., "3D Gaussian Splatting for Real-Time Radiance Field Rendering" (SIGGRAPH 2023): the paper only, not its code.
- Epic's and Godot's public user documentation, for behaviour and vocabulary.
