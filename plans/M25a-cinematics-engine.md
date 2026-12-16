# M25a: Cinematics engine (cinematic assets, live playback, faces, dialogue, pre-rendered shots)
Status: Planned (author decision, 2026-12-08; ADR-0520 Proposed) · Depends on: M2 (Terra signals, audio 2.7a, in-game UI 2.7b, replay 2.8), M8 (physics sensors), M12 (`.clip.ron`, curves, rigs, IK), M16 (the physical camera, DoF, motion blur), M20 (clip format additions, `anim.render` preview streaming) · Detail level: **Outline; refined at 25a.0** · Estimated effort: ~7–9 weeks, author plus parallel agent workstreams

> Added on 2026-12-08 by the author's decision. M25 is split into four parts, each with its own plan and gate: **M25a engine** (this file), [M25b script room](M25b-script-room.md), [M25c crew](M25c-cinematics-crew.md) and [M25d first film](M25d-first-film.md). ADR block 0520–0539. **Not test-first** (the author's decision, 2026-12-07): each step is built first, then the tests worth having are added at the end of the step, before its PR.

## Goal & context
A solo developer should be able to make a high-fidelity cutscene that the player triggers in the game, with an AI crew doing the labour (M25c) and the human supplying the taste (M25b). The engine already has many of the building blocks:
- clips, curves and tweens on any reflected field (`concordia-anim`)
- rigs and IK (`concordia-rig`)
- a physical camera with DoF and motion blur (M16)
- cues, buses and a bit-identical offline audio render (`concordia-audio`)
- trigger volumes that raise Terra signals
- deterministic replay
- the headless Blender bridge (ADR-0085)

What it lacks is the **cinematic** itself: a text asset that puts shots, cameras, performances, dialogue and sound on one timeline and binds them to live game entities. It also lacks faces, dialogue, capture and a pre-rendered path.

The author's decisions (2026-12-08):
1. **Live playback is the default.** A cinematic plays in the running game, in real time, with the player's actual character and gear. **Pre-rendered** video is an opt-in per cinematic, for very high-quality shots such as path-traced hero shots.
2. **Concordia owns the film; Blender is a workshop.** The cinematic, the bindings to the game, the trigger, the handoff, the audio and the final render all live in Concordia. Blender is optional: a shot goes out to Blender as a layout and comes back as a *take*. The engine never links Blender (ADR-0085).
3. **The word "cinematic"** is used for files, the API and the crate. "Sequence" already means an Animation Sequence in M20's editors.

## Scope / Non-goals
**In scope**
- The `.cinematic.ron` format and the `concordia-cinematic` crate: shots, tracks, bindings and takes.
- A deterministic evaluator and a player with the game handoff: trigger, input lock, camera blend, skip and restore.
- `cinematic.*` Engine API methods and MCP tools.
- Morph targets end to end, plus visemes and a lip-sync track.
- Dialogue lines, subtitles and ducking.
- Skeleton retargeting.
- Capture: frame sequences, a playblast, a contact sheet and an optional ffmpeg encode.
- Pre-rendered mode with in-game video playback.
- Blender bridge v2: layout export and take import.

**Not in scope**
- Any UI. That is M25b.
- The crew. That is M25c.
- Motion matching, full-body IK, physics-based animation and crowd cinematics (backlog).
- Cloud TTS or any API-keyed service. Voice comes from the human's recordings or an opt-in plugin (rule zero).
- Nonlinear video editing of external footage.

## Dependencies (what must already exist, from which milestone)
- **M2:**
  - Terra signals and observers.
  - `concordia-audio`: cues, buses and offline render.
  - In-game UI, used for subtitles.
  - Replay v0.
- **M8:** physics sensors (`ContactBegan`).
- **M12:** `.clip.ron`, `concordia-anim` curves and tweens, rigs, IK, baking.
- **M16:** `Camera` fields (aperture, focus, shutter, grading), DoF and motion blur.
- **M20:**
  - The clip format additions (ADR-0421).
  - `anim.render` streaming through the preview slot, which capture reuses.
  - The shared Hermite curves.
- **M4/M14:** `concordia-pathtrace` for path-traced frames.
- **M19** (optional): the player runtime, which must play pre-rendered video in shipped games.

## Crates, modules & directories (created / touched)
**New**
- `crates/concordia-cinematic`: the format, the evaluator, the player processor and takes.
- `crates/concordia-video`: decoding the pre-rendered video, and syncing it to the audio clock.

