# M20: Animation editors (the Sequence and Blueprint editors)
Status: **In progress** (20.0 merged #477; 20.1 merged #478; 20.2 merged #480; 20.3 merged #481; 20.4 merged #482; 20.5 merged #483; 20.6 merged #484; 20.7 merged #485; 20.8 merged #486; 20.9 merged #487: Phase 1, the Sequence editor, is complete; 20.10 merged #488; 20.11 merged #490; 20.12 merged #491; 20.13 merged #492; 20.14 merged #493; Phase 2 built. 20.15, the m20_blueprint gate and ADR-0422 Accepted, is deferred to the backlog §13 by the author, 2026-12-08). **Not test-first:** by the author's order (2026-12-08), each step is built first, then its tests (quality, acceptance and performance) are written and run at the end of that step, before its PR · Depends on: M2 (clips 2.4, animgraphs 2.4.3, `anim.*` tools 2.4.4), M12 (`.clip.ron`, `anim.key_*`, `anim.preview`, auto-key, rig baking), M13 (animgraph v2), M18 (Nightfall, the tabbed workspace ADR-0381, the material editor's preview slot ADR-0385) · Detail level: **Refined (20.0)** · Estimated effort: Phase 1 ~18–22 days, Phase 2 ~12–15 days, author plus agents

> Added on 2026-12-08 by the author's decision. ADR block 0420–0439.

## Goal & context
The engine can play, author and bake animation, but it has no UI for any of it. It has text clips (`.clip.ron`: control curves, bone tracks, events), imported clips (glb/fbx `ClipData`), animation graphs (`.animgraph.ron` v2), key editing (`anim.key_get/set/delete`), scrub posing (`anim.preview`), auto-key from the gizmo, and rig baking. M12 deferred the timeline, the dope sheet and the curve editor. ADR-0381 says the animation editors open as workspace tabs.

The author wants animation editors that feel like Unreal's Persona family: the same layout, buttons, menus and submenus. They are built clean-room from Epic's public documentation, never from Unreal code or art, in our Nightfall style with Phosphor icons.

The author's decisions (2026-12-08):
1. **Order.** Phase 1 is the Animation Sequence editor. Phase 2 is the Animation Blueprint editor for our animgraphs. The rest of Unreal's animation editors are follow-ups.
2. **Words.** The UI uses Unreal's words: Notifies, Animation Sequence, Skeleton Tree, Asset Details, Preview Scene Settings, Asset Browser, Curves, Tracks, Anim Blueprint, My Blueprint and Anim Preview Editor. Files and the API keep our names: clip, events and animgraph.
3. **Imported animations** are changed through **Create Editable Copy**, which writes a `.clip.ron` with bone tracks.
4. **Bone tweaks** are additive layers over the copied motion. **Apply Layers** bakes them in.
5. **Notifies on imported animations** are edited in place, in the model's `.import.ron` (`clip_events`), with no copy needed.

## Scope / Non-goals
**In scope**
- The `anim` tab (Sequence editor) and the `animgraph` tab (Blueprint editor).
- The engine reads, edits and previews they need.
- The `.clip.ron` additions, and an animgraph layout field.

**Not in scope** (see Follow-ups)
- Pose Assets, Notify States, runtime anim curves.
- The Skeleton editor, Blend Spaces, Montages, Root Motion.
- Compression, recording, retargeting, the cinematic sequencer.
- The Mesh and Physics editors.

**Left out of the UI on purpose**
- **Save:** every change saves at once, as one undo step.
- **Sequence editor:** Make Static Mesh, Edit In Sequencer, and the Physics and Mesh modes.
- **Blueprint editor:** Diff, Class Settings, Class Defaults and the Debug filter.
- **Add Conduit:** our format has no conduits.

**Greyed out, with the tooltip "Not yet"**
- Under Create Asset: Pose Asset, Montage, Blend Space, Blend Space 1D and Aim Offset.
- Record, Apply Compression and Export Asset.
- The Root Motion and Additive Anim Type rows.
- Add Notify State….

## Dependencies (what must already exist, from which milestone)
| What | Where |
|---|---|
| Text clips, sampling, `anim.key_*`, `anim.preview` | M12 (`concordia-anim`: `clip_text*`, `key_methods.rs`, `preview.rs`) |
| Imported clips and `ModelSettings.clip_events` | M2/M5 (`concordia-import-model/src/settings.rs`, `concordia-assets/src/data.rs` `ClipEvent`) |
| Animgraphs and their player | M2 2.4.3, M13 (`concordia-assets/src/anim_graph.rs`, `concordia-anim/src/graph_player.rs`, `graph_eval.rs`) |
| Rig baking | M12 (`concordia-rig/src/bake.rs`) |
| The preview slot and streamed images | M18 18.23 (`concordia-render/src/preview.rs`, `PREVIEW_SLOT` in `thread.rs`) |
| Undoable text writes | `Engine::write_text` (`concordia-api/src/engine.rs`); the pattern is `rig.apply` (`concordia-rig/src/engine/methods/apply.rs`) |
| Tabs, the frame queue, graph cards, inspector rows | M18 (`workspace/tabs.ts`, `viewport/frameQueue.ts`, `graph/GraphNode.tsx`, `inspector/fields.tsx`, `outliner/tree.ts` and `rows.ts`) |

## Crates, modules & directories (created / touched)
**Rust**
- `concordia-anim`:
  - `clip_text/edit.rs` (new);
  - `clip_text.rs` (format additions);
  - methods `anim.render`, `anim.clip_get`, `anim.skeleton`, `anim.clips`, `anim.clip_apply`, `anim.clip_copy` and `anim.curve_sample`;
  - `sampled_clip`, `bone_tracks` and `reduce_keys`, moved here from `concordia-rig`.
- `concordia-render`: `preview.rs` split into `preview/{stage,material,anim}.rs`; `overlay.rs` (selected-bone highlight).
- `concordia-import-model`: `settings.rs` (`clip_notify_tracks`).
- `concordia-assets`:
  - `anim_graph_edit.rs` (new);
  - the `AnimGraph.layout` field;
  - methods `animgraph.read`, `animgraph.validate`, `animgraph.apply` and `animgraph.preview`.
- `concordia-rig`: calls the moved helpers.

**Editor**
- `editor/ui/src/ui/Splitter.tsx`.
- `editor/ui/src/anim/`: `AnimEditor`, `AnimViewport`, `playback.ts`, `Transport`, `timeline/`, `CurveEditor`, the panels.
- `editor/ui/src/animgraph/`.
- `workspace/tabs.ts`, `files/FileSystem.tsx` and `icons/`.

**Tests**
- Crate tests.
- `editor/ui/tests/fixtures/projects/anim/`.
- `tests/gates/m20_sequence.rs` and `m20_blueprint.rs`.

## Architecture
These choices are recorded in ADR-0420 (the editors), ADR-0421 (the clip format additions) and ADR-0422 (editing animgraphs).

**Tabs**
- `anim:<ref>`, where `<ref>` is a `.clip.ron` path or `asset:<id>#clip/<name>`.
- `animgraph:<path>`.

**The engine renders the preview**
- `anim.render` uses the render thread's existing preview slot (`PREVIEW_SLOT`) and streams images the way `material.preview` does.
- We rejected a second native viewport: it breaks ADR-0381's one-slot rule and needs new shell, Metal and X11 work.
- We rejected re-rendering in three.js: it duplicates skinning and lighting, and breaks "the editor is just an API client".

**Playback runs on the client clock**
- `requestAnimationFrame` turns time × speed into a fractional frame.
- `FrameQueue` keeps one frame in flight and drops stale requests. Playback therefore stays real-time and skips frames when the engine is busy.
- Stepping lands on exact frames.

**Clip format additions** (ADR-0421). The version stays 1. Every new field is defaulted and is left out of the text when empty, like `Material.shader`.
- `notifies: NotifyLayout { tracks: Vec<String>, placed: BTreeMap<String, Vec<String>> }`.
  - `placed[event]` runs parallel to `events[event]` and gives each instance its track name. A missing entry means the first track.
  - It is cosmetic only: playback ignores it.
  - Text clips store events as name → frames (`BTreeMap<String, Vec<u32>>`), so placement is per instance, not per name.
- `preview_mesh: Option<AssetRef>`.
- `source: Option<AssetRef>`: the imported clip a copy came from.
- `layers: BTreeMap<String, Vec<Key>>`.
  - These are additive bone channels named `<bone>.<translation|rotation|scale>.<x|y|z>`. Rotation is in Euler degrees.
  - They are sampled with the shared Hermite curves and added over the bone tracks in `Clip::bone_clip` and at import.

**Imported clips' notifies**
- They live in `ModelSettings.clip_events` (`ClipEvent { time, name }`, with times in seconds). The editor converts at the clip's rate.
- Their track names go in one new optional, defaulted field beside it: `clip_notify_tracks: BTreeMap<clip, NotifyLayout>`.

**Edits**
- Each edit call is a `*.apply` that takes a list of edit enums.
- It is written through `Engine::write_text`, as one undo step per call, all or nothing.
- Tabs re-read on `edit` and asset events (ADR-0385).

**Reuse, don't duplicate**
- Move `sampled_clip`, `bone_tracks` and `reduce_keys` from `concordia-rig/src/bake.rs` into `concordia-anim`, and have rig call them there.
- Make `bone_pose` (`concordia-anim/src/preview.rs`) public as `clip_pose`.
- `anim.key_set` and `anim.key_delete` become thin wrappers over `ClipEdit`.
- The curve editor asks the engine for sampled curves (`anim.curve_sample`); it never re-implements Hermite in TypeScript.

## Machine limits (every step)
- **RAM:** at most 55 GB in total across agents, builds and tests. Builds run through `cgate`, which has 2 slots.
- **Disk:** keep at least 100 GB free. At that point, prune dead worktrees, `target/` directories and sccache before continuing.
- Use `CARGO_BUILD_JOBS=3` for the tests crate.

## Phases

### Phase 1: the Animation Sequence editor (`anim` tab)
**Layout** (from Epic's Animation Sequence Editor page)
```
┌ [Create Asset ▾][Browse][Preview Mesh ▾][Create Editable Copy][Key][Auto Key][Reimport Animation] … [Animation|Blueprint] ┐
├ Asset Details | Skeleton Tree ┊ Viewport (anim.render; debug text; viewport menu) ┊ Details | Preview Scene Settings      ┤
├ Timeline: track tree | ruler, red playhead, keys and notifies                                    ┊ Asset Browser          ┤
│   Notifies ▸ 1, 2…  ·  Curves ▸ control ▸ channel  ·  Tracks ▸ bone                               ┊                        │
│ info bar: Animation · Percentage · Current Time · Current Frame                                  ┊                        │
│ transport |◀ ◀| ◀ ● ▶/❚❚ |▶ ▶| ⟳  (the loop button is red when on)                               ┊                        │
```
- Every divider is a draggable splitter, with sizes saved per tab kind.
- **Create Asset ▾** has Create Animation (Editable Copy) and Anim Blueprint.
- **Provisional until checked against a live UE editor:** the main menu contents, the viewport's Character, Show and LOD menus, the scrubber's frame-editing menu, and the frames-or-seconds toggle. Epic's docs don't cover them.

#### 20.0: Plan and ADRs
**Deliverables**
- This file.
- ADRs 0420–0422, Proposed.
- The rows in `plans/README.md`.
- The milestone in `docs/design.md`.
- The follow-ups in `plans/later-backlog.md`.

**Tests:** `just check` stays green, and no private port-target names appear in the docs.

#### 20.1: `anim.render` (read-only)
**Params**
- `clip?`: a `.clip.ron` or an `asset:` clip. With none, it shows the rest pose.
- `draft?`, `mesh?`, `frame: f32`.
- `bones?` and `controls?`: unkeyed overrides.
- `yaw`, `pitch`, `distance`, `lighting`, `background`, `floor`.
- `overlays { bones, selected? }`, `width`, `height`.

**Result**
- The image and the frame shown.
- `stats { bones, triangles, vertices }`.
- `joints [{ name, x, y }]`, for clicking bones.

**How**
- Split `concordia-render/src/preview.rs` into `preview/{stage, material, anim}.rs`.
- Build the character with `prefab_doc_with` (`concordia-assets/src/db.rs`).
- Pose it with a one-entity `PoseSource` through `SceneCache::update_with`, sampling with `BoundClip` or `clip_pose`.
- Highlight the selected bone in `overlay.rs` `skeleton_lines`.

**Tests** (`concordia-render/tests/anim_preview.rs`)
- *Acceptance:* frames at different times differ; a looping clip wraps; the joints project onto the bones; the selected bone is drawn highlighted.
- *Quality:* the edit world is untouched; bad refs are refused with a pointer; no clip gives the rest pose; the existing material-preview tests stay green.
- *Performance:* a release benchmark at 512² reaches at least 20 fps. It is `#[ignore]`d on CI and run locally, and the result is recorded here. It is the go/no-go for streamed playback.

#### 20.2: Reads
**Methods**
- `anim.clip_get {clip, bones?, from?, to?}` returns:
  - the read-only flag, `source`, `rate`, `frames`, `looping`, `rig` and the preview mesh;
  - the events and notify tracks, the curves, the layers and the bone parts;
  - samples, only on request.
- `anim.skeleton {asset}` returns the bones with their parents and rest pose, in joint order.
- `anim.clips {mesh?}` lists the imported clips and `.clip.ron` files, with matched and unmatched bones, for the Asset Browser.

**Tests** (`clip_read.rs`)
- *Acceptance:* the documented shapes, for both a text clip and an imported clip.
- *Quality:* ranges are validated, and samples are left out unless asked for.
- *Performance:* `clip_get` without samples on the largest fixture clip takes under 50 ms.

#### 20.3: Edits
**Deliverables**
- The format additions, with validation.
- `ClipEdit` (`clip_text/edit.rs`) with these kinds:
  - `SetHeader`;
  - `SetKeys`, `DeleteKeys`, `MoveKeys` and `SetKeyShape`, which target curves or layers;
  - `AddEvent`, `MoveEvent`, `RemoveEvent` and `RenameEvent`;
  - `AddTrack`, `RemoveTrack` and `RenameTrack`;
  - `ApplyLayers` and `RemoveLayers`.
- `anim.clip_apply {clip, edits, actor}`. On an `asset:` clip, event and track edits write the model's `.import.ron`, and any other edit is refused with a pointer to Create Editable Copy.
- `anim.clip_copy {source, path, actor}` (Create Editable Copy), built on the moved `sampled_clip`.

**Tests** (`clip_apply.rs`, `clip_copy.rs`)
- *Acceptance:* every edit kind works; notifies on imported clips land in `.import.ron`; a copy samples within 1e-6 of the original and keeps its events.
- *Quality:* edits are all or nothing; each call is one undo step; `key_*` behaves exactly as before; the rig bake tests stay green after the move.
- *Performance:* measure the undo memory of the largest fixture clip and record it here. If it is too large, diffs or a sample sidecar go in a new ADR.

#### 20.4: The UI shell
**Deliverables**
- `ui/Splitter.tsx`.
- `anim/AnimEditor.tsx`.
- `AnimViewport.tsx`, following the `MaterialPreview` pattern:
  - `FrameQueue` and `ResizeObserver`;
  - orbit and zoom;
  - quick frames while playing, and a settled frame when paused;
  - debug text;
  - a viewport menu with Preview Scene Settings, Character ▸ Bones, Turn Table and speed ×0.1–×10.
- `playback.ts`: a pure clock.
- `Transport.tsx`.
- The tab wiring in `workspace/tabs.ts`, `Workspace.tsx` and `shell/Editor.tsx`.
- In `files/FileSystem.tsx`, double-clicking a `.clip.ron` opens it, and model rows expand to their `clip/*` sub-assets.
- New icons: clip, skipBack, skipForward, stepBack, playReverse, record, loop, key, notify and animgraph.
- Imported clips show a banner: "Imported animation (read-only for motion). Create Editable Copy".

**Tests**
- *Acceptance:* the tab opens, and play, pause, step and loop work (vitest, plus e2e on the new `anim` fixture project; `tests/e2e/engine.ts` gains a `project` option).
- *Quality:* the splitter clamps and persists its sizes; `playback.ts` handles speed, reverse, looping and exact stepping; the icon and no-raw-colours checks are updated.
- *Performance:* `FrameQueue` never has more than one frame in flight, and a slow engine makes playback skip frames rather than lag.

#### 20.5: The panels
**Deliverables**
- **Skeleton Tree:**
  - generalise `outliner/tree.ts` `buildTree`, and reuse `outliner/rows.ts` `flatten` and `rowWindow`;
  - search;
  - a gear filter with Show All, Animated in this Clip and Hide Bones;
  - selection shared with viewport clicks through `joints`.
- **Asset Details and Details:** built with `inspector/fields.tsx` `Rows` and `ValueEditor`.
- **Preview Scene Settings.**
- **Asset Browser:** uses `anim.clips`; a click previews a clip and a double-click opens it.

**Tests**
- *Acceptance:* selection syncs both ways; the filters work; the Asset Browser's click and double-click behave as described.
- *Quality:* large skeletons are windowed, and the outliner's tests stay green after `buildTree` is generalised.
- *Performance:* a 200-bone tree renders in under 16 ms.

#### 20.6: Notifies
**Deliverables**
- `anim/timeline/model.ts`, pure: frame ↔ pixel, zoom, lanes and snapping.
- `Timeline.tsx`, `NotifyTrack.tsx`, the red playhead, the scrub bar and the info bar.
- **Track menus:**
  - Add, Insert and Remove Notify Track;
  - on a track, Add Notify… (Add Notify State… greyed).
- **Notify menu:** Notify Begin Time, Notify Frame, Copy, Paste, Delete, and Replace with Notify….
- **Interaction:** drag a notify across time and tracks; it flashes when the playhead crosses it.
- This works on imported clips too, edited in place.

**Tests**
- *Acceptance (e2e):* add, move and rename a notify, then ⌘Z; the same works on an imported clip.
- *Quality:* the model round-trips frame and pixel, and snaps.
- *Performance:* a drag makes exactly one apply call, on release.

#### 20.7: Curves (control clips)
**Engine:** `anim.curve_sample {keys, frames}`.

**UI**
- A dope-sheet row of key diamonds: select, box-select, drag and Delete.
- Add Curve… lists the rig's animatable channels (`rig.read`).
- Edit Curve opens `CurveEditor.tsx`, an SVG editor:
  - Enter keys at the playhead;
  - drag keys and tangent handles;
  - a menu for interpolation and tangent mode.
- Key commits the previewed control value with `anim.key_set`. Auto Key commits each finished change.

**Tests**
- *Acceptance:* Key and Auto Key commit; keys and tangents edit.
- *Quality:* the drawn curve matches `anim.curve_sample`.
- *Performance:* box-selecting 1,000 keys stays responsive (one render pass).

#### 20.8: Tracks (bone layers on editable copies)
**Engine**
- Layer sampling in `Clip::bone_clip` and `ClipImporter`.
- `ApplyLayers` and `RemoveLayers`.
- A `target` param added to `key_*`.

**UI**
- Select a bone, and Details shows its local translation, rotation and scale at the playhead.
- Dragging a field previews through `anim.render`'s `layers` (as built: not `bones`, so the preview is exactly what Key writes).
- Key or Auto Key writes layer keys.
- A Tracks group in the timeline reuses the curve editor.
- Apply Layers is in the group's menu.

**Tests**
- *Acceptance (e2e):* rotate a bone, Key it, and the render changes; Apply Layers matches the layered sample.
- *Quality:* layered sampling matches the bake; `RemoveLayers` restores the original.
- *Performance:* layered sampling costs no more than 1.5× unlayered.

#### 20.9: Phase 1 close
**Deliverables**
- `editor/README.md`.
- ADRs 0420 and 0421 Accepted.
- The gate `tests/gates/m20_sequence.rs`: copy a clip, add a notify, set a layer key, the render changes, and Undo restores it.
- The new tools for the animator role, if its 50k budget allows; otherwise they are noted as the slim-schema follow-up.
- Screenshots.

### Phase 2: the Animation Blueprint editor (`animgraph` tab)
**Layout**
- Left: the Viewport above My Blueprint. My Blueprint lists Graphs (the AnimGraph and each State Machine) and Variables (the graph's parameters).
- Centre: the Graph, with breadcrumbs.
- Right: Details | Preview Scene Settings.
- Bottom right: Anim Preview Editor | Asset Browser.

**Toolbar**
- Compile, as a status button: live validation shown green, amber or red, with the problems listed.
- Find.

**Node labels:** Clip → "Sequence Player", Blend2 → "Blend", BlendN → "Blend Multi", Transition → "Blend Poses by Int", StateMachine → "State Machine". OneShot, TimeScale and TimeSeek keep their names.

#### 20.10: Engine reads and edits
**Methods:** `animgraph.read` (with diagnostics), `animgraph.validate`, and `animgraph.apply` with `AnimGraphEdit` (`concordia-assets/src/anim_graph_edit.rs`).

**Edit kinds**
- **Nodes:** Add, Remove, Rename (rewrites every reference), Set, Connect, SetRoot.
- **Parameters:** Add, Set, Rename, Remove.
- **State machines:** AddState, RemoveState, RenameState, SetStart, AddTransition, SetTransition, RemoveTransition, MoveTransition.
- **Layout:** SetPosition, with a cosmetic `AnimGraph.layout` field, like `.graph.ron`'s layout (`concordia-graph/src/format.rs`).

**Tests**
- *Acceptance:* every edit kind works, and Rename rewrites every reference.
- *Quality:* invalid graphs give diagnostics; edits are all or nothing; each call is one undo step.

#### 20.11: `animgraph.preview`
**Params:** `path` or `graph`, `mesh?`, `params` (as built: `floats`, `ints` and `bools`, like `AnimGraphPlayer`), `fire`, `travel`, `advance` (seconds) and `reset`, plus 20.1's camera fields.

**Result:** an image, and a report with the active state, the transition progress, the node weights and the events.

**How:** the player state is kept per session and path, and is never journaled. It reuses `graph_player.rs` and `graph_eval.rs`.

**Tests**
- *Acceptance:* the report is right for a fixture state machine.
- *Quality:* the state is per session and never journaled; `reset` works.
- *Performance:* one step stays within 20.1's frame budget.

#### 20.12: The graph UI
**Deliverables**
- `animgraph/graphModel.ts`, which mirrors `material/graphModel.ts`.
- `AnimCard.tsx`, built on `graph/GraphNode.tsx` and `GraphWire.tsx`.
- `AnimGraphEditor.tsx` and `MyBlueprint.tsx`.
- A palette, and connect and unplug, with loops refused.
- dagre auto layout and Tidy; dragging a node saves its position.
- Details built from the AnimNode schema (`inspector/widgets.ts`).

#### 20.13: The state machine view
- An Entry node, and states drawn as rounded boxes.
- Transitions are dragged from a state's border, as arrows.
- Transition Details: a condition picker with a live expression check, crossfade, curve and priority.
- Double-clicking a state opens its subgraph.

#### 20.14: Live preview
- A client loop calls `animgraph.preview` with `advance = dt`.
- The Anim Preview Editor has sliders, toggles and Fire buttons, plus Apply to Defaults.
- The active state glows, transitions show their progress, and wires are as thick as their node weights.
- Dragging a clip from the Asset Browser makes a Sequence Player.

**Tests for 20.12–20.14**
- *Acceptance (e2e):* open the fixture animgraph, add a state, and fire a trigger.
- *Quality:* the graph model refuses loops, and layout persists.
- *Performance:* the preview loop holds one request in flight.

#### 20.15: Phase 2 close
- The gate `tests/gates/m20_blueprint.rs`.
- ADR-0422 Accepted.
- `editor/README.md`.
- Screenshots.

## Milestone gate
`just gate M20` runs both halves.
1. **`m20_sequence.rs`:**
   - Create Editable Copy of an imported clip.
   - Add a notify to the copy and one in place on the original.
   - Set a layer key; the `anim.render` image changes.
   - Undo restores the file and the image.
2. **`m20_blueprint.rs`:**
   - Add a state and a transition with `animgraph.apply`.
   - `animgraph.preview` with a fired trigger reports the new state.
   - Undo restores the graph.
3. Every existing editor unit and e2e test passes, and the new specs pass.
4. The author has seen every step's screenshots, recorded in As built.

## Verification (each step)
**Engine**
- `cargo fmt`, `cargo clippy -D warnings`, and `cargo nextest run` on concordia-anim, -render, -assets, -rig, -import-model and -app.
- The existing bake, keyframe and material-preview tests stay green.

**UI:** `pnpm lint`, vitest and `pnpm build`. Unit tests use `FakeEngine`.

**E2E**
- The specs run on `editor/ui/tests/fixtures/projects/anim/`, which holds a glb with its sidecar and animgraph, and a rigged mannequin with a `.clip.ron`.
- E2E never asserts fps.

**Deny check:** run it on both Cargo locks, the main one and the editor shell's.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Streamed playback is too slow, especially in debug builds and on CI's lavapipe | One frame in flight, smaller frames while playing, and the 20.1 benchmark as go/no-go. Fallbacks, in order: JPEG frames, then a staged preview world, then a second native viewport slot (follow-up 13). E2E never asserts fps |
| The material and anim tabs share one preview slot | Only the visible tab renders; a fourth slot is the fallback |
| Large bone-track files: each `write_text` keeps the whole file twice in undo | Measure in 20.3; if it is too much, diffs or a sample sidecar (needs an ADR) |
| Edit events don't name files, so tabs re-read everything | `anim.clip_get` skips samples unless they are asked for |
| The animator role's 50k tool budget | Add the tools only if they fit; otherwise slim the schemas as a follow-up |
| Clean room | Epic's public docs only; our own icons and style; references recorded here and in the crates' `AGENTS.md` |

## Open questions
- None blocking.
- The provisional UI details (main menu, viewport menus, frame menu, frames-or-seconds toggle) wait for a check against a live UE editor.

## ADRs to write (block 0420–0439)
- **0420:** the animation editors: tabs, the engine-rendered preview, the client clock, Unreal's words over our names, and what is left out.
- **0421:** the clip format additions (notify layout, preview mesh, source, additive layers) and notifies for imported clips in `.import.ron`.
- **0422:** editing animgraphs: `AnimGraphEdit`, the cosmetic layout, and the stateful preview.

## Follow-ups (also in `plans/later-backlog.md`)
1. **Pose Asset editor:** a poselib read and apply method (`rig.pose_*` already exists).
2. **Notify States:** event durations, and begin and end signals.
3. **Anim Curves at runtime:** named float curves in `ClipData`, readable from scripts and materials.
4. **Skeleton editor:** sockets and virtual bones (a skeleton sidecar), `anim.skeleton_apply`, and a bone gizmo on preview images.
5. **Blend Space, Blend Space 1D and Aim Offset:** a `.blendspace.ron` format, interpolation, a BlendSpace `AnimNode`, and the Godot BlendSpace mapping.
6. **Montage and the Anim Slot Manager:** a `.montage.ron` format (sections, slots), a Slot node, and a slot-group registry.
7. **Root Motion and Additive Anim Type.**
8. **Apply Compression** (key reduction).
9. **Record, and Create Animation from Current Pose.**
10. **The Debug filter and Pose Watch** on play-world entities.
11. **Retargeting, Edit In Sequencer** (cinematic sequencer), **the Mesh editor and the Physics asset editor.**
12. **Resample, crop and insert frames.**
13. **A second native viewport slot,** if streamed playback is too slow.

## Effort estimate
| Step | Estimate |
|---|---|
| 20.0 Plan and ADRs | 0.5 day |
| 20.1 `anim.render` | 2–3 days |
| 20.2 Reads | 1 day |
| 20.3 Edits and copy | 2–3 days |
| 20.4 UI shell | 3 days |
| 20.5 Panels | 2 days |
| 20.6 Notifies | 2–3 days |
| 20.7 Curves | 2–3 days |
| 20.8 Tracks | 2–3 days |
| 20.9 Phase 1 close | 1 day |
| 20.10–20.11 Engine for Phase 2 | 4–5 days |
| 20.12–20.14 Graph UI and preview | 7–9 days |
| 20.15 Phase 2 close | 1 day |

## As built
### 20.1 `anim.render`
- `concordia-render/src/preview/` split into `stage.rs` (presets, sky maps, `Orbit`, `Stage`, `capture`), `material.rs` (`material.preview`, unchanged behaviour) and `anim.rs` (`anim.render`).
- `anim.render` loads the model's prefab (`concordia_assets::load_prefab`, made public from `prefab.instantiate`) into a preview world (`concordia_scene::load_entities`, split out of `load_into_world`), poses each distinct skin with `concordia_anim::pose_character` (new `posing.rs`) through a one-off `PoseSource`, frames the camera from the posed joints, and returns the image, the frame shown, `frames`, `rate`, `stats` and projected `joints`. The model defaults to the imported clip's, or the text clip's rig's skeleton (`ClipRig::rig_skin`).
- Control clips without a scene: `ClipRig::pose_rig` (implemented by `RigClipRig`, binding the rig on demand, cached per asset revision). `bone_pose` became the public `clip_pose`.
- `Overlays.selected_bone` highlights one bone in the skeleton overlay (orange, thicker).
- Tests (`concordia-app/tests/anim_render.rs`, 6 plus the benchmark): frames differ and the image shows it; looping wraps to the same pose; joints are in the image and the selected bone draws differently; rest pose and bone overrides; the scene, clip and undo history are untouched; eight bad inputs refused with their pointers. `posing.rs` unit tests for overrides.
- **Finding:** repeated renders are not bit-exact (worst channel differs by ~20–30 between identical calls, settled or quick: stochastic shadows and GI). Tests compare joint positions, and count only pixels that changed by more than 64 levels.
- **Benchmark (go):** 31.0 fps at 512² in release (`frames: 1`, RTX 3090, Linux Vulkan). Debug and CI don't assert fps.
- Screenshots: `CONCORDIA_SHOTS=<dir>` makes the tests keep every render (`target/m20/20.1/`).

### 20.2 Reads
- `concordia-anim/src/reads/`: `anim.clip_get`, `anim.skeleton`, `anim.clips`, and `resolve_clip` (an asset reference to a `.clip.ron` reads as the text clip).
- Shared helpers, not copies: `sample_channel` (one `Channel` sampled exactly as `BoundClip` plays it), `euler_degrees`/`from_euler_degrees` (now also the rig's), `concordia_assets::prefab_skins` (also `anim.render`'s), `concordia_assets::project_paths` (also `project.files`' walk).
- `anim.clips` lists `.clip.ron` files that aren't imported yet (read from their text); control clips match bones through their baked import when it exists.
- Planned fields that need 20.3's format (`source`, `preview_mesh`, notify tracks, layers) join `anim.clip_get` in 20.3.
- Tests (`concordia-app/tests/clip_read.rs`, 8): a text control clip and the same clip by asset reference; a text bone clip's events, parts and samples (Euler round trip); an imported clip's keyed parts and sample counts; imported samples equal `BoundClip`'s pose; the skeleton by model and by skin; `anim.clips` with and without a mesh; seven bad inputs with pointers; `clip_get` without samples under 50 ms (500 ms in debug).

### 20.3 Edits
- Format (ADR-0421): `Clip` gained `notifies` (`NotifyLayout`, in `concordia-assets` beside `ClipEvent`), `preview_mesh`, `source` and `layers`, each defaulted and left out of the text when empty; every example clip still rewrites byte for byte. Validation adds `Layer` (`<bone>.<part>.<axis>`, parsed from the right so bones may hold dots) and `Notify` (unique tracks; `placed` parallel to `events`).
- `ClipEdit` (`clip_text/edit.rs`) and `Notifies` (`clip_text/notify.rs`): one notify model for text clips and imported clips. A firing is addressed by event name and index in frame order (`anim.clip_get` returns `index` and `track` on every event, plus `tracks`, `layers`, `source` and `preview_mesh`). A clip without tracks has one, named `1`, and stores no layout. Removing a track removes its notifies; the last track stays.
- `anim.clip_apply`: all or nothing, one `write_text` (one undo step), each edit re-validated with errors at `/edits/<i>/...`. On imported clips only notify edits are allowed; they rewrite the model's `.import.ron` (`clip_events`, new `clip_notify_tracks` in `ModelSettings`, checked against the file's clips like `clip_events`), and the model re-imports.
- `anim.clip_copy`: `sampled_clip` on the clip's model skeleton, notifies rounded to whole frames in their tracks, `source` and `preview_mesh` set; refuses an existing path. `anim.render` now takes a text clip's `preview_mesh` as its model.
- Moved, not copied: `frame_time`, `sampled_clip`, `bone_tracks` now live in `concordia-anim/src/sampling.rs`; `concordia-rig::bake` re-exports them. `reduce_keys` stays in rig until 20.7 needs it (only the rig bake uses it). `put_key` is shared by `anim.key_set` and `ClipEdit`. `Sidecar::from_text`/`to_text` serve the sidecar edit.
- `ApplyLayers` and layer sampling landed with 20.8, where layers first play.
- **Undo cost (risk measured):** the editable copy of the largest fixture clip (the mannequin walk, 9 bones × 48 frames at 30 fps) is 23,534 bytes, about 54 bytes per bone-frame, and an edit keeps it twice. A 60-bone, 300-frame clip would be about 1 MB a side. That is acceptable for now; the test `the_undo_cost_of_the_largest_fixture_copy_is_measured` holds it under 1 MiB, and diffs or a samples sidecar (with an ADR) are the follow-up if real clips grow past it.
- Tests:
  - `concordia-app/tests/clip_apply.rs` (6): every motion edit kind; notify edits on tracks in a text clip; notify edits on an imported clip, which land in the sidecar, are refused with motion, and undo; all or nothing plus one undo per call (with redo, and an asset reference); 16 bad edits with pointers; an edit of the largest clip under 200 ms (2 s in debug).
  - `concordia-app/tests/clip_copy.rs` (5): samples within 1e-6; notifies, tracks, `source` and `preview_mesh` kept; one undo; 5 bad copies with pointers; the undo cost measurement.
  - `concordia-anim/tests/clip_format_additions.rs` (6).
  - A gltf import test for `clip_notify_tracks`.
  - `anim_render::an_editable_copy_renders_like_its_imported_clip`: joints within 0.5 px at frames 0, 12 and 30. Screenshots are in `target/m20/20.3/`.

### 20.4 The Sequence editor's shell
- `anim/AnimEditor.tsx` has Unreal's layout:
  - the toolbar: Create Asset ▾, Browse, Preview Mesh, Create Editable Copy, Key, Auto Key, Reimport Animation, and the Animation | Blueprint switch;
  - the read-only banner for imported clips;
  - Asset Details | Skeleton Tree (an animated-bone list here; 20.5 replaced it);
  - the viewport;
  - Details | Preview Scene Settings;
  - the timeline, with the Notifies, Curves and Tracks group headers, the transport and the info bar, beside the Asset Browser pane.
  Preview Mesh, Key, Auto Key, Record and Blueprint are greyed with "Not yet" until their steps. The Create Asset entries stay greyed (follow-ups).
- `anim/AnimViewport.tsx` follows `MaterialPreview`: `FrameQueue` keeps one frame in flight, quick frames are drawn while playing or moving and a settled frame when still, drag orbits and scroll zooms. `anim/clip.ts` holds the reference rules, `copyPath`, the camera and the render params.
- `anim/playback.ts` is the pure clock. `anim/Transport.tsx` has To Front, Step Back, Play Reverse, Record (greyed), Play Forward, Step Forward, To End and Loop (red when on); Space and ← → work as keys. The labels are provisional (see Risks).
- `ui/Splitter.tsx` has `clampSize`, `loadSize` and `usePaneSize`. It is keyboard accessible (arrow keys) and saves sizes to localStorage per key.
- Tabs and opening:
  - `workspace/tabs.ts` has the kind `anim` with `clip`, and the tab label is the clip name.
  - In FileSystem, double-clicking a `.clip.ron` opens it, and a model row expands to its imported clips (from `anim.clips`), which also open on double-click.
  - Create Editable Copy writes `<model folder>/<clip>.clip.ron` (or `_2`…`_5` when taken) and opens it.
  - Reimport Animation re-imports the model.
- Icons: `anim`, `copy`, `key`, `loop`, `record`, `stepBack`, `toEnd` and `toFront`. `MenuItem` gained `hint`, a tooltip.
- E2E: `tests/e2e/engine.ts` takes a `project` option (an example plus a scene). `anim.spec.ts` runs on `examples/m12-rig`, the example's own project, instead of a new fixture copy.
- Tests:
  - `tests/unit/anim-playback.test.ts` (8): the clock covers speed, reverse, loop wrap, one-shot stop, whole-frame steps, the limits, keys, splitter sizes, tab rules, copy paths and render params.
  - `tests/unit/anim-editor.test.tsx` (7):
    - the banner and copy, including a taken name;
    - greyed commands;
    - the transport (play 0.5 s ≈ 15 frames, pause, step, end, loop, reverse stopping at 0, keys);
    - **performance:** while playing against a stuck render, `anim.render` is called once and the clock still runs (one frame in flight, frames skipped);
    - render params follow the clock;
    - re-reads on edit;
    - splitters clamp and persist;
    - FileSystem clip rows.
  - `tests/e2e/anim.spec.ts`: open a model's clip, see the banner and render, play (the image changes), pause, step, loop, step back, then Create Editable Copy opens the new editable tab.
  - Screenshots are in `target/m20/20.4/`.

### 20.5 The panels
- **Skeleton Tree** (`anim/SkeletonTree.tsx`, `anim/skeleton.ts`):
  - It is the Outliner's `buildTree`, which now takes a sibling order; bones are its rows and joint order is the order, so there is no second tree builder. `outliner/rows.ts` supplies `flatten`, `rowWindow` and `scrollToShow`, so only the rows in view render.
  - Search keeps a match's ancestors. The gear menu has Show All Bones, Show Animated Bones and Hide Bones. Animated bones carry an amber dot.
  - Selection is shared with the viewport. A click (a press that moves ≤4 px) picks the nearest joint from `anim.render`'s `joints`, through `imagePoint`, which undoes `object-fit: contain`. The selected bone is drawn highlighted, and the tree scrolls to it.
- **Asset Details** (`anim/Details.tsx`): the clip's facts, plus Frame Rate, Number of Frames and Loop through the inspector's `Rows`. On a text clip each change is one `anim.clip_apply` `SetHeader`; on an imported clip they are read-only facts. **Details** shows the selected bone's parent and rest TRS.
- **Preview Scene Settings** (`anim/PreviewSettings.tsx`): Lighting, Background, Floor, Show Bones and Playback Speed. They are view state, not saved; changes merge into the latest settings.
- **Asset Browser** (`anim/AssetBrowser.tsx`): `anim.clips` for the model drawn, with search; All also lists clips whose bones the model lacks. A click previews a clip in the viewport (a "Previewing …" bar with Stop); a second click stops; a double-click opens it in its own tab.
- **Preview Mesh** lists the project's models. On a text clip it saves `preview_mesh` (`SetHeader`); on an imported clip it only changes the view.
- Engine: `anim.render` returns `mesh`, the model it drew, which the Skeleton Tree and the Asset Browser follow.
- Tests:
  - `tests/unit/anim-panels.test.tsx` (9): joint order, search with ancestors and the filters; joint picking and `imagePoint`; tree and viewport selection both ways (and a click on nothing clears it); the gear menu and search; the Asset Browser's fit filter, preview, stop and open; Preview Mesh on text and imported clips; header edits on text clips only; scene settings in the render params, and 2× speed.
  - **Performance:** a 200-bone tree renders only its window (≤40 rows) and costs no more than a 20-bone tree. Measured alone, it renders in 6.8 ms, inside the 16 ms budget. Under the parallel suite, jsdom timing swings past 16 ms, so the test asserts the window and the scaling rather than the absolute time.
  - `anim_render::an_imported_clip_plays_and_wraps_when_looping` checks `mesh`.
  - `tests/e2e/anim.spec.ts`: select a bone (the render changes and Details shows it), search, switch to the Checker background (the render changes), and preview another clip from the Asset Browser.
  - Screenshots are in `target/m20/20.5/` (`bone-selected.png`, `scene-settings.png`, `asset-browser-preview.png`).

### 20.6 Notifies
- `anim/timeline/model.ts` is pure. It holds:
  - `TimeScale` (pixels per frame plus an offset): `fitScale`, `frameToPx`/`pxToFrame`, `zoomAround` (which keeps the frame under the cursor) and `panBy`;
  - `snapFrame` (whole frames on text clips, held inside the clip) and `rulerTicks` (labelled ticks at least 48 px apart);
  - `lanes`, `dragTarget`, `moveEdits` (no edit when a notify stays put) and `nextTrackName` (1, 2, 3…);
  - `justFired` (the flash window, which wraps round a looping clip), `beginTime` and `frameAt`.
- `anim/timeline/Timeline.tsx` draws:
  - the scrub bar, where a drag scrubs and a double-click fits;
  - the red playhead;
  - the Notifies group, with one lane per track, under track headers with a ⌄ menu;
  - the Curves and Tracks group rows (built in 20.7 and 20.8).

  Ctrl+wheel zooms and wheel pans. Del, ⌘C and ⌘V act on the selected notify.
- **Menus.**
  - A track (its header, its ⌄ button or empty lane space) has Add Notify… (at the clicked frame or the playhead), Add Notify State… (greyed), Paste, Add / Insert / Remove / Rename Notify Track. Remove is greyed on the last track.
  - A notify has Notify Begin Time…, Notify Frame…, Copy, Paste, Delete and Replace with Notify….
  - The prompts are `anim/timeline/Prompt.tsx`, a one-field `Dialog` that refuses bad input inline: an empty name, a frame outside the clip, or a fractional frame on a text clip.
- `anim/timeline/NotifyTrack.tsx`: a notify drags across time and tracks, previewed locally, and saves **once, on release**. A click selects it, and Details shows its track, frame, begin time and firing. It flashes when playback crosses it.
- Every change is one `anim.clip_apply` and so one undo step. On imported clips the edits land in the model's `.import.ron`, and times there can be fractional (Begin Time takes exact seconds).
- Tests:
  - `tests/unit/anim-timeline.test.tsx` (11):
    - the model's round trips, zoom anchor, limits, snapping, ticks, lanes, drag targets, move edits, track names and flash window;
    - **performance:** a 50-move drag makes no call until release, then exactly one;
    - scrub, then Add Notify at the playhead, refusing an empty name;
    - the notify menu: frame (fractional refused on text clips), rename, copy and paste, delete;
    - the track menu: add, insert, rename, remove;
    - Begin Time on an imported clip (fractional allowed, out of range refused);
    - the keys;
    - the flash.
  - The editor tests' fake engine moved to `tests/unit/support/anim.tsx`, which the panel and timeline tests share.
  - `tests/e2e/anim.spec.ts` covers two clips:
    - on `wave.clip.ron`: scrub, add a notify (it is written to the file), drag it, rename it, then Ctrl+Z restores the old name;
    - on the imported walk: add a notify (it lands in `mannequin.glb.import.ron`), then Ctrl+Z removes it.
  - Screenshots are in `target/m20/20.6/` (`text-clip-notify.png`, `imported-clip-notify.png`).

### 20.7 Curves
**Engine**
- `anim.curve_sample {keys, frames}` → `{values}` samples keys through `keys_curve`, the key-to-`Curve` conversion that playback uses, so the editor never re-implements Hermite curves.
  - Errors point at `/keys` (no keys, or keys out of order or duplicated) or `/frames` (more than 65,536).
  - It took 25 ms to sample 65,536 frames over 200 keys (debug build).
- `rig.read` now returns `channels`: each animatable control's clip channels with their initial values, named through `control_keys`, the rig's one naming rule. The TypeScript doesn't copy that rule.

**UI**
- `anim/timeline/keys.ts` (pure) holds the key model:
  - key ids `<channel>@<frame>`, and `keysInBox`;
  - edits by channel: `moveKeyEdits` (moves held inside the clip by `clampMove`), `deleteKeyEdits`, `shapeEdits` and `setKeyEdits`;
  - the value axis: `fitValues`, `valueToY` and `yToValue`;
  - tangent handles (`handleOffsets` and `slopeOf`) and `sampleFrames`.

  Every function takes `curves` or `layers`, so 20.8 reuses them.
- `KeyLanes.tsx` is the dope sheet:
  - one diamond lane per channel, with the interp shown by colour;
  - click selects, and Shift/Ctrl add to the selection;
  - dragging empty space box-selects;
  - dragging a selected key moves the whole selection, saved once on release;
  - a right-click opens the interpolation and tangent menu.
- `CurveEditor.tsx` is the SVG curve editor:
  - It draws only `anim.curve_sample` results (`useCurveSamples`: one request in flight, the latest keys win). Key slopes come from samples just either side of each key.
  - Dragging a key changes its frame and value; a move is `DeleteKeys` plus `SetKeys` in one apply.
  - The selected Cubic keys show tangent handles. Dragging one sets `User [s, s]` with `SetKeyShape`.
  - The key menu has Constant, Linear and Cubic, Auto, Flat and User Tangent, and Delete.
  - Enter keys the curve at the playhead with its sampled value.
  - A gesture freezes the value axis, so nothing rescales under the cursor.
- **Curves group:**
  - **Add Curve…** lists the rig's unkeyed channels (the clip's `rig` asset is resolved to its path through `project.files`). It keys the chosen channel at the playhead with its initial value. It is greyed on imported clips.
  - A curve's ⌄ menu has **Edit Curve** and **Remove Curve**. Clicking a curve's name shows it in Details.
- **Key and Auto Key.** Details shows the selected channel's value at the playhead. Editing it previews: `anim.render` gets `controls`, and the label reads "Value (not keyed)". A preview holds until it is keyed or the playhead leaves the frame.
  - **Key** writes the previewed values with `anim.key_set`.
  - **Auto Key** (red when on) keys each change as it is made.
  - Both are text clips only.
- The timeline's region is now labelled "Timeline editor", since it holds notifies and curves.

**Tests**
- `crates/concordia-app/tests/curve_sample.rs` (4):
  - samples match `anim.key_get` on the saved clip within 1e-5, at half frames;
  - unsaved keys sample with their interpolation and hold outside their range;
  - bad input is refused with a pointer;
  - 65,536 samples stay quick.
- `concordia-rig` `rig_read_returns…` checks `channels` against `control_keys` for every animatable control, checks that non-animatable controls are left out, and that a broken file has no channels. The method-schema snapshot is updated.
- `tests/unit/anim-curves.test.tsx` (11):
  - the model: ids, moves, edits, axis and handle round trips, sample frames;
  - **performance:** box-selecting 1,000 keys is one pass (pure in under 5 ms, and a single selection update in the dope sheet);
  - the dope sheet: select, shift-select, one apply per drag, Delete;
  - Add Curve…, which is greyed on imported clips;
  - **quality:** the curve editor draws the engine's samples, not its own;
  - key drag, interpolation and tangent;
  - Enter;
  - Key with a previewed value, which is dropped when the playhead moves;
  - Auto Key.

  This test caught previewed controls not reaching `anim.render`, which is now fixed.
- `tests/e2e/anim.spec.ts` runs on the wave:
  - the dope sheet;
  - Edit Curve, then drag a key (the file changes) and select it (the tangent handles show);
  - Add Curve… (the file gains the channel);
  - preview a value (the render changes), then Key (the file changes);
  - Ctrl+Z.
- Screenshots are in `target/m20/20.7/` (`dope-sheet.png`, `curve-editor.png`, `keyed-control.png`).

### 20.8 Tracks
**Engine**
- `clip_text/layers.rs`: `Clip::layered_bones(bones?)` samples each layer channel with `keys_curve` and folds it over its bone's track: translation adds, Euler-degree rotation post-multiplies the track's rotation, scale multiplies. `bone_clip` plays the layered tracks, so the importer, `anim.render` and the runtime see one baked motion, and `anim.clip_get`'s samples are layered too.
- Validation refuses a layer on a part the clip doesn't animate (with a pointer at `/layers/<channel>`), since it would silently do nothing. So the 20.3 round-trip fixture gained a rotation track, and `clip_apply::every_motion_edit_kind_changes_a_text_clip` now edits layers on a copy of the walk rather than on the curves-only wave.
- `ClipEdit::ApplyLayers {bones?}` bakes the layers into the tracks and removes them; bones without a layer are refused before anything changes.
- `anim.key_set`, `anim.key_delete` and `anim.key_get` take `target` (`curves`, the default, or `layers`).
- `anim.render` takes `layers` (`{channel: value}`, text clips): the clip with those layer values keyed at the shown frame, as a draft. A zero layer renders the same as none; imported clips refuse it at `/layers`.

**UI**
- Details shows a selected animated bone at the playhead (`useBoneLayer`: `anim.clip_get` samples and `anim.key_get` on layers, the newest request wins): its pose ("Not animated" for parts the clip leaves) and a Layer row of X/Y/Z fields per animated part. Typing previews; dragging an axis letter (`ui/DragNumber.tsx`) previews live and commits once on release. Unkeyed changes read "Layer (not keyed)".
- Key writes previewed control values (target curves) and layer values (target layers); Auto Key keys each finished change.
- The timeline's Curves and Tracks groups are one key-group view (selection, menus, the dope sheet and the curve editor over `on`). Tracks rows pick their bone. The Tracks menu has **Apply Layers** and **Remove Layers**; a row's menu has Edit Curve, Apply Layers to `<bone>` and Remove Track.

**Tests**
- `crates/concordia-anim/tests/clip_layers.rs` (2): the ADR fold rules per part, and **performance**: 30 bones × 120 frames with every part layered import to the same channel count, and sampling them costs 1.02× the unlayered clip (budget 1.5×; importing took 3.7 ms in a debug build).
- `crates/concordia-app/tests/clip_layers.rs` (4): a layer changes the played motion and Apply Layers bakes exactly it (within 1e-3°); Remove Layers restores the file byte for byte and is undoable; `key_*` reach layers with `target`; bad layers and imported clips are refused with pointers.
- `anim_render::a_layer_preview_renders_what_keying_it_writes`: the preview moves the joints, a zero layer doesn't, keying the same value renders the preview's joints, and imported clips refuse `layers`.
- `tests/unit/anim-layers.test.tsx` (8): pose and fields per animated part; typed preview then Key; a 20-step drag previews live and Auto Key keys once; the Tracks group (row picks bone, Apply/Remove Layers, per-bone apply, Remove Track); the curve editor and dope sheet on layers; imported clips; unanimated bones.
- `tests/e2e/anim.spec.ts` `a_bone_layer_previews_keys_and_applies`: an editable copy of the walk, frame 10, upper_arm_r; a 40° preview changes the settled render; Key writes the layer and the Tracks lane shows it; Apply Layers empties the layers and the pose stays what the layer made it; Ctrl+Z.
- Screenshots are in `target/m20/20.8/` (`layer-preview.png`, `layer-keyed.png`, `layers-applied.png`).

### 20.9 Phase 1 close
- **Gate** `tests/gates/m20_sequence.rs` (`just gate-tests M20` picks it up by its prefix). On a copy of `examples/m12-rig` with the mannequin scene open, it:
  - makes an editable copy of the imported walk (`kind` text, `source` the walk);
  - adds a notify to the copy and one in place on the walk (written to `mannequin.glb.import.ron`);
  - keys a 40° `upper_arm_r.rotation.z` layer, which moves the arm's joints in `anim.render` by more than 2 px;
  - undoes, after which the file is byte for byte what it was and the joints are back within 0.5 px.

  It runs in 25 s. `m20_blueprint.rs` joins it at 20.15.
- **ADRs:** 0420 and 0421 are Accepted. 0421 gained an As built section: `reduce_keys` stayed in rig, layers fold in `layered_bones` and are refused on parts the clip doesn't animate, and `anim.render` previews through `layers`.
- **`editor/README.md`** has an Animation tabs section.
- **The animator role** gained `anim_clip_get`, `anim_clip_apply`, `anim_clip_copy` and `anim_render`. Its tool definitions take about 47.9k tokens: within the plan's 50k, under the test's 55k cap, and up from 39.8k. The rig-and-keyframe skill gained "Tweak an imported clip's bones (layers)", which uses every one of them. The `m3-studio-game` fixture's copies follow the roster, and the studio sync snapshot is updated.
- Screenshots: Phase 1's final state is 20.8's `target/m20/20.8/` set, with all three timeline groups.

### 20.10 Engine reads and edits
- `concordia-assets`: `AnimGraph.layout` (a node's position by its name, a state's as `<machine>/<state>`; cosmetic, left out of the text when empty). It is dropped from the text by `write_document_with` rather than `skip_serializing_if`, because the importer's postcard artifact needs every field; the importer is version 4, so cached graphs re-import.
- `AnimGraph::diagnostics()` lists every problem; `validate` is now its first entry, so each existing error and its order are unchanged (every invalid M13 fixture checks this). `AnimGraphDiagnostic` is the reflected form the editor highlights from: `node`, `parameter`, `transition`, `input`, `column`.
- `AnimGraphEdit` (`anim_graph_edit.rs`) and `apply_graph_edits`, all or nothing. Following `rig.apply`, an edit that leaves the graph invalid applies, so graphs can be built in steps and the Compile button shows what's left. An edit that can't apply is refused with a pointer: a missing or taken name, a loop, a node already played elsewhere (each node has one parent), an unknown pin, removing a parameter something reads, or removing the start state while others remain.
- Pins name a node's inputs: `a`, `b`, `base`, `shot`, `input`, `inputs/<i>` and `states/<state>`. Connecting at index = count appends an input. Unplugging a list input removes it, and a BlendN's weight with it. Re-plugging a Transition input keeps its settings. An unplugged single pin is `""`, and its diagnostic reads "has an input that plays nothing".
- Renames rewrite every reference:
  - **A node:** the pins, the states and the root, plus its layout and its states' layout.
  - **A parameter:** every node field, the transition conditions and the advance expressions. Expressions are rewritten by token (`anim_graph_expr::rename_parameter`), so `speedy` and literals stay.
  - **A state:** the start, the transitions and its layout key.
- Methods (`concordia-anim/src/graph_edits.rs`):
  - `animgraph.read` returns the graph even when it is invalid, with `ok` and the diagnostics.
  - `animgraph.validate` checks a `path` or an inline `graph`.
  - `animgraph.apply` makes one `write_text`, which is one undo step. A missing file starts an empty graph. A new graph file imports through the watcher or `asset.import`, as a new rig does.
- Tests:
  - `concordia-assets/tests/anim_graph_edit.rs` (13 tests): every edit kind; 29 refusals, each at its pointer, with the graph unchanged; renaming every node, parameter and state of the M13 gate graph and back again restores it exactly; diagnostics; and performance: 801 edits building a 400-node chain apply and diagnose in well under 2 s in debug and 0.25 s in release.
  - `concordia-app/tests/animgraph_apply.rs` (5 tests): a graph is built in three calls (invalid, invalid, then valid) and imports; one undo restores a three-edit rename and redo reapplies it; refused lists add no undo step; read and validate return the same diagnostics, and validate writes nothing; version 1 text reads as version 2; text that isn't a graph is refused at `/path`.

### 20.11 `animgraph.preview`
- Lives in `concordia-render` (`preview/anim_graph.rs`) beside `anim.render`, whose character loading and drawing it reuses; the player is `concordia-anim`'s (`graph_preview.rs`: `resolve_graph`, `step_graph`, `GraphSessions`).
- Players are kept in the anim module's `Previews`, by session and graph (`path`, or one slot for the inline draft), at most 32, least recently used dropped. They are view state: never saved, journaled or hashed.
- Each call validates the graph (the first diagnostic, at `/path` or `/graph`), sets parameters (`floats`, `ints`, `bools`; each must be a declared parameter of that kind, at `/floats/<name>` etc.), fires triggers on the first step (`/fire/<i>`), takes travel requests (`/travel/<machine>`), then advances `advance` seconds (0..=10) in steps of at most 1/60 s, the play world's step. A call with no advance still takes one step, so its triggers land.
- An edited graph keeps playing: it is rebound and keeps its playback while its node names are unchanged. Any non-graph document change (a clip edit, a reimport) marks every player to bind its clips again on its next call.
- The report is `anim.inspect`'s `GraphReport` (no second report), which gained `progress` (a running cross-fade, 0..1) and `via` (the transition being faded) on each node. Node weights come from a traced evaluation (`BoundGraph::evaluate_traced`): each node visit is recorded and scaled by the same shares as clip events, so gameplay's `evaluate` pays nothing and plays identically (checked tick by tick). Events are the clip events crossed by the call.
- `mesh` defaults to the first model one of the graph's clips belongs to; text clips belong to no model and are skipped. `render: false` steps and reports without drawing.
- Tests:
  - `concordia-app/tests/animgraph_preview.rs` (8 tests): the report through an Idle → Walk cross-fade (state, previous, transition, progress, weights summing to 1); a one-shot trigger fires once and shares the pose; a clip event added to the imported walk reaches a playing preview; players are per session and graph, nothing is journaled, and `reset` restores defaults; a saved graph edit keeps playback; 17 refusals at their pointers; stepping cost (debug: a 1/60 s step well under 50 ms, 600 steps under 2 s); and a GPU render of idle, walk and wave.
  - `concordia-anim/tests/graph.rs`: traced and plain evaluation match tick by tick, with the cross-fade and Blend2 shares checked.
  - Performance (release, `#[ignore]`d `a_live_step_stays_within_the_playback_budget`): 25.1 calls a second at 512² (a 1/60 s step and a quick frame each), against the 20 a second target; `anim.render` alone ran at 29.8 fps in the same run (Linux Vulkan, RTX 3090, 2026-12-08).

### 20.12 The Blueprint graph UI
- The `animgraph:<path>` tab opens on a double-click of an `.animgraph.ron` in the FileSystem (`animgraph/files.ts`). Its layout:
  - left: the Viewport (an `animgraph.preview` with `reset: true` through `FrameQueue`; a graph that does not compile shows why instead of a picture) over My Blueprint (Graphs; Variables, with Add Variable for Float, Int, Bool and Trigger, and each variable's name, default value and Delete);
  - centre: the breadcrumbs, the palette (Unreal's names) and the React Flow graph;
  - right: Details | Preview Scene Settings, over the Asset Browser (a double-click adds a Sequence Player).
- Toolbar:
  - Compile: a live status (Compiled, Compiled with warnings, Compile errors) whose results dialog lists the engine's diagnostics;
  - Find: dims cards that don't match; Enter selects and centres the first match;
  - Tidy: lays every card out again.
- `animgraph/graphModel.ts` is pure. It holds the cards, pins and wires, and builds the edits:
  - every pose input is a pin; a list (Blend Multi, Blend Poses by Int) shows one free pin at its end;
  - a connection that would make a loop is refused before the engine sees it; a node played elsewhere is unplugged there in the same call; a state's node stays a state; the Output Pose makes a node the root;
  - layout is dagre, right to left from the Output Pose, and saved positions win.
- Each gesture is one `animgraph.apply` (so one undo step): palette add, connect, unplug, delete, drag (on release only), rename, a Details field, a variable edit, and Tidy (a `SetPosition` per node).
- Details are built from the `AnimNode` schema. Parameter fields pick from the graph's variables of the right kind (Amount, Scale and Seek Request take a Float; Select takes an Int; Request, Abort and Fade Out Request take a Trigger). A Sequence Player's clip picks from `anim.clips`.
- Nodes the root never reaches are an engine error (they "are not reachable from the root"), so a freshly added node turns Compile red until it is wired in, and the viewport says why.
- Tests:
  - `editor/ui/tests/unit/animgraph.test.tsx` (8): cards, pins and wires for every kind; layout keeps saved positions and is stable; Tidy; loops refused, a played node moved, a state's node kept, unplugging; the tab id; the layout, labels, compile status and results; a compile error shown instead of the preview; palette, Details and variable edits each one apply; an engine refusal shown; Find.
  - `editor/ui/tests/e2e/animgraph.spec.ts`: an agent writes a graph; it opens from the FileSystem, previews, and takes a palette add (Compile errors, named in the results), a rename (the root follows), a new variable and Tidy. Screenshots are in `target/m20/20.12`.

### 20.13 The state machine view
- The centre shows one of three graphs, chosen by double-click, by My Blueprint's Graphs (each machine with its states nested under it) or by the breadcrumbs (file › AnimGraph › machine › state):
  - the AnimGraph: its own nodes; nodes a state plays live in that state's graph. Nodes nothing plays show in every pose graph, so they can be wired in;
  - a State Machine: Entry, states as rounded boxes, transitions as arrows;
  - a state's graph: the nodes it plays and the Output Animation Pose, which is the machine's `states/<state>` pin (`Connect`). Its first added node becomes its pose.
- Machine gestures, one `animgraph.apply` each:
  - drag from a state's rim (12 px outside its edge) to another state: `AddTransition`; from Entry: `SetStart`;
  - the palette's State, or a clip dropped from the Asset Browser: `AddState` (with a Sequence Player for the clip);
  - Delete removes a state with the nodes it plays (Unreal deletes a state's graph), or transitions, highest index first.
- Transition Details:
  - Condition picks a Bool or Trigger variable;
  - Expression is checked with `animgraph.validate` 250 ms after typing rests ("Column 8: expected a value, …" or "✓ Valid") and saved on Enter or blur;
  - the other fields come from the `StateTransition` schema, in Unreal's words where they differ (Crossfade Duration, Blend Curve, Priority Order).
- State Details: rename, what it plays, Start State, its transitions out (click to select one), Open Graph and Delete.
- Arrows run rim to rim; arrows joining the same states take lanes, so A→B and B→A sit apart; a round rule icon in the middle selects one and draws above the states.
- Fixed on the way (both canvases):
  - Cards keep their measured size when rebuilt. React Flow hides a node it hasn't measured, so a card blinked out for a frame after each selection and a double-click's second click fell through to the pane.
  - Adding a card first pins the view's unplaced cards (in the same apply), so the automatic layout never moves them.
  - A palette click places the card near the view's centre, clear of the others (80 px around a state, for its arrows).
- Tests:
  - `editor/ui/tests/unit/animgraph-machine.test.tsx` (10):
    - what each graph shows, and a state's output pin;
    - links (transition, start, self and unknown refused);
    - removals;
    - the machine graph's lanes and problems;
    - layout, Tidy and pins;
    - rule text and error wording;
    - arrow geometry and free spots;
    - a 150-state, 300-transition machine laid out under 500 ms;
    - the tab: opening, My Blueprint's nesting, State and Transition Details, the live check, an empty state's first node.
  - `editor/ui/tests/e2e/animgraph.spec.ts`: an agent writes a two-state machine. It opens from its card, a state is added, a transition is dragged rim to rim, its rule is checked live and saved, and the new state's graph takes a Sequence Player and compiles. Screenshots are in `target/m20/20.13`.

### 20.14 The live preview
- The viewport plays the graph live: each animation frame asks for a picture, and the frame queue sends one when the last is back, so one call is in flight at a time.
  - A call's `advance` is the seconds since the last call was sent, times the playback speed (Preview Scene Settings), at most 0.25 s, so a hidden tab or a stall doesn't jump the preview. Paused, it is 0.
  - Each call sends every variable's value (`floats`, `ints`, `bools`) and the triggers fired since the last call. The first call, and the one after Restart, sends `reset`.
  - A changed graph keeps playing: the engine re-binds its player and keeps its time.
- The Anim Preview Editor is a tab beside the Asset Browser:
  - a slider and an exact field for a Float, a field for an Int, a box for a Bool, and Fire for a Trigger. Values that differ from the default show in amber;
  - play or pause, Restart (variables back to their defaults, every node at its start), and the preview's time;
  - Apply to Defaults: one `SetParameter` for each changed value, in one apply.
- The last report reaches the cards through a React context:
  - the active state glows, and the state it is fading out of keeps a dimmer rim;
  - a running cross-fade fills its arrow as far as it has got;
  - each card that played shows its weight (a percentage, and a glow that grows with it);
  - each pose wire's width follows its node's weight (`GraphWire` takes an optional width).
- A clip dragged from the Asset Browser onto either canvas becomes a Sequence Player (or, in a machine, a state playing it) where it is dropped. `CLIP_DRAG` now lives in the Asset Browser, so the Sequence editor's bundle doesn't load React Flow.
- A node dropped and not yet wired is unreachable, which the engine counts as an error, so the preview stops until it is wired in. That is unchanged from 20.12.
- Tests:
  - `editor/ui/tests/unit/animgraph-live.test.tsx` (7):
    - the player's time, speed, pause, stall cap, triggers sent once, and restart;
    - preview values that fall back to their defaults, and Apply to Defaults;
    - slider ranges, wire widths, and a result without a report;
    - the Anim Preview Editor driving the calls;
    - the report lighting states and weighing cards;
    - a clip row's drag data;
    - one call in flight while frames pass, and at most one call a frame.
  - `editor/ui/tests/e2e/animgraph.spec.ts` test 3: an agent writes a two-state machine with a speed expression and a `stop` trigger. The speed field moves the glow to Walk, Fire stop brings it back to Idle, Apply to Defaults saves the speed, the state's graph shows weights, and a clip dragged from the Asset Browser lands as a Sequence Player. Screenshots are in `target/m20/20.14`.

## References (clean room)
Epic's public documentation only (layout, panel names, menu wording; no code, no art). Checked 2026-12-08.
- Animation Editors: https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-editors-in-unreal-engine (toolbar, mode switcher, viewport menus, Preview Scene Settings)
- Animation Sequence Editor: https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-sequence-editor-in-unreal-engine (panels and toolbar)
- Animation Sequence Editor, 4.27 (the timeline: notify tracks, transport, notify menus): https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-sequence-editor?application_version=4.27
- Animation Editors, 4.27: https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-editors?application_version=4.27
- Skeleton Editor: https://dev.epicgames.com/documentation/en-us/unreal-engine/skeleton-editor-in-unreal-engine (Skeleton Tree, its gear menu)
- Animation Notifies: https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-notifies-in-unreal-engine
- Animation Curves: https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-curves-in-unreal-engine
- Animation Blueprint Editor: https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-blueprint-editor-in-unreal-engine
- State Machines: https://dev.epicgames.com/documentation/en-us/unreal-engine/state-machines-in-unreal-engine
- Blend Nodes: https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-blueprint-blend-nodes-in-unreal-engine
- Animation Montage: https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-montage-in-unreal-engine (follow-up 6)
- Blend Spaces: https://dev.epicgames.com/documentation/en-us/unreal-engine/blend-spaces-in-unreal-engine (follow-up 5)
- Pose Assets: https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-pose-assets-in-unreal-engine (follow-up 1)
- Godot 4 AnimationPlayer (MIT): https://docs.godotengine.org/en/stable/classes/class_animationplayer.html (playback semantics, for comparison)
- Phosphor Icons (MIT) for every icon; Nightfall tokens (ADR-0380) for every colour.
- Note: Epic's UE5 pages render client-side; scripted checks use `dev.epicgames.com/community/api/documentation/document.json?path=en-us/unreal-engine/<slug>`.
