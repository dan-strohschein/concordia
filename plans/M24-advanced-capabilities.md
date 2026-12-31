# M24: Advanced Capabilities (morph targets, faces and lip sync, ragdolls, terrain, world partition, Gaussian splats)
Status: Planned (author decision, 2026-12-30; ADR-0560 Proposed) · Depends on: M1 (Jolt, glTF), M2 (animation, FBX, navigation), M4 (meshlets, virtual shadow maps, path tracer), M9 (Photon), M12 (rigs), M13 (animation graphs), M19 (the cook and the pack), M21 (`HeightField` colliders, level streaming), M22 (what a server owns) · Detail level: **24.1–24.7 refined 2026-12-30; 24.0 and 24.8 outline** · Estimated effort: ~30–41 weeks of work, less in calendar time because four streams run in parallel (rough until 24.0)

> Added on 2026-12-30 by the author's decision: six features the README's comparison table marks as planned, gathered into one milestone. ADR block 0560–0579. **Runs before M25** (author, 2026-12-30), because M25a needs its faces. Morph targets and lip sync moved here from M25a (its 25a.5 and 25a.6).

## Goal & context
Close six gaps between Concordia and the large engines, each usable by an agent over MCP and each shown in one sample scene.

| Feature | What exists today | What is missing |
|---|---|---|
| Morph targets | glTF weight channels import (`ChannelPath::Weights`) | Sampling skips them; no mesh deltas, no GPU pass |
| Faces and lip sync | Aim and look-at rig units (M12) | Visemes, expressions, a lip-sync track |
| Ragdolls | Jolt bodies, skeletons, kinematic attachment (M21) | Joints of any kind (the shim wraps none), falling, getting up, flinches, lost limbs |
| Terrain | `HeightField` colliders; imported landscapes become fixed chunks with up to four paint layers | A terrain asset an AI can edit as text, levels of detail, holes, dents and footprints |
| World partition | Scripts stream whole scenes in and out (ADR-0450), loaded in one step | Cells, automatic loading by distance, background loading, budgets, a far view |
| Gaussian splats | Nothing | Import, clean-up, sorting, drawing, collision and simple light |

## Scope / Non-goals
**In scope:** the six features, their Engine API methods and MCP tools, importer mappings where a source engine has the same thing, packaging, and a sample.

**Not in scope** (these stay where they are)
- Motion matching, full-body IK and muscle-driven animation (backlog §12).
- Vehicles. The joints built here are a base for them (backlog §12).
- Foliage and water (backlog §12).
- Terrain brushes in the editor (backlog §12), voxel ground, and ground that changes shape during play.
- Data layers, and worlds past 16 km with 64-bit positions (backlog §1).
- Training splats from photos (users bring trained files), moving captures and full relighting.
- Ragdolls that affect play (backlog §12).
- Dialogue lines, subtitles and the cinematic timeline (M25a).
- Any API-keyed service (rule zero).

## Crates & directories
**New** (names confirmed at 24.0)
- `crates/concordia-face`: face maps, viseme tracks, the face in play and lip sync.
- `crates/concordia-ragdoll`: ragdoll assets, falling, getting up, flinching and lost limbs.
- `crates/concordia-terrain`: the terrain asset, tiles, levels of detail and edits.
- `crates/concordia-partition`: cells, streaming sources, budgets, what is left behind and the far view.
- `crates/concordia-splat`: splat import, clean-up, compression and proxies.

**Touched**
- `concordia-anim`, `concordia-assets`, `concordia-import-gltf`, `concordia-import-fbx`: morph weights and deltas.
- `concordia-render`, `concordia-pathtrace`, `concordia-photon`: morphs, terrain and splats.
- `jolt-sys`, `concordia-physics`: joints, Jolt's ragdolls and the effects world.
- `concordia-nav`: navmesh tiles that load with cells.
- `concordia-scene`, `concordia-api`, `concordia-mcp`, `concordia-package`: cells, tools and the cook.
- `concordia-interchange` and the Godot and Unreal importers: skeleton joints and terrain.

**Elsewhere:** `tests/gates/m24.rs`, `examples/m24-valley/` (the sample).

## How M24 is built and tested
The author's standing loop (2026-12-11): build each stream, then write its new tests and run them suite by suite, re-running only what failed. The full regression runs once, at the milestone's end.

**Streams.** Morphs → faces (A), joints → ragdolls (B), terrain → world partition (C), splats (D). A, B, C and D can run at the same time in their own worktrees. A and D both touch the renderer, so the lead merges them in turn.

## Phases
### Phase 24.0: Refinement and ADRs
- **Deliverables:** the refined steps re-checked against the code as it is by then, answers to the open questions, ADR-0560 to 0567 confirmed, budgets for each feature on both reference machines.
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
Detail level: **Refined 2026-12-30** · ADR-0563 · Estimate: 2–2.5 weeks

**Objective.** Connect two bodies in every common way, with motors, springs and joints that snap. Godot and Unreal joints import.

**The author's decision (2026-12-30):** the full everyday set plus machines (gears, pulleys, rack and pinion, rails).

#### What the code does today
- The vendored Jolt has every constraint needed. `crates/jolt-sys/shim` wraps none, and no component names one.
- Bodies follow their entities each tick in id order, and a body is rebuilt when its collider changes (`runtime.rs`, `sync_bodies`).
- `cj_world_save` already saves constraint state, because it saves the whole Jolt system. `PhysicsRuntime::state_hash` covers bodies and characters only.
- `CollisionExceptions` can stop two bodies from colliding.

#### Decisions
| # | Decision | Why |
|---|---|---|
| J1 | **A joint is a component on an entity of its own**, naming body A and body B. No B means the world. | One body can have many joints. The joint's `Transform` is its anchor, so a gizmo can place it. |
| J2 | **One `Joint` component with a `kind`**, not a component per kind. | One tool, one inspector, one importer target. |
| J3 | **Gears and racks name two joints, not two bodies.** | A gear links the turning of two hinges, which is how Jolt models it. |
| J4 | **Joints are simulation state**, stepped by the server only. | They move real bodies. |
| J5 | **Chains and ropes are made by a tool** that spawns links and joints. | They stay ordinary entities that anyone can edit. |