**Touched**
- `concordia-anim`: morph weight channels in `clip.rs` (skipped today) and a retarget module.
- `concordia-render`: GPU morph targets next to `skinning.rs`, frame-sequence capture, and a video plane or fullscreen pass.
- `concordia-pathtrace`: morph parity and frame capture.
- `concordia-audio`: dialogue lines, a ducking sidechain, and subtitles timing.
- `concordia-import-gltf` and `concordia-import-fbx`: shape keys and cameras.
- `concordia-api` and `concordia-mcp`: `cinematic.*`, `dialogue.*`, `face.*`, `blender.*`.
- `tools/blender-bridge`: layout export and take import.

**Elsewhere**
- `tests/gates/m25a.rs`.
- `examples/m25a-cinematic/`: a small original scene.

## Phases
Each step lists its objective, deliverables, the tests added at the end of the step, implementation notes and done criteria. 25a.0 refines them in detail.

### Phase 25a.0: Refinement and ADRs
- **Objective:** turn this outline into refined steps and write ADR-0520.
- **Deliverables:**
  - The refined plan.
  - ADR-0520 confirmed, with ADR-0523+ as needed (the video codec, the viseme set).
  - The codec decision (see Open questions).
- **Done criteria:** the author approves the refined plan.

### Phase 25a.1: The `.cinematic.ron` format
- **Objective:** a canonical, diffable text format for a cinematic.
- **Deliverables:**
  - `Cinematic { version, rate: Rational, mode: Live|Prerendered, bindings, shots, tracks, takes, source }`.
  - **Bindings** are by entity name, tag, or *spawnable* (a prefab spawned for the cinematic and despawned after).
  - **Shots** are ranges on the master timeline with a camera binding.
  - **Tracks:** transform, clip, property curve, camera cut, audio cue, dialogue line, signal, subtitle, visibility, spawn.
  - **Takes:** several alternatives per track slot, with one `active`.
  - **`source`** links shots and lines to screenplay block ids (M25b).
  - Stable ids, canonical formatting, and an in-memory migration slot for later versions (the ADR-0281 pattern).
- **Tests (end of step):** round-trip and canonical formatting; unknown fields refused (`deny_unknown_fields`); rate and timecode maths; bad bindings reported with the offending path.
- **Implementation notes:** reuse `concordia-scene`'s canonical RON writer. Timecode is a frame count at a rational rate, never floating seconds.
- **Done criteria:** a hand-written two-shot cinematic parses, formats canonically, and round-trips byte for byte.

### Phase 25a.2: Evaluator
- **Objective:** a pure function from (cinematic, time) to the writes for that time.
- **Deliverables:**
  - `evaluate(&Cinematic, Frame) -> Evaluation`. Its output is transform writes, poses (clip sampling plus blends), reflected property writes (via `concordia-reflect`), the active camera, cues to start or stop, and signals to raise.
  - Blending between overlapping clips, with ease curves.
  - Takes resolved to the active one.
- **Tests (end of step):** sampling at shot boundaries, blends, property curves on `Camera.focus_distance`, take switching, and determinism (identical output across runs and thread counts).
- **Implementation notes:**
  - Reuse `concordia-anim`'s curves, tweens and clip sampling, and the reflected-field path tweens already use.
  - No new curve maths: one Hermite implementation (M20).
- **Done criteria:** the evaluator drives the example scene headless, and its frame hashes are stable.

### Phase 25a.3: The player and the game handoff
- **Objective:** play a cinematic in the live game and hand control back cleanly.
- **Deliverables:**
  - A `CinematicPlayer` component and processor.
  - The signals `PlayCinematic`, `CinematicStarted`, `CinematicFinished` and `CinematicSkipped`.
  - A trigger recipe: a sensor's `ContactBegan` goes through a script or event graph to `PlayCinematic`.
  - An input lock with a skip action.
  - Camera blend in and out through `Camera.priority`.
  - Saved and restored game state for bound entities, with an `on_finish: Restore|Keep` choice per binding.
  - Pausing gameplay processors by phase.
- **Tests (end of step):** a replay of trigger → play → skip → control back; player position and input state restored; a skip mid-blend; the cinematic fires once unless it is marked repeatable.
- **Done criteria:** in the example, walking into the sensor plays the cinematic and returns control.

### Phase 25a.4: The Engine API and MCP tools
- **Objective:** agents and the editor build cinematics through the API.
- **Deliverables:**
  - `cinematic.create`, `cinematic.get`, `cinematic.apply` (an edit list, all or nothing, one undo step through `Engine::write_text`, the M20 pattern), `cinematic.evaluate` (a pose or frame report at a timecode), `cinematic.play`, `cinematic.stop`, `cinematic.take_select` and `cinematic.render` (25a.9).
  - Edits go through `concordia-command` with an `Actor`.
  - The tools are added to role scopes in M25c. The schemas are slimmed so each role stays within the 55k budget (ADR-0073).
- **Tests (end of step):** apply all-or-nothing, undo, attribution, and the schema size per tool.
- **Done criteria:** an MCP client builds the example cinematic from empty.

### Phase 25a.5: Morph targets
- **Objective:** shape keys play, render, and path-trace.
- **Deliverables:**
  - Morph weights sampled in `concordia-anim/src/clip.rs`, which skips them today.
  - A `MorphWeights` component.
  - GPU morph deltas applied before skinning, in the same pass family as `concordia-render/src/skinning.rs`.
  - CPU parity in the CPU skinning reference and the path tracer.
  - Shape keys from glTF and FBX.
- **Tests (end of step):** CPU and GPU parity on a morphed cube within tolerance; golden stills of a face at three weights; imported weight channels sampled.
- **Done criteria:** a glTF face with shape keys animates in the viewport and in a reference render.

### Phase 25a.6: Faces and lip sync
- **Objective:** faces that speak and emote.
- **Deliverables:**
  - The engine's **viseme set**, taken from public phoneme→viseme research and recorded in the ADR, plus a face map from visemes and expressions to a model's shape keys.
  - A viseme track, plus eye look-at (reusing the M12 aim and look-at units) and blinks.
  - `face.lipsync` builds a viseme track offline from a line's audio and its text. It uses energy and spectral features plus the text's phonemes from a small built-in grapheme→phoneme table. Better aligners are opt-in plugins.
- **Tests (end of step):** a deterministic viseme track for a fixture line; the face map validated against the model's shape keys.
- **Done criteria:** a fixture line plays with readable lip sync, as judged by the author on a still strip.

### Phase 25a.7: Dialogue, subtitles and ducking
- **Objective:** lines spoken, captioned and mixed.
- **Deliverables:**
  - `.line.ron` dialogue lines: speaker, text, the source screenplay block id, a VO cue, a viseme track and timing.
  - A dialogue track.
  - Subtitles drawn through in-game UI, with a style asset.
  - Ducking: a dialogue bus sidechains music and SFX buses, with attack and release.
  - `dialogue.*` tools.
- **Tests (end of step):** subtitle timing against line timing; ducking gain curves in the bit-identical offline render; missing VO falls back to subtitles plus a timing estimate.
- **Done criteria:** the example's two lines play with subtitles, and the music ducks under them.

### Phase 25a.8: Retargeting
- **Objective:** play library or mocap clips on any humanoid.
- **Deliverables:**
  - A skeleton map (`.skelmap.ron`: bone roles to bones).
  - Rest-pose retargeting, with scale handling for translation.
  - `anim.retarget` writes a `.clip.ron`.
  - This takes over M20 follow-up 11's retargeting part.
- **Tests (end of step):** retargeting a clip between two fixture skeletons keeps foot contact within tolerance; round-tripping to the same skeleton is the identity.
- **Done criteria:** a clip made for one fixture skeleton plays on another in the example.

### Phase 25a.9: Capture
- **Objective:** produce the frames humans review and the pre-rendered path uses.
- **Deliverables:**
  - `cinematic.render { range, quality: Playblast|Final|PathTraced, size }` writes a frame sequence under `.concordia/renders/<id>/`, plus the offline audio render.
  - A contact sheet: one still per shot at its mid point, or at marked frames.
  - An optional encode with the user's own `ffmpeg` (found on `PATH`, like Blender), giving a review MP4.
  - Without ffmpeg, the frames and a WAV are the review output.
- **Tests (end of step):** frame counts and rates; deterministic frames in Final quality (golden hashes on CPU paths); the contact sheet's layout; ffmpeg absence handled.
- **Implementation notes:** reuse the preview slot and the frame streaming from M20's `anim.render`, and `capture.reference` for path-traced frames.
- **Done criteria:** the example renders a playblast and a contact sheet in minutes on the dev Mac.

### Phase 25a.10: Pre-rendered mode
- **Objective:** opt-in, very high-quality shots that play as video in the game.
- **Deliverables:**
  - `mode: Prerendered` per cinematic, or per shot as a hybrid.
  - `cinematic.bake` renders the shot or cinematic and encodes it into the project's cooked format.
  - In-game playback: a fullscreen pass or a video plane, audio-clock sync, skip, and the same signals and handoff as live mode.
  - M19's player must include the decoder.