#### Public API
```rust
pub struct Joint {
    pub a: EntityId,
    pub b: Option<EntityId>,
    pub kind: JointKind,
    pub collide: bool,               // whether A and B still collide (default false)
    pub break_force: Option<f32>,    // N; none: never breaks
    pub break_torque: Option<f32>,   // N·m
    pub enabled: bool,
}
pub enum JointKind {
    Fixed, Point,
    Hinge { limits_deg: Option<(f32, f32)>, spring: Option<Spring>, motor: Option<Motor> },
    Slider { limits: Option<(f32, f32)>, spring: Option<Spring>, motor: Option<Motor> },
    Distance { min: f32, max: f32, spring: Option<Spring> },
    Cone { half_angle_deg: f32 },
    SwingTwist { swing_deg: (f32, f32), twist_deg: (f32, f32), motor: Option<Motor> },
    SixAxis { linear: [Axis; 3], angular: [Axis; 3] },
    Gear { hinge_a: EntityId, hinge_b: EntityId, ratio: f32 },
    RackAndPinion { slider: EntityId, hinge: EntityId, metres_per_turn: f32 },
    Pulley { fixed_a: Vec3, fixed_b: Vec3, ratio: f32, length: (f32, f32) },
    Rail { points: Vec<Vec3>, closed: bool, motor: Option<Motor> },
}
pub struct Motor { pub target: MotorTarget /* Speed | Position */, pub max_force: f32, pub spring: Spring }
pub struct Spring { pub frequency_hz: f32, pub damping: f32 }
pub struct JointState { pub position: f32, pub force: f32, pub torque: f32, pub broken: bool } // written by the engine
```
- The hinge or slide axis is the joint entity's local X.
- **Signal:** `JointBroke { joint, a, b }`, raised once, next tick, in entity order like contacts.
- **Tools:** `physics.joints { entity? }` lists joints with their state and problems. `physics.chain { from, to, links, … }` builds a chain or rope as one undo step. Everything else is `component.*`.

#### Steps
**24.3a: The shim and the runtime (4 days)**
1. `cj_joint_add`, `_remove`, `_set_motor`, `_set_limits`, `_set_enabled`, `_state`, with one plain struct per kind, and layout checks like the other structs.
2. `sync_joints` runs after `sync_bodies`, in joint id order. A joint is rebuilt when a body it uses is rebuilt, and gears and racks after the joints they name.
3. Bad joints are skipped and reported in `TickReport::rejected`: a missing body, two static bodies, limits the wrong way round, a gear naming something that is not a hinge.
4. The force used last tick decides breaking, after the step. A broken joint stays as a component with `JointState.broken`, so a save or a replay agrees.
5. `state_hash` takes in each joint's position and broken flag. `restore_state` needs the same joints as well as the same bodies.
6. A sleeping body wakes when its joint's motor or limits change, or when the joint goes.

**24.3b: Motors, springs, breaking and machines (3 days)**
1. The remaining kinds, `JointBroke`, script access to motors and limits, and the guest mirror.
2. A client only follows the server's body poses and never steps. It needs no joints, but `JointState.broken` replicates, for sounds and effects.

**24.3c: Import, tools and drawing (3–4 days)**
1. **Godot:** `PinJoint3D`, `HingeJoint3D`, `SliderJoint3D`, `ConeTwistJoint3D` and `Generic6DOFJoint3D` map. Settings with no equal are reported by name. The interchange format gains `IxComponent::Joint`.
2. **Unreal:** the exporter writes physics constraint components, and the importer maps them to `SixAxis`, or to a simpler kind when the limits allow.
3. `physics.joints`, `physics.chain`, a debug layer (axis, limits, colour by strain) and a gizmo.
4. Guide: `docs/guides/joints.md`.

**Tests:** one per kind that it moves only as allowed; `a_motor_reaches_its_target`, `a_weak_joint_breaks_once`, `a_gear_keeps_its_ratio`, `a_chain_of_twenty_hangs_still`, `joints_give_the_same_hashes_at_every_thread_count`, `a_saved_joint_world_continues_the_same`, `a_rebuilt_body_keeps_its_joints`, `godot_joints_import`, `a_bad_joint_is_reported_not_fatal`.

**Done when** the sample has a door on a hinge, a hanging lantern chain, a lift on a rail and a gate worked by gears, and its replay hashes match on both platforms.

### Phase 24.4: Ragdolls, hit reactions and lost limbs
Detail level: **Refined 2026-12-30** · ADR-0564 · Estimate: 4.5–6 weeks · Needs 24.3a

**Objective.** Characters collapse when they die, are knocked down and get up, flinch where they are hit, and can lose limbs.

#### The author's decisions (2026-12-30)
| # | Decision |
|---|---|
| G1 | All four uses: falling at death, knock-down and getting up, flinching, lost limbs. |
| G2 | **Looks only.** A fallen body never blocks a player, a shot or an enemy. "Real" ragdolls that do go to the backlog. |
| G3 | **Settle, freeze, cap.** At most a set number fall at once, and the oldest bodies fade out past a second limit. Both are game settings. |

#### How it works
Everything about how the body moves is **presentation**, as garments are (`cloth.step`). It never changes the world hash and a server never computes it. Whether a character is down, for how long, and what it has lost is **simulation**.

| # | Design | Why |
|---|---|---|
| D1 | **A second Jolt world, the effects world**, holds ragdolls. It borrows what is near them: still scenery, plus moving bodies and characters as things to bump against. | The game's own physics is hashed and shared. A looks-only body in it would change the game. |
| D2 | **Ragdolls push only props marked `cosmetic`.** Those live in the effects world. A gameplay prop acts as a solid to a body, and doesn't move. | It follows from D1. Marking bottles and stools as cosmetic keeps the look. |
| D3 | **A knocked-down character's position belongs to the game.** The server slides its capsule along the blow. Each client's ragdoll is pulled toward the capsule by the hips. | The character must get up in the same place on every screen. |
| D4 | **Poses go to `PresentedPose`.** | It is drawn, blended between ticks and skinned already. |
| D5 | **Use Jolt's own `Ragdoll`** for building, stabilising, driving by motors and parent-child collision rules. | It exists, is tested and is MIT. |

#### Public API
```ron
// goat.ragdoll.ron
(
    version: 1,
    skin: "asset:<id>#skin/0",
    parts: {
        "pelvis": (shape: Capsule(radius: 0.12, half_height: 0.10), mass: 12.0),
        "thigh.L": (shape: Capsule(radius: 0.07, half_height: 0.18), mass: 7.0,
                    joint: SwingTwist(swing_deg: (70.0, 30.0), twist_deg: (-20.0, 20.0))),
    },
    get_up: (front: "asset:<id>#clip/up_front", back: "asset:<id>#clip/up_back"),
    cuts: { "forearm.L": (cap: "asset:<id>") },
)
```
- **Components (simulation, replicated):** `Ragdoll { asset, state }`, where `state` is `Up`, `Dead { since }`, `Down { since, until }` or `Rising { since }`; `LostLimbs { bones }`; `Corpse { since }`.
- **Signals in:** `RagdollDie { blow }`, `KnockDown { blow, seconds }`, `HitReact { bone, blow }`, `LoseLimb { bone, blow }`, where `Blow { point, impulse }`. **Out:** `RagdollSettled` (presentation only) and `RoseUp`.
- **Settings:** `[ragdoll] max_falling = 20`, `max_corpses = 60`, `fade_seconds = 2.0`, `settle_seconds = 4.0`.
- **Tools:** `ragdoll.generate { model, out }`, `ragdoll.check { path }`, `ragdoll.test { model, ragdoll, blow }` (returns a strip of stills), `ragdoll.cut { model, ragdoll, bone }`.

#### Steps
**24.4a: The asset and its generator (3–4 days)**
1. `crates/concordia-ragdoll`: the format, canonical text, checks against the skin, the importer and the cook.
2. `ragdoll.generate` fits a capsule or box to the vertices each bone moves, and merges small bones (fingers, toes) into their parent. Limits come from a table for known body parts, by name and position, else a 30° cone. Masses share out a total by volume.
3. The check reports overlapping parts, missing hips and unlimited joints. A debug layer draws shapes and limits.
4. Godot's `PhysicalBone3D` set and Unreal's physics assets map to this file.

**24.4b: The effects world and falling (5–6 days)**
1. `EffectsWorld` in `concordia-physics`: a small world of its own, built on `jolt.rs`. Each tick it takes the solids within 3 m of an active ragdoll from `PhysicsQueries::bodies_in_box`, which works on clients too, and lets go of what is far.
2. The shim wraps Jolt's `Ragdoll`: create, set pose, drive by motors, read the pose, apply a push, stabilise.
3. `ragdoll.step` (Presentation, after `rig.present` and before `cloth.step`): starts each fall from the pose and speed of that tick, applies the blow at its point, steps at the tick rate, and writes `PresentedPose`.
4. **Settle and freeze:** when every part has slowed, or after `settle_seconds`, the bodies are removed and the pose is held. Past `max_falling`, the most settled freezes first.
5. **Corpses:** `Corpse` count and age are simulation state, so every machine fades the same ones. The server despawns after the fade.
6. **What hangs on the body:** weapons follow `Pose`, so a dropped character's sword would float. Extraction must place attachments by `PresentedPose` when there is one. Garments must read it too.
7. A player who joins late sees bodies already lying down: the fall is run ahead before the first drawing, a few per frame.

**24.4c: Knock-down and getting up (4–5 days)**
1. `KnockDown` in the simulation: the capsule slides along the blow and slows by friction, the mover ignores input, and the state goes `Down` → `Rising` → `Up`. Predicted characters use the same code.
2. The hips are pulled toward the capsule, gently in the air and firmly near the end.
3. **Rising:** the client picks the front or back clip from how the body lies, turns it to match, and blends from the lying pose over 0.3 s. Both clips are played over the same `Rising` time.
4. A blow while down or rising restarts the fall. Death while down goes straight to `Dead`.

**24.4d: Flinching (4–5 days)**
1. `HitReact` makes the parts from the hit bone up to the chest dynamic for 0.4 s, driven toward the animation by motors that go from weak to strong. The rest follows the animation exactly.
2. Hits add up to a limit, and the feet never move. A character past the screen-size limit skips it.
3. Flinching never changes where shots land: hit tests use the simulated pose.
4. One tuning strip in `ragdoll.test`, since this is judged by eye.

**24.4e: Lost limbs (6–9 days)**
1. **`ragdoll.cut` prepares a limb ahead of time.** It splits the skinned mesh by a plane across the joint into a body part and a limb part, both still skinned, and saves them as derived meshes. Caps are generated by closing the cut's edge loop, with the material the file names. A model can bring its own caps instead.
2. A cut whose edge doesn't close (an open sleeve, a cape) is refused with a note naming the mesh. That model then needs its own cap.
3. Until a limb goes, the original mesh is drawn, so nothing costs more.
4. `LoseLimb` records the bone. The limb becomes a small ragdoll of its own, and counts toward the limits. Anything attached to it goes with it.
5. A living character can lose a limb: its bones past the cut stop being drawn, and animation goes on.
6. Shapes (24.1) and garments: shapes carry over the split. A garment over a lost limb is not cut in this milestone.
7. **A setting turns it off** (`[ragdoll] limbs = false`), for games and players who don't want it.

**24.4f: Scripts, sample and docs (3 days).** The guest API, `docs/guides/ragdolls.md`, Animator and Gameplay role scopes, and a goblin-style original character in the sample with both get-up clips.

**Tests:** `ragdolls_leave_the_world_hash_alone`, `the_first_limp_tick_matches_the_pose`, `limits_hold_after_a_hard_hit`, `a_settled_body_costs_no_physics`, `the_cap_freezes_the_most_settled`, `every_client_fades_the_same_corpse`, `a_knocked_down_character_rises_at_its_capsule`, `the_right_get_up_clip_plays`, `a_flinch_returns_to_the_animation`, `a_sword_falls_with_its_hand`, `a_cut_mesh_is_whole_until_cut`, `an_open_cut_is_refused`, `a_server_makes_no_effects_world`, `a_client_ragdoll_never_moves_a_real_prop`.

**Targets, first measured in 24.4b:** 20 falling bodies under 1.5 ms a tick on the M3 Pro; 60 frozen ones add no physics time.

**Done when** the author has watched a death, a knock-down, a flinch and a lost arm in the sample, and approved each.

**Risks for 24.3 and 24.4**
| Risk | Mitigation |
|---|---|
| Bodies shake or explode | Jolt's stabilising pass, generator checks, a speed limit on parts |
| The hips' pull looks like a string | Tune it in the air and on the ground apart; judge on the strip |
| Generated limits suit people but not beasts | Four-legged entries in the table, and `ragdoll.check`; files stay editable |
| Limb cuts look wrong on layered clothes | Refuse them with a reason; allow made caps |
| Two physics worlds cost memory | Borrow only what is near; frozen bodies leave |