- **Tests (end of step):** A/V sync drift under one frame over 60 s; skip mid-video; signals match live mode; the bake is reproducible from the same inputs.
- **Done criteria:** the example's hero shot plays pre-rendered inside the live game.

### Phase 25a.11: Blender bridge v2
- **Objective:** the round-trip to the optional workshop.
- **Deliverables:**
  - `blender.layout_export {cinematic, shot}` writes a `.blend` with proxies of the set, bound characters at their marks, the shot camera, the frame range and scratch audio.
  - `blender.take_import` brings back actions, shape-key animation and cameras as clips and camera tracks. They land as a new **take** with provenance: the Blender version, the script hash and the time.
  - The bridge stops forcing `export_cameras=False` for takes, and exports shape keys.
  - These run headless through the existing bridge process (ADR-0085). A human can also open the `.blend` by hand.
- **Tests (end of step):** layout then import is the identity on an untouched shot; an imported take's camera matches its focal length and sensor; provenance is recorded. Tests skip cleanly without Blender, like Vulkan tests on a Mac.
- **Done criteria:** an animator agent keys a shot in Blender headless, and it plays as a take.

## Milestone gate
`tests/gates/m25a.rs` (run by the workspace test run; `just gate M25a`). On `examples/m25a-cinematic/`:
1. A sensor triggers a two-shot cinematic with a camera cut, a VO line with subtitles and ducking, a morph-driven face, and a handoff back to the player.
2. Golden stills at fixed timecodes.
3. A replay of the trigger, a skip and the handoff.
4. A bit-identical offline audio render.
5. The pre-rendered variant plays in-game, with the same signals.
6. A Blender take round-trips (skipped when Blender is absent).

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Lip sync without an ML aligner looks poor | Keep the track editable in Blender (25a.11), with opt-in aligner plugins; judge it on still strips, not by a metric |
| The video codec's licence and size in shipped games | Pick a royalty-free codec with a permissive decoder (AV1 via dav1d, BSD-2); decide at 25a.0 |
| Restoring game state after a cinematic is subtle | Restrict it to bound entities, with explicit `on_finish`; replay tests on every edge (skip, mid-blend) |
| Tool schemas exceed role budgets | Slim schemas: one `cinematic.apply` with an edit enum, not one tool per edit |
| Path-traced frames are slow on the dev Mac | Pre-rendered bakes are opt-in and resumable per frame, and the playblast is the review default |

## Open questions
1. **The video codec:** AV1 (dav1d), VP9 (libvpx) or an image-sequence pack. I recommend AV1 via dav1d.
2. **Hybrid cinematics** (some shots pre-rendered, some live): should that be in 25a.10, or later? I recommend in, since it is the common case for hero shots.
3. **Lip sync without audio** (a scratch line from text only): timing from the text's word rate. I recommend yes.

## ADRs to write (block 0520–0539)
- **0520:** the cinematics architecture: the `.cinematic.ron` asset, bindings and takes, live by default with pre-rendered as an opt-in, the handoff, and the Blender-as-workshop boundary.
- **0523** (if needed): the video codec and in-game playback.
- **0524** (if needed): the viseme set and the face map.

## Effort estimate
| Step | Estimate |
|---|---|
| 25a.0 Refinement | 1 day |
| 25a.1 Format | 2–3 days |
| 25a.2 Evaluator | 3–4 days |
| 25a.3 Player and handoff | 3–4 days |
| 25a.4 API and tools | 2 days |
| 25a.5 Morph targets | 3–4 days |
| 25a.6 Faces and lip sync | 4–6 days |
| 25a.7 Dialogue | 3 days |
| 25a.8 Retargeting | 3–4 days |
| 25a.9 Capture | 3 days |
| 25a.10 Pre-rendered | 5–7 days |
| 25a.11 Blender bridge v2 | 3–4 days |
| Gate | 1–2 days |

## As built
(Filled in as each step lands.)

## References (clean room)
- Public phoneme→viseme research and published viseme tables (cited in ADR-0524 when written).
- glTF 2.0 specification: morph targets and cameras.
- Blender Python API documentation (the bridge runs in the user's own Blender).
- dav1d (BSD-2) documentation, if chosen.
- Film-craft literature on shot grammar is cited in M25c's skills, not here.