**Order.** 24.3a → 24.4a–24.4b. 24.3b–24.3c run beside them. 24.4c, 24.4d and 24.4e are independent after 24.4b.

### Phase 24.5: Terrain
Detail level: **Refined 2026-12-30** · ADR-0565 · Estimate: 6–8 weeks

**Objective.** Real ground, up to 4 km across, that an AI can shape in words, that looks right from far and near, and that shows footprints and dents during play.

#### The author's decisions (2026-12-30)
| # | Decision |
|---|---|
| T1 | One terrain is **up to 4 km** across. 24.6 places several side by side. |
| T2 | **A sheet with holes.** Caves are models placed in an opening. No voxels. |
| T3 | **The ground's shape is fixed during play. Dents, footprints and trails are looks only.** |
| T4 | Ground is made by **AI tools, generation and import**. Editor brushes go to the backlog. |

#### What the code does today
- `ColliderShape::HeightField` (up to 4,096 samples a side) becomes a triangle mesh in Jolt, although Jolt has its own `HeightFieldShape` with holes and up to 16 bits a sample.
- Imported landscapes turn into 32-quad chunk models, a triangle collider and a material of at most four layers.
- `EditOp::Document` edits text files with undo. Materials with world position offset already specialise the vertex stage in every pass, so terrain can use the same route.
- `concordia-gen` has seeded noise that avoids platform maths, so its results are the same on macOS and Linux.
- No raycast says what kind of surface it hit.

#### Decisions
| # | Decision | Why |
|---|---|---|
| D1 | **The source is a text list of steps**, `.terrain.ron`. Heights, weights and holes are built from it into the DDC. | It fits "text is the source of truth". An AI can read it, change one line and see a small diff. Moving a road doesn't undo the hill under it. |
| D2 | **Imported heights stay as image files**, used by an `Image` step. | They are source art, as textures are. |
| D3 | **Heights live in texture pages; tiles share one grid mesh.** 24.6 loads and drops the pages. The vertex stage reads the height and blends between levels (CDLOD, Strugar 2009). | A 4 km terrain at 0.5 m has 67 million points. As ordinary meshes that would take gigabytes. |
| D4 | **Collision uses Jolt's height field, one per tile.** | Smaller and faster than triangles, with holes built in. |
| D5 | **Light bounces and the path tracer use a coarser mesh of each tile**, made from the same heights. | Photon and the path tracer need triangles. |
| D6 | **Snow and mud are drawn above the collider** by their layer's depth, and dents press down to it. | Feet stand on the collider, so they look sunk into the snow and never float over a dent. |

#### The file
```ron
// highlands.terrain.ron
(
    version: 1,
    size: (2048.0, 2048.0),     // metres, up to 4096
    spacing: 0.5,               // metres between points: 0.5, 1 or 2
    height: (-50.0, 450.0),     // stored as 16 bits over this range
    layers: [
        (name: "grass", material: "asset:<id>"),
        (name: "rock",  material: "asset:<id>", triplanar: true),
        (name: "snow",  material: "asset:<id>", soft_depth: 0.25, recover_seconds: 120.0),
    ],
    steps: [
        (id: "land", do: Mountains(seed: 7, scale: 900.0, height: 320.0)),
        (id: "rain", do: Erode(seed: 7, amount: 0.6)),
        (id: "camp", do: Flatten(at: (310.0, 140.0), radius: 35.0, edge: 15.0, height: None)),
        (id: "road", do: Road(points: [(300.0, 150.0), (420.0, 260.0)], width: 4.0, edge: 3.0)),
        (id: "rocky", do: Paint(layer: "rock", where: Slope(from_deg: 35.0, to_deg: 45.0))),
        (id: "mine", do: Hole(at: (512.0, 88.0), radius: 3.0)),
    ],
)
```
**Steps:** `Mountains`, `Hills`, `Noise`, `Erode`, `Terrace`, `Raise`, `Flatten`, `Smooth`, `Road`, `River` (a channel, no water), `Image`, `Paint`, `PaintImage`, `Hole`. Any step can be limited by a mask: slope, height, a circle, a box, a line or an earlier step.

- **Components:** `Terrain { asset }`, `TerrainMarker { radius, depth, strength }` (presents dents under an entity), and the signal `TerrainDent { at, radius, depth }`.
- **Tools:** `terrain.create`, `terrain.edit` (add, change, move or remove steps; one undo step), `terrain.at { points }` (height, slope, layers), `terrain.preview` (a shaded overhead picture with contour lines and coordinates), `terrain.import`, `terrain.check`.
- **Scripts:** `ctx.terrain_at(x, z)` → height, normal and strongest layer, for footstep sounds and spawning.

#### Steps
**24.5a: The asset and the builder (6–8 days)**
1. `crates/concordia-terrain`: the format, canonical text, checks, and limits (at most 8,193 points a side, 16 layers, 1,000 steps).
2. The builder evaluates steps in order over 128-quad tiles. Each step reports the area it touches, so a change rebuilds only the tiles from that step on. Noise is shared with `concordia-gen`.
3. **`Erode` touches everything**, so its result is cached by the hash of the steps before it. Steps after it stay quick to change.
4. Only `+ − × ÷`, `sqrt` and `floor` are used, so every platform builds the same bytes.
5. **Tests:** `the_same_file_builds_the_same_bytes_at_any_thread_count`, `an_edit_rebuilds_only_its_tiles`, `moving_a_road_restores_the_hill_under_it`, `neighbouring_tiles_share_their_edge_exactly`, `bad_steps_name_their_id`.

**24.5b: Drawing it (8–10 days)**
1. Tiles are chosen from a quadtree by distance and size on screen, and culled by the frustum. One index buffer is shared, with blending near each level's edge so there are no cracks or pops.
2. The vertex stage is a variant of every pass that uses vertices: forward, prepass, shadows, motion vectors and card capture. Holes discard their quads.
3. **Layers:** each point stores its four strongest layers of the sixteen. Pixels blend by weight and by the layer materials' height, so stones poke through sand. `triplanar` stops stretching on cliffs, and a second scale hides tiling far away.
4. Decals, fog, view modes and picking work on it.
5. **Tests:** a golden per feature; `no_cracks_at_any_level_boundary` (a bright backdrop must never show through); `drawn_ground_stays_within_5_cm_of_the_collider_near_the_camera`; `a_hole_shows_what_is_below`.

**24.5c: Standing on it (4–5 days)**
1. The shim gains Jolt's height field. Tiles are padded to the sizes Jolt wants, and triangles split the same way as the drawn ones.
2. The navmesh reads terrain tiles as triangles, holes included, for each volume that touches them. Blocking and cost areas work as today.
3. Existing `ColliderShape::HeightField` uses the new shape where the grid allows, else the triangle mesh as now. If simulation hashes of existing scenes change, the goldens are updated on purpose, in their own commit.
4. **Tests:** `a_character_walks_over_a_tile_seam_without_a_bump`, `a_body_falls_through_a_hole`, `paths_go_around_a_hole`, `hashes_match_at_every_thread_count`.

**24.5d: Light (3–4 days)**
1. Coarse tile meshes feed Photon's distance fields and cards, and the path tracer. Level by distance, rebuilt with their tile.
2. **Test:** the ground's shading agrees with the path tracer within the usual bounds.

**24.5e: Dents and footprints (5–7 days)**
1. A texture centred on the camera (1,024² over 64 m, about 6 cm a texel) holds how pressed the ground is. It scrolls with the camera. It is presentation only: each client makes its own, and nothing is sent or hashed.
2. `TerrainMarker` on feet, wheels or bodies presses it while touching. `TerrainDent` presses it once, for spells. Ragdolls from 24.4 press it too.
3. The vertex stage lowers the soft layer, and the pixel stage takes normals from the dents. Near tiles get up to two finer levels where dents are, about 12 cm between vertices.
4. Depth depends on the layer: snow is deep, mud shallow, rock none. Dents fill back in over `recover_seconds`.
5. **Limit:** dents more than 32 m from the camera are forgotten.
6. **Tests:** `dents_leave_the_world_hash_alone`, `feet_on_snow_never_float`, `a_trail_fades`, `rock_takes_no_dent`, a golden of footprints.

**24.5f: Tools, import and the sample (6–8 days)**
1. The six tools, the script call, and scopes for the level-building roles. `terrain.preview` is how an AI checks its work.
2. **Unreal** landscapes import as an `Image` step with `PaintImage` steps, holes included. The old chunk path is removed.
3. **Height images** import from 16-bit PNG and raw files. That needs a 16-bit reader; textures stay 8-bit.
4. **Godot** has no terrain of its own. The two common add-ons, Terrain3D and HTerrain, are mapped from their documented files. Check their formats and licences first; one that can't be read is reported by name.
5. The editor lists the steps in the inspector and shows the chosen step's area in the viewport. No brushes.
6. A sample valley with a road, a river bed, a mine entrance and snow above a height. Guide: `docs/guides/terrain.md`.
7. **Tests:** `an_agent_makes_a_valley_over_mcp`, `an_unreal_landscape_imports_with_all_its_layers`, `undo_restores_the_ground_exactly`.

**Targets, first measured at the end of 24.5b:** 4 km at 0.5 m draws in under 1.5 ms on the M3 Pro at 1440p; under 400 MB of GPU memory; a `Flatten` shows within half a second.

**Done when** an agent makes a valley over MCP, a character crosses it leaving footprints, and the author approves the pictures.

**Risks**
| Risk | Mitigation |
|---|---|
| Sixteen layers cost too much per pixel | Blend four; drop to two far away |
| Erosion on 67 million points is slow | Erode at a coarser grid, then add detail; cache |
| Long step lists get slow | Cache checkpoints every few steps; `terrain.check` warns |
| Many new shader variants | One terrain vertex part, reusing the world-position-offset route |
| Memory at the largest size | 16-bit heights; weights at half the resolution if needed |

**Order.** 24.5a, then 24.5b and 24.5c side by side, then 24.5d and 24.5e. The tools in 24.5f start after 24.5a, since `terrain.preview` helps every later step.

### Phase 24.6: World partition
Detail level: **Refined 2026-12-30** · ADR-0566 · Estimate: 9–12 weeks

**Objective.** Worlds larger than memory, up to 16 km across, with no loading screens. Each game sets how it behaves.

#### The author's decisions (2026-12-30)
| # | Decision |
|---|---|
| W1 | Worlds up to **16 km** across, with today's number format. Larger worlds stay in the backlog. |
| W2 | **The engine is for any kind of 3D game**, so the far view is a setting. Both ways are built: chosen landmarks, and automatic stand-ins for everything. |
| W3 | **An area left behind can reset or be remembered**, as the game chooses. The default is reset. |
| W4 | **An automatic grid, plus rooms marked by hand** that load whole. |

#### What the code does today
- `stream_in` and `stream_out` (ADR-0450) load a whole scene in one go, between ticks, on the simulation thread. Modules that set up at play start (spawners, authored subsystems) miss what streams in, and end-play processors don't run for what leaves.
- `AssetDb` loads need `&mut` access and happen when first drawn. Nothing evicts GPU data by budget.
- `sync_bodies` walks every entity each tick. Adding bodies has no batch path.
- The navmesh is made of tiles, but the Recast shim can only add them.
- The server knows which entities each player can see. A scene entity whose level isn't loaded on a client "arrives bare".
- `concordia-cluster` and meshoptimizer simplify meshes, and M15 can unwrap a merged one.

#### Decisions
| # | Decision | Why |
|---|---|---|
| D1 | **What is loaded is simulation state, decided by tick.** A cell is asked for at one tick and joins a fixed number of ticks later. If the disk is late, the game waits and logs it. | Replays, servers and thread counts must agree, whatever the disk speed. |
| D2 | **Budgets that change the simulation are counts, not milliseconds** (entities joined per tick). Drawing budgets can be in time and bytes. | Same reason. |
| D3 | **The source is one text file per cell**, plus one for what is always loaded. | Small diffs, and two people or agents can work in different places. |
| D4 | **A root entity takes its children along.** Big things go in a coarser grid. | A house never loses its door. A castle isn't cut in four. |
| D5 | **This extends ADR-0450's streaming.** Both use one way in and one way out. | No second path. |
| D6 | **Pictures may lag, never the simulation.** A mesh not yet uploaded shows its stand-in, or nothing. | A hitch is worse than a late texture. |

#### The file and the settings
```ron
// highlands.world.ron        next to highlands.cells/always.scene.ron, 3_-2.scene.ron, …
(
    version: 1,
    cell_size: 128.0,          // metres
    coarse_levels: 2,          // 512 m and 2,048 m, for big things
    load_distance: 256.0,
    unload_distance: 320.0,    // farther than loading, so an edge never flickers
    join_after_ticks: 60,
    joins_per_tick: 256,
    left_behind: Reset,        // or Remember
    far_view: Full,            // Land | Landmarks | StandIns | Full
)
```
- **Components:** `StreamingSource { distance_scale, look_ahead_seconds }` (players and cameras have it by default); `AlwaysLoaded`; `LoadRegion { name, shape, load: Near(f32) | Manual }` with `InRegion(name)`; `LeftBehind(Reset | Remember)`, which overrides the world's setting for an entity or a region; `Landmark { mesh, shown_from }`; `NoStandIn`.
- **Signals:** `CellLoaded`, `CellUnloading`, `RegionLoaded`.
- **Scripts:** `ctx.is_loaded(at)`, `ctx.load_region(name)`, `ctx.hold_loaded(at, radius)` (before a teleport or a cutscene).
- **Tools:** `partition.create { scene }`, `partition.open { area }`, `partition.status`, `partition.check`, `partition.assign`, `partition.build_far`, `partition.fly { path }`.

#### Steps
**24.6a: Files and editing (6–8 days)**
1. `crates/concordia-partition`: the format, sorting entities into cells, canonical text. `partition.create` splits any scene and loses nothing.
2. The edit world opens an area, not everything. Saving writes only the cells touched, and moving something across a line moves its text. One undo step covers both files.
3. **References:** inside a cell, a region or to what is always loaded, always fine. Across cells, a script sees "not loaded" until the other side is there. `partition.check` lists each one.
4. The editor draws the grid, with loaded cells and regions in colour.
5. **Tests:** `splitting_and_joining_a_scene_loses_nothing`, `moving_an_entity_moves_its_text`, `an_untouched_cell_file_is_never_rewritten`, `a_cross_cell_reference_is_reported`.

**24.6b: Loading in play (8–10 days)**
1. A system picks cells from the sources' positions and speeds, in hashed state. A background thread reads and parses. Entities join in id order, still things first, up to the count per tick.
2. Modules get `cell_joined` and `cell_leaving` hooks. Spawners, authored subsystems and end-play processors work for them. This closes ADR-0450's known gaps.
3. Physics bodies are added and removed in batches, and `sync_bodies` visits only what changed.
4. **Teleports:** `hold_loaded` first, or the game waits at arrival.
5. **Regions** load near their door, or by hand.
6. **Tests:** `a_replay_hashes_the_same_on_a_slow_disk`, `loading_order_is_the_same_at_any_thread_count`, `walking_an_edge_never_flickers`, `a_room_loads_whole`, `spawners_in_a_cell_start_when_it_joins`, `a_late_cell_makes_the_game_wait_and_says_so`.

**24.6c: Pictures, ground and paths (7–9 days)**
1. Meshes, textures and materials load in the background from the DDC or the packs, nearest and largest on screen first. GPU data is dropped, least recently used first, past a byte budget.
2. **Terrain:** the far levels stay loaded, and near height pages, colliders and dents come with their cell. Terrains side by side share their edge exactly.
3. **Navigation:** the shim gains `remove_tile`. Tiles are baked per cell, with borders, and join up when both sides are loaded. A path to somewhere unloaded goes as far as it can and says so.
4. Photon, shadows and distance fields let go of what leaves.
5. The cook lays out packs so that a cell's data is read together.
6. **Tests:** `gpu_memory_stays_under_its_budget`, `terrain_edges_meet_across_cells`, `a_path_crosses_a_cell_line`, `no_tick_does_file_reading_on_the_simulation_thread`.

**24.6d: What is left behind (4–6 days)**
1. **Reset (default):** a cell that leaves is forgotten. It comes back as authored.
2. **Remember:** what changed is kept as a small difference from the authored cell: moved, changed, destroyed and newly spawned entities. It is hashed, and it can be given to and taken from a save game (`ctx.partition_memory()`).
3. **Wanderers:** an entity belongs to the cell it stands in. One that walked away is not made twice when its home cell loads. When its new cell leaves, it resets to its home or is remembered there.
4. Components that hold engine state are left out of the difference by the same list that saves use.
5. **Tests:** `a_reset_camp_is_whole_again`, `a_remembered_sword_is_where_it_fell`, `a_wanderer_is_never_doubled`, `memory_survives_a_save_and_load`, `one_remembered_chest_in_a_reset_world`.

**24.6e: The far view (12–15 days)**
1. **Landmarks:** always loaded, and drawn with a simple mesh of their own or one made by simplifying. They swap for the real thing when its cell is ready, with a short dithered fade.
2. **Stand-ins:** for each coarse cell, the still meshes are merged, simplified and unwrapped, and their materials baked into one small set of textures. Results are cached by content, so only changed cells are rebuilt. The cook builds what is missing.
3. Up to two levels of stand-ins, for middle and far distances. They cast shadows into the far cascade and appear in fog, but light doesn't bounce from them.
4. **Settings:** `far_view` for the world, `NoStandIn` for one thing, and the size below which small things are left out. `Land` builds nothing.
5. **Tests:** `every_far_view_setting_shows_what_it_says`, `a_change_rebuilds_one_stand_in`, `a_swap_has_no_gap_or_double`, and a picture test of stand-ins against the real meshes at their swap distance.

**24.6f: Many players (4–5 days)**
1. The server loads what every player's sources need. A client loads what its own need, with a little more distance than the server uses to send.
2. An entity that arrives before its cell waits for it, and is never shown bare.
3. **Reset** happens once no player is near.
4. **Tests:** `two_players_far_apart_load_two_areas`, `an_entity_never_arrives_bare`, `a_cell_stays_while_one_player_remains`.

**24.6g: Import, sample and docs (4–5 days)**
1. Unreal: worlds with World Partition import with their grid size and always-loaded actors. Data layers and Unreal's own far meshes are reported, not mapped.
2. A sample world of 8 km with a town, a dungeon under a field and a landmark, seen from above and from the ground. `partition.fly` measures the crossing.
3. Guide: `docs/guides/world-partition.md`, with settings suggested for a top-down game, a first-person game and a driving game.

**Targets, first measured in 24.6b:** no tick or frame over budget because of loading at 30 m/s on the M3 Pro; at most 1 ms a tick for joining; memory flat after ten minutes of flying.

**Done when** the sample is crossed on foot and at driving speed with no hitch, under both `Reset` and `Remember`, and the author approves the far view from the ground and from above.

**Risks**
| Risk | Mitigation |
|---|---|
| Hidden "everything is loaded" assumptions in modules | The two hooks, and a test that runs each sample scene partitioned |
| Waiting for a slow disk is itself a hitch | Look ahead by speed; longer `join_after_ticks` for fast games |
| Baked stand-ins look unlike the originals | Picture test at the swap distance; landmarks for what matters |
| Remembered differences grow without end | A size report and a limit, with the oldest reset first and logged |
| Accuracy at 8 km from the centre | A test walks, stacks boxes and animates there |

**Order.** 24.6a → 24.6b. Then 24.6c, 24.6d and 24.6f side by side. 24.6e can start after 24.6a. Terrain paging in 24.6c needs 24.5b and 24.5c.

### Phase 24.7: Gaussian splats
Detail level: **Refined 2026-12-30** · ADR-0567 · Estimate: 5–6.5 weeks

**Objective.** Photo-real captures of real places that players can walk through, beside ordinary game objects that look as if they belong there.

#### The author's decisions (2026-12-30)
| # | Decision |
|---|---|
| S1 | **Places to walk in**, as well as objects and backdrops. A hidden shape gives collision. No moving captures. |
| S2 | **Tint, shadows and simple light.** A capture keeps its own light, game objects shade it, and lamps brighten it roughly. Each part can be turned off. No full relighting. |
| S3 | **PLY, SPZ and glTF** import. |
| S4 | **Clean-up by AI tools:** crop, remove floaters, turn upright, scale and thin out. Nothing changes the original file. |

#### What the code does today
- Nothing knows about splats.
- Sparx sorts particles on the GPU per emitter (`sparx_sort.slang`). A capture needs millions sorted together.
- The translucent pass, the temporal resolve, fog and depth of field all read scene depth.
- `concordia-gen` turns distance fields into meshes (surface nets), and meshoptimizer simplifies them. `TriMesh` colliders and the navmesh take the result.

#### Decisions
| # | Decision | Why |
|---|---|---|
| D1 | **Work from the paper only** (Kerbl et al. 2023). The authors' own code is non-commercial and is never opened. | Clean-room rule. |
| D2 | **Splats are blended in the colour space they were trained in**, in a target of their own, then turned into scene light and laid over the frame. | Trained colours blend as screen colours. Blending them as linear light looks wrong. |
| D3 | **One sort for all captures in view**, by distance. | Two captures that overlap must mix correctly. |
| D4 | **Every capture can have a proxy:** a plain mesh of its solid parts, made by a tool. | Collision, navigation, shadows, lamps and Photon all need a surface. |
| D5 | **Clean-up is a list of steps in a text file**, applied at import. | Same idea as terrain (ADR-0565): readable, undoable, and the source stays whole. |
| D6 | **A budget of splats per frame**, with coarser levels made at import. | A phone scan has a million; a street can have ten. |

#### The file and the component
```ron
// chapel.splat.ron           beside the source file, chapel.spz
(
    version: 1,
    source: "chapel.spz",
    steps: [
        Upright(up: (0.02, 0.99, -0.05)),
        Scale(from: 1.37, to_metres: 2.0),       // a known length in the capture
        CropBox(min: (-6.0, -0.2, -9.0), max: (6.0, 8.0, 9.0)),
        RemoveFloaters(neighbours: 8, distance: 0.3, min_opacity: 0.05),
        Thin(keep: 0.7),
    ],
    colour_detail: 2,                            // 0 to 3: how much colour shifts with the view
    proxy: (voxel: 0.08, solid_above: 0.5, max_triangles: 60000),
)
```
```rust
pub struct SplatCloud {
    pub asset: AssetRef,
    pub tint: [f32; 3],
    pub brightness: f32,          // how bright the capture is in scene light
    pub receive_shadows: f32,     // 0 to 1; 0 turns it off
    pub receive_lights: f32,      // 0 to 1
    pub cast_shadows: bool,       // the proxy casts
    pub light_others: bool,       // Photon bounces the capture's colours onto game objects
}
```
- **Tools:** `splat.import`, `splat.edit` (steps), `splat.proxy`, `splat.stats` (counts, memory, size, floaters, what each step removed), `splat.preview` (overhead and side pictures, with a metre grid).
- **Settings:** `[render.splats] budget = 2000000`, `memory_mb = 512`.

#### Steps
**24.7a: Reading and cleaning (5–6 days)**
1. `crates/concordia-splat`: readers for PLY and SPZ in Rust, and glTF's splat extension in the glTF importer. Bad numbers, wrong counts and huge files are refused with a reason.
2. Each format's axes and units become ours. Captures rarely know their real size, so the stats say so until `Scale` is set.
3. The clean-up steps run in order, the same on every platform, and the result is cached.
4. The artifact: splats in groups of 256 by position, packed small, with coarser levels made by merging near ones.
5. **Tests:** one per format from files the tests generate; `the_same_steps_give_the_same_bytes`, `a_floater_goes_and_the_wall_stays`, `a_broken_file_is_refused_with_a_reason`, `spz_and_ply_of_one_capture_agree`.

**24.7b: Drawing (8–10 days)**
1. The GPU drops groups out of view, picks levels to fit the budget, sorts by distance with a radix sort, and draws one quad per splat with an indirect draw. Works on Metal and Vulkan.
2. Blending as in D2. Meshes in front hide splats by depth, and splats cover meshes behind them by their opacity.
3. A depth is written where a capture is mostly solid, so fog, depth of field, picking and the temporal resolve work.
4. **Limit, stated in the guide:** glass and particles sort against a capture as a whole, by the depth above, and not against single splats.
5. **Measure at the end of this step.** If two million splats cost over 5 ms on the M3 Pro at 1440p, lower the default budget before going on.
6. **Tests:** `the_sort_matches_the_cpu`, `a_small_cloud_matches_a_cpu_drawn_picture`, `a_mesh_passes_in_front_and_behind`, `two_clouds_mix_in_order`, `a_still_camera_gives_a_still_picture`, `the_budget_holds`.

**24.7c: The proxy (4–5 days)**
1. `splat.proxy` adds up how solid each small cube is, makes a surface from that, simplifies it, and keeps the capture's average colours on its corners.
2. It becomes a static collider and feeds the navmesh. It is an ordinary mesh asset, so a person or an AI can replace it with a better one.
3. The preview draws the proxy over the capture, so holes in a floor are easy to see. `splat.stats` reports gaps in walkable ground.
4. **Tests:** `a_character_walks_through_a_captured_room`, `the_proxy_stays_within_two_cubes_of_the_surface`, `a_path_crosses_a_captured_floor`.

**24.7d: Light (5–6 days)**
1. **Shadows on it:** the sun's and lamps' shadows from game objects darken the capture, using the depth from 24.7b and the proxy's normals. The proxy itself never shadows the capture, since the photo already has those shadows.
2. **Lamps:** a lamp adds the capture's colour times its light, by distance and the proxy's normal.
3. **Onto others:** the proxy casts shadows on game objects, and Photon treats its colours as a faint light, so a character in a red room picks up red.
4. The path tracer draws the proxy with its colours and says so. It doesn't draw splats.
5. **Tests:** `feet_cast_a_shadow_on_a_captured_floor`, `the_capture_never_shadows_itself`, `each_part_turns_off`, and goldens for each.

**24.7e: Tools, sample and docs (3–4 days)**
1. The five tools, their role scopes, and captures inside 24.6's cells and regions, loaded and dropped by the memory budget.
2. The cook ships the cleaned artifact, never the original, and lists the capture's licence with the other assets.
3. A sample room with a character, a lamp and thrown boxes. The capture must be the author's own or openly licensed.
4. Guide: `docs/guides/gaussian-splats.md`: how to capture, clean up and set the size, and what splats can't do.

**Done when** a character walks through a captured room, casts a shadow, is lit by it, and the author approves the pictures.

**Risks**
| Risk | Mitigation |
|---|---|
| Too slow on the dev Mac, with many soft layers over each pixel | The measure in 24.7b; levels, the budget and dropping nearly invisible splats |
| Popping as the sort or the levels change | Sort every frame; fade between levels |
| Shiny or thin things leave holes in the proxy | Reported gaps; replaceable proxy |
| Private things in real captures (faces, papers, plates) | The guide says to check, and the crop removes them from what ships |
| glTF's compressed splat extension was still a draft when this was planned | Read the registry at the start; take the base extension first |

**Order.** 24.7a → 24.7b. 24.7c needs only 24.7a. 24.7d needs both. The phase needs nothing from 24.1–24.6 except the last tie-in in 24.7e.

**References (documents and permissive code only)**
- Kerbl, Kopanas, Leimkühler and Drettakis, "3D Gaussian Splatting for Real-Time Radiance Field Rendering" (SIGGRAPH 2023): the paper, not its code.
- [SPZ](https://github.com/nianticlabs/spz), Niantic's compressed format (MIT, by Niantic's statement).
- `KHR_gaussian_splatting`: reported as ratified on 2026-09-03 by [one secondary source](https://radiancefields.com/platforms/the-khronos-group), with SPZ compression a separate draft. Confirm in Khronos' registry.

### Phase 24.8: Gate, docs and close-out
- **Deliverables:** the gate, guides for each feature, Studio role scopes for the new tools (within ADR-0073's budgets), the README's comparison rows ticked, the full regression.

## Milestone gate
`tests/gates/m24.rs` (`just gate M24`), on `examples/m24-valley/`:
1. The player crosses a partitioned terrain on foot and at driving speed. Cells load and unload within budget, footprints show in the snow, and far landmarks and stand-ins swap without a gap.
2. A character's face plays a spoken line through morph targets.
3. A character flinches at a hit, is knocked down and gets up. Another dies and loses a limb. A door on a hinge and a chain move as joints.
4. The player walks through a captured room and casts a shadow in it.
5. Golden stills at fixed points on Metal and Vulkan.
6. The replay gives the same hashes twice, and the packaged build plays the same replay.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Six features make a long milestone | Independent streams, each merged when ready; M25 needs only 24.1 and 24.2 |
| Background loading breaks deterministic replay | Cells join the world on a recorded tick, never "when the disk is ready" |
| Large worlds lose position precision | 16 km at most (24.6, W1), with a test 8 km from the centre |
| Splats cost too much on the dev Mac | A splat budget with levels of detail; measure early in 24.7 |
| Splat reference code has a non-commercial licence | Work from the papers only, and record it in the crate's `AGENTS.md` (clean-room rule) |
| Lip sync without a trained aligner looks poor | Tracks stay editable; opt-in aligner plugins; judged on still strips |

## Open questions (for 24.0)
1. **One milestone or lettered parts?** Splitting M24 as M23 and M25 are gives each part its own gate. I recommend M24a characters (24.1–24.4), M24b worlds (24.5–24.6) and M24c splats (24.7).
2. **What M22 and M23 changed.** These steps were written before M22 and M23 finished. Check the network and actor parts of 24.4 and 24.6 against them.
3. **Is the glTF splat extension final?** Read Khronos' registry (24.7).

## ADRs to write (block 0560–0579)
- **0560:** the milestone and its boundaries (written, Proposed).
- **0561:** morph targets (written, Proposed). **0562:** faces and lip sync (written, Proposed).
- **0563:** joints (written, Proposed). **0564:** ragdolls (written, Proposed).
- **0565:** terrain (written, Proposed).
- **0566:** world partition (written, Proposed).
- **0567:** Gaussian splats (written, Proposed).

## Effort estimate
| Phase | Estimate |
|---|---|
| 24.0 Refinement | 2–3 days |
| 24.1 Morph targets | 7–9 days |
| 24.2 Faces and lip sync | 8–11 days |
| 24.3 Joints | 2–2.5 weeks |
| 24.4 Ragdolls, hit reactions, lost limbs | 4.5–6 weeks |
| 24.5 Terrain | 6–8 weeks |
| 24.6 World partition | 9–12 weeks |
| 24.7 Gaussian splats | 5–6.5 weeks |
| 24.8 Gate and close-out | 1–2 weeks |

24.1 and 24.2 were 3–4 and 4–6 days in M25a's outline. Refining them added the path tracer's posed meshes, the Godot import, eyes and blinks, and playing in games as well as cinematics. The other phases are sized from their refined steps, and nothing has been measured yet.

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
