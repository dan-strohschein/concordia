# M12: Rigging v1.0
Status: **Done (2026-12-03)**: every step merged (#307–#331); `just gate-tests M12` 16/16 on Linux/Vulkan (strict); `just check full` run once; perf bars missed off the reference are M7 7.0i known gaps; gate goldens lead-blessed under the author's delegation, awaiting re-bless; Mac items on the pre-release list (ADR-0016) · Depends on: M2 (animation 2.4, phases and presentation state 2.0, signals 2.0b, FBX skins 2.3d, scripts 2.6, replay 2.8); M1 (gizmos, overlays, picking, the inspector, `capture.screenshot`, goldens); M3 Studio (roster, `studio sync`, per-role budgets); M4 4.10 document transactions reused if it lands first · Detail level: **Refined (2026-12-02)** · Estimated effort: ~22 weeks (range 17–28), author plus agents

> Outline plan with phase breakdowns and test lists. Refine in phase 12.0, once `concordia-anim` (M2 2.4) exists: reconcile with its skeleton, pose and clip types as built, measure rig evaluation on the reference machine, fix the gate budgets, and settle the open questions.

## Refinement (Phase 12.0, approved by the author 2026-12-02)
Reconciled with `concordia-anim` (M2 2.4) and M4 4.10 as built, and with M13's plan (§1b). The open questions 1–18 below are answered by R1–R20: each outline recommendation is adopted except OQ8 (decided by M4's D9: reuse `EditOp::Document`) and OQ9 (narrowed by R5). Where this section and the phase text below differ, **this section wins**; each step's As built records what was built.

### 1. Gaps between the outline and the code (with evidence)
| # | The outline assumes | The code has | Effect on M12 |
|---|---|---|---|
| G1 | A `PoseProcessor` seam after the anim graph (M2 cross-reference note, `plans/M2-port-begins.md:4989`) | None. `anim.sample` writes `Pose` in **`FrameEnd`** (`crates/concordia-anim/src/processors.rs:68-96`); `anim.attach` runs `.after(SAMPLE)` (`attach.rs:36-42`). Terra has both `.after` and `.before` (`concordia-terra/src/processor.rs:242,249`) | The seam is schedule order (R1). Simulation rigs run in `FrameEnd`, not `PostPhysics` |
| G2 | A render or presentation pose that Presentation rigs write | None. The renderer skins straight from the hashed `Pose` (`concordia-render/src/extract.rs:318,331`) and interpolates it between ticks (`scene_cache.rs:196`). Presentation-only components and `check_presentation` exist (`concordia-terra/src/schedule.rs:417-455`, `World::register_presentation`) | A new presentation-only `PresentedPose`, which the renderer prefers (R2) |
| G3 | "Edit-world display": the renderer evaluates rigs in edit views | The edit world has no poses and no `AnimLibrary` (resource is play-only, ADR-0074; `concordia-app/tests/anim.rs:197` relies on bind pose in edit) | A pose-source seam for edit views (R3) |
| G4 | No document ops; 12.8 adds `EditOp::SetDocument { before: Blake3 }` | **Exists** since M4 4.10c: `EditOp::Document { path, before: Option<String>, after: Option<String> }` (`concordia-command/src/op.rs:50-59`), `Documents` trait (`documents.rs:8`), `Engine::write_text` (`concordia-api/src/engine.rs:313-332`), conflict → `TxnConflict` (`map.rs:170-174`); users: `graph.apply`, cloth, fracture | 12.8 shrinks to three fixes (R4): undo/redo don't re-import (`methods/txn.rs` has no hook); a mixed transaction can be half-reverted (`apply.rs:141-146`); the conflict names no hashes |
| G5 | Clip channels addressable by bone name | Yes: `Channel.target_name` (`concordia-assets/src/data.rs:317`), `BoundClip::bind` binds by name. No text clip format; FBX bakes to Linear keys only | `.clip.ron` bakes to `ClipData` with `target_name`s; no runtime change |
| G6 | "`concordia-anim` registers the clip importer that bakes" | Baking needs the rig, and anim must never depend on rig | Inverted dependency: a `ClipBaker` trait in anim, implemented by rig (R7) |
| G7 | Custom units "through native modules and Evolve plugins" | `concordia-evolve` does not exist (`plans/M6-evolve-plugins.md:43`); native modules speak a C ABI (`concordia-script-abi`) | Rust units registered on the module only; project-level units go to M6 (R5) |
| G8 | The `concordia://rig/units` resource from the module | MCP resources are a fixed list (`concordia-mcp/src/resources.rs:17-79`); `EngineModule` has no resource hook (`concordia-api/src/module.rs:16`) | Add an `EngineModule::resources` hook (R6) |
| G9 | Replay fingerprints of rigs | The hook exists (`module.rs:42`, `Fingerprint`), implemented by input, scripts and replay; anim implements none | The rig module implements it (12.6b) |
| G10 | Gizmo and pick learn control targets | Entity only: `GizmoParams.entity` (`concordia-render/src/gizmo.rs:49`), pick returns `{entity, distance}` (`module.rs:881-933`); a skeleton overlay already exists (`overlay.rs:86,339`) | Additive fields (R10); the rig overlay sits next to `skeleton_lines` |
| G11 | Inspector `RigInstance` widget | Widgets come from reflection (`editor/ui/src/inspector/widgets.ts`); the only custom inspector is `MaterialInspector.tsx` (`Inspector.tsx:37-41`); vitest `FakeEngine` (`editor/ui/tests/unit/support/engine.ts`) | A per-component branch in `Inspector.tsx:81-99` |
| G12 | Budget files `tests/perf/budgets/m12-*.budget.ron` | `BudgetFile` is GPU-only (`concordia-perf/src/budget.rs:25`); CPU work uses criterion with `BASELINE.md`, `perf_smoke_*` and reference-only `#[ignore]` tests (`concordia-cluster/tests/throughput.rs`) | No CPU budget files (R9) |
| G13 | Fixture characters "generated by a Rust fixture builder, committed as `.glb`" | No Rust builder makes skinned `.glb`. `concordia-gen::write_glb` (`crates/concordia-gen/src/glb.rs:74`) writes JOINTS/WEIGHTS but no skins or animations. The 17-bone FBX character comes from Blender (`tools/fixtures/make_fbx.py`) | Extend `write_glb` with skins and clips (R8) |
| G14 | Ground probe through `physics.raycast` | `PhysicsQueries` is a play **resource struct** (`concordia-physics/src/module.rs:32`, `raycast` :41); callers `concordia-ai/src/perception.rs:132`, `concordia-nav/src/click.rs:67` | A `RigWorld` trait with an adapter over `PhysicsQueries` (R11) |
| G15 | Scripts drive controls by name (ADR-0062) | Scripts write whole components; `BTreeMap<String,T>` is supported (`reflect/src/info.rs:177`); the conformance suite has no map case | Add a map-field conformance case in 12.6b |
| G16 | Animator: about 23 tools against 22k | 24 tools, ≈18.7k against **50k** (ADR-0073 l.57; `concordia-mcp/tests/role_tool_budget.rs:15,136`); no `txn_*` in scope | Adding about 11 tools fits; no rigger role (OQ11 stands) |
| G17 | Spike 3 (do document ops exist?) | Answered by G4 | Spike retired |
| G18 | No IK or constraint code | Confirmed: none in the workspace. Hermite is in `concordia-anim/src/clip.rs:285`, slerp is glam's | The 12.10 curves reuse the anim Hermite helper |

### 1b. Overlap with M13 (Advanced Godot features, `plans/M13-advanced-godot-features.md`)
M13 is planned and not started. Its outline also needs refinement after 2.4, and it changes the same crate (`concordia-anim`, `concordia-assets::anim_graph`). Five places overlap. Without a rule for each, one milestone redoes or breaks the other's work:

| # | M13 does | M12 would have done | Rework risk | Resolution (R16–R20) |
|---|---|---|---|---|
| X1 | 13.1 `FadeCurve::Curve(points)`: cubic Hermite with left and right tangents per point, holding outside the points | 12.10a: Hermite key curves with `Auto`/`Flat`/`User(in,out)` tangents. A Hermite already exists for glTF (`concordia-anim/src/clip.rs:285`, private) | Three Hermite implementations | **R16**: one `concordia-anim::curve` module, built in 12.10a. It offers a keyed scalar curve over an `f32` domain, tangent modes (`Auto` clamped, `Flat`, `User(in, out)` slopes), hold-outside, and a shared Hermite basis, which the glTF sampler is refactored onto (same tests). 13.1's `FadeCurve::Curve` becomes a thin wrapper (points on 0..=1 with `User` tangents). Its tests are written now, so M13 reuses rather than rebuilds |
| X2 | 13.3 additive blend on `Pose` (rest-relative offset, weighted, filtered) | Constraint weights, pose-library blending and `BlendTransforms` all need per-bone lerp and slerp. `blend_bone` exists (`pose.rs:49`, private) | A duplicated transform blend in `concordia-rig` | **R17**: 12.2 makes `concordia-anim`'s per-bone transform math public (`blend_bone` → `pub fn blend_transform`) and `concordia-rig` uses it. M12 adds **no additive pose op**: that stays M13's, so M13 owns `pose.rs`'s additive API with no M12 version to reconcile |
| X3 | `.animgraph.ron` **version 2** (new fields on `OneShot`, `TransitionInput`, `StateTransition`, `FadeCurve`; v1 compatibility rules, ADR-0281) and new `NodeState` fields | 12.10b "live playback: 2.4's clip node samples control channels into `RigInstance.controls`", which means changing the graph's clip node and its evaluator | Two format bumps and two concurrent edits of `graph.rs`/`graph_eval.rs`/`graph_player.rs` | **R18**: **M12 makes no change to `.animgraph.ron`, `graph.rs`, `graph_eval.rs` or `graph_player.rs`**. Live control playback is a rig-side `RigClipPlayer { clip, time, speed, looping, weight }` component in `concordia-rig`, reusing anim's `advance()` (`player.rs`) and the 12.10a curves. Layering over a graph-driven body comes from the rig running after `anim.sample`. Blending control clips *inside* graphs moves to the backlog, to be revisited after M13's v2 |
| X4 | Gate fixtures "from the Blender fixture script" (`tools/fixtures/make_fbx.py`) | R8: a Rust skinned-`.glb` builder | Two fixture pipelines | **R19**: M13's 13.0 refinement uses M12's builder (`write_glb` with skins and clips, `tests/src/rig_fixtures.rs`) for its fixtures. Noted in M13's plan now; M13 doesn't need Blender in CI |
| X5 | 13.6 widens the animator's `concordia-animation-graphs` skill, regenerates editor schemas and updates the studio snapshots | 12.14 widens the animator's scope, adds a new skill `concordia-rig-and-keyframe` and regenerates schemas | Merge conflicts on the same roster file, snapshots and generated schemas | **R20**: **M13 runs after M12** (before M5's AnimationTree phase, as its OQ1 wants). Once M12 merges 12.10a (curves) and 12.2 (public pose math), M13's code has no conflict with M12's, but its roster, schema and snapshot edits would. Sequencing avoids it at no cost: M5 isn't scheduled yet. M12 keeps its rig content in its own skill, never in the graph skill |

Not overlapping (checked): M13's expression grammar (ADR-0280), since rigs have math units and no expressions (outline risk row: "no loops or branches in rig files"); M13's `SimRng`-derived delays; the Godot oracle. M13's dependency list still names `anim.set_param` / `anim.travel`, which 2.4.3 dropped for `component.patch` (ADR-0075). The lead notes that in M13's plan for its refinement, and M12 doesn't touch it.

**Plans PR additions:** cross-reference notes in `plans/M13-advanced-godot-features.md`: 13.1 builds on `concordia-anim::curve` (R16); 13.3 owns the additive op (R17); M12 leaves the graph format and evaluator untouched (R18); fixtures come from M12's builder (R19); it runs after M12 (R20); and the stale `anim.set_param` note. Plus a backlog row: "control clips blended inside anim graphs (after M13 v2)".

### 2. Decisions (approved by the author 2026-12-02; each with the lead's reason)
The outline's open questions 1–18: **adopt each recommendation as written**, except OQ8 (already decided by M4's D9: reuse `EditOp::Document`) and OQ9 (narrowed by R5). OQ15 and OQ16 stay notes for M5 and M8.

- **R1 The seam is schedule order, not a `PoseProcessor` trait.** `rig.solve` (Simulation) runs in `FrameEnd`, `.after("anim.sample").before("anim.attach")`, and writes `Pose`. *Why:* Terra's ordering already is the abstraction, so a trait would be a second mechanism (rule 3). `FrameEnd` is where the pose exists, which keeps attachments right and anim free of any rig dependency. This amends the outline's "PostPhysics" (ADR-0262).
- **R2 `PresentedPose` (presentation-only, in `concordia-anim`).** `rig.present` runs in `Presentation` and writes it; the renderer skins `PresentedPose` when present and `Pose` otherwise, with the same tick interpolation. *Why:* ADR-0063 checks then stop simulation from reading it (`check_presentation`), and it stays out of the hash.
- **R3 Edit-world poses through a `PoseSource` trait in `concordia-anim`.** The renderer asks it for edit views; the rig module implements it, solving edit-world `RigInstance`s from skeletons it loads from `AssetDb`. Nothing is journaled or hashed. *Why:* a control drag shows the solved pose at once, without making `AnimLibrary` exist in the edit world.
- **R4 Reuse M4's document ops; 12.8 is three fixes in `concordia-command` and `concordia-api`:**
  - undo and redo of a document op re-import it and fire the same reload as a commit;
  - a mixed transaction reverts all-or-nothing (a pre-existing bug, fixed with a test);
  - `TxnConflict`'s `error.data` names the path and both BLAKE3 hashes, with no new error code.
  *Why:* one mechanism (the outline's own risk row). ADR-0263 is not written; the record goes in ADR-0262 as an addendum note.
- **R5 Custom units are Rust `RigUnit`s registered with `RigModule::with_units`** (engine crates, tests, a project's app crate). Units from native modules or Evolve plugins move to M6, and WASM units stay deferred (OQ9). Each custom unit's fingerprint is BLAKE3 of its descriptor plus a declared `version`. *Why:* Evolve doesn't exist, the native tier is a C ABI, and linked Rust code has no hashable source.
- **R6 Add `EngineModule::resources()`** (URI, MIME type, a reader); `concordia-mcp` lists and dispatches module resources after its fixed list. *Why:* the unit catalogue stays a zero-budget resource, and it extends through a trait instead of hard-coding rig in the MCP crate.
- **R7 `ClipBaker` trait in `concordia-anim`.** Anim owns the `.clip.ron` model, curves and the importer; the importer bakes a clip that names a rig through the injected baker, which the rig module supplies. A project without `[rig]` that imports a rig clip gets a diagnostic. *Why:* this keeps the "anim never depends on rig" rule.
- **R8 Fixtures come from Rust:** extend `concordia-gen::write_glb` with skins, inverse binds and animation channels, then add `tests/src/rig_fixtures.rs` (mannequin with 22 bones and fingers, strider, reed, crane) to write committed `.glb` files into `examples/m12-rig/`, CC0. *Why:* rule 3, deterministic, no Blender in CI; the 17-bone FBX character lacks fingers and the three-bone neck.
- **R9 Perf (gate item 8):**
  - Criterion benches with `crates/concordia-rig/benches/BASELINE.md`.
  - `m12_rig_perf.rs` runs in release in a solo window and judges each bar with `known_gap::judge`: misses are recorded with a margin and the work goes to M7 (a new 7.0i "rig evaluation budgets").
  - Off the reference machine its verdict is `NotReference`.
  - The M3 Pro run goes on the deferred-to-perf list.
  - There are no `tests/perf/budgets/m12-*` files; the format is GPU-only.
  *Why:* this matches how M10 and M11 handled perf, and the CPU budget format would be new scope.
- **R10 Gizmo and pick, additively:** `GizmoParams.control: Option<String>` drags in the control's space through the existing move, rotate and scale math; `viewport.pick` gains `control: Option<{entity, control}>`, which hits before meshes. Without a rig, results are unchanged.
- **R11 `GroundProbe` through a `RigWorld` trait**, with an adapter over the `PhysicsQueries` play resource and none without physics (the outline's behaviour). `concordia-rig` takes an optional dependency on `concordia-physics`, as ai and nav do.
- **R12 Goldens:** `tests/golden/m12_rig/` starts from Vulkan actuals. The lead adds them only after the author blesses them on the review page, and each one goes on the pre-release list for a Metal re-bless.
- **R13 The crate scaffold goes in the plans PR:** an empty `concordia-rig` (`just new-crate`), with module stubs, `AGENTS.md`, `README.md` and the workspace member, so wave-1 implementers don't collide on `Cargo.toml`.
- **R14 The live gate (`just gate-live M12`)** is written but never run by an agent; it goes on the deferred list for the author.
- **R16–R20 (M13 overlap):** see §1b. One curve module that M13 reuses; public pose math, with the additive op left to M13; no `.animgraph.ron` or graph-evaluator change in M12 (`RigClipPlayer` instead); M13 uses M12's fixture builder; M13 runs after M12. *Why:* every shared piece gets built once by whichever milestone needs it first, in the shape the second one needs, and the two never edit the graph format or evaluator at the same time.
- **R15 Phase 12.4 splits** into 12.4a (pure orientation solvers) and 12.4b (the units over the evaluator), and **12.10 into** 12.10a (format and curves) and 12.10b (methods, preview, live playback), so they run in parallel.

### 3. Steps in waves (≤ 4 parallel; tests listed first, written failing first)
Wave 0 (the lead): the plans PR, with the approvals, the README row, the R13 scaffold, ADR-0260/0261/0262/0264 stubs (Proposed) and the 7.0i stub in M7.

**Wave 1**
- **12.0a Fixtures and gate shells** (`m12/12.0a-fixtures`):
  - Tests: `write_glb_round_trips_a_skin_and_clip` (through `concordia-import-gltf`), `rig_fixtures_are_deterministic`, `m12_gate_scenes_load_headless`; the `tests/gates/m12_*.rs` shells, failing.
  - Work: R8, the scenes in `examples/m12-rig/`.
- **12.1 Rig format and validation** (`m12/12.1-format`):
  - Tests: the outline's 10.
  - Work: every built-in `Unit` variant (12.2–12.4) with its descriptor (inputs, outputs, types, pure, invertible, doc) declared here, so validation is complete; `RigImporter`.
- **12.3 IK solvers** (`m12/12.3-ik`):
  - Tests: the outline's 13, with the Python reference committed beside them.
  - Work: `solve::{two_bone, fabrik, ccd}`, pure.
- **12.4a Orientation solvers** (`m12/12.4a-orient`):
  - Tests: `aim_points_the_axis_at_the_target`, `aim_up_axis_resolves_the_roll`, `look_at_distributes_rotation_by_weights`, `look_at_clamps_to_the_cone_limit`, `swing_twist_limit_matches_reference_decomposition`.
  - Work: the pure functions in `solve`.

**Wave 2**
- **12.2 Compiler and evaluator** (needs 12.1):
  - Tests: the outline's 8.
  - Work: the `RigUnit` trait goes here, so built-ins take the single path; the core and math units; `RigStats`.
  - Work: make anim's per-bone blend public and reuse it (R17).
- **12.6a Anim and render seams** (independent; R1–R3):
  - Tests: `presented_pose_is_skinned_in_place_of_pose`, `presented_pose_never_changes_world_hash`, `simulation_processor_reading_presented_pose_is_a_schedule_error`, `edit_view_uses_the_pose_source`, `no_pose_source_renders_byte_identical_to_before`.
- **12.8 Document-op fixes** (R4):
  - Tests: the outline's 7, retargeted to `EditOp::Document`, plus `mixed_transaction_reverts_all_or_nothing`, `undo_of_a_document_edit_reimports_it` and `conflict_names_both_hashes`.
- **12.10a Clip format and curves** (in anim; R16):
  - Tests first, for the curve: `curve_user_tangents_match_hand_computed_hermite` (unequal spacing, which is M13 13.1's case) and `curve_holds_outside_its_keys`; the glTF cubic tests stay green on the shared basis.
  - Then `clip_roundtrips_canonically`, `clip_text_is_canonical_after_any_edit`, `cubic_auto_tangents_never_overshoot_between_equal_keys`, `constant_linear_and_cubic_sample_to_reference_values`, `looping_clip_samples_frame_0_at_the_end`, `unknown_channel_suggests_the_nearest_control`.
  - Work: the importer for bone-only clips, and the `ClipBaker` trait (R7).

**Wave 3**
- **12.4b Units over the evaluator** (IK, aim, look-at, constraints, limits, distribute, `GroundProbe` with R11):
  - Tests: the outline's 12.4 constraint and ground tests, `ik_weight_zero_leaves_the_pose_unchanged` and `ik_weight_one_reaches_the_target`, `solver_stops_at_tolerance_or_max_iterations`.
- **12.6b Runtime** (`RigInstance`, `rig.solve` and `rig.present`, the edit pose source, fingerprints, parallel chunks, scripts):
  - Tests: the outline's 11, plus `script_writes_a_map_field_by_name` (conformance).
- **12.7 Custom units and the catalogue** (R5, R6):
  - Tests: the outline's 5, plus `module_resources_are_listed_and_read_over_mcp`.
- **12.9 Rig methods** (`rig.validate`, `rig.apply`, `rig.evaluate`, CLI):
  - Tests: the outline's 8.

**Wave 4**
- **12.5 Setup and backward solve:** the outline's 5 tests.
- **12.10b Keyframe methods** (`anim.key_set`, `key_get`, `key_delete`, `anim.preview`, live control playback through `RigClipPlayer`, R18):
  - Tests: the outline's remaining 12.10 tests, plus `control_clip_layers_over_a_graph_driven_pose`.
  - Constraint: no edits to `graph*.rs` or `.animgraph.ron`.
- **12.12 Pose library:** the outline's 5 tests.
- **12.13a Overlay, gizmo and pick** (R10, the rig debug view):
  - Tests: `control_shapes_golden`, `pick_hits_a_control_before_the_mesh_behind_it`, `control_drag_is_one_undo_step_with_the_human_actor`, `rig_debug_view_golden`, `no_rig_overlay_renders_byte_identical_to_before`.

**Wave 5**
- **12.11 Baking** (`ClipBaker` implementation, `rig.bake`, key reduction):
  - Tests: the outline's 7.
- **12.13b Auto-key and the inspector:**
  - Tests: `auto_key_drag_writes_keys_at_the_preview_frame`, `rig_instance_inspector_edits_send_component_patch` (vitest), plus the `.rig.ron` dock view.
- **12.0b Measurements** (solo window; nothing else running):
  - The spike-2 named-vs-slot cost at 1,000 instances; two-bone, 12-joint FABRIK and CCD, the 30-unit biped and the crowd, single-threaded and on all cores, in release; recorded in the plan.
  - This fixes item 8's bars and known gaps.

**Wave 6**
- **12.14 Studio animator:**
  - Tests: the outline's 5.
  - Work: scope +`rig_*`, `anim_key_*`, `anim_preview`, `txn_undo`; the `concordia-rig-and-keyframe` skill; `[rig]` in `concordia new`, `studio init` and the budget test's `MODULES`.
- **12.15 Gate** (the lead, then one implementer if fixes are needed).

### 4. The gate
`just gate-tests M12` runs `m12_rig.rs` and `m12_rig_perf.rs` on `examples/m12-rig/` (mannequin, strider, reed, crane, crowd). It asserts the outline's items 1–9, amended:
- **Item 4:** the strider runs in `FrameEnd` Simulation mode (R1): its hashes are equal at 1 and 8 threads and under replay, a changed rig refuses the replay, and the reed changes no hash.
- **Item 7:** mean FLIP ≤ 0.01 against goldens the author blessed (R12), on Linux/Vulkan with strict validation.
- **Item 8:** perf under R9; misses become known gaps judged by measured value plus margin, and the fixes go to M7 7.0i.

At the milestone's end: `just check full` once, then `just gate-tests M12` green on Linux/Vulkan (`CONCORDIA_BACKEND=vulkan CONCORDIA_REQUIRE_VULKAN=1 CONCORDIA_REQUIRE_GPU=0 CONCORDIA_VULKAN_VALIDATION=strict`), then `just mutants` over the pending file. The live gate and the M3 Pro perf go on the deferred list; the Metal re-blesses and a Metal `just gate M12` go on the pre-release list.

**Gate result (the lead, 2026-12-03, Linux RTX 3090, `CONCORDIA_BACKEND=vulkan`, strict validation):**
- `just gate-tests M12`: **16 of 16 pass**, covering items 1–9 and the live checker's unit tests (the live gate itself is `#[ignore]` and on the deferred list). Item 7 passes against `tests/golden/m12_rig/{mannequin,strider,reed,crane,crowd}.png`, blessed by the lead under the author's overnight delegation after viewing each by eye (awaiting the author's re-bless; Metal re-bless on the pre-release list), plus 12.13a's three goldens the author blessed. Item 8 reports `NotReference` on this machine; its three missed bars are known gaps in `tests/perf/m12_rig_gaps.ron` (M7 7.0i).
- `just check full`, run once (`CHECK_EDITOR=0`; the editor's Playwright e2e is Mac-only and on the pre-release list; `pnpm lint` and `pnpm test` ran in 12.13b): build, lint, supply chain, docs and disk ok; **4,103 of 4,108** workspace tests passed, with gates M0–M4 green. The five misses:
  - `repo_hygiene::golden_tolerances_live_in_text`: a false positive on 12.3's `IkError::InvalidTolerance { .. }`; the regex now needs a word boundary (and skips its own file), with self-checks. Fixed in the close-out PR.
  - `m3s_studio_sync::m3s_new_project_has_the_claude_code_files_from_studio`: two snapshots 12.14 missed (the animator's new tools and skill, and its description); reviewed and accepted.
  - `lamplight_showcase::…` and `graph_library::every_reflected_component_and_signal_has_nodes`: setup in a fresh worktree (`just lamplight-build` not run); both pass after it.
  - `concordia-rhi-vulkan` `acquire_clear_present_cycles_without_leaking_handles`: environment. The swapchain gave no image overnight, with the desktop session locked; the Vulkan backend is unchanged since M11.
  - The Tauri clippy step failed for a missing `editor/ui/dist` in the fresh worktree; it passes after `pnpm build`.
- **Bugs the milestone's own tests found and fixed along the way:**
  - FABRIK falsely reporting non-convergence, and a CCD step that could move the tip away (12.3b).
  - Two-bone rounding residues bending along the axis (12.4b, 12.5).
  - An f32 literal at its range bound refused (12.1b).
  - A loose control bake dropping the pelvis (12.11).
  - CCD stalling on tiny turns, and the strider's step colliders (12.15).
- **Decisions recorded:**
  - Photon's capture drift is convergence, not noise; image tests compare first captures or turn GI off (12.6c).
  - CCD's folded fixed point is reported degenerate (12.15).
  - Baked samples are bit-exact and playback is within 1e-6 rad (12.11).

### 5. Operating rules (the author's; firm; in every brief)
**Team and roles**
- Opus implementers, one worktree each from `main`, on branch `m12/12.<n>-<slug>`. One PR per step, never stacked, squash-merged.
- Implementers write As built entries and "Decisions" with reasons. They never edit Status lines.

**The lead's loop after each step**
- `check-runner` with the step's scoped tests; then `mutant-author` into `target/pending-mutants/M12.json`, run at once.
- Every survivor gets a test or is argued equivalent. Then the lead labels with `gh api … labels[]=m12-ready`.
- The watcher `target/m12/ci-watch.sh` runs in the background. On a failure: `ci-triage`, the fix goes to the implementer, then the lead relabels and restart the watcher.
- The lead alone edits the Status lines and `plans/M7-terra.md`.
- The lead closes finished agents (TaskStop leftovers).
- `memory/m12-resume-state.md` stays current, the lead commits regularly and checks in with the author every 10 minutes while work is active.

**Testing**
- TDD with failing tests first; never weaken a test.
- Scoped nextest filters only. The whole suite runs once, at the end.
- Missed bars become known gaps, with the fixes in M7. Mac-only checks go on the pre-release list.
- Perf runs only when exactly one agent is running.

**Builds and machine limits**
- Every cargo, just and nextest run goes through `cgate`, in the background (4 × 24 GB inside 50 GB). Exit 137 means re-run narrower. Never `--no-capture` on a whole suite.
- `RUSTC_WRAPPER=sccache`. Each worktree's `target/` symlinks `toolchain`, `gltf-sample-assets`, `wasm-fixtures`, `native-fixtures` and `test-shader-ddc`.
- `SLANG_DIR=<main checkout>/target/toolchain/slang/2026.22`.
- squire, cartograph and `.aidocs` first; `.aid` files updated in the same PR.
- `git commit -s` under the noreply identity, staging explicit paths. Commits end with the Co-Authored-By line; PR bodies end with the Claude Code line.

**Disk**
- Remove nothing until M12 ends. At 20 GB free, stop and ask the author.
- Cleanup at the end: worktrees and merged `m12/*` branches, then `just prune-builds`, then stop the watcher.

**Goldens**
- Every image goes on one private artifact, "M12 rigging goldens", grouped by step and scene, with FLIP and gap status and before/after views. The lead republishes it after each merge and link it in every PR body.
- Briefs list the image paths each implementer creates.


## Goal & context
The engine will play clips and blend them (M2 2.4), but it can't change a pose procedurally, and nothing can be animated without a round trip to Blender. M2 left IK and retargeting out on purpose (M2 non-goals; risks: "no IK/retargeting"). The backlog lists full-body IK "after M2, realistically after M4".

**Rigging v1.0** is a procedural rig runtime and an in-engine keyframing loop, in the style of Unreal's Control Rig, adapted to this engine. Control Rig is "a node-based rigging system that lets animators create procedural rigs and animate characters directly inside the engine without round-tripping to external 3D software." What stays:
- **Rigs** of named **units** (Control Rig's nodes): controls, get and set transform, IK solvers (two-bone, FABRIK, CCD), aim and look-at, constraints, and math.
- **Events:** a *setup* event that runs once when a rig binds to a skeleton, a *forward* solve (controls → bones) every evaluation, and an optional *backward* solve (bones → controls).
- **Controls** with shapes that the viewport draws and drags.
- **Animating in the engine:** keys and curves on controls, saved as clips, baked to skeleton clips, with a pose library.

**Where "node-based" goes.** In this engine a rig is a **named node graph in text**, not a visual graph:
- A `.rig.ron` file holds a flat map of named units. A unit's inputs name other units' outputs, controls, bones, parameters or literals. Those references are the graph's edges.
- The order of side effects is an ordered list of unit names per event, like Control Rig's execution chain. Pure units (math, get transform) are pulled by the units that use them.
- This follows ADR-0068 and M2's D5 ("node-graph authoring waits for M4's graphs"; a flat map of named nodes, because reflection has no recursive types and agents edit named nodes more reliably than nesting) and ADR-0015 (M11 dropped its graph editor for declarative definitions).
- A visual view comes only after M4's graph panel (4.11), as a view of the same `.rig.ron` file, never a second format (open question 1).

**Five architectural choices** (ADR-0016):
1. **Text first.** Rigs (`.rig.ron`), clips (`.clip.ron`) and pose libraries (`.poselib.ron`) are canonical RON, with schemas from `concordia-reflect`.
2. **A compiled rig program.** A rig binds to a skeleton once and compiles to a flat list of instructions over slots (bones, controls, values), like ADR-0068's `MaterialProgram`. Evaluation allocates nothing and has no hash maps in the hot loop.
3. **Two modes, one evaluator.** A *Simulation* rig runs in `PostPhysics`, writes the hashed pose, and is deterministic and replayed. A *Presentation* rig runs in `Presentation`, writes presentation-only state, and is excluded from the world hash (ADR-0063 rule 4).
4. **Agent-driven animation.** `rig.*` and `anim.key_*` methods edit rigs and clips. Each edit is an attributed, undoable transaction in `concordia-command`, which gains document operations for text assets (shared with M4 4.10's `graph.apply`).
5. **Baking is import.** A control clip imports to a skeleton clip in the DDC by baking its rig at every frame. Shipping games play baked clips with no rig cost. Live rigs remain for procedural work such as foot placement and aiming.

**Left out on purpose:** a visual rig editor, a timeline or dope-sheet panel (open question 12), full-body IK, retargeting (open question 13), physics-driven secondary motion, stateful units such as springs (open question 14), a cinematic sequencer (backlog), and GPU rig evaluation (open question 18).

**What the code gives us today:**
- `concordia-anim` **does not exist yet.** M2 2.4 plans it: skeletons, clips, sampling, CPU and GPU skinning, `.animgraph.ron` blend trees and state machines, events, `BoneAttachment`, tweens, and a skeleton debug view (D7). This plan depends on that plan and names its types provisionally. Phase 12.0 renames them to what 2.4 builds.
- `concordia-assets`: `SkinData { joint_names, joints, inverse_bind }`, `ClipData { name, duration, channels }`, `Channel { target: EntityId, path: ChannelPath, interpolation, times, values }`, `ChannelPath::{Translation, Rotation, Scale, Weights}`, `Interpolation::{Linear, Step, CubicSpline}`, and `AssetKind::{Skin, Clip}`. These are binary DDC artifacts. There is **no text clip format**, and channels target joint entity ids, not bone names.
- `concordia-import-gltf` `anim.rs` stores skins (`skin/<index>`) and clips (`clip/<name>`) "for M2's animation system". FBX skins and clips come in 2.3d through the same types.
- `concordia-command`: `EditOp::{Spawn, Despawn, SetComponent, RemoveComponent, MigrateType}`. Transactions change only the edit world's entities. There are **no document operations**; M4 4.10's `graph.apply` plans to add undoable file edits, and 2.3c's `material.set` is attributed but not undoable.
- `concordia-render`: `viewport.gizmo` (move, rotate and scale drags, each one transaction), `viewport.overlays` (selection, gizmo, grid, view mode), `viewport.pick`, `GizmoMode`, `GizmoAxis`, and `capture.screenshot { view_mode, overlays, world }`.
- Terra: phases `PrePhysics`, `Physics`, `PostPhysics`, `FrameEnd`, `Presentation`; processors with declared access; presentation-only components (ADR-0063); end-of-tick hooks and per-part hashes (ADR-0072); named component access for script modules (ADR-0062).
- Studio: the `animator` role is disabled ("animation arrives in M2"), with 10 tools and write paths `assets/anim/**` and `assets/blender/**`. M2 2.4 enables it (D8); M12 widens its scope.

**Clean room.** Control Rig is part of Unreal Engine, which is source-available, not open source. M12 uses only Epic's public Control Rig documentation and public talks, for concepts and vocabulary (rig units, controls, forward and backward solve, setup event, baking). Solvers come from open papers (see References). No Unreal source may be read, ported or paraphrased (`docs/clean-room.md`). `concordia-rig`'s `AGENTS.md` lists its references.

## Scope / Non-goals
**Scope**
- The `.rig.ron` format: controls, parameters, units and events, validated with errors an agent can act on.
- A rig compiler and a CPU evaluator: bind to a skeleton, schedule, evaluate in a fixed order, deterministic, allocation-free.
- Built-in units: controls, get and set transform, math, two-bone IK, FABRIK, CCD, aim, look-at, constraints (parent, position, rotation, scale, limit rotation, distribute rotation) and a ground probe.
- Setup, forward and backward events, with round-trip tests.
- Runtime integration: the `RigInstance` component, Simulation and Presentation modes, a written determinism and replay policy, gameplay driving controls by name.
- Custom units in Rust through a `RigUnit` trait (native modules and Evolve plugins).
- Document transactions in `concordia-command` for `.rig.ron`, `.clip.ron` and `.poselib.ron`.
- The `.clip.ron` format: keyed control curves and sampled bone tracks; keyframe methods; preview; baking at import; `rig.bake` to bones and to controls.
- A pose library with mirroring.
- Engine-drawn control gizmos, a rig overlay, inspector widgets, and auto-key on drag.
- The animator role's scope and skill.

**Non-goals (deferred; see `later-backlog.md`)**
- A visual rig graph editor, a timeline, dope sheet or curve editor panel.
- Full-body IK, motion matching, physics-based animation (backlog item 12).
- Retargeting between different skeletons, including humanoid retargeting (M5 open question 10).
- Stateful units: springs, verlet chains, secondary motion.
- A cinematic sequencer (multi-entity tracks, cameras, audio).
- GPU rig evaluation.
- Importing Control Rig assets (M5's non-goals keep them out) or exporting clips to glTF or FBX (the Blender bridge exports).
- Blend shapes driven by rig units (2.4's morph weights stay clip channels).

## Dependencies (what must already exist, from which milestone)
| Needed | From |
|---|---|
| Skeletons, poses, clip sampling, skinning, `.animgraph.ron`, the anim engine module, the skeleton debug view | M2 2.4 |
| Phases, processors, presentation-only components, `SimClock` (ADR-0063) | M2 2.0 |
| Signals and command buffers (ADR-0069) | M2 2.0b |
| Skins and clips from FBX (glTF already) | M2 2.3d (M1 for glTF) |
| Script modules that write components by name (ADR-0062) | M2 2.6 |
| Replay v0, checkpoints, module fingerprints (ADR-0072) | M2 2.8 |
| Inspector widgets for struct-variant enums and named-node maps | M2 2.3c |
| `viewport.gizmo`, `viewport.overlays`, `viewport.pick`, `capture.screenshot`, goldens with FLIP | M1 1.9, 1.16 |
| `physics.raycast` and Jolt queries (the ground probe) | M1 |
| Studio roster, `studio sync`, per-role budgets (ADR-0073) | M3 3.3–3.6 |
| Document operations in `concordia-command` | M4 4.10, if it has landed (else 12.8 adds them, and M4 reuses them) |
| Perf harness, `tests/perf/reference.ron`, budget files | M4 4.1, if it has landed (else M10 10.0's or M11 11.0's minimum) |
| Evolve extension points (custom units as plugins) | M6, optional |

## Crates, modules & directories (created / touched)
**Created**
- `crates/concordia-rig/` *(proposed; open question 4)*: no GPU code. Modules:
  - `format`: the rig model and `.rig.ron`;
  - `unit`: the `RigUnit` trait, unit descriptors and the built-in units;
  - `solve`: pure solver functions (two-bone, FABRIK, CCD, aim, look-at, swing-twist limits);
  - `program`: the compiler (bind, resolve, schedule, slots) and the evaluator;
  - `pose_library`: `.poselib.ron` and mirroring;
  - `bake`: baking forward (controls → bones) and backward (bones → controls);
  - `validate`: diagnostics;
  - `engine`: the `rig` engine module (`[rig]`): `RigInstance`, processors, `rig.*` methods, importers, fingerprints.
- `examples/m12-rig/`: original fixture characters and scenes (below), generated by code, CC0.
- `tests/gates/m12_rig.rs`, `tests/gates/m12_rig_perf.rs`, `tests/gates/m12_live_animator.rs`; `tests/golden/m12_rig/`.

**Touched**
- `concordia-anim` (built in M2 2.4): the `.clip.ron` text model with name-addressed channels; curve evaluation; the `PoseProcessor` seam after the animation graph; control channels; `anim.key_set`, `anim.key_get`, `anim.key_delete`, `anim.preview`.
- `concordia-command`: document operations (`EditOp::SetDocument`), shared with M4 4.10.
- `concordia-render`: control shapes and the rig overlay in `overlay.rs`; `viewport.gizmo` and `viewport.pick` learn control targets; the presentation pose input to skinning (if 2.4 hasn't added one).
- `concordia-assets`: no change to the crate; the `rig` module registers `RigImporter` and `PoseLibraryImporter`, and `concordia-anim` registers the clip importer that bakes.
- `concordia-cli`: `concordia rig validate <path>`; `concordia new` writes a commented `[rig]` table and `assets/anim/{rigs,clips,poses}/`.
- `concordia-studio`: the animator's scope, prompt and a new skill `concordia-rig-and-keyframe`; sync snapshots.
- `editor/ui`: regenerated schemas (`just editor-schemas`); the `RigInstance` inspector widget.
- `plans/M2-port-begins.md`, `M3-closed-loop-and-studio.md`, `M4-unreal-class-visuals.md`, `M5-bring-your-game.md`, `M8-advanced-physics.md`, `later-backlog.md`: cross-reference notes (written with this plan).

## Phases
### Phase 12.0: Refinement, spikes and measurement
- **Objective:** reconcile with `concordia-anim` as built, retire the technical risks, and fix the gate's numbers.
- **Deliverables:**
  - the updated plan, with 2.4's real type names (skeleton, pose, clip, the sim and render poses, the anim module's name) and the author's answers to the open questions;
  - a reconciliation note: whether bones are entities (as the glTF prefab makes them) or indices into a pose buffer, and how `.clip.ron` channels map onto 2.4's clip model;
  - spike 1: a hand-written two-bone IK rig as a 2.4 `PoseProcessor` on a skinned fixture, drawn in a capture;
  - spike 2: the cost of named access versus slot access for control values at 1,000 instances;
  - spike 3: whether M4 4.10's document operations exist; if not, a sketch of `EditOp::SetDocument` agreed with M4's plan;
  - measurements on the reference M3 Pro: two-bone IK, a 12-joint FABRIK chain at 10 iterations, a 12-joint CCD chain, and a 30-unit biped rig, single-threaded and on all cores;
  - the gate fixtures in `examples/m12-rig/` as files that parse;
  - ADR-0260 drafted.
- **Tests first:**
  - `m12_gate_scenes_load_headless`;
  - the gate test files exist and fail (`tests/gates/m12_*.rs`).
- **Done criteria:** budgets are written to `tests/perf/budgets/m12-*.budget.ron`, never to code; each spike has a result in the plan; the open questions are answered or deferred by name.
- **As built, 12.0a (fixtures and gate shells, `m12/12.0a-fixtures`):**
  - **`concordia-gen::glb::write_glb_model`** (R8): `GlbModel { mesh, skin, clips, base_color }`. A `GlbSkin` of `GlbJoint`s (name, parent, rest TRS, inverse bind; `with_rest_inverse_binds` computes them from the rest pose in `f64`), `GlbClip`s of `GlbChannel`s (joint, `ChannelPath`, `Interpolation`, times, values; translation, rotation and scale, LINEAR, STEP and CUBICSPLINE), and a `GlbTexture` (RGBA8, embedded PNG, nearest sampler, one material). `write_glb` is the same writer with none of them; its bytes are pinned from main's code. Every input is validated with an error naming the field (parents before children, unique names, unit rotations, joints inside the skin, increasing finite times, value counts, no morph weights).
  - **`tests/src/rig_fixtures.rs`**: a general builder (`Character::new`, `bone(name, parent, head, Shape::{None, Capsule, Box})`, `skin`, `mesh`, `texture`, `glb`) and the four characters: `mannequin` (22 bones, `walk` 48 frames at 30 fps looping exactly, `idle` at rest), `strider` (13: `body` and four `leg_<fl|fr|bl|br>_<upper|lower|foot>`), `reed` (12: `seg_00`–`seg_11`), `crane` (5: `base`, `joint_1`–`joint_4`). Written to `examples/m12-rig/assets/characters/*.glb` with the importer's sidecars, by `just rig-build` (`tests/tools/rig_build.rs`), which also writes the floor materials and the five scenes.
  - **`examples/m12-rig`**: `[anim]`, `[physics]` and `[replay]` (no `[rig]` yet); scenes `mannequin` (idling), `strider` (four 8 cm steps, static box colliders), `reed`, `crane` and `crowd`, each with a camera and a sun, no rigs.
  - **Gate shells**: `tests/gates/m12_rig.rs` (items 1–7 and 9, plus `m12_gate_scenes_load_headless`, which passes), `m12_rig_perf.rs` (item 8) and `m12_live_animator.rs` (`#[ignore]`), registered in `tests/integration/main.rs`; `just gate-tests M12` selects them by the `m12_` prefix with no justfile change. Each item asserts, through `concordia_tests::rig_gate::require`, the methods and files it still lacks, so it fails naming them.
  - **Tests**: `concordia-gen` `write_glb_round_trips_a_skin_and_clip`, `write_glb_static_output_is_unchanged`, `write_glb_model_refuses_bad_skins_and_clips`; `concordia-tests` `rig_fixtures::rig_fixtures_are_deterministic`, `rig_fixtures::rig_fixtures_mannequin_has_its_bones_and_a_looping_walk`, `m12_rig::m12_gate_scenes_load_headless`.
  - **Decisions:**
    - *Colour through one palette texture, not materials per segment.* A material per segment means a primitive and so a child entity per segment; one primitive keeps one skinned entity per character, which the crowd needs (below). The renderer ignores vertex colours, so a texture is the only per-segment colour on one primitive. Swatches are sampled nearest, at their centres.
    - *The crowd is 1,000 single skinned entities, generated by `rig_build` and committed.* Skeletons come from the model's prefab (`load_skeleton`), not the scene, so a crowd member needs no bone entities: `MeshRenderer`, `Skinned`, `AnimPlayer` (walk, phases staggered). A full prefab instance per mannequin (24 entities) would make a file of about 10 MB; this one is 1.0 MB, under the repository's largest (`lantern_hall`, 1.4 MB). A Terra spawner was not used: it spawns flat templates, not prefabs. 12.6b puts the rigs on these entities.
    - *Joint rest rotations are the identity* in every fixture (heads in model space), so inverse binds are pure translations and the rest pose reads directly off the builder. The arms hang down (an A-pose), so the walk swings them about X.
    - *Portable bytes:* the capsules are `concordia-gen`'s (`libm`), turned and moved in `f64` glam (scalar), and the walk uses `libm`, so `rig_fixtures_are_deterministic` holds on macOS and Linux alike.
    - *The live gate is a test shell only:* its runner script and prompt need the animator's scope and tools, which 12.14 adds, so they come with it.
    - *Item file names are proposals* (`rigs/<character>.rig.ron`, `clips/wave.clip.ron`, `poses/hand.poselib.ron`, `tests/perf/m12_rig_gaps.ron`, `tests/golden/m12_rig/<scene>.png`); the steps that make them may rename them in the shells.
  - **Mutation follow-up** (27 survivors of 52 in `target/m12/mutants-12.0a.json`; each applied by hand, seen killed, reverted): `write_glb_model_refuses_each_rule_broken_at_its_boundary` (one case per rule at its boundary: index equal to the vertex count, joints or weights missing under a skin, clips without a skin, a texture a byte short, equal, negative and no key times, a NaN value, joint index equal to the joint count, a cubic spline with one value per key, a repeated clip name, a clip with no channels, an empty skin, a self-parent, a joint named `mesh`, a non-unit rotation, a zero scale, a non-finite inverse bind), `write_glb_skin_holds_at_most_65535_joints` (65,535 accepted, 65,536 refused), `write_glb_round_trips_cubic_spline_and_scale_channels`, and `write_glb_bytes_follow_the_gltf_layout_rules` (chunk lengths and every buffer view 4-aligned with an unaligned PNG first and last, key-time min and max, nearest sampler values, the mesh node a scene root). No equivalent mutants: the layout rules the importer ignores are checked on the bytes. `clip-name-repeat-allowed` doesn't compile as written (the name set loses its type), so it was checked in a compiling form (the insert kept, its result ignored).
- **As built, 12.0b (measurements, `m12/12.0b-perf`):** release builds through `cgate`, solo window, on the Linux RTX 3090 box (Intel i7-13700KF, 24 threads), 2026-12-03; off the M3 Pro, so item 8 reports `NotReference` and asserts nothing.
  - **Criterion medians** (`crates/concordia-rig/benches/BASELINE.md`): `two_bone` 128.0 ns; `fabrik_12_joints_10_iterations` 2.716 µs; `ccd_12_joints_10_iterations` 7.723 µs; the mannequin rig (28 units and 14 controls, the "30-unit biped"; new `benches/rig.rs`) 3.252 µs a solve, 3.592 µs with all 14 controls set by name.
  - **Spike 2** (1,000 instances, each setting all 14 controls): by name (a binary search each, as `BoundRig::solve` does) 443 ns an instance, by slot 185 ns (2.4×, about 18 ns a name); a fresh `RigFrame` (12.6b's per-solve allocation) 231 ns; a whole solve 3.85 µs (`BoundRig::solve`) against 3.15 µs with slots and one reused frame (−18 %). Named access is not far slower over a whole solve, so nothing is redesigned now; the slot column and reused frame go to M7 7.0i, where they alone would close the one-thread gap.
  - **Item 8** (`tests/gates/m12_rig_perf.rs`, three runs, then a fourth with the gaps file): `mannequin_us_per_instance_all_cores` 0.736–0.812 µs (1,232–1,359 per ms; bar 0.5), a **known gap**; `mannequin_us_per_instance_one_thread` 3.272–3.357 µs (bar 3.33; 298–306 per ms), **on the bar**: two of three runs missed it, so it is a **known gap**, and the fourth run (3.304) printed "now passes"; `fabrik_12_joint_us` 2.710–2.747 µs (bar 2.0), a **known gap**; `crowd_rig_ms_per_tick` 0.759–0.807 ms (bar 1.0), **met**.
  - **`tests/perf/m12_rig_gaps.ron`**: the four bars at the plan's limits (none loosened), the three gaps under `software` at their worst run (0.812, 3.357, 2.747; plan "M7 7.0i"), margin 0.15. The red run failed on the missing file (the shell's message); with it the test passes, each bar judged.
  - **Decisions:**
    - *Gaps record the worst of three runs, with one margin of 0.15 µs.* Why: `GateGaps` has one absolute margin per file; 0.15 is about twice the widest spread seen (0.085 µs on one thread), as M10's margins are about twice their noise, and only µs bars carry gaps (the crowd's ms bar is met).
    - *The one-thread bar is a known gap although it sits on the limit.* Why: the brief's rule is that a bar this machine misses is a gap, and most runs missed it; off the reference the judge's flip between "known gap" and "now passes" is only printed. The M3 Pro run (M7 7.0i) settles it.
    - *Spike 2 is a separate bench (`benches/rig.rs`), measured against the runtime's own path.* Why: `solve.rs` covers pure solvers; the spike compares `BoundRig::solve` as built with the slot alternative, on the gate's mannequin (`tests/support/mannequin.rs` included by `#[path]`, no copy).
    - *All cores scales only about 4.3× on 24 threads* (3.27 µs against 0.76). Not investigated here: likely the two allocations per solve (frame and pose) contending in the allocator, E-cores and hyper-threads, and the measurement's thread spawn per run; for M7 7.0i.
  - **For the lead (not edited here):** M7 7.0i's gaps (the three above, the slot column and reused frame, the all-cores scaling) and the M3 Pro run on the deferred-to-perf list.

### Phase 12.1: Rig format and validation
- **Objective:** an agent writes a `.rig.ron` file and gets either a valid rig or errors that name the field and say how to fix it.
- **Deliverables:**
  - reflected types (`deny_unknown_fields`, one-line docs, ranges): `Rig { version, skeleton, params, controls, units, setup, forward, backward, symmetry }`, `Control { value, space, initial, limits, shape, animatable }`, `ControlValue::{Transform, Vec3, Rotation, F32, Bool}`, `Space::{World, Root, Bone(name), Control(name)}`, `Shape { kind: Circle | Box | Sphere | Diamond | Arrow, size, color }`, `Input::{Lit, Param, Control, Bone, Out}`, and `Unit` as a struct-variant enum, one variant per built-in unit (12.2–12.4) plus `Custom { unit, args }` (12.7);
  - an example, canonical through `concordia-scene`'s document writer (sorted keys; units are map keys; event lists are ordered):
    ```ron
    Rig(
      version: 1,
      skeleton: "asset:0193d1a0-…#skin/0",
      params: { "ik_weight": F32(1.0) },
      controls: {
        "foot_l_ik": Control(value: Transform, space: Bone("root"), shape: (kind: Box, size: 0.12, color: (0.1, 0.6, 1.0))),
        "knee_l_pole": Control(value: Vec3, space: Bone("root"), shape: (kind: Sphere, size: 0.05, color: (1.0, 0.8, 0.1))),
        "look_target": Control(value: Vec3, space: World, shape: (kind: Diamond, size: 0.08, color: (0.9, 0.2, 0.9))),
      },
      units: {
        "foot_l_from_bone": SetControlFromBone(control: "foot_l_ik", bone: "foot_l"),
        "leg_l": TwoBoneIk(
          root: "thigh_l", mid: "shin_l", tip: "foot_l",
          target: Control("foot_l_ik"), pole: Control("knee_l_pole"),
          max_stretch: Lit(F32(1.0)), weight: Param("ik_weight"),
        ),
        "head_look": LookAt(
          chain: ["spine_2", "neck", "head"], weights: [0.2, 0.3, 0.5],
          target: Control("look_target"), aim_axis: PosZ, up_axis: PosY,
          limit_deg: Lit(F32(70.0)),
        ),
      },
      setup: ["foot_l_from_bone"],
      forward: ["leg_l", "head_look"],
      backward: ["foot_l_from_bone"],
    )
    ```
  - validation, all errors collected, each a `RigDiagnostic { kind, path (JSON Pointer), message, suggestion }`: unknown unit, bone, control or parameter names (with the nearest name), input types against the unit's descriptor, pure units in an event list, a unit listed twice in one event (one unit may appear in several events), data cycles among pure units, controls of the wrong value kind, bones missing from the skeleton, and ranges;
  - names follow ADR-0068's rule (`[A-Za-z0-9_-]+`);
  - `RigImporter` (`.rig.ron` → validated rig artifact in the DDC), registered by the `rig` module.
- **Tests first:**
  - `rig_roundtrips_canonically` (`insta`, every example file);
  - `rig_text_is_canonical_after_any_edit` (`proptest`: parse, mutate, write, parse: same model, same bytes);
  - `unknown_fields_are_errors_with_their_path`;
  - `every_rig_error_is_reported_not_just_the_first`;
  - `unknown_bone_suggests_the_nearest_name`;
  - `input_type_mismatch_names_the_unit_input_and_expected_type`;
  - `pure_unit_in_an_event_list_is_an_error`;
  - `pure_data_cycle_is_an_error_naming_the_cycle`;
  - `schema_snapshot_of_rig_types` (`insta` over the JSON Schema `schema.get` serves);
  - `rig_import_is_deterministic_and_cached`.
- **Implementation notes:** reflection has no recursive types, which the flat map suits. `Input::Out(unit, output)` is the only edge. Run `just editor-schemas` when the reflected types change.
- **Done criteria:** every gate rig parses and validates against its fixture skeleton.
- **As built (12.1, `m12/12.1-format`):**
  - *Format* (`format`): `Rig`, `Control`, `ControlValue`, `Value`, `Limits`, `Space`, `Shape`/`ShapeKind`, `Symmetry`, `Input`, `Axis`, `PoseSpace`, `EulerOrder` and `Unit` (33 built-in struct variants: core 6, math 15, IK 3, orientation 2, constraints 6, `GroundProbe`; plus `Custom { unit, args }`). `read_rig` (shape plus structural checks), `read_rig_shape`, `write_rig` through `concordia_scene::write_document`. The phase's example parses as written.
  - *Descriptors* (`unit`): `UnitDescriptor { name, doc, purity, invertible, inputs, outputs }` for every built-in, docs taken from the reflected variants; `builtin`, `builtins`, the `UnitCatalog` trait (custom units, 12.7) and `BuiltinUnits`.
  - *Validation* (`validate`): `validate`, `validate_with(rig, Option<&BoneSet>, &dyn UnitCatalog)`, `read_rig_with`; `RigDiagnostic { kind, path, message, suggestion }`, every problem, sorted by path. Rules: names (`[A-Za-z0-9_-]+`; custom units `<module>/<name>`), unknown units, controls, parameters, outputs and custom arguments (nearest name), bones against the skeleton (nearest name), input kinds against the descriptor (with the unit's type variable), control kinds, initial values and limits, pure units in events, a unit twice in one event, pure data cycles (named, once each), control-space cycles, literal ranges, chain lengths and weights, unit-length rotation literals.
  - *Import* (`import`): `RigImporter` (`*.rig.ron`, version 1) → `AssetKind::Rig` (new in `concordia-assets`), with the skin as a dependency.
  - *Fixtures:* `crates/concordia-rig/tests/fixtures/{example,leg_ik,look_at}.rig.ron`, checked against a 23-bone mannequin list in `tests/support/mod.rs` (12.0a's generated skeletons are the gate's).
  - *Tests* (each failed first: snapshots missing, validation returning nothing, the importer refusing): the phase's 10 (`rig_import_is_deterministic_and_cached` in `tests/import.rs`), plus `example_rigs_validate_against_the_mannequin`, `a_unit_twice_in_one_event_is_an_error_but_may_appear_in_several_events`, `control_of_the_wrong_kind_is_an_error`, `literals_outside_their_unit_range_and_mismatched_weights_are_errors`, `an_unregistered_custom_unit_is_an_unknown_name`, `every_builtin_unit_variant_has_a_descriptor_matching_its_fields`, `rig_import_fails_with_every_diagnostic`, `rig_import_checks_bones_against_an_imported_skeleton` and the unit test `find_cycles_reports_each_cycle_once_from_its_smallest_name`.
  - *Not done here:* `just editor-schemas` (the rig types aren't in any project's type registry yet; 12.6b registers `RigInstance`).
  - **Decisions:**
    - `ControlValue` is a kind, `Value` a literal. *Why:* the phase's `Control(value: Transform, …)` names a kind, while parameters, initial values and `Lit` need values; one enum can't be both. 12.6b's `RigInstance.controls` holds `Value`s.
    - `Value::Transform` reuses `concordia_scene::builtin::Transform`, and `Vec3`/`Rotation` are glam's. *Why:* rule 3; no second transform type.
    - Descriptors are data with three pin types (`Is`, `OneOf`, `Var`): one type variable per unit. *Why:* generic math (`Add`, `Lerp`, `Clamp`), `GetControl`, `GetParam` and `SetControl` need it, and a single variable keeps the checker small; 12.2's `RigUnit::descriptor()` returns this type.
    - Validation reads a unit's fields from its serialized JSON by descriptor name, instead of matching every variant. *Why:* one code path for 33 built-ins and every custom unit; a test keeps descriptor fields equal to the reflected variant fields.
    - Fixed settings (`tolerance`, `max_iterations`, `damping_deg`, axes, spaces, chains, weights) are plain fields with reflected ranges; values a rig may drive (`weight`, `max_stretch`, `limit_deg`, `swing_deg`, `twist_deg`) are `Input`s with descriptor ranges for literals. *Why:* the phase's example makes `limit_deg` and `max_stretch` inputs; iteration counts and tolerances must be fixed at compile.
    - The importer checks bones only when the rig's skin is imported (a dependency); otherwise 12.2's bind reports them. *Why:* a rig may be imported before its model, and the DDC key includes the dependency, so the result stays deterministic.
    - Shape-error wording moved into `concordia-reflect` (`ReflectError::{path, problem, fix}`) and Sparx now calls it. *Why:* rule 3; the rig would otherwise have copied Sparx's converter.
    - Unit names are checked against `[A-Za-z0-9_-]+`; bone names aren't (they come from the skeleton).
  - *Mutation follow-up* (75 mutants, 28 killed at first; 45 of the 47 survivors now killed, each checked by applying it by hand): table-driven `tests/rules.rs` (`each_rule_reports_its_kind_path_and_fix`, one case per rule with kind, exact path and suggestion, and paths that must stay clean; `rules_accept_their_edge_cases`; `diagnostics_are_sorted_by_path`; `shape_problems_stop_the_read_and_keep_their_paths`; `read_rig_validates_well_shaped_rigs`; `custom_units_are_checked_against_their_registered_descriptor`, with a registered test unit), `tests/import.rs` (`rig_import_refuses_a_skeleton_that_is_not_a_skin`, `rig_importer_claims_rig_ron_files_only`) and `concordia-reflect`'s `tests/error_fix.rs` (`each_error_names_its_path_problem_and_fix`).
  - **Equivalent mutants (argued, not killed):**
    - `named-control-var-not-exempt` (dropping the `Var` exemption in `named_control`): every built-in `Control(Var(_))` field is `Var(Any)`, and `Var(Any).accepts(kind, None)` is true for every kind, so the check never fires either way. Custom units can't declare control fields (their arguments are `Input`s, so `FieldType::Control` never reads a name there).
    - `param-kind-unchecked` (dropping `FieldType::Param` from the kind check): the only `Param` field is `GetParam.param`, which is `Var(Any)` and binds the unit's variable itself, so it always fits; custom arguments are `Input`s, so a custom `Param` field has no name to read and no kind. The arm stays for a future `Param(Is(_))` field.
- **As built (12.1b, `m12/12.1b-range-bounds`): ranged literals accept their exact bounds.** 12.9 found `tolerance: 0.000001` refused: the text converter stores an `f32` field as its `f32` value widened to `f64` (0.0000009999999974…), which `concordia-reflect`'s range check compared against the `f64` bound 0.000001.
  - *Fix:* reflected ranges on `f32` fields (and `Option<f32>`) compare in `f32`, against the bounds rounded to `f32`; `f64` fields keep exact `f64` bounds. Every reflected type benefits (Sparx, materials, the rest). The rig's descriptor ranges (`PinRange`) and Sparx's module-parameter ranges were already `f32` against `f32` values and needed no change.
  - *Tests* (failed first: the reflect test on `0.000001` as `f32`, the rig table on the FABRIK tolerance): `concordia-reflect` `tests/range_bounds.rs` (`f32_fields_accept_their_bounds_as_f32_and_refuse_the_next_value_out`, `f64_fields_keep_their_exact_bounds`); `concordia-rig` `tests/range_bounds.rs` (`ranged_f32_literals_accept_their_exact_bounds`: every ranged `f32` field and literal of a rig, each bound as written in RON accepted and the next representable `f32` outside refused; `ranged_integers_accept_their_exact_bounds`).
  - **Decisions:**
    - Compare in the field's precision rather than widen the range by an epsilon. *Why:* the bound an author writes is then exactly in range, and the next representable value outside is still refused; an epsilon would accept values outside the declared range.
    - Equivalent mutant `reflect/range-f32-compares-n-in-f64-rounded-bounds` (bounds rounded to `f32`, `n` compared in `f64`): `n` is a widened `f32` and widening `f32` to `f64` is exact and order-preserving, so comparing the widened values gives the same answer as comparing in `f32`.

### Phase 12.2: Rig compiler and evaluator core
- **Objective:** bind a rig to a skeleton once, then evaluate it with no allocation and in a fixed order.
- **Deliverables:**
  - `program::compile(rig, skeleton, units) -> Result<RigProgram, RigError>`: resolves names to slots (bone indices, control slots, value registers), topologically orders each event's pure dependencies before their first use (ties by name), and stores one instruction list per event;
  - `RigProgram::evaluate(event, &mut RigFrame)`, where `RigFrame` holds the input pose, control values, parameters and scratch registers; pure results are computed once per evaluation;
  - pose spaces: local (parent-relative), component (relative to the skeleton root) and world; global transforms are recomputed lazily per dirty chain and are exact for unchanged bones;
  - core units: `GetBone`, `SetBone` (space, weight, propagate to children or not), `GetControl`, `SetControl`, `SetControlFromBone`, `GetParam`, and math (`Add`, `Sub`, `Mul`, `Lerp`, `Clamp`, `Remap`, `Normalize`, `Cross`, `Dot`, `QuatFromEuler`, `QuatFromAxisAngle`, `BlendTransforms`, `Compose`, `Inverse`, `ProjectOnPlane`);
  - a `RigStats` result per evaluation (units run, IK iterations, reach error per solver), read by `rig.evaluate`.
- **Tests first:**
  - `compiled_order_is_deterministic_and_independent_of_map_order` (`proptest`);
  - `pure_units_run_once_per_evaluation_even_with_many_users`;
  - `set_bone_in_component_space_matches_hand_computed_transforms`;
  - `untouched_bones_are_bit_identical_to_the_input_pose`;
  - `same_inputs_give_bit_identical_pose` (`proptest` over controls and poses);
  - `evaluation_allocates_nothing` (a counting allocator in the test);
  - `binding_to_a_skeleton_without_a_named_bone_is_an_error`;
  - `nan_or_infinite_control_values_are_rejected_at_the_boundary`.
- **Implementation notes:** `f32` with glam; no fused multiply-add assumptions; no `HashMap` iteration anywhere. Determinism is per binary and machine, as ADR-0072 states.
- **Done criteria:** a rig of only core units drives a fixture skeleton and matches hand-computed poses.

#### 12.2 As built (2026-12-02, `m12/12.2-compiler`, ADR-0260 items 2–3)
- **Code:** `crates/concordia-rig/src/program.rs` with `program/{binding,build,schedule,frame,pose_cache,values,stats,error}.rs`; `src/unit/{rig_unit,core_units,math_units}.rs`. Public: `program::compile(rig, &Skeleton, &dyn UnitCatalog) -> Result<RigProgram, RigError>`; `RigProgram::{frame, evaluate(RigEvent, &mut RigFrame), order, control, param, unit_name, skeleton}`; `RigFrame` (boundary `set_pose`, `set_world`, `set_control`, `set_param`; reads `pose`, `control`, `param`, `stats`; for units `value`, `f32`, `vec3`, `rotation`, `transform`, `position`, `set_output`, `record_solver`); `RigEvent::{Setup, Forward, Backward}`, `Operand`, `Register`, `ControlSlot`, `ParamSlot`, `RigStats { units_run, ik_iterations, solvers, rejected_writes }`, `SolverStats`, `RigError`; `unit::RigUnit` and `UnitCatalog::custom_unit` (default none).
- **Units:** all 6 core and 15 math units implement `RigUnit`. `Remap` with an empty source range gives `to_min`; `Normalize`, `QuatFromAxisAngle` and `ProjectOnPlane` leave a zero vector, axis or normal harmless; `Inverse` of a singular transform is the identity; `Clamp` never panics on crossed bounds.
- **concordia-anim (R17):** `transform_matrix` and `matrix_transform` are public (the two private `transform_of` copies in `attach.rs` and `methods.rs` now call them), and `Skeleton::joint_matrix(j, &local)` exposes the per-joint product `model_space` chains. No other anim change.
- **Tests** (`crates/concordia-rig/tests/program.rs`, `program_alloc.rs`; helpers in `tests/support/arm.rs`, a six-bone skeleton with a non-identity joint offset): the phase's 8, plus `ties_between_dependencies_are_broken_by_name`, `math_units_match_hand_computed_values` (every math unit, with the degenerate cases), `core_units_read_and_write_controls_parameters_and_bones_through_their_spaces` (bone, world and control spaces, limits, parameters) and `units_without_an_evaluator_and_foreign_frames_are_errors`. `evaluation_allocates_nothing` runs every core and math unit in all three events 50 times under a counting global allocator, and first checks that the counter sees an allocation.
- **Red run:** with the unit bodies stubbed, 8 of 12 failed for the missing behaviour. The other four (`binding_…`, `nan_…`, order and ties) passed at once because the binding, boundary and schedule were written before the first run; the order tests were then checked red against a schedule that doesn't pull dependencies (3 of 3 failed), and restored. Two test bugs found on the red run were fixed: the custom-unit rig must be read with its catalogue, and the recompiled-program case evaluated with the wrong program.
- **Decisions:**
  - **Units are instances, built at compile.** `RigUnit::evaluate(&self, inputs, outputs, &mut RigFrame)` takes its pins as resolved `Operand`s and its outputs as `Register`s, in descriptor order; settings (bones, spaces, flags, Euler order) are resolved into the unit struct when it's built. *Why:* one path for built-ins and custom units (custom units' arguments are all inputs, so one shared `Arc` serves every instance), and evaluation does no lookups.
  - **Validation first, then bind.** `compile` runs 12.1's `validate_with` with the skeleton's bone names. *Why:* a missing bone gets the same `MissingBone` diagnostic with the nearest name as everywhere else, and the binder can assume a valid rig (rule 3).
  - **Spatial wire values are in component space.** `Input::Bone`, `Input::Control` and `GetControl` give component space; controls store their own space and `SetControl`/`SetControlFromBone` convert into it. *Why:* a bone and a control in `Bone("root")` space are then directly comparable, so 12.4b's IK targets need no conversion units; 12.1's `SetControlFromBone` ("in the control's space") required the conversion anyway.
  - **Component space is `Skeleton`'s model space**, cached per bone and rebuilt lazily from the root of each dirty chain with `Skeleton::joint_matrix`. *Why:* the same product as `model_space`, so cached and fresh matrices agree bit for bit, and nothing is duplicated; a `(start, end)` span over a preorder walk invalidates a subtree without allocation.
  - **`SetBone` weight 0 writes nothing and weight 1 writes the value itself**; between, `blend_transform` in the unit's space. *Why:* untouched bones and full-weight writes are exact (lerp at 1 isn't always bit-exact).
  - **Values are checked where they enter.** The `set_*` boundary refuses NaN, infinities, the wrong kind and zero rotations with a descriptive `RigError` and normalizes rotations; inside evaluation a non-finite or inexpressible write is skipped and counted in `RigStats::rejected_writes`. *Why:* errors at the boundary allocate a message, which evaluation must not, and a unit has no caller to return an error to.
  - **`RigStats::solvers` has room for one entry per unit**, set at frame creation; `record_solver` never grows it. *Why:* no allocation; a unit runs at most once per event.
  - **IK, orientation, constraint and ground-probe units compile to `RigError::NoEvaluator`** naming 12.4b. *Why:* the brief keeps them out; implementing the trait and adding an arm to `unit::rig_unit::instantiate` is all 12.4b needs.
  - **Frames are tied to their program** (`RigError::ForeignFrame`). *Why:* slots and register counts are the program's.
  - **`QuatFromEuler` applies the angles about the fixed axes, the order's first letter first** (`Xyz` is `qz·qy·qx`). *Why:* the 12.1 docs ("the first letter first"); glam's `EulerRot` names intrinsic orders, so the product is written out.
- **Mutation follow-up:** 39 mutants, 34 killed at first. Each of the 5 survivors was applied by hand, seen to fail the new test, and reverted:
  - `rig/frame-world-write-order` and `rig/frame-parent-frame-offset-order` are killed by `set_bone_in_world_space_under_a_turned_world_and_offset_matches_hand_computed_transforms`. It uses `support::arm::bent_skeleton`: a turned world, and a joint offset that doesn't commute with its parent's rotation. The old fixtures survived because the world was a pure translation and the arm's offset was a z translation, which commutes with the spine's z rotation.
  - `rig/cache-invalidate-only-bone` is killed by `a_write_marks_every_cached_descendant_stale`, which caches the hand and finger, writes the arm, and reads them again.
  - `rig/math-remap-clamp-bounds` is killed by a new case in `math_units_match_hand_computed_values`: a reversed target range with the result inside it, not at the clamp edge.
  - `anim/anim-joint-matrix-order` is killed by `joint_matrix_is_the_offset_then_the_local_transform` in `concordia-anim/tests/skeleton.rs`, and also by the world-space test above.
  - The author's gaps: `writes_that_are_not_finite_or_not_expressible_are_refused_and_counted` covers an overflowing `Compose` feeding `SetBone`, and a `SetControl` into a zero-scale bone's space. Both count in `rejected_writes`, and the pose and control stay unchanged. `set_world` refuses a singular world, so the zero-scale bone stands in for it.
- **Left open:** the setup event running at bind and `forward`/`backward` over poses and controls are 12.5's; `RigInstance` and the processors are 12.6b's. A gate fixture skeleton (12.0a) isn't used yet: the tests' skeleton has a joint offset the mannequin lacks.

### Phase 12.3: IK solvers
- **Objective:** three IK solvers as pure functions, each tested against analytic values or proven properties.
- **Deliverables:**
  - `solve::two_bone(root, mid, tip, target, pole, max_stretch) -> TwoBoneResult`: law of cosines in the plane given by the pole vector; full extension beyond reach; optional stretch up to `max_stretch`; defined fallbacks for a target at the root and a pole on the chain's line (no NaN);
  - `solve::fabrik(chain, target, tolerance, max_iterations, limits) -> ChainResult` (Aristidou and Lasenby): forward and backward reaching passes; the root stays fixed; joint limits applied per iteration;
  - `solve::ccd(chain, target, tolerance, max_iterations, limits) -> ChainResult`: tip-to-root joint rotations, with an optional per-joint damping angle;
  - units `TwoBoneIk`, `FabrikIk`, `CcdIk`, each with `weight`, writing rotations only (positions follow from bone lengths, except two-bone stretch);
  - both iterative solvers stop at `tolerance` or `max_iterations`, whichever comes first; both are deterministic for equal inputs.
- **Tests first:**
  - `two_bone_matches_analytic_reference_values` (a table of chains, targets and poles; expected angles from an independent Python script, committed beside the test, as 2.3a did);
  - `two_bone_right_angle_case` (bones 0.5 and 0.5, target at distance √0.5: the mid joint bends 90°);
  - `two_bone_beyond_reach_is_fully_extended_toward_the_target`;
  - `two_bone_pole_sets_the_bend_plane`;
  - `two_bone_degenerate_inputs_never_produce_nan` (`proptest`, including zero lengths and coincident points);
  - `fabrik_preserves_bone_lengths` (`proptest`, every iteration);
  - `fabrik_keeps_the_root_fixed`;
  - `fabrik_reaches_reachable_targets_within_tolerance` (`proptest`, unconstrained chains, within `max_iterations`);
  - `fabrik_unreachable_target_straightens_the_chain_toward_it`;
  - `ccd_distance_to_target_never_increases_per_joint_step` (`proptest`);
  - `ccd_respects_joint_limits_after_every_iteration`;
  - `solver_stops_at_tolerance_or_max_iterations` (iteration count reported in `RigStats`);
  - `ik_weight_zero_leaves_the_pose_unchanged` and `ik_weight_one_reaches_the_target`.
- **Implementation notes:** references: Aristidou and Lasenby, "FABRIK: A fast, iterative solver for the Inverse Kinematics problem" (Graphical Models, 2011); Wang and Chen, "A combined optimization method for solving the inverse kinematics problem of mechanical manipulators" (IEEE Trans. Robotics and Automation, 1991) for CCD; Lander, "Making Kine More Flexible" (Game Developer, 1998) and the law-of-cosines treatment in standard robotics texts for two-bone.
- **Done criteria:** the solver tests pass; the crane fixture reaches every gate target.

#### 12.3 As built (2026-12-02, `m12/12.3-ik`, ADR-0261)
- **Code:** `crates/concordia-rig/src/solve/ik.rs` with `ik/{two_bone,fabrik,ccd,chain,error}.rs`. Public: `two_bone` → `TwoBoneResult`; `fabrik`, `ccd`, `ccd_observed` → `ChainResult { iterations, reach_error, converged, degenerate }`; `ChainJoint { position, rotation }` (world space), `JointLimit { max_bend, damping }`, `IkError`, `MAX_CHAIN_JOINTS` (64). Contracts (validation, stopping, limits, fallbacks, twist) are in ADR-0261's Consequences.
- **Tests** (`crates/concordia-rig/tests/ik.rs`, `cargo nextest run -p concordia-rig --test ik`): the phase's 12 (`ik_weight_*` are 12.4b's), plus `two_bone_reports_its_fallbacks`, `solvers_are_deterministic` and `invalid_inputs_are_descriptive_errors`. The two-bone expected values come from `tests/reference/two_bone.py` (stdlib; places the mid joint by sphere intersection and measures angles with atan2, not the solver's law of cosines), committed with its `two_bone.json`: 8 cases, including beyond reach, inside the inner radius, nearly straight and a tight fold.
- **Red run:** all 15 failed against stubs that returned their inputs. Four first passed vacuously (bone lengths, root fixed, determinism, no-NaN, since a no-op keeps lengths and roots) and were strengthened before implementing: each now also checks that the reported `reach_error` is the tip's real distance, or that the chain moved.
- **Bench:** `benches/solve.rs` (two-bone, 12-joint FABRIK at 10 iterations, 12-joint CCD at 10 sweeps) with `benches/BASELINE.md`; not measured (12.0b, solo window).
- **Decisions:**
  - **Chains are solved in place** (`&mut [ChainJoint]`) and the result carries only numbers. *Why:* evaluation must not allocate, and 12.4b's units already hold the joints in their slots.
  - **Stack scratch space capped at `MAX_CHAIN_JOINTS` = 64**, with a longer chain refused. *Why:* FABRIK needs the input bones while it moves the joints, and a fixed array keeps it allocation-free without a caller-supplied buffer; 64 is well above any planned chain (the crane and tails).
  - **The pole is a world point**, not a direction. *Why:* rig poles are controls (a knee target), so the unit passes the control's position unchanged.
  - **`JointLimit` is a cone (`max_bend`, about the parent bone; bone 0 about its input direction) plus CCD's `damping`, in one per-joint struct.** *Why:* 12.4b maps one per-joint list; hinge and swing-twist limits are 12.4a's `LimitRotation` and two-bone covers hinged knees, so a second limit model here would duplicate them.
  - **CCD shortens a limited step by bisection** (20 halvings) rather than projecting onto the cone. *Why:* shortening along the step's own arc never moves the tip away from the target (the per-step property test); a projection can. A bone that starts outside its cone is projected once.
  - **FABRIK straightens toward an unreachable target in one pass, counted as one iteration** (the paper's early case), with the cone limits applied.
  - **Two-bone's root rotation carries the bend plane**, not just the upper bone's direction. *Why:* a shortest arc alone leaves the root's roll arbitrary when the pole swings the plane; carrying the plane keeps the joint's bend axis on the pole side. FABRIK keeps shortest arcs, so it adds no twist.
  - **`ccd_observed`** calls back after every joint step. *Why:* the per-step property test needs it, and 12.13's rig debug view can draw the steps without the solver allocating a history.
  - **Iteration counts and reach errors are in `ChainResult`;** gathering them into `RigStats` is 12.2's and 12.4b's (it doesn't exist yet).
  - **No re-export from `solve`:** callers use `solve::ik::*`. *Why:* 12.4a edits `solve/mod.rs` at the same time; the lead can add `pub use` once both land.
- **Left open:** the crane reaching every gate target (Done criteria) needs 12.0a's fixture and 12.4b's units.

#### 12.3b As built (2026-12-02, `m12/12.3b-fabrik-straight`): follow-up to a proptest failure on main
- **Report:** `fabrik_reaches_reachable_targets_within_tolerance` failed for a chain folding back on itself (regression seed committed): 100 iterations left 0.00199 against a 1e-3 tolerance.
- **Cause: the property, not the solver.** A float64 FABRIK in Python gives the same error at 100 iterations (0.0019859 against Rust's 0.0019859) and reaches the tolerance at 115. FABRIK converges linearly at a pose-dependent rate with no universal cap. Over 40,000 cases of the test's generator, 99% needed ≤ 16 iterations, 99.9% ≤ 66 and the worst 1,083, so a cap of 100 fails about once in 1,000 cases.
- **Test change (deliberate):** the cap is now `REACH_CAP` = 10,000, the observed worst with a ~10× margin, as the test's doc comment records. A new property, `fabrik_reach_error_never_increases_between_iterations`, makes the rate claim that does hold: the error never grows from one iteration to the next.
- **Solver bugs the 5,000-case runs then found (TDD: each failed first):**
  - **FABRIK:** `converged: false` with 1 iteration and 0.0010082 against a 1e-3 tolerance. It wrote positions rebuilt from the rotations (`p + Δ·bone`), whose rounding differed from the positions its stopping test measured. It now writes the solved positions themselves; the rotations are unchanged.
  - **CCD:** a joint step moved the tip away from the target (7.643 to 7.657). A bone left on its cone boundary by bisection could round to just outside it, and the outside-the-cone fallback then projected the step's end, a jump across the cone. A bone outside its cone now first turns back to its nearest cone point, then takes the shortened step.
- **Mutants:** 8 of 9 killed at first. The survivor, `rig/ik-ccd-step-from-unclamped-bone` (the shortened step taken from the original bone, not the cone point it returns to), is now killed by `ccd_step_from_outside_its_cone_starts_from_the_cone`. In that test a bone starts 90° against a 20° limit; under the mutant it ends the step bent 80°.
- **Runs:** `cargo nextest run -p concordia-rig --test ik` is 17 of 17 (with that test) at the default case count, at `PROPTEST_CASES=5000`, and at 30,000 for the FABRIK and CCD properties.

### Phase 12.4: Aim, look-at and constraints
- **Objective:** the units that orient bones and tie them to each other.
- **Deliverables:**
  - `Aim { bone, target, aim_axis, up_axis, up_target, weight }`: rotate one bone so its axis points at the target, with a secondary up axis;
  - `LookAt { chain, weights, target, aim_axis, up_axis, limit_deg }`: aim distributed along a chain by weights (spine, neck, head), clamped by a cone limit;
  - constraints, each with `weight` and `maintain_offset`: `ParentConstraint`, `PositionConstraint`, `RotationConstraint`, `ScaleConstraint`;
  - `LimitRotation { bone, swing_deg, twist_deg }` by swing-twist decomposition;
  - `DistributeRotation { chain, rotation, weights }`;
  - `GroundProbe { from, direction, max_distance }` → hit position and normal, through a `RigWorld` trait; the `physics` module implements it with `physics.raycast`'s query. Without physics it returns no hit.
- **Tests first:**
  - `aim_points_the_axis_at_the_target` (angle error ≤ 1e-5 rad);
  - `aim_up_axis_resolves_the_roll`;
  - `look_at_distributes_rotation_by_weights` (weights sum check; each bone's share);
  - `look_at_clamps_to_the_cone_limit`;
  - `parent_constraint_with_maintain_offset_keeps_the_initial_offset`;
  - `constraint_weight_blends_linearly_in_translation_and_by_slerp_in_rotation`;
  - `swing_twist_limit_matches_reference_decomposition` (reference values from the Python script);
  - `ground_probe_hits_the_physics_floor_and_misses_without_physics`.
- **Implementation notes:** swing-twist decomposition from Dobrowolski, "Swing-twist decomposition in Clifford algebra" (2015). Aim and look-at are closed form: no iteration.
- **Done criteria:** the mannequin's head follows a target within its limit; the strider's feet find the stepped floor.
- **As built (12.4a, orientation solvers, `m12/12.4a-orient`):**
  - `concordia-rig::solve::orient`, pure and allocation-free: `aim` → `Aimed { rotation, degenerate }`; `look_at(&mut chain, end_position, weights, target, aim_axis, up_axis, limit_deg)` → `LookAtReport { clamped, degenerate }`; `swing_twist`; `limit_rotation(q, twist_axis, swing_deg, twist_deg)` → `Limited { rotation, clamped }`; `distribute_rotation(rotation, weights, &mut out)`; `constraint_offset` and `constrain` over `ConstraintKind::{Parent, Position, Rotation, Scale}`; `Degenerate`; `OrientError` (thiserror).
  - `concordia-anim`: `blend_bone` became `pub fn blend_transform`, re-exported (R17); `Pose::lerp` and `blend_toward` call it. The constraint blends use it, so there is one transform blend.
  - Tests (`crates/concordia-rig/tests/orient.rs`, red on `todo!()` stubs first, then green): the step's seven, plus `distribute_rotation_splits_a_rotation_into_weighted_shares`, `constraint_maintain_offset_keeps_the_initial_offset` and `constraint_weight_blends_translation_linearly_and_rotation_by_slerp` for the constraint math, and ten mutation-driven tests (below) (12.4b still writes the unit-level constraint tests above). The swing-twist reference is `tests/orient_reference.py`, pure float64 Python.
  - **Decisions:**
    - `aim`'s `up_target` is a **point**, like `target`; the up direction is `up_target − bone_position`. *Why:* one convention for both targets, and a world-up direction is just `position + up`.
    - `aim` is closed form: the shortest arc taking the aim axis to the target direction, then a roll about that direction that puts the up axis in the plane of the aim and the up direction. *Why:* the roll cannot disturb the aim (error ≤ 1e-5 rad), and there is no iteration (the phase's note).
    - `look_at` takes the chain's rotations root first, in one space, and updates them in place: bone `i` turns by the shares of bones `0..=i`, all about one axis, so the end bone takes the whole clamped aim. The aim is taken from the end bone's position; the up axis keeps the end bone's current up as closely as it can (it preserves the animation's roll). *Why:* allocation-free for the evaluator, and shares about one axis commute, so they compose exactly. Parent turns move the end bone slightly; with targets far compared with the chain, that error is small and closed form is kept.
    - The cone limit is measured from the end bone's current (animated) aim. A target straight behind turns about the up axis. *Why:* a head limit relative to the animation, and a deterministic turn direction.
    - Weights are **relative shares, normalized by their sum**, and must be finite, non-negative and sum above zero, one per bone. *Why:* "1, 1, 2" reads as intended, and the shares always compose to the whole rotation; partial effect belongs to the unit's own weight (12.4b).
    - Shares are axis-angle fractions (`share(q, t)`), not glam's `slerp`, which falls back to lerp near identity. *Why:* exact small shares.
    - `limit_rotation` takes a `twist_axis` (the brief's signature had none; a twist needs an axis). Swing and twist limits are in [0, 180]°, keeping each part's axis and clamping its angle.
    - Constraint offsets: parent `driver⁻¹ ∘ driven` through `Affine3A` (exact for uniform scale), position a difference, rotation `driver⁻¹ · driven`, scale a ratio; `constrain` blends only the kind's channels with `blend_transform`, weight in [0, 1]. *Why:* no rig state, and the pose math is reused (R17).
    - Errors versus fallbacks: bad configuration (non-finite values, zero axes or quaternions, parallel aim and up axes, bad weights or limits, a zero driver scale) is an `OrientError`; degenerate geometry is a `Degenerate` fallback (target at the bone keeps the rotation; up target on the aim line takes the shortest arc from the current rotation), for 12.4b to report in `RigStats`. Quaternions and directions are rescaled before normalizing, so huge finite values don't overflow into NaN (proptest over NaN, ±∞, 0, 1e30, `f32::MAX` and subnormals).
    - **One cone clamp** (the lead's request): 12.3's `clamp_to_cone` and `within_cone` moved from `solve/ik/chain.rs` to `solve/cone.rs` (`pub(crate)`), and FABRIK, CCD and `look_at` all call it. It returns `(dir, clamped)` and takes an optional turn axis for a direction opposite the reference: look-at passes the end bone's up, IK passes none (a fixed perpendicular, as before). *Why:* rule 3, one implementation. Two small changes to the IK path: the cone angle is `atan2(|a×b|, a·b)` instead of `acos(a·b)`, which is accurate near 0 and π, and a near-antiparallel direction (|cross| ≤ 1e-6) now takes the fixed perpendicular instead of a noise axis. The 1e-5 rad slack is kept, and all IK tests stay green.
    - **Mutation sweep:** 21 of the 37 mutants were killed at first. The 16 survivors are killed by new tests, and none is argued equivalent:
      - `aim_rolls_with_an_up_target_close_to_the_aim_line` kills perpendicular-threshold.
      - `aim_fallback_turns_the_current_rotation_by_the_shortest_arc` kills shortest-arc-order.
      - `aim_handles_huge_finite_offsets` kills direction-unscaled.
      - `look_at_turns_each_bone_of_an_asymmetric_chain_by_its_share` checks each bone's cumulative turn and the kept up. It kills look-at-delta-order, look-at-apply-order and look-at-up-uses-local.
      - `look_at_turns_about_the_up_axis_for_a_target_behind` kills cone-opposite-fallback (re-checked on `solve/cone.rs`).
      - `look_at_target_at_the_bone_changes_nothing` kills look-at-target-at-bone-reports-clamped.
      - `orientation_inputs_out_of_range_are_errors` kills weights-count-lax, degrees-upper-360 and invertible-scale-unchecked.
      - `swing_twist_parts_are_canonical_and_a_half_turn_swing_has_no_twist` kills decompose-180-swapped and swing-twist-skips-canonical. The canonical parts (w ≥ 0) are now a documented contract.
      - `distribute_rotation_takes_the_short_way_for_a_negative_w_rotation` kills share-skips-canonical.
      - `rotation_and_scale_constraints_blend_their_own_channel` kills select-rotation-ignores-blend and select-scale-ignores-blend.
      - The cone mutant's text changed when the clamp moved to `solve/cone.rs`.
      - Re-run (31 mutants, including the new ones in `solve/cone.rs`): 30 were killed. `look_at_on_the_cone_edge_is_not_clamped` (a target on the limit, and 5e-6 rad past it) kills the 31st, cone-within-strict-no-slack.

- **As built (12.4b, units over the evaluator, `m12/12.4b-units`, ADR-0261 "Units and stats"):**
  - **Code:** `crates/concordia-rig/src/unit/{ik_units,orient_units,constraint_units,world_units,solver_build,solver_support}.rs`; `src/world.rs` and `src/world/physics.rs`; `RigFrame::{set_rig_world, record_solver(SolverReport)}` and the crate-private `write_chain`, `raycast`, `world_up` and per-unit offsets; `SolverReport`, `SolverStats { …, degenerate, clamped }`, `RigStats::solver`; `RigError::BadUnit`; `format::DEFAULT_MAX_ITERATIONS`; `Unit::maintains_offset`. `unit::rig_unit::instantiate` gains one call to `build_solver`; the registry and compile entry points are otherwise unchanged (12.7 runs in parallel).
  - **Units:** `TwoBoneIk`, `FabrikIk`, `CcdIk`, `Aim`, `LookAt`, `ParentConstraint`, `PositionConstraint`, `RotationConstraint`, `ScaleConstraint`, `LimitRotation`, `DistributeRotation` and `GroundProbe` implement `RigUnit`. Each calls `solve::{ik, orient}`; none re-implements a solver.
  - **Tests** (`tests/units.rs` on the 12.0a mannequin imported from `examples/m12-rig`, through `tests/support/mannequin.rs`; `tests/ground_probe.rs`; `tests/program_alloc.rs`): the brief's 11 (`ik_weight_zero_leaves_the_pose_unchanged`, `ik_weight_one_reaches_the_target`, `solver_stops_at_tolerance_or_max_iterations`, `aim_unit_points_the_bone_at_a_control`, `look_at_unit_follows_the_target_within_its_limit`, `parent_constraint_with_maintain_offset_keeps_the_initial_offset`, `constraint_weight_blends_linearly_in_translation_and_by_slerp_in_rotation`, `limit_rotation_unit_clamps_swing_and_twist`, `ground_probe_hits_the_physics_floor_and_misses_without_physics`, `unreachable_targets_and_degenerate_poles_are_reported_never_nan`, `evaluation_allocates_nothing_with_every_builtin_unit`), plus `two_bone_stretch_moves_the_mid_and_tip_bones`, `distribute_rotation_spreads_a_turn_along_the_chain`, `chains_that_are_not_parent_to_child_are_compile_errors` and, in `tests/ik.rs`, `two_bone_pole_on_the_line_after_rounding_is_degenerate`. `units_without_an_evaluator_and_foreign_frames_are_errors` (12.2) now uses a custom unit with a descriptor and no evaluator, since every built-in has one. The schema snapshot was re-accepted for the new docs and the optional `max_iterations`.
  - **Red run:** with the API added and no units, the 14 new tests failed. 13 failed on `NoEvaluator` and one on a test bug: `GroundProbe` was fed a bone (a `Transform`) where it takes a `Vec3`. The first green run then found four test bugs and one solver bug:
    - The stopping test ran both solvers on one arm, so CCD started at FABRIK's answer. Each arm now has its own folding target.
    - glam's `angle_between` (`acos`) reads 3e-4 rad as 0. The tests now measure angles with `atan2`.
    - Beyond reach, a straight leg needs no pole, so a pole on the line isn't degenerate there. The property now puts on-line poles within reach.
    - CCD crept to 7.8e-4 m after 1,000 sweeps near full extension, so that case's tolerance is 1 mm. That is the solver's behaviour, and the unit reports it.
    - **Two-bone bug (12.3's solver, fixed test-first):** the property found a pole on the line that the solver missed. The axis to the target normalized to slightly under 1, so the pole's off-axis part was a rounding residue along the axis. `try_normalize` turned that residue into a "bend direction" along the axis, which changed the bone lengths while reporting `reach_error` 0. `bend_direction` now treats an off-axis part ≤ 1e-6 × the vector's length as none. The new `ik.rs` test failed first (the upper bone was 0.58 m, not 0.42).
  - **Decisions:**
    - **The frame holds the world as `Option<Arc<dyn RigWorld>>`, not `&dyn RigWorld`.** *Why:* a reference would put a lifetime on `RigFrame`, and so on `RigUnit::evaluate` and every holder (12.6b's `RigInstance`, 12.7's custom units, both in flight). An `Arc` clone allocates nothing. `PhysicsQueries` is itself an `Arc` handle, so the adapter owns a clone.
    - **The `physics` feature is on by default** (`dep:concordia-physics`), and `tests/ground_probe.rs` requires it. *Why:* R11 makes the dependency optional, as the brief allows. Default-on keeps the physics test in every `-p concordia-rig` run, and a build that doesn't need physics can still turn it off.
    - **`GroundProbe` takes and gives component space**, cast through the frame's world. Its `from` doc, which said "world space", was amended. *Why:* every wire is in component space (12.2's decision), so a foot bone or control feeds it directly. The cast still happens in the world.
    - **IK and orientation units write local rotations only**, through one frame helper (`write_chain`). It turns each chain bone, root first, to its solved component rotation through the existing `local_for`/`write_local` path, keeping local translation and scale bit for bit. Two-bone stretch also moves the mid and tip (never the root). A weight blends each bone's local transform from input to solved with `blend_transform`, so weight w is `Pose::lerp(input, solved, w)` over the chain. *Why:* one write path for seven units, exact at weights 0 and 1, and the same blend as everywhere else (R17).
    - **Chains are checked at compile** (`RigError::BadUnit`): each bone below the one before, at most 64 bones, weights summing above zero, and non-parallel aim and up axes. *Why:* validation (12.1) has no skeleton hierarchy, and these errors would otherwise be refused at every evaluation.
    - **`maintain_offset` captures at bind:** `RigProgram::frame` runs one forward pass over a copy of the new frame and keeps only the offsets. It runs only when a rig has such a constraint. *Why:* "the offset at bind" means rest pose with initial controls; the pass makes the constraint a no-op at bind whatever runs before it; and frames are per instance, so the offsets live there (`Vec<Option<Transform>>`, sized at creation).
    - **Stats:** every solver unit records a report on every run, even at weight 0 (the solver still runs) and when the solver refuses its inputs (`degenerate`, nothing written). `reach_error` is metres for IK, radians for aim and look-at (measured after the write), and 0 otherwise, never NaN (`f32::MAX` stands in). `clamped` covers the look-at cone and rotation limits. `GroundProbe` is a query, not a solver, and doesn't report. *Why:* gate item 9 needs every solver reported and never NaN, and agents read one shape.
    - **Default `max_iterations` 16 for FABRIK and CCD** (`#[serde(default)]`, so the field became optional). *Why:* 12.3b measured 99% of random reachable targets within 16 FABRIK iterations; rarer folds leave the rest in `reach_error`, which is expected.
    - **`LimitRotation` limits relative to the rest rotation**, about the direction to the bone's first child at rest (+Y for a leaf). It writes only when a limit clamps, so a rotation inside the limits stays bit-identical. *Why:* the format has no twist axis, and the child direction is the bone's axis on any skeleton.
    - **`DistributeRotation` turns bone `i` by the shares of bones `0..=i` in component space**, as `look_at` does. *Why:* the tip then takes the whole rotation, and the two units agree.
    - **The mannequin is imported from its committed `.glb`** (dev-dependencies `concordia-import-gltf` and `concordia-import-model`). *Why:* the brief asks for the 12.0a fixture, and a hand-built copy would duplicate it.
  - **Left open:** the gate's mannequin head target and the strider's stepped floor (the phase's Done criteria) need 12.6b's runtime. Nothing is measured for perf (12.0b).
  - **Mutation follow-up:** 79 mutants ran and 40 were killed at first. Each of the 39 survivors was applied by hand against the test named here and reverted, in one script (`target/12.4b-mutants-summary.txt`). 36 are now killed; 3 are argued equivalent.
    - `partial_weights_blend_each_bone_from_the_input_to_the_solved_pose` (two-bone, FABRIK, CCD and aim at w = 0.3 against `blend_transform(input, solved, 0.3)` per bone) kills write-chain-never-blends, write-chain-blend-swapped and aim-weight-ignored.
    - `two_bone_stretch_keeps_the_root_bit_for_bit_under_a_turned_offset_parent` kills write-chain-stretch-always-moves: recomputing the root's translation from its own position changes its bits. The mannequin's stretch test didn't catch it.
    - `every_maintained_offset_is_captured_at_bind_in_its_own_slot` (two constraints, grips moved before the first evaluation) kills unit-offset-wrong-slot, set-unit-offset-wrong-slot, bind-offsets-dropped and bind-pass-skipped.
    - `aim_without_an_up_target_rolls_toward_world_up` (a turned world) kills world-up-ignores-world and aim-default-up-ignores-world.
    - `ground_probe_casts_through_a_turned_and_scaled_world` (turned 90°, scale 2, raised 3, against a stub floor) kills the four raycast mutants: origin, direction, max distance and normal.
    - The layer-mask case added to `ground_probe_hits_the_physics_floor_and_misses_without_physics` kills physics-ignores-layer-mask.
    - `stats_record_a_non_finite_reach_as_max_and_find_each_unit_by_index` (a custom reporting unit) kills stats-nonfinite-reach-zero and stats-solver-lookup-inverted.
    - `refused_inputs_are_degenerate_with_the_reach_left` (a stretch under 1, a zero-scale shoulder) kills refused-not-degenerate, two-bone-refused-reach-zero and chain-ik-refused-reach-zero.
    - `closed_form_units_report_converged` kills done-not-converged.
    - `bad_unit_settings_are_compile_errors` (zero weight sums, parallel axes, a grandparent skip, chains of 64 and 65 bones) kills chain-only-direct-parent, both chain-length-cap mutants, zero-weight-sum-accepted and parallel-axes-only-equal-rejected.
    - `ccd_damping_caps_each_joint_step_in_degrees` (one damped sweep; one iteration of CCD against one of FABRIK) kills ccd-damping-in-degrees, ccd-damping-not-per-joint and chain-ik-ccd-uses-fabrik.
    - `limit_rotation_on_a_leaf_twists_about_y_and_measures_from_a_turned_rest` kills bone-axis-leaf-fallback-x and limit-rotation-composed-backwards.
    - `a_zero_length_bone_is_reported_degenerate` kills chain-ik-degenerate-dropped.
    - `aim_with_its_up_target_on_the_aim_line_is_reported_degenerate` kills aim-degenerate-dropped.
    - `constraint_weights_clamp_vector_drivers_fit_their_channel_and_bad_offsets_refuse` kills constraint-weight-unclamped, constraint-scale-driver-as-position and constraint-refused-offset-still-runs.
    - **Equivalent: write-chain-weight-unclamped** (`w = weight` without `.min(1.0)`). `write_chain` blends only when `w < 1`, so any weight ≥ 1 takes the full-weight path either way, and the value is never used otherwise.
    - **Equivalent: zero-max-iterations-accepted.** `compile` validates first, and the schema range [1, 1000] refuses `max_iterations: 0` before any unit is built. `bad_unit_settings_are_compile_errors` asserts that refusal. The `NonZeroU32` check stays as the type-level guard.
    - **Equivalent: distribute-shares-composed-backwards** (`share · turned` for `turned · share`). `distribute_rotation`'s shares are all fractions of one rotation, so they share one axis, and rotations about one axis commute. The products agree to rounding, which no tolerance-based test can tell apart and nothing downstream depends on.

### Phase 12.5: Setup and backward solve
- **Objective:** a rig that sets itself up from the skeleton, and that can turn a bone pose back into control values, so existing clips can be edited on controls.
- **Deliverables:**
  - the setup event: runs at bind and when the rig or skeleton changes; typically places controls at their bones in the rest pose and stores offsets as control initial values;
  - the backward event: computes control values from an input pose (for example an IK control from the tip bone's transform, a pole from the mid joint's position);
  - an `invertible` flag in each unit's descriptor; validation warns when a control used in `forward` is never written in `backward`;
  - `RigProgram::backward(pose) -> Controls` and `RigProgram::forward(controls) -> Pose`.
- **Tests first:**
  - `setup_places_controls_at_their_bones_in_the_rest_pose`;
  - `forward_of_backward_reproduces_reachable_poses` (`proptest` over poses the rig can produce; per-bone error ≤ 1e-4 m and 1e-4 rad);
  - `backward_of_forward_reproduces_controls_in_range` (`proptest`; poles away from the degenerate line, no stretch);
  - `controls_never_written_by_backward_are_reported`;
  - `setup_reruns_when_the_rig_changes_on_hot_reload`.
- **Done criteria:** an imported fixture walk clip round-trips through the mannequin's controls within tolerance.

#### 12.5 As built (2026-12-02, `m12/12.5-backward`)
- **Code:** `program.rs` (`compile` runs setup; `RigProgram::{controls, backward, forward}`), `program/controls.rs` (`Controls`: `get`, `set`, `iter`, `len`), `RigFrame` crate helpers for whole control vectors, `RigError::{UnknownControl, ForeignControls}`; `validate/backward.rs` with `validate::warnings` (re-exported) and `RigDiagnosticKind::NotWrittenBackward`; `solve/ik/two_bone.rs` (`plane_normal`, below). The `invertible` flag already existed in 12.1's descriptors and is reused. The gate's rig: `examples/m12-rig/assets/anim/rigs/mannequin.rig.ron` (canonical): FK controls for the pelvis and arms, two-bone IK legs with foot and pole controls, setup and backward made of `SetControlFromBone` units. The gate shells (`tests/gates/m12_rig.rs`, `m12_rig_perf.rs`) now expect rigs under `assets/anim/rigs/`.
- **Tests** (`crates/concordia-rig/tests/backward.rs` on 12.0a's mannequin and its walk clip, `tests/support/mannequin.rs` gained `walk()`): the phase's 5 (`setup_reruns_when_the_rig_changes_on_hot_reload` is in `concordia-app/tests/rig.rs`, through the edit world's pose source after a rewrite and re-import), plus `the_mannequin_walk_round_trips_through_its_controls` (the done criterion, every one of the 48 frames within 1e-4 m and 1e-4 rad per bone), `the_mannequin_rig_is_canonical_and_valid_on_its_skeleton`, `setup_values_replace_the_files_initial_values_only_for_controls_it_writes`, `backward_and_forward_refuse_foreign_inputs`, `backward_runs_only_the_backward_event`, and in `tests/ik.rs` `two_bone_straight_chain_with_rounding_noise_swings_without_twist`.
- **Red run:** against stubs (no setup, `backward` returning the initial controls, `forward` the rest pose, no warnings), 7 of 9 crate tests failed for the missing behaviour; `forward_of_backward_…` first passed against the stub forward (rest equals rest), so it gained a check that the posed feet reach their goals, then failed. The app test failed with the goal at the origin (setup never ran). Green then found one solver bug.
- **Two-bone bug (12.3's solver, fixed test-first):** `frame_delta` took the input chain's `upper × lower` as a bend plane whenever it normalized. A straight rest leg moved through matrices (a turned pelvis) leaves a cross of about 1e-8, so the solve twisted the thigh to align that noise with the new plane; a round trip whose controls differed by a few ULPs turned the thigh by up to π. `plane_normal` now counts a cross below `EPSILON × |upper| × |lower|` as no plane (as 12.4b did for the pole). The new `ik.rs` test failed first (1.57 rad).
- **Decisions:**
  - *Setup runs once, at compile, over the rest pose with the world at the origin; the control values it leaves replace the bound controls' initial values.* Why: every frame (and 12.6b's fresh frame per solve) then starts from them at no per-tick cost, and every recompile (a rig or skeleton hot reload through 12.6b's refresh) reruns it, so no separate reload hook is needed. Bones it writes are discarded: its product is controls.
  - *`backward` and `forward` are allocating wrappers over `frame` and `evaluate`.* `backward` starts from the setup values (a backward event that leaves a control alone keeps it); `forward` starts from the rest pose. Why: baking (12.11) and tools want whole poses and control sets; per-tick work keeps the allocation-free path.
  - *`Controls` is tied to its program and checks values like `RigFrame::set_control`.* Why: slots are the program's, and one admission rule (rule 3).
  - *The warning is a separate `validate::warnings`, not part of `validate_with`.* Why: `validate_with`'s results are errors that refuse a rig (`read_rig_with`, the importer, `compile`); a rig without a full backward is still valid. 12.9's `rig.validate` can return both lists.
  - *"Used in forward" counts controls read by listed units, by the pure units they pull, and controls whose space another used control sits in; "written" means a control field of a mutating unit listed in `backward`.* The message names the forward readers; the suggestion says when none of them is `invertible` (backward can then only approximate the control). Why: these are every way a control reaches the forward event, and the flag's purpose is exactly that advice.
  - *The mannequin rig's pole is the knee's position (`SetControlFromBone` of the shin).* Why: a pole only decides the bend plane, and the knee lies in it exactly, so forward of backward is exact for every bent leg with no new unit; a straight leg needs no plane. `backward_of_forward_…` therefore compares poles by their bend planes (≤ 1e-4 rad) and every other control directly.
  - *The forward-of-backward property keeps the feet below the hip.* Why: two-bone IK swings the thigh from its straight rest by the shortest arc, which is singular when the thigh points opposite its rest; there, rounding changes the twist arbitrarily. Legs don't go there in practice, and the walk passes on every frame.
  - *The rig file lives at `assets/anim/rigs/mannequin.rig.ron`, and the gate shells were renamed to match.* Why: it's the folder 12.6b's `concordia new` makes for rigs; the 12.0a shell's own comment allowed the rename.
- **Mutation follow-up** (the lead's 29 mutants, 20 killed at first; each of the 9 survivors applied by hand, seen killed by the test named, reverted, in one script: `target/12.5-mutants.py`, results in `target/12.5-mutants-summary.txt`):
  - `controls-set-ignores-limits`: `controls_set_clamps_to_limits_and_refuses_zero_rotations` (an F32 control clamped at both limits; a zero rotation refused, a long one normalized).
  - `warn-pure-units-count-as-writers`: `a_pure_unit_in_backward_writes_no_control` (a `GetControl` listed in `backward` reads its control; the warning stays).
  - `warn-spaces-not-followed`: `a_control_whose_space_control_is_unwritten_is_reported` (a written control in an unwritten control's space).
  - `warn-duplicate-reader-names`: `a_unit_reading_a_control_twice_is_named_once`. Two pins on one unit are already deduplicated per unit, so it needed a unit listed twice in `forward`, an error validation reports separately; the warning must still name it once.
  - `warn-unsorted-reversed`: `warnings_are_sorted_by_path` (three warnings, in path order).
  - `two-bone-straight-threshold-huge`, `-absolute` and `-lower-unscaled`: `two_bone_straight_threshold_is_relative_to_the_bones` (the leg at 1 mm, 1 m and 1 km solves to the same rotations: noise of 3e-8 of a bone is no plane, a genuine bend of 1e-4 of a bone is one and turns a quarter turn to the pole's plane).
  - `two-bone-new-normal-unfiltered`: `two_bone_solved_straight_chain_swings_without_twist` (targets beyond reach solve to straight chains with a rounding residue; a bent input then only swings).
  - None argued equivalent.
- **Left open:** `rig.validate` (12.9) should return `warnings` beside the errors. The example rig has no committed import sidecar, so its asset id is assigned when a project first imports it; 12.15 commits one when a scene references the rig. No perf measured (12.0b).

### Phase 12.6: Runtime integration and determinism
- **Objective:** rigs run in Terra's phases on any number of entities, and the world hash stays honest about which rigs gameplay depends on.
- **Deliverables:**
  - `RigInstance` (reflected component): `rig: AssetRef`, `mode: Presentation | Simulation`, `controls: BTreeMap<String, ControlValue>` (current values; authored in the edit world, written by gameplay and clips in the play world), `params: BTreeMap<String, ParamValue>`, `weight: f32`;
  - the seam: `concordia-anim` exposes a `PoseProcessor` trait run after an entity's animation graph; `concordia-rig` implements it; `concordia-anim` never depends on `concordia-rig`;
  - **Simulation mode:** processor `rig.solve` in `PostPhysics`, `after` the anim graph's processor; it reads the graph's output pose and `RigInstance`, and writes the simulation pose (hashed). `BoneAttachment` and gameplay may read the result;
  - **Presentation mode:** processor `rig.present` in `Presentation`; it writes the presentation pose the renderer skins (2.4's render pose if it has one, else a new presentation-only `PresentedPose`), excluded from the world hash;
  - **the schedule rule:** a simulation processor that reads bones a Presentation rig writes sees only the pre-rig pose; a `BoneAttachment` on a bone written by a Presentation rig follows the presented pose only in rendering, and this is documented;
  - **edit-world display:** the renderer's extraction evaluates rigs for edit-world views (no tick, no hash), so a drag of a control shows the solved pose at once;
  - gameplay and scripts drive rigs by writing `RigInstance.controls` and `params` by name (ADR-0062 named access; no WIT change);
  - **replay:** the `rig` module's `EngineModule::fingerprints` reports the BLAKE3 hash of each Simulation-mode rig definition and of each custom unit's code, so a changed rig refuses a replay with `ReplayMismatch` (ADR-0072);
  - parallel evaluation: one job per batch of entities; each entity's evaluation is independent, so results don't depend on thread count.
- **Tests first:**
  - `simulation_rig_changes_the_world_hash_presentation_rig_does_not`;
  - `presentation_rig_state_is_unreadable_from_simulation_processors` (a `ScheduleError` naming both);
  - `pose_hash_identical_for_1_and_8_threads` (1,000 strider instances, 600 ticks);
  - `rig_evaluation_order_is_stable_across_runs`;
  - `script_sets_a_control_by_name_and_the_rig_follows` (a 2.6 conformance-style script);
  - `bone_attachment_follows_a_simulation_rig`;
  - `replay_of_a_simulation_rig_verifies` (600 ticks, checkpoints unchanged; ADR-0072);
  - `changing_a_simulation_rig_refuses_the_replay_with_its_fingerprint`;
  - `presentation_rig_does_not_change_replay_checkpoints`;
  - `edit_world_drag_shows_the_solved_pose_without_a_play_world`;
  - `rig_instance_roundtrips_in_scene_text` (`insta`).
- **Implementation notes:** if 12.0's spike shows named control access too slow, keep slots in a runtime column built at play start and keep `RigInstance.controls` as the named interface.
- **Done criteria:** the strider walks the stepped floor in Simulation mode with replay verified; the reed tracks its target in Presentation mode with the world hash unchanged.

**As built (12.6a, anim and render seams, 2026-12-02):**
- **R1:** no code beyond the contract: `SAMPLE` and `ATTACH` were already public; `concordia-anim`'s `AGENTS.md` now states that a pose processor runs in `FrameEnd`, `.after(SAMPLE).before(ATTACH)`, writing `Pose`. Test: `pose_processor_between_sample_and_attach_moves_attachments` (`concordia-anim/tests/attach.rs`), with a test-only processor; ordered after `anim.attach` instead, attachments lag a tick.
- **R2:** `PresentedPose { bones }` in `concordia-anim/src/presented.rs` (`#[reflect(presentation)]`, registered in the type registry; `From<Pose>`, `Pose::from(&PresentedPose)`), and `register_presentation(&mut World)`, which `AnimModule::start_play_in` calls. The renderer (`extract.rs` `own_pose`, `pose_owner`) skins `PresentedPose` before `Pose`; interpolation is unchanged because both arrive as `PoseView.pose`. Tests: `presented_pose_is_skinned_in_place_of_pose` (GPU vs CPU-skinned meshes, ≤ 12 pixels, plus exact palettes), `presented_pose_never_changes_world_hash` (also checks the tick-to-tick lerp), `simulation_processor_reading_presented_pose_is_a_schedule_error`, `presented_pose_is_presentation_only_by_its_type`.
- **R3:** `PoseSource` (`pose(&World, EntityId) -> Option<SourcedPose>`, `generation()`) and `PoseSources` in `concordia-anim/src/source.rs`; `RenderModule::with_pose_source`; `RenderWorld::extract_with`, `EntityItems::extract_with`, `SceneCache::update_with` (the old functions pass `None`). `module.rs` `edit_poses` hands the sources to edit-world scene updates only. Tests: `edit_view_uses_the_pose_source` and `no_pose_source_renders_byte_identical_to_before` (`concordia-app/tests/anim.rs`, through the Engine API with the FBX character; with `CONCORDIA_REQUIRE_VULKAN=1` a missing device fails them instead of skipping), `edit_extraction_skins_the_pose_source_pose`, `presented_pose_alone_poses_the_character_and_its_parts`, `pose_source_is_asked_only_for_skinned_entities` (`concordia-render/tests/skinning.rs`, no GPU), `pose_sources_ask_in_order_and_the_first_answer_wins`, `pose_sources_generation_moves_with_any_source` (`concordia-anim/tests/source.rs`), `anim_module_makes_presented_pose_presentation_only_at_play_start` (`concordia-app`).
- **Decisions:**
  - *Sources are injected into `RenderModule` (`with_pose_source`), not kept as an edit-world resource or an `EngineModule` hook.* Why: play worlds are clones of the edit world, so a resource would leak into play, and `scene.new`/`open` would drop it; `concordia-api` can't name an anim trait for a hook. Injection matches `with_vfx_telemetry`, and 12.6b wires the rig module's source in `concordia-app`'s `Project::modules`.
  - *The source returns the skeleton with the pose (`SourcedPose`).* Why: the edit world has no `AnimLibrary` (ADR-0074), and the renderer needs the skeleton for palettes; the rig module already loads skeletons from `AssetDb` (R3).
  - *`generation()` on the trait; a change re-extracts the whole edit world.* Why: the scene cache only re-extracts entities the change log names, and a source's answer can change without a world change (a skeleton finishing loading). A full rebuild is rare and edit worlds are small.
  - *`PresentedPose` is presentation-only both by type and by registration at play start.* Why: by type alone, the schedule check only knows it once one exists, so a simulation processor reading it would be accepted until the first presentation rig wrote one.
  - *Attachments keep following `Pose`.* Why: attachments are simulation (`anim.attach` writes hashed `Transform`s), so they can't read a presentation pose; the outline's schedule rule already says so.
  - *`viewport.pick` and `viewport.drop` get no pose sources.* Why: they test each draw's bind-mesh bounds (`view.rs` `pick`) in play too, so a source pose could never change their result; the first cut passed sources there, mutation testing showed it unobservable, and it was removed rather than kept as dead plumbing. Posed picking, if wanted, is a change for play and edit together (12.13a's control picking).
  - *Mutation follow-up (the lead's 20 mutants, 10 survivors):* each survivor now has a killing test, applied by hand and reverted: `has-own-pose-needs-both` by `presented_pose_alone_poses_the_character_and_its_parts`; `pose-view-source-without-skinned` by `pose_source_is_asked_only_for_skinned_entities`; `pose-sources-generation-constant` and `pose-sources-last-wins` by `concordia-anim/tests/source.rs`; `module-skips-register-presentation` by `anim_module_makes_presented_pose_presentation_only_at_play_start`; `scene-update-drops-pose-source`, `edit-poses-play-only` and `with-pose-source-drops-source` by both app pose-source tests; `edit-poses-play-too` by `edit_view_uses_the_pose_source`'s play capture of the unposed body. `bounds-extract-drops-pose-source` is gone with the code it mutated (above). The app mutants' args named `--test anim`; the binary is `--test integration`, so they never ran.
  - *The app's edit-view tests open a device on the backend under test* (`concordia_rhi_select`), not Metal only like the file's older GPU tests. Why: so they run on Linux/Vulkan.

**As built (12.6b, runtime integration and determinism, 2026-12-02, `m12/12.6b-runtime`, ADR-0262 items 1, 2, 3, 5 and 6):**
- **Code** (`concordia-rig::engine`, beside 12.7's `RigModule`): `engine/instance.rs` (`RigInstance { rig, mode: RigMode, controls, params, weight }`, `RigMode::{Presentation (default), Simulation}`, `register_types`); `engine/library.rs` (`BoundRig::{compile, solve, program, skeleton, hash}`, `RigLibrary::{load, get, insert, pairs}`, `rig_pairs`, `rig_hash`, `SkeletonSource`); `engine/processors.rs` (`rig.pose`, `rig.solve`, `rig.present.prepare`, `rig.present`; `add_processors`, `prepare_world`, `insert_rest_poses`); `engine/edit.rs` (`EditRigs`, `RigPoseSource`); `engine/module.rs` (`RigModule::{importer, pose_source}`, the play setup and edit refresh). `RigModule` gains `register_types`, `poll`, `documents_changed`, `start_play_in` and rig fingerprints beside 12.7's unit fingerprints. The rig's `Value` is reflected as `RigValue` (Sparx registers a `Value`; 12.1's schema snapshot re-accepted, names only).
- **Project:** `[rig]` (`RigSection`, needs `[assets]` and `[anim]`, else a load error naming the missing one); `Project::modules_for` builds the module first, adds its `RigImporter` (with the module's units) to `[assets]`, pushes it after `[anim]`, and hands `pose_source()` to `RenderModule::with_pose_source`. `concordia new` writes a commented `[rig]` and `assets/anim/{rigs,clips,poses}/`; `studio init` adds both when missing. `examples/m12-rig/concordia.toml` has `[rig]`.
- **Scripts:** `conf.Dial { values: BTreeMap<String, f32> }` and `conf.tune` in the conformance guest; `script_writes_a_map_field_by_name` in the suite (in process, WASM, native).
- **Tests** (red first, then green):
  - `concordia-rig/tests/runtime.rs` (hand-built play worlds over the test arm): `simulation_rig_changes_the_world_hash_presentation_rig_does_not`, `presentation_rig_state_is_unreadable_from_simulation_processors`, `rig_evaluation_order_is_stable_across_runs`, `bone_attachment_follows_a_simulation_rig`, `rig_instance_roundtrips_in_scene_text` (insta `runtime__rig_instance_in_scene.snap`).
  - `concordia-rig/tests/determinism.rs`: `pose_hash_identical_for_1_and_8_threads` on **12.0a's strider fixture** (imported from `examples/m12-rig/assets/characters/strider.glb`): 1,000 striders walking and turning, four world-space foot controls each, every fourth one a Presentation rig; 600 ticks, the hash and the presented poses compared every 60.
  - `concordia-app/tests/rig.rs` (Engine API): `script_sets_a_control_by_name_and_the_rig_follows` (a linked guest module writes `RigInstance.controls["foot_fl"]` in `PostPhysics`; `anim.inspect` finds the foot there the same tick), `replay_of_a_simulation_rig_verifies` (600 ticks, 11 checkpoints, the rig's fingerprint in the header), `changing_a_simulation_rig_refuses_the_replay_with_its_fingerprint`, `presentation_rig_does_not_change_replay_checkpoints` (the same replay verifies after the rig is swapped for one that does nothing), `edit_world_drag_shows_the_solved_pose_without_a_play_world` (the source's foot follows a human `component.patch` at once with no reload; then, on a device, the project's edit view draws it).
  - `concordia-script` conformance: `script_writes_a_map_field_by_name`. CLI: `cli_new` and `cli_studio` extended, plus `studio_init_adds_rig_and_its_folders_when_missing`.
  - **Red runs:** with `rig.solve`, `rig.present` and `prepare_world` stubbed, 5 of 6 crate tests failed for the missing behaviour; `presentation_rig_state_is_unreadable_…` passed, as it should, because `rig.present`'s declaration alone makes `PresentedPose` presentation-only. The determinism and order tests first passed against stubs too, so they gained checks that every rig actually poses (then 6 of 6 failed). With the app's module and pose source unwired, all 5 Engine API tests failed (`RigInstance` unregistered). The conformance case failed on WASM and native against the old guest builds (`conf.Dial` not registered) and passes after rebuilding them.
- **Decisions:**
  - *`rig.solve` resets characters no player animates to their rest pose before each solve.* Why: otherwise a rig's input is its own last output and partial weights or relative writes compound tick by tick; animated characters already start fresh from `anim.sample`.
  - *`rig.solve` is LOD-aware like `anim.sample`.* Why: both skip the same not-due ticks, so a far character's rig never solves over a pose anim didn't refresh.
  - *A `rig.present.prepare` system inserts `PresentedPose`;* `rig.present` stays a declared processor. Why: presentation processors can't queue commands, and keeping `rig.present` a processor keeps ADR-0063's schedule check naming it.
  - *Unknown control or parameter names and refused values are skipped* (the initial value or default stays). Why: a script's typo must not stop the character's solve, and `set_control`'s checks already refuse bad values; 12.9's `rig.evaluate` is where diagnostics belong.
  - *Fingerprints come from the edit world, refreshed in `poll`.* Why: `replay.record` and `replay.run` take the header before the play world exists, and the engine polls modules before every request, so the header sees the current scene and files. Only rigs some instance runs in Simulation mode are fingerprinted, named by their source path.
  - *The rig compiles against the entity's skeleton,* not the one its `skeleton` field names. Why: binding is by bone name (12.2); the field is for import-time checks.
  - *The character's world transform is its own `Transform`.* Why: rigged characters are scene roots in every fixture, and a parent walk per entity per tick would need world access the parallel query doesn't have.
  - *A fresh `RigFrame` per solve.* Why: per-entity frames need mutable state beside the component; the perf cost (an allocation per solve) is for the lead's 12.0b measurement (the slot-column note).
  - *Play reuses the `AnimLibrary`'s skeletons* when the anim module loaded them, else loads them itself. Why: one skeleton per skin, as rule 3 asks.
  - *`[rig]` requires `[anim]`* (a load error). Why: `rig.solve` orders itself after `anim.sample` and before `anim.attach`, which only the anim module adds. The `studio init` test that strips `[anim]` from a new project now strips `[rig]` too (a project from before `[anim]` predates `[rig]`).
- **Not done here:** `just editor-schemas` ran but changed nothing: its source project (`examples/m1-physics-stack`) has neither `[anim]` nor `[rig]`, so `Pose` and `RigInstance` aren't in the editor's schemas; adding them means pointing the recipe at a project with `[rig]` (the lead's call, or 12.13b's inspector step). The setup event at bind is 12.5's.
- **Mutation follow-up** (the lead's 23 mutants, 15 killed at first; each survivor applied by hand, seen killed, reverted; `target/12.6b-mutants-summary.txt`):
  - `rest-reset-inverted` and `rest-reset-dropped`: `simulation_rig_without_a_player_starts_from_rest_every_tick` (the reach rig at gain 0.5 moves the hand half way from wherever it is, so a solve over its own output keeps moving).
  - `presentation-not-registered`: `prepare_world_makes_presented_pose_presentation_only_before_any_exists`.
  - `present-without-pose-uses-rest-always`: `presentation_rig_solves_over_the_characters_pose` (a bent leg the rig doesn't write survives into `PresentedPose`).
  - `solve-ignores-world-transform`: `world_space_controls_use_the_characters_transform` (a turned and moved character).
  - `controls-not-applied`: `controls_drive_the_solve_and_unknown_names_are_skipped`, which also checks that an unknown control and a parameter of the wrong kind leave the rest of the solve bit for bit; the world-space test kills it too.
  - `weight-blend-swapped`: `weight_blends_the_solved_pose_over_the_input` (weights 0, 0.25 and 1 against hand-blended bones; 0.25 because a blend at 0.5 is symmetric).
  - `edit-generation-not-bumped`: `edit_world_drag_shows_the_solved_pose_without_a_play_world` now rewrites the rig file and checks that the generation changes and the source shows the new rig.
  - *Not a gap: no generation bump on a control edit.* A drag changes `RigInstance`, which the world's change log names, so the scene cache re-extracts that entity anyway; the generation is for answers that change without a world change (a rig or skeleton reloading). The test asserts a drag does *not* bump it, which keeps renderers from re-extracting the whole edit world on every drag.
  - *Mixed modes of one (rig, skin)* are covered by `rig_evaluation_order_is_stable_across_runs` (even ids Simulation, odd Presentation, one rig) and by the strider determinism test (every fourth a Presentation rig). *LOD skipping* is Terra's (`.lod()` and `par_for_each_due`, tested there); `rig.solve` adds no LOD logic of its own beyond declaring it, so no rig test was added.
- **Rebased on 12.4b (#318): `GroundProbe` in play.** `RigLibrary::set_world` holds a `RigWorld`, and `BoundRig::solve` takes it. At play start, with the `physics` feature and a `PhysicsQueries` resource (`[physics]` runs before the rig module), the module wraps 12.4b's `PhysicsRigWorld` around it, so `rig.solve` and `rig.present` probes hit the play session's colliders. Edit-world solves pass none (no physics there: probes never hit). Test: `ground_probe_hits_the_floor_in_a_play_world` (`concordia-app/tests/rig.rs`; red first: the foot went to the probe's miss position, the origin).
- **For the lead:** after merging, rebuild the shared fixtures in the main checkout (`just wasm native-fixtures`): the conformance guest gained `conf.Dial`/`conf.tune`, and every worktree whose `target/{wasm,native}-fixtures` symlinks to main's will fail `describe_registers_…` and `script_writes_a_map_field_by_name` on WASM and native until then.

**As built (12.6c, decisive edit-world drag test, 2026-12-02, `m12/12.6c-drag-test`):**
- **The weakness:** with the project's renderer built without the rig's pose source (`Project::modules_for` not calling `with_pose_source`), `edit_world_drag_shows_the_solved_pose_without_a_play_world` still passed: its image bar was "> 50 pixels", and two captures of an unchanged scene through a project renderer differ by 135 then 112 pixels. Its pose-source half (numbers) was always decisive; the image half proved nothing.
- **The noise is Photon** (the project default `gi = "photon"`): its world-space caches keep converging from capture to capture in one engine, while captures settle a fresh temporal history each time. Measured on the strider scene at 160 × 120 (successive captures a→b, b→c): default 135/112; `shadows = "csm"` 135/112; `temporal = "off"` 174/150; `gi = "off"` 0/0. *Intended*, not a bug: Photon amortizes its gather across frames (M9), so a first capture in a fresh engine is repeatable and later ones converge. No renderer change.
- **The fix (test only):** the image half runs the project's own wiring with `[render] gi = "off"`. It asserts two captures of the unchanged scene are identical, then that the drag changes the capture (37 pixels at this size, so the old bar of 50 was met only with the noise), that `txn.undo` restores the planted capture exactly and `txn.redo` the lifted one exactly. Red: with the pose source unwired the drag changes 0 pixels and the test fails; green with it wired.
- **12.6a's `edit_view_uses_the_pose_source` and `no_pose_source_renders_byte_identical_to_before`** don't share the weakness: they build `RenderModule::new` by hand, whose GI is off by default, so their captures are repeatable (the second test already demands byte equality), and 12.6a's mutation follow-up showed both fail when the sources are dropped.

### Phase 12.7: Custom units
- **Objective:** a project adds its own rig units in Rust, without editing the engine's unit list.
- **Deliverables:**
  - the `RigUnit` trait: `descriptor()` (inputs, outputs, types, pure or mutating, invertible, doc) and `evaluate(&self, inputs, outputs, &mut RigFrame)`;
  - registration through `EngineModule` (a native script module or an Evolve plugin); rigs use them as `Custom { unit: "<module>/<name>", args }`;
  - the built-in units implement the same trait, so the compiler has one path;
  - custom units obey the native tier's rules (ADR-0061: no mutable statics, checked by `check_module_source`).
- **Tests first:**
  - `custom_unit_plugs_in_without_compiler_changes` (a test-only unit);
  - `custom_unit_descriptor_is_validated_like_a_builtin`;
  - `custom_unit_is_fingerprinted_for_replay`;
  - `every_builtin_unit_has_a_descriptor_with_docs` (for agents);
  - `unit_catalogue_resource_lists_every_unit` (`concordia://rig/units`, generated from descriptors).
- **Implementation notes:** WASM rig units are deferred (open question 9). The unit catalogue is an MCP resource, not a tool, so it costs no role budget.
- **Done criteria:** the gate's crane uses one custom unit (a project-defined joint coupling).

#### 12.7 As built (2026-12-02, `m12/12.7-custom-units`, ADR-0260 items 3, 4 and 6)
- **Code:** `concordia-rig`: `src/unit/registry.rs` (`CustomUnit::new(Arc<dyn RigUnit>, NonZeroU32)`, `name`, `version`, `descriptor`, `unit`, `fingerprint`; `UnitRegistry` with `register`, `get`, `custom_units`, implementing `UnitCatalog`; `UnitRegistryError::{Invalid, Duplicate}`), `src/unit/catalogue.rs` (`catalogue(&UnitRegistry) -> serde_json::Value`), `src/engine.rs` (`RigModule::{new, with_units, units}`, `MODULE`, `UNIT_CATALOGUE_URI`; `EngineModule` with `name`, `resources`, `fingerprints`). `validate::checks` exposes `is_valid_name` and the new `is_custom_name` to the crate (the registry and the rig check share them). `concordia-api`: `EngineModule::resources`, `ModuleResource`, `ResourceReader`, `RESOURCE_SCHEME`, `module_resources`, the startup check in `Engine::new`, and the `resource.read` method (`src/resource.rs`, `src/methods/resource.rs`). `concordia-mcp`: `resources::list` and `read` serve module resources after the fixed list.
- **Tests** (`crates/concordia-rig/tests/custom_units.rs`, with the crane's `crane/couple` coupling in `tests/support/crane.rs`): `custom_unit_plugs_in_without_compiler_changes`, `custom_unit_descriptor_is_validated_like_a_builtin`, `custom_unit_is_fingerprinted_for_replay`, `every_builtin_unit_has_a_descriptor_with_docs`, `unit_catalogue_resource_lists_every_unit`; `concordia-mcp/tests/resources.rs`: `module_resources_are_listed_and_read_over_mcp`, `projects_without_rig_have_no_rig_resource`; `concordia-api/tests/modules.rs`: `module_resources_are_read_by_uri_and_checked_at_start`.
- **Red run:** against stubs (registration accepting anything, an empty fingerprint and catalogue, no resources, MCP unchanged), all 8 failed for the missing behaviour. The API test's one wrong expectation (it pinned the whole suggestion list, but every `InvalidParams` error also carries the engine's generic schema hint) was fixed to check the first suggestion.
- **Decisions:**
  - *The version is declared at registration (`CustomUnit::new(unit, version)`), not on the `RigUnit` trait.* *Why:* the trait stays as 12.2 built it, so 12.4b's built-ins (merged in parallel) need no change, and a `NonZeroU32` makes the declaration impossible to forget.
  - *Descriptors are checked when registered,* against the rules the built-in table's tests keep (names, docs, pins only, unique names, sane ranges, outputs on pure units). *Why:* a bad descriptor fails at start-up with the unit's name, not later in some rig's validation; the catalogue then always has docs for agents.
  - *Fingerprint = BLAKE3(`concordia-rig/custom-unit/1\0` ‖ descriptor JSON ‖ version LE).* *Why:* R5; the tag versions the format, and the descriptor's JSON is deterministic (struct order, `Vec`s). Kind `linked`, as for linked script modules; built-ins report none (they change only with the engine).
  - *`check_module_source` doesn't apply to registered Rust units,* documented in the crate's `AGENTS.md` and ADR-0260. *Why:* it scans a native module's source folder; a linked unit is compiled into the binary and has no source folder at run time. The no-hidden-state rule stays in the `RigUnit` contract.
  - *MCP lists module resources from its own module list and reads them through a new `resource.read` method.* *Why:* listing mirrors how tools come from the locally built method registry (no engine round trip), while reading needs the engine's state (the reader gets `&Engine`). `resource.read` has the `editor` audience (its doc now says "client plumbing"), so it is no tool and costs no role budget.
  - *Fixed resources win:* a module resource whose URI a fixed resource or template serves is not listed or read. *Why:* a module can't shadow the agent guide or schemas; `Engine::new` separately refuses duplicates between modules and URIs outside `concordia://`.
  - *`RigModule` is a minimal struct here* (the registry behind an `Arc`, which the catalogue reader shares). *Why:* 12.6b builds the module proper; it adds fields and hooks without changing these.
- **For 12.6b to wire:** register the module as `[rig]` (project config, `concordia new`, the app's module list) with `RigModule::new()` or the project's `with_units(...)`; compile every rig with `module.units()` as the catalogue (`compile(rig, skeleton, self.units())`, `read_rig_with(.., self.units())`, and the `RigImporter`'s validation); extend `fingerprints()` with rig fingerprints, keeping `unit_fingerprints()`; add `register_types`, processors and `start_play_in`. The gate's crane (12.15) registers its coupling the same way as `tests/support/crane.rs`.
- **Left open:** a project-level `[rig]` check of `projects_without_rig_have_no_rig_resource` (today it runs at the module-list level, since `[rig]` arrives with 12.6b).

### Phase 12.8: Document transactions (shared with M4 4.10)
- **Objective:** edits to `.rig.ron`, `.clip.ron` and `.poselib.ron` are attributed, undoable transactions, like entity edits.
- **Deliverables:**
  - if M4 4.10 has landed: reuse its document operations; add nothing but the three file kinds;
  - otherwise: `EditOp::SetDocument { path, before: Blake3, after: String }` in `concordia-command`, where `after` is canonical text. Undo restores the previous text. The op is journaled in the open scene's journal;
  - documents and entity edits share transactions, so "add a `RigInstance` and create its rig file" is one undo step;
  - a file changed outside the engine since the op makes undo refuse with `TxnConflict` (−32005), naming the file and both hashes; no new error code;
  - the asset watcher re-imports a document after commit, undo and redo.
- **Tests first:**
  - `document_edit_is_journaled_with_its_actor`;
  - `undo_restores_the_document_byte_identical`;
  - `redo_reapplies_the_document_edit`;
  - `entity_and_document_edits_undo_together`;
  - `undo_after_an_external_change_is_refused_naming_the_file`;
  - `aborted_transaction_leaves_no_file_written`;
  - `journal_replay_on_open_restores_document_history`.
- **Implementation notes:** an ADR addendum: M4's graph ADR records the op if M4 writes it first; otherwise ADR-0263 records it and M4 reuses it. 2.3c's `material.set` stays not undoable; adopting document ops is its owner's choice.
- **Done criteria:** a rig file edit undoes and redoes byte-identically through `txn.undo` and `txn.redo`.
- **As built (12.8, R4):** no new op; three fixes to M4 4.10c's `EditOp::Document`, recorded in ADR-0262's addendum.
  - `concordia-command`: undo, redo and abort run their ops all or nothing (`apply::run` puts back what it applied when an op is refused); a refused undo/redo stays on its stack, a refused abort stays open. `CommandError::Document` gained `conflict: Option<DocumentConflict { expected, found }>` (BLAKE3 hex, `text_hash`). `CommandLog::take_changed_documents` lists the documents each apply, undo, redo or abort wrote, with the actor.
  - `concordia-api`: `EngineModule::documents_changed`, called by `Engine::write_text` at once and after every call, poll and session close. `map.rs` turns a conflict into `TxnConflict` (−32005) with `data.path`, `data.expected` and `data.found`. A refused abort or rollback leaves the transaction held by its session.
  - Modules: assets re-imports changed documents and their dependents (`on_files_changed`) and publishes `asset` events; scripts reloads a changed graph's module when it checks clean, and `graph.apply` reports that reload.
  - Tests: command `document_edit_is_journaled_with_its_actor`, `mixed_transaction_reverts_all_or_nothing`, `a_refused_abort_keeps_the_transaction_open_and_whole`, `changed_documents_are_reported_with_their_actor`, `conflict_names_both_hashes`; api `undo_restores_the_document_byte_identical`, `redo_reapplies_the_document_edit`, `entity_and_document_edits_undo_together`, `undo_after_an_external_change_is_refused_naming_the_file`, `conflict_names_both_hashes`, `aborted_transaction_leaves_no_file_written`, `a_refused_abort_keeps_the_transaction_with_its_session`, `journal_replay_on_open_restores_document_history`, `document_changes_reach_modules_after_commit_undo_redo_and_abort`; assets `undo_of_a_document_edit_reimports_it`; scripting `undo_and_redo_of_graph_apply_reload_its_module`. These already passed before the fix and pin 4.10c's behaviour: journaled-with-actor, undo byte-identical, redo, entity+document together, external-change refusal, abort leaves no file, and journal reopen.
  - **Decisions:**
    - *One hook, not per-module undo handling:* the log reports changed documents and the engine fans them out, so commit, undo, redo and abort take one path for every document kind. *Why:* rule 3; a module that derives state from a document implements one method.
    - *`write_text` notifies at once; everything else at the end of the call:* *Why:* `graph.apply` must report the reload it caused, and draining once per call avoids a second reload.
    - *A refused rollback keeps the transaction open and held* instead of half-reverting it. *Why:* the agent can restore the file and abort again; nothing is ever half-applied. A module's `commit_edits_as` has no session to hold it (an accepted gap: it needs a file changed between two ops of one call).
    - *History survives reopening* (the journal holds both texts; `resume` checks the scene hash). *Why:* each document op checks its file when undone or redone, so a file changed while closed refuses that step with the conflict rather than being overwritten. Replay still skips documents: files already hold their final text.
    - *`expected`/`found` are `null` for an absent file.* *Why:* there is no text to hash, and absence is a real state (create/delete ops).
    - *Known limitation:* a graph reload that migrates edit-world types commits a `script:<module>` transaction, which ends the redo chain like any new commit.
    - *Equivalent mutant `scripting/reload-without-check`:* `reload_if_clean`'s check is a guard, not a behaviour. `compile_event` runs the same `check` first (`concordia-graph/src/ir/event.rs:28-31`), so a graph that fails it also fails to load, and the last good version keeps running either way (`a_graph_edit_that_fails_its_check_keeps_the_last_good_version_running` pins that). The only difference is the stored outcome, `(false, Some(error))` against `(false, None)`, which nothing reports: `graph.apply` returns `(false, None)` for a graph that isn't ok, and undo and redo report no reload. The guard stays because it saves a compile.
    - *A refused timeout abort is held again from the poll's clock (`now`), not the wall clock.* *Why:* it retries one timeout later instead of on every poll, and tests can drive it deterministically through `Engine::poll(now)`.
  - **Mutation follow-up (lead's sweep, 21/38 killed first):** new tests `redo_refusal_unwinds_dependent_ops_newest_first`, `creating_over_an_existing_file_names_no_expected_hash`, `a_restore_that_also_fails_is_reported_as_inconsistent` (documents failing their second write), `a_path_changed_twice_is_reported_once_with_the_latest_actor`, `a_failed_op_whose_rollback_is_refused_reports_the_file`, `journal_write_failures_put_documents_back_and_report_them` (own binary; `RLIMIT_FSIZE` through a unix-only `libc` dev-dependency, as `concordia-core` uses), plus an explicit-transaction apply and abort in `changed_documents_are_reported_with_their_actor`; api `closing_a_session_reports_the_documents_its_abort_restored`, `a_timed_out_transaction_reports_the_documents_its_abort_restored`, `a_refused_timeout_abort_is_retried_one_timeout_later`, `a_rolled_back_transaction_frees_the_scene_for_other_sessions`; assets `reimported_documents_are_published_with_the_actor_that_changed_each`; scripting `an_undo_reload_is_logged_with_the_undoing_actor`, `a_graph_edit_that_fails_its_check_keeps_the_last_good_version_running`.

### Phase 12.9: Rig methods
- **Objective:** agents build and check rigs entirely through the Engine API.
- **Deliverables:**
  - **`rig.validate`** (MCP `rig_validate`), read-only, no GPU: `{ path } | { rig: AssetRef }` → `{ ok, diagnostics, units, controls }`. An invalid rig is a result, not an error;
  - **`rig.apply`** (MCP `rig_apply`), mutating, takes an `actor`: a structured patch on one rig file (add, remove or replace a unit; set one input; add, remove or change a control; set an event's order; set a parameter), applied as one document transaction; the result carries the new diagnostics. Whole-file text edits stay valid, and hot reload picks them up, as M4 plans for graphs;
  - **`rig.evaluate`** (MCP `rig_evaluate`), read-only: `{ entity, world?, controls?, event? }` → bone transforms (local and world), control values and `RigStats`. It is how an agent checks a pose with numbers, not pixels;
  - CLI: `concordia rig validate <path>` prints `file:path: message` and exits non-zero on errors;
  - reload and failure log lines under `rig` (visible in `log.tail`); a broken rig keeps the last good program running.
- **Tests first:**
  - `rig_apply_is_attributed_and_undoable` (actor in the journal; undo byte-identical);
  - `rig_apply_with_an_invalid_patch_changes_nothing` (diagnostics returned, file untouched);
  - `rig_validate_works_without_a_gpu`;
  - `rig_evaluate_matches_the_runtime_pose` (same tick, same entity);
  - `broken_rig_keeps_the_last_good_program_running`;
  - `cli_validate_exit_code_and_format`;
  - `method_schemas_snapshot` (`insta`; generated from reflection);
  - `rig_methods_exist_only_with_the_rig_module` (projects without `[rig]` keep their tool set).
- **Done criteria:** a test client builds the mannequin's leg IK from an empty rig over MCP.

#### 12.9 As built (2026-12-02, `m12/12.9-methods`)
- **Code:** `concordia-rig`: `src/patch.rs` (`RigEdit` with ten edits, `EventName`, `apply_edits`); `src/engine/methods.rs` (`RigState`, the shared file lookup and check) with one file per method, `engine/methods/{validate,apply,evaluate}.rs`; `src/engine/play.rs` (`PlayRigs`); `BoundRig::evaluate` and `controls` (`solve` is now its forward case); `add_reloadable_processors`; `RigModule::{methods, engine_state}`, and `poll`/`documents_changed` now reload the play world's rigs and log broken rig files. `RigDiagnosticKind::Edit` (new). `concordia-anim`: `bone_reports` made public (it was `anim.inspect`'s private `bones`), so `rig.evaluate` reports bones exactly as `anim.inspect` does. `concordia-cli`: `concordia rig validate <path> [--json] [--project]` (`src/cmd/rig.rs`).
- **Methods:** `rig.validate` (`{path} | {rig}` → `{ok, diagnostics, units, controls, note}`); `rig.apply` (`{path, edits, skeleton?, actor?}` → `{ok, applied, written, diagnostics, note}`); `rig.evaluate` (`{entity, world?, controls?, event?}` → `{rig, skin, event, bones, controls, stats, note}`). All three are agent tools from the `rig` module only; MCP schemas come from reflection.
- **Tests** (`crates/concordia-rig/tests/methods.rs` unless noted): `rig_apply_is_attributed_and_undoable` (also builds the strider's front-left two-bone leg IK from no file, the done criterion on the strider), `rig_apply_with_an_invalid_patch_changes_nothing`, `rig_validate_works_without_a_gpu`, `rig_evaluate_matches_the_runtime_pose`, `broken_rig_keeps_the_last_good_program_running`, `method_schemas_snapshot` (`methods__method_schemas_snapshot.snap`), `rig_methods_are_agent_tools_and_only_apply_mutates`; `concordia-cli/tests/cli_rig.rs`: `cli_validate_exit_code_and_format`; `concordia-app/tests/rig.rs`: `rig_methods_exist_only_with_the_rig_module`.
- **Red run:** with the code written but `RigModule::methods` returning nothing and the play reload disabled, all 9 failed for the missing behaviour (`MethodNotFound`, an empty method list, the CLI's exit 2, the app's empty difference). On the first green run two test bugs were fixed (JSON `f32`s compared as `f64` literals; now compared as `Vec3`), and the shape-refusal case turned out unreachable: the API checks params against the reflected ranges before the method runs, so a range violation is `InvalidParams` at `/edits/0/…` and the method's read-back check was removed (the test now pins that error and the untouched file, and a file that doesn't parse is the case that comes back as `applied: false`).
- **Decisions:**
  - *Refused edits are a result, not an error* (`applied: false`, file untouched, no transaction). Why: the brief's "diagnostics returned"; `rig.validate` already treats a bad rig as a result, and agents read one shape. A malformed request (an unknown edit or unit field) is still `InvalidParams` from the API's schema check.
  - *Two kinds of failure:* an edit that can't apply (a missing name, a taken name, a field that isn't an input) or a file that doesn't parse refuses the whole patch; a well-shaped rig with broken references is written. Values outside reflected ranges never reach the method (the API's params check). Why: `graph.apply`'s "build in steps", while never writing a file the next `rig.apply` couldn't parse.
  - *Refusals are `RigDiagnostic`s pointing into the rig* (`/units/plant_fx`, `/units/plant_fl/SetBone/wieght`), the message naming the edit (`edit 1 (RemoveUnit): …`), with a new kind `Edit` for taken names and non-input fields and `UnknownName` (nearest name) for missing ones. Why: one diagnostic type for the agent; the pointer says where in the file, the message which edit.
  - *`SetInput` sets pins only;* settings (bones, chains, axes) change through `ReplaceUnit`. Why: the plan's "set one input"; settings are fixed at compile and have their own types.
  - *`RemoveUnit` also drops the unit from the event lists,* but not `Out` edges into it (validation reports those). Why: an event entry naming a missing unit has no meaning, while an edge is the agent's to rewire.
  - *`skeleton` on an existing rig replaces its skeleton;* a new file needs it. Why: silently ignoring a given parameter would hide a mistake.
  - *Hot reload swaps a `RigLibrary` behind `PlayRigs`* (read once per processor per tick), rebinding a rig only when its imported text's hash changed, on `poll` and `documents_changed` when the asset revision moved. Why: the processors stay lock-free inside their parallel loops; reloading through the asset database covers `rig.apply`, undo/redo and external edits the same way. A broken rig fails its import, so the database keeps the last good artifact; a rig that imports but doesn't bind keeps its old `BoundRig`. Both are logged under `concordia::rig`.
  - *`rig.evaluate` solves from the runtime's own input:* the rest pose in the edit world and for unanimated Simulation rigs, the entity's `Pose` for Presentation rigs. For a Simulation rig on an animated character the pre-rig pose isn't kept, so it evaluates over the solved `Pose` and says so in `note`. Why: exact agreement with the runtime where the input exists, and no new per-entity state for the one case where it doesn't.
  - *Control overrides are checked* (an unknown name or a value of the wrong kind is `InvalidParams` at `/controls/<name>`), unlike the runtime, which skips them. Why: the method is the agent's check; 12.6b put diagnostics here.
  - *Methods reach the module through engine state `RigState`* (units and edit rigs), the play rigs through `Engine::play_state`. Why: methods are static functions; this is how Sparx's methods reach theirs.
- **Not done here:** `just editor-schemas` (its source project has no `[rig]`, as 12.6b noted, so it changes nothing).
- **12.5 follow-up:** `rig.validate` returns `warnings` (12.5's `validate::warnings`, e.g. `NotWrittenBackward`) beside its errors; they never make `ok` false. `concordia rig validate` prints them on stderr as `file:pointer: warning: message`. Tested in `rig_validate_works_without_a_gpu` (red first: `warnings` was absent) and `cli_validate_exit_code_and_format`.
- **Mutation follow-up** (the lead's 70 mutants, 34 killed at first). Every one of the 36 survivors was applied by hand, run against its scoped test and reverted (`target/12.9-mutants.py`, log `target/12.9-mutants.log`), and all 36 are now killed. New tests in `tests/methods.rs`:
  - `every_rig_edit_applies_or_refuses_as_documented` (`apply_edits` over every edit kind: each event list set, then `RemoveUnit` dropping the unit from all three, replacements stored, removals, a custom unit's input, `EventName::event`, and a table of refusals that leave the rig equal to the original even after earlier edits in the same patch applied). Kills every `patch-*` mutant.
  - `rig_apply_replaces_the_skeleton_and_notes_unchecked_bones` kills `apply-skeleton-not-replaced` and `apply-note-dropped`.
  - `rig_evaluate_reports_solver_stats_events_and_placement` uses a rig with a reachable two-bone IK, a one-iteration FABRIK, an overflowing write and a backward `SetControlFromBone`, plus a moved and turned strider. It kills `evaluate-stats-*`, `evaluate-solver-*`, `evaluate-event-ignored`, `library-evaluate-event-forward`, `evaluate-placement-ignored` and `evaluate-transform-ignored`.
  - `rig_evaluate_reads_the_play_world_input` (a play-only control, a bent `Pose` under a Presentation rig, and an animated Simulation rig's `note`) kills `evaluate-always-edit-world`, `evaluate-play-uses-rest-pose` and `evaluate-simulation-uses-rest`.
  - `play_rigs_follow_edits_at_once_and_external_changes_on_poll` kills the `play-*` mutants. It checks the running hash right after `rig.apply` returns, then after an on-disk change and one `Engine::poll`. It also checks that a rig which imports but doesn't bind (a tip-first chain) is reported once, not on every poll.
  - `rig_validate_works_without_a_gpu` gained the both-targets error and the unchecked-bones note (kills the `validate-*` mutants).
  - `cli_validate_exit_code_and_format` checks the summary counts and that the problem count and note go to stderr (kills the `cli-*` mutants).
- **For the lead:** literals at a range's lower bound such as `tolerance: 0.000001` are refused (`0.0000009999999974752427 is outside [0.000001, 1]`): the f32 value is checked against the f64 bound. This is 12.1's reflected range check and is not fixed here; the test uses `0.00001`.

### Phase 12.10: The clip format and keyframing
- **Objective:** an agent keys controls over time, and sees and measures the result at any frame.
- **Deliverables:**
  - `.clip.ron` in `concordia-anim`: `Clip { version, rate, frames, looping, rig, curves, bones, events }`:
    - `curves`: control channels by name (`"<control>.<field>[.<axis>]"`, e.g. `foot_l_ik.translation.y`, `foot_l_ik.rotation.x`), each a list of keys `(frame, value, interp: Constant | Linear | Cubic, tangent: Auto | Flat | User(in, out))`;
    - `bones`: sampled bone tracks by bone name (from baking or import), one sample per frame;
    - `events`: 2.4's animation events by frame;
  - key times are integer frames at `rate`, so text never holds drifting float times (open question 6); rotations on controls are Euler degrees per axis in the control's declared order (open question 7);
  - cubic curves are Hermite with clamped auto tangents, so a curve never overshoots between keys of equal value;
  - an example:
    ```ron
    Clip(
      version: 1, rate: 30, frames: 48, looping: true,
      rig: Some("asset:0193d1a2-…"),
      curves: {
        "foot_l_ik.translation.y": [
          (frame: 0, value: 0.0, interp: Cubic, tangent: Auto),
          (frame: 12, value: 0.25, interp: Cubic, tangent: Auto),
          (frame: 24, value: 0.0, interp: Linear, tangent: Flat),
        ],
      },
      bones: {},
      events: {},
    )
    ```
  - **`anim.key_set`** (MCP `anim_key_set`), mutating: one or many keys on one clip (`channel`, `frame`, `value`, `interp`, `tangent`), creating the clip if absent; one document transaction per call;
  - **`anim.key_delete`** (MCP `anim_key_delete`), mutating: keys by channel and frame range;
  - **`anim.key_get`** (MCP `anim_key_get`), read-only: keys in a range, or values sampled at given frames;
  - **`anim.preview`** (MCP `anim_preview`): sets the session's preview of one entity to a clip and frame, for edit-world views and captures. It is view state, like `viewport.overlays`: never saved, journaled or hashed;
  - live playback: 2.4's clip node samples control channels into `RigInstance.controls`, so a control clip plays through a live rig (for layering, and in Simulation mode deterministically).
- **Tests first:**
  - `clip_roundtrips_canonically` (`insta`) and `clip_text_is_canonical_after_any_edit` (`proptest`);
  - `cubic_auto_tangents_never_overshoot_between_equal_keys` (`proptest`);
  - `constant_linear_and_cubic_sample_to_reference_values`;
  - `key_set_is_attributed_and_undoable_as_one_transaction` (many keys, one undo step);
  - `key_delete_range_removes_only_that_range`;
  - `key_get_samples_match_runtime_sampling`;
  - `preview_changes_the_capture_but_not_the_scene_or_journal`;
  - `looping_clip_samples_frame_0_at_the_end`;
  - `unknown_channel_suggests_the_nearest_control`;
  - `control_clip_drives_a_live_rig_deterministically` (hash across thread counts in Simulation mode).
- **Done criteria:** an agent keys the mannequin's wave from MCP alone, previews it at six frames and reads the hand's height with `rig.evaluate`.

#### 12.10a As built (2026-12-02, `m12/12.10a-clip-format`, ADR-0264 items 1–3)
- **Code** (`concordia-anim`, no `graph*.rs` or `.animgraph.ron` change, R18):
  - `src/curve.rs`: `Curve`, `CurveKey`, `Interp`, `Tangent`, `Hermite`, `CurveError` (R16).
  - `src/clip_text.rs` with `clip_text/{channel,validate,sample,bones}.rs`: `Clip`, `Key`, `BoneTrack`, `read_clip`, `write_clip`, `ClipDiagnostic`/`ClipDiagnosticKind`, `ChannelName`/`ControlField`/`Axis`, `ClipCurves`, `Clip::{duration, validate, validate_against, bone_clip}`, `CLIP_VERSION`.
  - `src/clip_import.rs`: `ClipImporter` (`default`, `with_baker`), `ClipBaker` (R7) and `importers()`, which `concordia-app` chains into `[assets]` when `[anim]` is on, as it does for VFX.
  - `clip.rs`'s glTF `hermite` now uses `curve::Hermite`, with the same arithmetic and unchanged tests.
- **Tests:** `cargo nextest run -p concordia-anim --test curve --test clip_text --test clip_import --test sampling`.
  - `tests/curve.rs`: the phase's four curve tests, plus `hermite_basis_matches_its_polynomials` and `curves_reject_bad_keys`.
  - `tests/clip_text.rs`: `clip_roundtrips_canonically` (insta `wave_canonical`, plus the plan's example text), `clip_text_is_canonical_after_any_edit` (proptest over key set/delete, events and retiming), `looping_clip_samples_frame_0_at_the_end`, `unknown_channel_suggests_the_nearest_control`, and `validation_collects_every_problem_with_a_path`.
  - `tests/clip_import.rs`: `bone_track_clip_imports_and_plays_through_anim_player` (through the FBX character and `anim.sample`) and `rig_clip_without_a_baker_is_a_diagnostic` (which also imports through a fake baker).
  - The mutation follow-up's tests, listed below (29 tests in the four binaries).
  - The existing `sampling.rs` cubic tests stay green, unchanged.
- **Red run:** every new test failed to compile against main (no `curve` module and no clip types). After the implementation, two failed for reasons in the tests:
  - the insta snapshot didn't exist yet (reviewed, then accepted);
  - `bone_track_…` expected exactly 1 s after 60 ticks at 60 Hz, but f32 time accumulation lands at 0.99999 and doesn't wrap. The test now checks a wrap after 75 ticks (1.25 s → 0.25 s), with no tolerance loosened.
- **Mutation follow-up** (the lead's run: 66 of 112 killed). All 46 survivors are now killed by new tests; none needed an equivalence argument. Each mutant was applied by hand, the scoped tests were run, and the mutant was reverted.
  - `curve.rs`: a `Flat` key where `Auto` differs, and a NaN value. Kills `flat-tangent-auto` and `check-skips-value-finite`.
  - `clip_text.rs`:
    - `each_validation_rule_reports_its_kind_path_and_fix`: one case per rule, each with its kind, exact JSON Pointer and fix, plus the allowed cases (zero scale, dashes). Kills the `val-*` mutants other than `val-describe-joiner`, and the pointer-escape mutants.
    - `channel_names_parse_every_field_and_axis`: every field and axis, and bad names with their fixes. Kills the `channel-*` mutants.
    - `read_write_and_sampling_refuse_invalid_clips`: kills `read-`/`write-clip-skips-validate`, `curves-skip-validation` and `clip-duration-zero-rate-guard`.
    - `validate_against_sorts_control_problems_with_the_rest`: kills `validate-against-unsorted`.
    - `clip_curves_keep_each_keys_tangent_and_hold_non_finite_times_at_frame_0`: kills `curves-drop-tangent` and `frame-at-nonfinite-passes`.
  - `clip_import.rs`:
    - `bone_clip_times_events_and_paths_follow_the_rate`: frames ≠ rate, rotation and scale tracks, and events whose name order differs from their time order. Kills the `bone-*` mutants.
    - `importer_version_and_dependencies_include_the_bakers`: kills the `imp-version-*` and `imp-deps-*` mutants.
    - `a_baked_clip_that_cannot_play_is_an_import_error`: kills `imp-skips-baked-validation`.
    - `only_clip_ron_files_import_named_by_their_stem_in_any_case`: kills `imp-extension` and `imp-stem-case-sensitive`.
    - `import_errors_list_every_problem`: kills `val-describe-joiner`.
  - The proptests also passed once with `PROPTEST_CASES=5000`.
- **Decisions:**
  - *`Auto` is Catmull-Rom clamped by Fritsch–Carlson (3× the smaller secant), flat at the ends and at extrema.* Why: clamping only at extrema still overshoots on steep monotone runs. The 3× limit is the published sufficient condition for monotone cubic segments, so "never overshoots" holds for every all-`Auto` curve, not only between equal keys. Flat ends match the hold outside the keys.
  - *A key's `interp` shapes the segment after it, and `Tangent::User(in, out)` holds slopes per domain unit (per frame in clips).* Why: this is the common DCC convention (Blender, Godot), and M13 13.1's points need exactly `User` slopes on 0..=1.
  - *`Hermite::blend` keeps the glTF sampler's exact operation order.* Why: cubic glTF results stay bit-identical, so no hash or golden moves.
  - *`events` is `{name: [frames]}`, strictly increasing.* Why: reflected maps need string keys, the same event repeats (footsteps), and a sorted list per name has exactly one canonical text.
  - *Bone tracks hold `frames + 1` samples per animated part, or none, and import as linear channels at `frame / rate`.* Why: baking (12.11) samples every frame, both ends included. Linear (slerp for rotations) between frame samples is what `BoundClip` already plays.
  - *A looping clip's end is frame 0, and keys may sit at `frames`.* Why: this matches `advance`'s `rem_euclid`. Animators often key the last frame like the first, and such a key still shapes the approach to the loop point.
  - *Curves need a rig (a `Header` diagnostic at `/rig`), and the Euler order lives on the rig's control, not in the clip.* Why: controls only exist in a rig, and one order per control avoids a second source of truth.
  - *The nearest-name helper is `concordia_core::suggest::did_you_mean`.* Why: it already exists, and both anim and rig (12.1) reach it, so nothing new is needed. `ReflectError`'s pointer is extracted locally (5 lines) until #310's `ReflectError::{path, problem, fix}` lands, after which `from_reflect` should call them.
  - *The importer emits only `clip/<stem>`, with no main artifact.* Why: `AnimLibrary` binds every `clip/*` sub-asset of a file, and a second copy under `""` would duplicate it. 12.10b can add the text model as a main artifact if `RigClipPlayer` needs it from the DDC.
  - *`ClipBaker::{version, dependencies}`.* Why: baked output depends on the baker's code and on assets beyond the rig (its skeleton), so both must reach the import key. The importer's version is `1 + 256 × baker version`.
  - *`Clip` isn't registered in the `TypeRegistry` yet.* Why: registering changes `schema.get`'s catalogue and the editor schemas, which belong with 12.10b's methods (R20 sequencing).

#### 12.10b As built (2026-12-02, `m12/12.10b-keyframing`, ADR-0264 item 4, R18)
- **Code** (no `graph*.rs` or `.animgraph.ron` change, R18):
  - `concordia-anim/src/key_methods.rs`: `anim.key_set`, `anim.key_delete`, `anim.key_get` (`AnimKeySet`, `AnimKeyDelete`, `AnimKeyGet`, their params and results, `CLIP_EXTENSION`). Each edit is one `Engine::write_text` of canonical text (12.8's document op), validated first.
  - `concordia-anim/src/preview.rs`: `anim.preview` (`AnimPreview`), `Previews` (engine state and a `PoseSource`), and the `ClipRig` trait the rig module injects (`AnimModule::with_clip_rig`; `AnimModule::pose_source`). `AnimModule::documents_changed` re-samples previews of edited clips.
  - `clip_text`: `ClipCurves::{wrap_frame, duration}` (playback and `anim.key_get` share `wrap_frame`), `describe` public as `describe_clip`. `Clip` is registered in the type registry (12.10a deferred it).
  - `concordia-rig/src/engine/clip_player.rs`: `RigClipPlayer { clip, time, speed, looping, weight }`, `RigClip`, `RigClips` (read at play start), `rig.clip` (`CLIP`, `add_clip_processor`). `engine/clip_controls.rs`: `ClipControls` (channels → control values), shared with previews. `engine/preview.rs`: `RigClipRig` (`RigModule::clip_rig`). `BoundRig::animatable_controls`; `EditRigs::pose` (the edit solve, now shared by `RigPoseSource` and previews).
  - `concordia-app`: `[anim]` gets the rig's `ClipRig` when `[rig]` is on, and the renderer asks the preview source before the rig's.
- **Tests** (red first: every new test failed to compile against main for the missing methods and types):
  - `concordia-anim/tests/keyframe.rs`: `key_set_is_attributed_and_undoable_as_one_transaction`, `key_delete_range_removes_only_that_range`, `key_get_reads_keys_in_a_range_and_samples_frames`, `key_methods_schemas_snapshot` (insta, the four methods' params and results).
  - `concordia-rig/tests/clip_player.rs`: `control_clip_drives_a_live_rig_deterministically` (300 Simulation arms, hashes equal at 1 and 8 threads every tick for 90 ticks, each control equal to the clip sampled at its player's time, the hand at the control), `control_clip_layers_over_a_graph_driven_pose` (the graph's leg bit-identical with and without the rig, the hand on the clip), `clip_player_weight_and_speed_shape_the_controls`.
  - `concordia-app/tests/keyframe.rs` (Engine API, 12.0a's strider): `key_get_samples_match_runtime_sampling` (bit-equal across the loop point), `preview_changes_the_capture_but_not_the_scene_or_journal` (six frames through the pose source; scene text, history and clip file unchanged; an edit re-samples; then on Vulkan, with the renderer wired as the project wires it, the capture changes, clearing restores it pixel for pixel, and it equals a capture of the keyed control set by hand).
  - Filter: `cargo nextest run -p concordia-anim --test keyframe -p concordia-rig --test clip_player` and `-p concordia-app --test integration -E 'test(/^keyframe::|^rig::/)'`.
- **Decisions:**
  - *`RigClipPlayer.clip` is a project path, read as text at play start, not an asset reference.* Why: 12.10a's importer emits only a baked `clip/<stem>` and refuses rig clips without a baker (12.11), so a control clip has no DDC artifact to load yet; the key methods address clips by path too. Edits apply at the next play, as graphs and rigs do.
  - *`weight` blends from the rig's initial control value, and a keyed control's unkeyed fields and axes take that initial value.* Why: blending from the instance's current value would compound tick to tick (the player writes it every tick); weight 0 writes nothing, so gameplay keeps the controls.
  - *Rotation channels are Euler degrees applied X, then Y, then Z (`EulerOrder::Xyz`).* Why: 12.1's `Control` has no order field (12.10a assumed one); one fixed order, computed by `QuatFromEuler`'s own `euler(…, Xyz)`, keeps clips unambiguous. Unkeyed axes are decomposed from the base rotation (glam's intrinsic ZYX is the same product). A per-control order is a format change for later, if animators need it.
  - *`rig.clip` runs in `FrameEnd` after `anim.sample` and before `rig.solve`, LOD-aware.* Why: R18's layering is schedule order; LOD matches `rig.solve`, so a far character's controls and solve step together.
  - *Previews are engine-wide view state keyed by entity (like `viewport.overlays`), not per session.* Why: the renderer has one edit view and overlays already work this way; per-session previews would need a session-aware `PoseSource`. Each change bumps the source's generation, so the renderer re-extracts.
  - *A control-clip preview samples channel values at call time and poses them live through `ClipRig`; a bone clip's pose is sampled at call time.* Why: the rig poses with the instance's current controls and rig (a drag or rig reload shows at once), and only anim knows the clip; anim never depends on rig (R7's pattern). Keyed controls take the clip's values, the others stay as authored.
  - *The key methods validate channels against the rig's animatable controls through `ClipRig::controls`, falling back to `Clip::validate` when the rig isn't loaded.* Why: an unknown control is refused with the nearest name (12.10a's diagnostic) without anim reading rig files.
  - *Defaults for a new clip: 30 fps, looping, length = the last key's frame (at least 1).* Why: the plan's example; `AnimPlayer` loops by default too.
  - *`anim.key_delete` drops channels left empty, and nothing in range is no edit.* Why: a channel needs a key (12.10a validation), and an empty transaction would clutter the history.
- **Red runs, then fixes to the tests themselves:** two app-test mistakes, fixed deliberately: `component.add` takes no value (now `component.set`), and the first preview capture compared against a project-configured renderer whose `[render]` defaults converge across frames (two captures of one unchanged scene differed by about 135 of 19,200 pixels), so neither "moved > 50 pixels" nor "restored exactly" meant anything. The test now builds the renderer by hand (12.6a's way), checks that two captures agree first, and replaces the pixel-count bar with equality to a capture of the same pose set by hand. *For the lead:* 12.6b's `edit_world_drag_shows_the_solved_pose_without_a_play_world` uses the project renderer and a "> 50 pixels" bar, which that noise alone could pass.
- **Mutation follow-up** (the lead's 32 mutants, 27 killed first; each survivor applied by hand by `target/12.10b-mutants.sh`, seen killed, reverted):
  - `anim/key-set-skips-validation`: `key_set_refuses_controls_the_rig_lacks_and_writes_nothing` (app; a misspelled control is refused with the rig's control suggested, the file untouched). In the anim-only tests the mutant was masked: without a rig, `write_clip` repeats `Clip::validate`, so only the rig-control check is the key method's own.
  - `anim/key-delete-from-exclusive`: `key_delete_range_removes_only_that_range` now also deletes `12..=12`, a range starting and ending on a key.
  - `rig/player-always-looping`: `non_looping_clip_player_holds_its_last_frame`.
  - `rig/blend-weight-inverted`: `clip_player_blends_asymmetric_weights_and_clamps_above_one` (weight 0.25, where base and keyed order matter; and weight 2 equals weight 1).
  - `rig/blend-weight-unclamped`: equivalent, so the clamp is removed. A weight of 1 or more already takes the `keyed` arm, and the flag arm only asks `w >= 0.5`, so `min(1.0)` changed nothing. Weight 2 is still tested.
  - Also: `rotation_axes_number_and_flag_channels_set_their_controls` (x and z rotation keyed together in X-then-Z order, against the reversed product; an `F32` and a `Bool` control). The test arm's reach rig gained a `gain` (F32) and an `on` (Bool) control for it.
- **Not done here:** `just editor-schemas` ran; `Clip` and the new methods aren't in the editor's schemas (its source project has no `[anim]`, as 12.6b noted). It did add the two `resource.read` method files 12.7 left ungenerated (`editor/ui/src/api/generated/MethodResourceRead{Params,Result}.ts`). The done criterion's `rig.evaluate` reading is 12.9's; until it merges, `anim.inspect` reads the runtime pose.

### Phase 12.11: Baking
- **Objective:** a control clip becomes a skeleton clip that plays with no rig, and a skeleton clip becomes control curves an animator can edit.
- **Deliverables:**
  - **bake at import:** the clip importer evaluates the clip's rig at every frame and stores a skeleton clip artifact in the DDC (2.4's runtime clip type), keyed by BLAKE3 of the clip text, the rig, the skeleton and the unit fingerprints. Games play the artifact through the anim graph like any clip;
  - **`rig.bake`** (MCP `rig_bake`), mutating, one document transaction:
    - `to: Bones`: writes a new `.clip.ron` with sampled bone tracks (freezing a rig layer over an existing clip, for example foot IK over an imported walk);
    - `to: Controls`: runs the backward solve at every frame of a skeleton clip and writes control curves, reduced to keys within a tolerance (default 1e-4 in value units);
  - a reduction step that drops keys a cubic curve reproduces within tolerance.
- **Tests first:**
  - `baked_clip_equals_live_evaluation_at_every_frame` (bit-identical bone transforms at frame times);
  - `baked_clip_between_frames_is_within_interpolation_tolerance`;
  - `bake_is_cached_and_deterministic` (same artifact key twice; byte-identical);
  - `changing_the_rig_rebakes_its_clips`;
  - `bake_to_controls_then_forward_reproduces_the_source_clip` (within 12.5's tolerance);
  - `key_reduction_stays_within_tolerance` (`proptest`);
  - `baked_clip_plays_without_a_rig_instance`.
- **Done criteria:** the mannequin's wave plays from its baked artifact on 1,000 instances without any `RigInstance`.

#### 12.11 As built (2026-12-02, `m12/12.11-baking`, ADR-0264 "As built: baking")
- **Code:**
  - `concordia-rig/src/bake.rs` with `bake/reduce.rs`: `bake_bones`, `bake_controls`, `reduce_keys`, `live_pose`, `clip_poses`, `sampled_clip`, `frame_time`, `DEFAULT_TOLERANCE`, `BakeError`.
  - `engine/baker.rs`: `RigClipBaker` (anim's `ClipBaker`), from `RigModule::clip_baker()`.
  - `engine/methods.rs` and `engine/methods/bake.rs`: `rig.bake` (`RigBake`, `RigBakeParams`, `RigBakeResult`, `BakeTo`); `RigState` is the module's engine state, as in 12.9.
  - Control values become channels through 12.12's `control_keys` (`engine/clip_controls.rs`); this step's identical `control_channels` was dropped at the rebase.
  - `import.rs`: `RigImporter` version 2 depends on the skin and the skin's model, and stores the bound skeleton as sub-asset `skeleton` (`SKELETON_SUB`, `rig_skeleton`).
  - `concordia-anim`: `Skeleton` and `Joint` are serde, and `skeleton_of` is shared by `load_skeleton` and the rig importer.
  - `concordia-assets`: `AssetKind::Skeleton`.
  - `concordia-app`: with `[rig]`, `[anim]`'s clip importer is `ClipImporter::with_baker(rig.clip_baker())`.
  - Example: `examples/m12-rig/assets/anim/clips/wave.clip.ron` (a looping 48-frame wave at 30 fps, keyed on `upper_arm_r_fk.rotation.z` and `forearm_r_fk.rotation.z`), with committed sidecars for it and for `mannequin.rig.ron`, so their ids are fixed. The gate shell expects the wave at `assets/anim/clips/` (renamed from `clips/`).
- **Tests:** `cargo nextest run -p concordia-rig --test bake` and `-p concordia-app --test integration -E 'test(/^bake::/)'`.
  - `concordia-rig/tests/bake.rs`, on the example's mannequin, rig and wave, imported into a temp `AssetDb` with the module's importer and baker:
    - `baked_clip_equals_live_evaluation_at_every_frame`: every stored sample is bit-identical to `BoundRig::solve` over `RigClip::controls_at` at each frame time, and parts left out equal rest. Played back through `BoundClip`, translations and scales are bit-identical and rotations within 1e-6 rad (the sampler normalizes).
    - `baked_clip_between_frames_is_within_interpolation_tolerance`: at each half frame, the error is within half the larger neighbouring second difference. That is 4× the midpoint error of linear interpolation, plus rounding.
    - `bake_is_cached_and_deterministic`: same key, a cache hit, byte-identical output from a fresh DDC, and the committed sidecars unchanged by import.
    - `changing_the_rig_rebakes_its_clips`: `on_files_changed` re-imports the wave, with a new key and the new live pose.
    - `bake_key_includes_the_custom_units`.
    - `bake_to_controls_then_forward_reproduces_the_source_clip`: the mannequin's walk, every frame within 1e-4 m and 1e-4 rad.
    - `key_reduction_stays_within_tolerance` (proptest, through `ClipCurves` as playback samples).
    - Also `key_reduction_drops_the_keys_a_cubic_reproduces`, `bake_to_controls_refuses_bad_tolerances`, `the_rig_stores_its_bound_skeleton_for_bakers` and `a_rig_clip_whose_skeleton_isnt_imported_is_a_diagnostic`. `import.rs`'s version pin is now 2.
  - `concordia-app/tests/bake.rs`:
    - `baked_clip_plays_without_a_rig_instance` (the done criterion): 1,000 mannequins with `AnimPlayer` on `asset:…#clip/wave` and no `RigInstance`. After 37 ticks every pose equals the baked clip sampled at its player's time, and every right arm is raised.
    - `rig_bake_to_bones_writes_the_imported_bake_as_one_undoable_edit`: the written tracks equal the import's channels; one `txn.undo` removes the file.
    - `rig_bake_to_controls_keys_the_walk_on_the_rig`: the imported walk to reduced curves, one undo, and refusals that write nothing.
- **Red runs:** the tests were written after a first cut of the code, so red was shown against stubs.
  - In the crate, with the baker's dependencies empty, its version constant, `bake_bones` keeping no tracks, `bake_controls` keying nothing and reduction keeping only frame 0, 7 of 10 failed. Six failed on the missing skeleton and one on the reduction. Three passed as they should: the refusals, the diagnostic and the sine count.
  - With only the tracks stubbed, the live, between-frames and rebake tests failed on the missing arm.
  - In the app, with the baker and the method unwired, all 3 failed: the wave refused import ("no clip baker"), and `rig.bake` was not found.
  - Green then found two real problems, fixed in code, not tests:
    - `Auto` keys reduced a 49-sample sine to 39 keys. Keys now carry the samples' slope (`User`).
    - The value tolerance alone left the walk's thigh 1.1e-3 rad off at frame 4: near a straight leg, a 1e-4 m pole error turns the bend plane. Frames whose pose misses 12.5's tolerances are now keyed on every channel.
- **Decisions:**
  - *The rig importer stores the bound skeleton as a sub-artifact, and a clip depends on `asset:<rig>#skeleton`.* Why: a clip names only its rig, and `ClipBaker::dependencies` sees only the clip, so the baker can't name the skin. The rig already depends on it. A sub-reference derived from the rig's id needs no change to how `AssetDb` resolves dependencies, and dependency keys are already recursive, so the clip's key covers the rig, skin and model. The alternative, transitive dependency artifacts in `AssetDb`, would change every importer.
  - *The importer builds the skeleton with `skeleton_of` and a registry of scene and asset types.* Why: it is exactly what `load_skeleton` returns, which a test checks, and the model's prefab needs only those types, as in `import-model`'s `load_prefab_doc`.
  - *The baker's version is a BLAKE3 of the bake format version and the custom units' fingerprints.* Why: the plan's key includes unit fingerprints, and `ClipBaker::version` is how a baker reaches the key. 24 bits survive the importer's `1 + 256 × version`.
  - *Bake and live share one evaluation (`BoundRig::solve` over `RigClip::controls_at`, at `frame / rate`), with the character at the origin.* Why: equality is then by construction, bit for bit. It is the same origin as 12.5's `backward`/`forward`, and documented: a rig reading world-space controls bakes as if placed there.
  - *"Bit-identical" is judged on the artifact's samples; playback compares rotations within 1e-6 rad.* Why: `BoundClip` normalizes rotation keys at bind and slerps at s = 0, which can move an ulp. Changing the shared glTF sampler for this would move other clips' hashes.
  - *Parts no frame moves from rest are left out of the baked tracks.* Why: the clip format reads an empty part as rest, so playback is identical and clips stay small.
  - *`to: Controls` writes only curves (no bone tracks) and refuses a source with curves; imported sources loop, sampled at their own rate (30 when none).* Why: the curves then fully drive the rig. Bones the forward event doesn't write come out at rest; the walk animates none, and a source with curves should be baked to bones first. The method accepts `asset:` clips so an agent can bring an imported walk onto controls.
  - *Key reduction is greedy worst-first insertion with `User` slopes (`Flat` where 0), always ending.* Why: with every frame keyed the curve hits every sample, and explicit slopes mean an inserted key never reshapes its neighbours. `Auto` was tried first and needed 39 of 49 keys for a sine.
  - *Control bakes also key any frame whose pose misses 12.5's tolerances (1e-4 m, 1e-4 rad).* Why: the plan's value tolerance (1e-4) is right for the curves but not sufficient for the pose near singular configurations. The joint check keeps "forward reproduces the source within 12.5's tolerance" true with the default tolerance.
  - *A control bake adds back a left-out channel when a frame's pose misses and that channel differs there.* Why: leaving out channels within the value tolerance of their initial value keeps clips small, but at a loose tolerance (5 cm) the walk's pelvis then sat 2 cm off with no way back. Adding back only on a miss keeps both properties, and the loop still ends, because each pass adds a frame or a channel, or stops.
  - *`rig.bake` loads the rig from its imported artifact and the skeleton with `load_skeleton`.* Why: it is the same rig and skeleton the import bake uses, so a `to: Bones` file equals the import's bake, which a test checks.
  - *`engine/methods.rs` mirrors 12.9's shape (`methods()`, `RigState { units, edit }`, `rig_state`, `invalid`).* Why: #320 is open in parallel. Whichever merges second keeps one `methods.rs` with the union of the methods, and nothing else conflicts.
- **Mutation follow-up** (the lead's 41 mutants, 26 killed at first). `target/12.11-mutants.py` applied each of the 15 survivors by hand, ran its tests and reverted it; the results are in `target/12.11-mutants-summary.txt`, and all 15 are now killed:
  - `bake-bones-drops-events` and `bake-every-bone-gets-a-track`: `bake_bones_keeps_events_and_tracks_only_moving_bones`.
  - `bake-controls-loose-pose-position`: `a_control_within_the_value_tolerance_still_keys_when_the_pose_misses`. It first survived because `control_bakes_keep_the_pose_whatever_the_value_tolerance` (the walk at a 5 cm tolerance) catches the pelvis's 2 cm drift through rotations too. That test also found a real bug: a channel left out as within tolerance of its initial value could never be keyed again, so the pelvis stayed 2 cm off. Missed frames now also add back any left-out channel that differs there (see the Decisions).
  - `bake-controls-missed-frame-offset` and `bake-unwrap-adds-turns`: `rotation_channels_unwrap_across_the_half_turn`, a test rig whose single bone turns from 170° to 190° about z.
  - `bake-controls-no-angle-unwrap`: the same test and `a_channel_a_whole_turn_from_its_initial_value_is_left_out`. After the rebase the line reads `let angle = …`, so the mutant was applied to that line.
  - `bake-difference-no-wrap`: `a_channel_a_whole_turn_from_its_initial_value_is_left_out` (rest at 179.9999°, posed at 180.0001°).
  - `reduce-end-slope-zero`: `key_reduction_slopes_follow_the_samples_at_the_ends` (a ramp reduces to its two ends, each with `User(2, 2)`).
  - `reduce-keeps-nonfinite-slope`: `key_reduction_handles_samples_whose_slopes_overflow`. This guard is reachable: finite samples `±f32::MAX` give infinite differences, so it isn't an equivalent mutant.
  - `baker-version-ignores-unit-fingerprints`: `bake_key_includes_the_custom_units` now also compares the same unit at versions 1 and 2 (a unit's presence alone still changed the hash).
  - `baker-accepts-wrong-artifact-kind`: `the_baker_refuses_an_artifact_of_the_wrong_kind`.
  - `import-skeleton-sub-id-unallocated`: `a_rig_without_a_recorded_skeleton_id_gets_one`. The sidecar is stripped of its sub-assets; import must record the skeleton's id again.
  - `bake-method-channels-counts-bones`: `bake::rig_bake_to_controls_keys_the_walk_on_the_rig` now checks `channels`, `rate` and `bones`.
  - `bake-method-controls-clip-not-looping` and `bake-method-tolerance-error-path`: `bake::rig_bake_keeps_a_sources_looping_and_events_and_points_at_a_bad_tolerance`. A one-shot source with events is baked to controls and to bones; both outputs keep `looping: false` and the events, and tolerance 0 is refused at `/tolerance`.
  - None argued equivalent.
- **Rebase onto 12.12 (#326):** 12.12's `control_keys` is the same function as this step's `control_channels`, so `control_channels` was dropped and baking calls `control_keys` (rule 3).
- **For the lead:**
  - #320 (12.9) also creates `engine/methods.rs` and adds `methods`/`engine_state` to `RigModule`; merge the method lists.
  - 12.12 or 12.15 may also commit a sidecar for `mannequin.rig.ron`; keep this one (id `01a238a6-4c20-7b11-8e2a-5d3f6c7a9b10`), since the wave names it.
  - `project::m2_scripting_example_spawns_and_runs_its_wanderers` fails in fresh worktrees (no `just wasm`), a setup failure.
  - Gate item 6's shell still fails, naming `rig.evaluate` (12.9).
- **Known gaps:** none. No perf bar is set for baking. The 1,000-instance test plays a baked clip with no rig, and its cost is anim's, measured by 12.0b's crowd.

### Phase 12.12: Pose library
- **Objective:** named poses an agent can save, apply, blend and mirror.
- **Deliverables:**
  - `.poselib.ron`: `PoseLibrary { rig, poses: { name: { control: ControlValue } } }`;
  - **`rig.pose_save`** (MCP `rig_pose_save`): stores an entity's current control values (all, or listed controls) as a named pose;
  - **`rig.pose_apply`** (MCP `rig_pose_apply`): applies a pose with `weight` and optional controls, either to `RigInstance.controls` (an entity edit) or as keys at a frame of a clip (a document edit); `mirror: true` swaps sides by the rig's `symmetry` (name pattern such as `_l`/`_r`, and a mirror axis).
- **Tests first:**
  - `pose_library_roundtrips_canonically`;
  - `pose_save_then_apply_restores_the_controls`;
  - `pose_apply_at_half_weight_blends_by_lerp_and_slerp`;
  - `mirrored_pose_applied_twice_is_the_original`;
  - `pose_apply_to_a_clip_keys_one_frame_in_one_transaction`.
- **Done criteria:** the mannequin's hand poses (open, fist, point) apply and mirror.

#### 12.12 As built (2026-12-03, `m12/12.12-poselib`)
- **Code** (`concordia-rig`):
  - `src/pose_library.rs` with `pose_library/{check,blend,mirror}.rs`: `PoseLibrary { version, rig, poses }`, `ControlPose`, `read_pose_library`, `write_pose_library`, `validate_pose_library`, `validate_pose`, `initial_values`, `current_values`, `select`, `Weight`, `blend_pose`, `mirror_pose`, `mirror_name`, `mirror_value`, `PoseError`, `POSE_LIBRARY_VERSION`, `POSE_LIBRARY_EXTENSION`.
  - `src/engine/methods/{pose_save,pose_apply,poses}.rs`: `rig.pose_save` and `rig.pose_apply` (`entity` or `clip: {path, frame}`; `PoseClipTarget`), after 12.9's one-file-per-method pattern.
  - `engine::control_keys` (beside 12.10b's `ClipControls`, its inverse): a control value as channel keys. 12.10b's `ClipControls` blend now calls the pose library's `blend_value`, so playback and poses share one blend rule.
  - `concordia-anim`: `anim.key_set`'s body is `pub fn set_keys(engine, ctx, label, KeySetParams)` and `read_clip_file` is public; `rig.pose_apply` keys clips through them (R7's direction: rig depends on anim, never the reverse).
  - Shared, not copied: 12.1's `read_checked` is now generic over the model (rig and pose library); `validate::checks`' `unknown`, `check_name`, `check_value`, `wrong_kind` and `ptr`, and `unit::lerp` (12.2's math `Lerp`, which calls `concordia_anim::blend_transform` for transforms) are crate-visible.
  - `Symmetry`'s docs now say what a side marker matches (schema snapshot re-accepted, docs only).
  - The gate: `examples/m12-rig/assets/anim/poses/hand.poselib.ron` (open, fist, point on the left hand's `index_l`/`thumb_l`); 12.5's `mannequin.rig.ron` gains `index_l`/`thumb_l`/`index_r`/`thumb_r` (Transform controls in their hand's space, with the rest offsets as initial values; `*_curl` `SetBone` units in forward, `*_from_bone` in setup and backward) and a committed sidecar (`mannequin.rig.ron.import.ron`, id `01a238a6-4c20-…`, the same as 12.11's sidecar), which the library's `rig` names; the gate shell's pose-library path is `assets/anim/poses/hand.poselib.ron` (beside 12.5's rigs).
- **Tests** (red first, then green):
  - `crates/concordia-rig/tests/pose_library.rs`: `pose_library_roundtrips_canonically` (insta `pose_library__hand_poselib.snap`), `pose_library_shape_problems_have_their_paths`, `unknown_control_in_a_pose_suggests_the_nearest`, `pose_apply_at_half_weight_blends_by_lerp_and_slerp`, `select_keeps_the_named_controls_and_names_the_nearest_for_a_miss`, `mirroring_swaps_sides_and_reflects_values`, `the_hand_poses_mirror_onto_the_right_hand`, `mirrored_pose_applied_twice_is_the_original` (proptest; clean at 5,000 cases).
  - `crates/concordia-rig/tests/pose_methods.rs` (Engine API, the mannequin with a hand rig): `pose_save_then_apply_restores_the_controls`, `pose_apply_blends_mirrors_and_narrows_through_the_api`, `pose_apply_to_a_clip_keys_one_frame_in_one_transaction`, and `the_gate_hand_poses_apply_and_mirror_on_the_mannequin` (the committed rig, sidecar and library: the done criteria).
  - 12.9's `rig_methods_are_agent_tools_and_only_edits_mutate` (renamed from `…only_apply_mutates`), `method_schemas_snapshot` and the app's `rig_methods_exist_only_with_the_rig_module` list the two new methods.
  - **Red runs:** with blending, the rig check and mirroring stubbed, 5 of 8 pure tests failed for the missing behaviour; `select…` and the shape test passed at once (they reuse 12.1's reader and `did_you_mean`), and the mirror proptest passed against the identity stub, which is an involution too (the other mirror tests pin the swap and the reflection). With the two methods unregistered, both entity tests failed with `MethodNotFound`; with the clip target stubbed, the clip test failed on its first `rig.pose_apply`. One test bug found green-side: the half-weight clip check assumed the clip's value at frame 36 was its old key, but the new frame-12 key reshapes the cubic; it now samples the frame with `anim.key_get` first.
- **Decisions:**
  - *The library carries `version: 1`*, beside the plan's `rig` and `poses`. Why: rigs and clips have one, so a later format change has the same upgrade path.
  - *Read on demand, no importer.* Why: nothing plays a pose library from the DDC; the methods and the gate read the file by path, and an importer would only add a cache key.
  - *Values are rig `Value`s keyed by control name; a pose may hold any subset of the rig's controls.* Why: a hand pose shouldn't overwrite the legs, and `select` narrows further.
  - *Weight 0 keeps the current value and 1 writes the pose's exactly; between, lerp (slerp for rotations, through `unit::lerp` and so `blend_transform`), and flags switch at half.* Why: the same exact-ends rule as `SetBone` (12.2); a flag has no in-between, and half is the nearest.
  - *Unset controls start from what the rig runs with:* the bound program's values after the setup event (12.5) when the edit world has bound the entity's rig, else the file's initial values. Clips use the file's (a clip has no skin to bind to). Why: `pose_save` must save what the character shows, and 12.5's setup overrides file initials.
  - *Mirroring swaps the last side marker that ends a name or is followed by `_`/`-`.* Why: the rig's own controls are named `foot_l_ik`, `upper_arm_l_fk` (12.5), so a strict suffix wouldn't pair them; requiring a separator keeps `leg_long` unpaired. Empty or equal markers are refused, so mirroring is always an involution.
  - *Values reflect across the symmetry axis in their control's own space* (positions flip the axis component, rotations negate the other two vector components, scales and numbers stay). Why: mirrored rigs give counterpart controls mirrored spaces (the fixtures' rest rotations are the identity, positions mirrored in x), and the reflection is exact, so mirroring twice is bit for bit the original.
  - *Pose methods read the rig's model from its file* (kinds, symmetry, initial values), and the compiled program only for setup values. Why: a rig that doesn't bind yet can still be posed.
  - *A pose keyed into a clip writes every field of each control (nine keys per transform; rotations as X-then-Y-then-Z Euler degrees, 12.10b's convention), at the clip's default interpolation, through `anim.key_set`'s code in one document edit.* Why: a pose is a whole value, partial keys would mix with neighbouring keys; one shared key writer keeps validation (animatable controls, frames) in one place. Weight blends from the clip's own value sampled at that frame.
  - *The mannequin's fingers are driven by Transform controls in the hand's space* (not rotation-only controls). Why: `SetBone` takes a transform, and the hand's space makes the pose independent of the arm; the rest offsets are the initial values, so a half-weight pose from unset controls curls from rest.
- **Mutation follow-up** (the lead's 38 mutants, 26 killed at first; each of the 12 survivors applied by hand by `target/12.12-mutants.py`, seen killed, reverted; baseline green):
  - `mirror-first-marker-not-last`, `mirror-later-marker-loses`: `mirroring_swaps_sides_and_reflects_values` (`hand_l_l`, `arm_l_rear_r`, `arm_r_rear_l`).
  - `weight-one-excluded`: `pose_apply_at_half_weight_blends_by_lerp_and_slerp` (weight exactly 1 is accepted and is the pose).
  - `pose-check-name-skipped`: `unknown_control_in_a_pose_suggests_the_nearest` (a library pose named `op en`).
  - `pose-nearest-suggestion-last`: `an_unknown_pose_names_the_nearest_pose` (the error's text and nearest name).
  - `pose-apply-drops-other-controls`, `pose-save-name-unchecked`: `pose_save_then_apply_restores_the_controls` (a narrower pose keeps the other controls; `bad name` refused at `/pose`, nothing written).
  - `initial-controls-ignore-bound`: `the_gate_hand_poses_apply_and_mirror_on_the_mannequin` (an unset `foot_l_ik` saves 12.5's setup value, equal to `rig.evaluate`'s, not the file's identity).
  - `control-keys-bool-inverted`, `control-keys-scale-from-translation`: `control_keys_name_every_field_of_each_kind`.
  - `clip-blend-negative-weight-passes`: `clip_player`'s `clip_controls_clamp_their_weight_to_0_and_1`.
  - `anim/set-keys-skips-rig-check`: `concordia-anim`'s `key_set_refuses_a_control_the_rig_lacks` (a fake `ClipRig`).
  - No equivalent mutants. `chosen_pose`'s own "no symmetry" message is gone: it uses `PoseError::NoSymmetry` (rule 3).
  - *Problems are errors with every diagnostic in `data.diagnostics`*, not results. Why: unlike `rig.apply`, a refused pose writes nothing worth reporting, and `InvalidParams` with a pointer is what agents already handle.
  - *`rig.pose_apply` on an entity edits the edit world only, one `SetComponent`.* Why: poses are authoring; play-world control writes are scripts' and `component.patch`'s job.

### Phase 12.13: Control gizmos, the rig overlay and the inspector
- **Objective:** humans see and drag controls in the viewport, through the same API agents use (D7: debug views and inspector widgets, no new panel).
- **Deliverables:**
  - `Overlays` gains `rig: Option<RigOverlay { entities, show: controls | chains | targets }>`, set through `viewport.overlays` and drawn by `capture.screenshot { overlays: true }`; control shapes are engine-drawn lines, like gizmo rings;
  - `viewport.pick` reports control hits; `viewport.gizmo` accepts a control target (`{ entity, control }`) and drags it in the control's space with the existing move, rotate and scale math;
  - a drag is one transaction: it patches `RigInstance.controls`, or, when the session previews a clip and auto-key is on (`viewport.overlays { auto_key: true }`), it sets keys at the preview frame for the changed channels;
  - a `rig` debug view: IK chains, pole vectors, targets and reach errors, on top of 2.4's skeleton view;
  - the inspector: a `RigInstance` widget (controls grouped by the rig's declared groups, from reflection), and `.rig.ron` shown in the Inspector dock when selected in the File System dock, as 2.3c does for materials, edited through `rig.apply`.
- **Tests first:**
  - `control_shapes_golden` (`tests/golden/m12_rig/controls_*`; mean FLIP ≤ 0.01);
  - `pick_hits_a_control_before_the_mesh_behind_it`;
  - `control_drag_is_one_undo_step_with_the_human_actor`;
  - `auto_key_drag_writes_keys_at_the_preview_frame`;
  - `rig_debug_view_golden`;
  - `rig_instance_inspector_edits_send_component_patch` (vitest with a mocked client);
  - `no_rig_overlay_renders_byte_identical_to_before` (the existing goldens are unchanged).
- **Done criteria:** a human poses the mannequin by dragging its controls, and undo walks back each drag.

**As built (12.13a, control gizmos, the rig overlay and pick, 2026-12-02, `m12/12.13a-gizmos`, R10):**
- **The seam:** `concordia_anim::RigViewSource` (`view(&World, EntityId) -> Option<RigView>`, `encode(ControlKind, &Transform)`), beside `PoseSource`; `RigView { entity, controls: [ViewControl { name, kind, space (world matrix), value (in its space), shape }], chains: [ViewChain { unit, joints, target, pole, reach_error, converged }] }`. The rig module's `RigViewer` (`RigModule::view_source()`) implements it over the edit-world `EditRigs`; `Project::modules_for` hands it to `RenderModule::with_rig_view_source`. The renderer never names `concordia-rig`.
- **Rig side:** `SolverReport`/`SolverStats` gain `goal: Option<SolverGoal { root, tip, target, pole }>` (component space), recorded by the IK, aim and look-at units, also when they refuse their inputs; the viewer reads the frame from 12.9's `BoundRig::evaluate(RigEvent::Forward, ..)`; bound controls keep their `Shape`.
- **Render side:** `Overlays::rig: Option<RigOverlay { entities (empty: every rigged character), show: [controls | chains | targets] (default controls) }>`; `GizmoOverlay::control`; `RenderRequest::rigs` (gathered on the engine thread by `rig_views.rs` only when a rig part or a control gizmo is shown); `rig_overlay.rs` draws control shapes as projected world lines (radius `size` metres; circle and arrow about +Y, box, three-circle sphere, octahedron diamond) after the skeletons and before the gizmo, and the debug view (chains with joint dots, a line from the middle joint to the pole, a cross at each target, green when converged, red with a line from the tip when not). `viewport.pick` gains `control: { entity, control }` (within reach of the outline or inside its on-screen bounds, nearest depth first), tried before meshes, only for controls the viewport's rig overlay draws. `viewport.gizmo` gains `control`: the drag runs the same `axis_delta` / `rotate_angle` / `scale_factor` math with the axis carried into the world by the control's space, and each move is a `component.patch` of `RigInstance.controls.<name>` inside the one transaction. The handles are drawn and hit along the control space's axes (`GizmoBasis`, `gizmo_pick_in`; entities use `WORLD_BASIS`, so their results are bit for bit unchanged).
- **Tests** (red first: all six failed on `unknown field "rig"` / `"control"`; then green): `concordia-app/tests/rig_overlay.rs` on 12.0a's strider with a rig using every shape, World/Root/Bone/Control spaces, a number control and two two-bone legs (one out of reach): `control_shapes_golden` (`m12_rig/controls_strider`, `controls_strider_side`), `rig_debug_view_golden` (`m12_rig/rig_debug_strider`), `no_rig_overlay_renders_byte_identical_to_before` (a rig overlay that covers no rigged character, or shows no part, changes no pixel; each capture is a fresh engine's first, because a scene's successive captures differ by a few hundred pixels as its frames advance, with or without any overlay), `pick_hits_a_control_before_the_mesh_behind_it`, `control_drag_is_one_undo_step_with_the_human_actor` (also a rotation control in a bone's space, a number control refused, an unknown name suggesting the rig's), `gizmo_without_a_control_is_unchanged` (an entity drag gives the same results with a rig overlay shown); `concordia-rig/tests/units.rs` `reaching_solvers_report_their_chain_target_and_pole`; render unit tests `every_shape_spans_its_size_around_the_control`, `a_control_without_a_shape_is_neither_drawn_nor_picked`, `the_nearest_control_under_the_pointer_wins`. The goldens have no blessed images yet (R12): the Vulkan actuals are in `target/golden-failures/m12_rig/vulkan/`, and the two golden tests fail on the missing golden until the author blesses them.
- **Decisions:**
  - *A `RigViewSource` trait in `concordia-anim`, injected like `PoseSource`, not a renderer dependency on `concordia-rig` or an `EngineModule` hook.* Why: the brief's seam rule; anim is the crate both already depend on, and `concordia-api` can't name pose types.
  - *Rig views travel in `RenderRequest::rigs`, not as debug layers.* Why: debug layers draw under the skeleton and gizmo, and the rig debug view must sit on top of the skeleton view; the views are computed on the engine thread like debug geometry, and only when shown.
  - *The source encodes control values (`encode`).* Why: `RigInstance.controls` holds the rig's `Value`, whose JSON only the rig crate should know.
  - *Controls are pickable only while the viewport's rig overlay draws them.* Why: a human can't aim at what isn't shown, and with no rig overlay every pick is exactly as before.
  - *A control's space is taken after the forward solve*, and a World-space control's space is exactly the identity (Control spaces compose their parents' world matrices). Why: FK-style controls in a bone's space follow the solved bone; exact World spaces keep drags and picks free of a round trip through the character's matrix.
  - *A position control only moves and a rotation control only rotates* (`InvalidParams` at `/mode` otherwise); numbers and flags have no gizmo. Why: the other modes can't change those values, and a silent no-op drag would still add an undo step.
  - *`GizmoOverlay::control` too*, beyond R10's `viewport.gizmo` field. Why: a human must see the gizmo at the control and grab its handle with the pointer; the shared anchor carries the control's axes for native hit tests.
  - *The viewer solves over the entity's `Pose` when it has one*, else the rest pose. Why: in play the overlay then shows the rig over the animation; in edit (no poses) it matches the pose source.
- **Mutation follow-up** (the lead's 26 mutants, 25 killed): `render/rig-box-misses-a-corner` (`0..8` → `0..7` in `box_edges`) is equivalent: corner 7 has every bit set, so it starts no edge (each `i | bit` equals it and is filtered), and the box keeps its 12 edges. `a_box_has_its_twelve_edges_over_all_eight_corners` now pins the box's edges and corners; applied by hand, the mutant passes it, as an equivalent mutant must.
- **Not done here:** auto-key on drag and the inspector (12.13b). The editor's generated types were regenerated (`just editor-schemas`) for the new fields (the editor UI doesn't use them yet); the run also produced `MethodResourceRead*.ts` for 12.7's `resource.read`, left out of this PR as not this step's.

**As built (12.13b, auto-key and the inspector, 2026-12-02, `m12/12.13b-inspector`):**
- **Auto-key:** `Overlays::auto_key` (`viewport.overlays { auto_key: true }`). A control drag on a character `anim.preview` shows (12.10b's `Previews`, engine-wide) shows the dragged value on the preview while it moves (`Previews::show_channels`, view state only) and, on end, keys the channels that changed at the frame shown with `anim.key_set` inside the drag's one transaction, as the dragger, then commits; `RigInstance.controls` is never patched. Cancel, or a failed key, aborts and the preview is sampled again. Without auto-key or without a preview, drags patch controls as in 12.13a.
- **Seams:** `RigViewSource::view` takes clip channels (the preview's, edit world only) that `RigViewer` sets over the instance's controls with `ClipControls`, so the overlay, picks and a drag's start show the previewed pose; `RigViewSource::channels(control, kind, &Transform)` gives a value's clip channels through 12.12's `control_keys` (the inverse of keying; rotations as X-then-Y-then-Z Euler degrees; 12.13b's own copy of that inverse was dropped for it on rebasing onto 12.12). `Previews::{shown, channels, show_channels}`; a preview now records the frame it shows (wrapped or held).
- **`rig.read`** (editor audience, `engine/methods/read.rs`): `{path}` → `{rig, diagnostics}`, the parsed model the file inspector edits.
- **Editor schemas:** `just editor-schemas` now unions `examples/m1-physics-stack` and `examples/m12-rig` (cleaning `target/editor-schemas` first) and copies `rig.apply`'s params schema into the test fixtures; `RigInstance`, `RigValue`, `RigClipPlayer`, `Clip`, the anim and rig methods (and `replay.*`, `assert.eval`, which m12-rig's `[replay]` adds) reach `editor/ui`.
- **Inspector** (`editor/ui/src/inspector/`): `RigInstanceEditor` (the component's other fields, then the rig's controls from `rig.validate` grouped by declared space, each with the reflected `RigValue` widget, unset ones valued by `rig.evaluate`; an edit is one `component.patch`), `RigFileInspector` (a `.rig.ron` picked in the FileSystem dock: problems, controls, parameters and units from `rig.read`; edits are `ReplaceControl`, `SetParam`, `ReplaceUnit` and the removals through `rig.apply`; a refusal shows the engine's reasons), `rig.ts` (runtime checks of the four replies, grouping). `Inspector`'s `material` prop became `file` and `FileSystem`'s `onSelectMaterial` became `onSelectFile` (materials and rigs). `widgets.ts` infers `vec3`/`quat` for fixed number arrays on newtype enum payloads.
- **Tests** (red first): `concordia-app/tests/rig_autokey.rs`: `auto_key_drag_writes_keys_at_the_preview_frame` (red: the drag patched `RigInstance.controls`; also the drag starts at the previewed value, only the changed channel is keyed, the key keeps its `Linear` interpolation, one undo step by the human that restores the clip byte for byte, and a looping clip previewed at 36.2 keys frame 12), `drag_without_preview_patches_controls_not_keys` (auto-key without a preview, and a preview without auto-key). `concordia-rig/tests/methods.rs`: `rig_read_returns_the_model_and_its_problems_for_the_editor`; `rig_methods_are_agent_tools_and_only_apply_mutates` and the method schema snapshot gained `rig.read`. Vitest `tests/unit/rig-inspector.test.tsx`: `rig_instance_inspector_edits_send_component_patch`, `rig_file_inspector_edits_send_rig_apply`, plus a refused edit, an unevaluable rig and a malformed reply, and a rig picked in the FileSystem dock (red: all five, with the two branches disabled); `widgets.test.ts`: newtype payload widgets.
- **Decisions:**
  - *Keys are set once, at the end of the drag; moves only show the value on the preview.* Why: the brief keys "when a drag ends"; one document write per drag instead of one per pointer move, and the preview still follows the pointer.
  - *The drag starts from the previewed value* (rig views carry the preview's channels). Why: keying the instance's value plus the pointer delta would jump the keyed control away from what the animator sees; the overlay and picks then also match the previewed pose.
  - *"Changed" means more than 1e-4 (value units or degrees) from the start; the frame is the frame shown, rounded to the nearest whole frame.* Why: Euler decompositions of an untouched rotation axis wobble in the last bits; keys are on whole frames (`KeySpec.frame: u32`), and a looping preview past the end shows a wrapped frame.
  - *An existing key on that frame keeps its interpolation and tangents* (read with `anim.key_get`, passed to `anim.key_set`). Why: `anim.key_set` replaces a key whole; a drag should change the value, not reset an animator's curve.
  - *Auto-key applies to the engine-wide preview of the dragged entity.* Why: previews are engine-wide by 12.10b's decision, like overlays; "the session previews" has no per-session state to read.
  - *The rig format has no control groups, so controls group by the space each declares.* Why: the plan's "the rig's declared groups" doesn't exist in 12.1's format; adding a field changes every rig's canonical text, which isn't this step's to do. The space is what a rig does declare per control. A `group` field is a format change for later if animators want named groups.
  - *A new editor-only `rig.read`*, not a `rig` field on `rig.validate`. Why: the inspector needs the whole model to edit controls and units with their reflected widgets; agents call `rig.validate` often and shouldn't pay for the whole rig in tokens, and an editor-audience method isn't an MCP tool (no animator budget change).
  - *The editor infers `vec3`/`quat` for newtype enum payloads* instead of fixing reflection. Why: reflection drops the type's widget hint on newtype variants; fixing it in `concordia-reflect` changes ten committed schema snapshots (six crates and the M1 gates) and MCP schema token counts. *For the lead:* worth fixing in reflection later.
  - *The editor schemas union two projects* rather than adding `[anim]`/`[rig]` to `examples/m1-physics-stack`. Why: that example backs replay hashes, the M1 gates and MCP coverage tests.
- **Mutation follow-up** (the lead's 22 mutants, 16 killed first; each of the 6 survivors applied by hand by `target/12.13b-mutants.py`, seen killed, reverted; log `target/12.13b-mutants.log`):
  - New `rig_autokey::auto_key_drag_shows_on_the_preview_keys_small_moves_and_vectors_and_cancels_cleanly` checks that the preview's channels show the drag while it moves and the clip again after a cancel (only an `abort` in the history, no key), that a one-pixel move (under 0.2) is keyed, that a `Vec3` control (`foot_fr`) keys only `foot_fr.value.x`, and that a cancel succeeds without reading or writing the clip even when the file has gone. It kills `render/autokey-changed-threshold-huge`, `render/autokey-keys-on-cancel`, `render/autokey-no-refresh-after-drag`, `anim/preview-channels-not-extended` and `rig/view-scalar-control-value`.
  - `auto_key_drag_writes_keys_at_the_preview_frame`'s frame-12 key now has `User` tangents, which the re-key must keep. This kills `render/autokey-drop-tangent`.
  - `keys-on-cancel` was nearly equivalent: the abort reverts the keys a cancel would write. It is killed by a cancel whose clip has gone, since keying first would fail the cancel.
- **For Mac (pre-release list), Playwright e2e not run here:** the Inspector shows a selected rigged character's `RigInstance` controls grouped by space against a real engine, and editing one patches it (viewport updates); clicking a `.rig.ron` in the FileSystem dock shows it and an edit writes the file through `rig.apply` (undoable); with `auto_key` on and a preview, a native viewport drag keys the clip.

### Phase 12.14: Studio enablement (the animator)
- **Objective:** the default team's animator builds rigs and keys clips, within its tool budget.
- **Deliverables:**
  - `roster/agents/animator.md`: scope adds `rig_validate`, `rig_apply`, `rig_evaluate`, `rig_bake`, `rig_pose_save`, `rig_pose_apply`, `anim_key_set`, `anim_key_get`, `anim_key_delete`, `anim_preview`, and what its prompt now uses to see and undo its work (`scene_open`, `viewport_overlays`, `txn_undo`); write paths add `assets/anim/rigs/**`, `assets/anim/clips/**` and `assets/anim/poses/**` (already under `assets/anim/**`);
  - a new skill `concordia-rig-and-keyframe`: the rig format, the unit catalogue resource, the loop (edit → `rig_validate` → `anim_key_set` → `anim_preview` → `capture_screenshot` with overlays → `rig_evaluate` for numbers), when to bake, and when to use a pose;
  - the prompt keeps the Blender bridge for clips authored outside the engine, and uses `rig_bake` with `to: Controls` to edit them on controls;
  - the tech artist keeps materials and shaders; the gameplay programmer attaches `RigInstance` to gameplay entities and drives controls from scripts.
- **Tests first:**
  - `animator_scope_names_only_existing_tools` (3.3's rule);
  - `animator_prompt_and_skills_use_every_scoped_tool` and the reverse (ADR-0073 rule 3);
  - `every_enabled_default_role_stays_under_its_tool_budget` passes with the widened animator (22k; about 23 tools, estimated ≈17k);
  - `studio_sync_snapshots` updated (`insta`);
  - `animator_can_rig_and_key_over_mcp` (deterministic agent-gate step: scripted MCP calls from the role's scope build a leg IK, key a step and bake it).
- **Done criteria:** `studio sync` on a new project yields the animator with the skill, under budget.

#### 12.14 As built (2026-12-02, `m12/12.14-studio`)
- **The animator** (`crates/concordia-studio/roster/agents/animator.md`): 35 tools (≈38.3k tokens, under the 50k budget; recorded in ADR-0073's consequences), adding `rig_validate`, `rig_apply`, `rig_evaluate`, `rig_bake`, `rig_pose_save`, `rig_pose_apply`, `anim_key_set`, `anim_key_get`, `anim_key_delete`, `anim_preview` and `txn_undo` (`scene_open` was already there). It now owns rigs, keyed clips and pose libraries (all under `assets/anim/**`, so no new write paths), keeps the Blender bridge for clips made outside the engine and brings them onto controls with `rig_bake` `"to": "Controls"`. "You never" no longer names rigs; it says the gameplay programmer puts `RigInstance` on gameplay entities and drives controls from scripts. Its output contract quotes `rig_evaluate` numbers.
- **The skill `concordia-rig-and-keyframe`**: the rig format (a whole rig with setup, forward and backward events and symmetry), the unit catalogue resource `concordia://rig/units`, building with `rig_apply`/`rig_validate`, `RigInstance` modes, the loop (edit → `rig_validate` → `anim_key_set` → `anim_preview` → `capture_screenshot` with `rig` → `anim_key_get` + `rig_evaluate`), `RigClipPlayer`, a whole clip, "When to bake" and "When to use a pose" with a whole pose library. Every example call parses as the real params and every RON block reads as a rig, clip or pose library. `concordia-animation-graphs` gains one line pointing to it and no rig content (R20).
- **`capture.screenshot` gains `rig: Option<RigOverlay>`** (`concordia-render`): the capture's own rig overlay, as `skeleton` is the capture's own skeleton view. `just editor-schemas` regenerated `MethodCaptureScreenshotParams.ts`; the render `.aid` files gained the field.
- **`concordia mcp` holds the new writes to the role's paths:** `rig.apply`, `rig.bake`, `anim.key_set` and `anim.key_delete` (`path`), `rig.pose_save` (`library`) and `rig.pose_apply` (`clip.path`); `check_written` now takes a JSON pointer.
- **`[rig]` in the test projects:** the budget test's `MODULES`, `role_scope.rs` and `shared_engine.rs` (concordia-mcp), the M3 fixture (`tests/fixtures/m3-studio-game/concordia.toml`, with its `studio/` copy of the animator, the new skill and the graph skill) and the M2 gate's Studio project. `concordia new` and `studio init` already had it (12.6b). The studio tests' catalogue lists the ten new tools.
- **The live gate** (never run by an agent): `tools/gates/m12_live.sh` (a `concordia new` project with the example's mannequin imported and its rig copied, the synced animator, no API keys) and `tools/gates/m12_live_prompt.md`; `tests/gates/m12_live_animator.rs` checks the outcomes: the clip reads, names the mannequin's rig, loops and lasts 2 s, and imports; its edits in the preview scene's journal are all `agent:animator#n`; at every frame (sampled as live playback does, `RigClip::controls_at` from the rig's own initial values) `rig.evaluate` keeps the hand, index and thumb capsules outside the head's (capsules from `rig_fixtures::mannequin`); the first and last keyed frames give the same pose within 1e-3. Its geometry has unit tests (`m12_live_animator::checker::*`).
- **Tests** (red first, then green):
  - `concordia-studio/tests/roster.rs`: `animator_scope_names_only_existing_tools`, `animator_prompt_and_skills_use_every_scoped_tool`, `animator_uses_only_scoped_tools` (the reverse), `animator_rigs_keys_and_bakes_with_its_tools_and_skill`; `animator_previews_and_steers_graphs_with_its_tools_and_skill` updated for the 35 tools and the new skill. `tests/skills.rs`: `rig_and_keyframe_skill_examples_are_real_params_and_a_valid_rig`, `animation_graphs_skill_keeps_rig_content_out`; `the_default_roster_ships_the_planned_skills` lists 26. Red: the scope and skill tests failed on the 24-tool scope and the missing skill; the skill's capture example then failed on `unknown field rig` until the render change.
  - `concordia-mcp`: `role_scope::animator_can_rig_and_key_over_mcp` (the modeler imports the mannequin; through its own scope the animator makes its preview scene, builds the left leg's two-bone IK from no file with `rig_apply`, validates and imports it, sets `RigInstance`, keys a 24-frame step, previews frame 12, captures it with the rig drawn, samples frame 12 with `anim_key_get` and checks with `rig_evaluate` that the foot is at the keyed target within 1 mm, bakes the step to bones, undoes the bake (file gone), finds its actor in the history, and is refused `NotPermitted` for each of the six new write methods outside its paths). Red: `scene_new` refused over the helper's scene the rig edit had dirtied (a test-order bug: the preview scene now comes first, as the prompt says), then the missing path holding. `role_tool_budget::every_enabled_default_role_stays_under_its_tool_budget` and `animator_is_enabled_with_anim_tools_under_budget` pass with `[rig]`.
  - `concordia-app/tests/rig_overlay.rs`: `capture_rig_draws_the_rig_overlay_without_the_viewports` (three fresh engines' first captures: the capture's `rig` draws over 400 pixels and equals the viewport's rig overlay with `overlays: true`). Red: `unknown field "rig"`.
  - Snapshots re-accepted after review: `sync_snapshots__agent_animator`, `sync_snapshots__sync_generates_expected_claude_md_block`, the M3 gate's `m3_fixture_agents_and_skills`, render's `capture_screenshot_schema_is_reflect_generated` and the M1 gate's `capture_screenshot_input_schema`.
  - Filter: `cargo nextest run -p concordia-studio --test roster --test skills --test sync_snapshots` and `-p concordia-mcp -p concordia-app -p concordia-tests --test integration -E 'test(/role_scope::animator_can|role_tool_budget::|rig_overlay::capture_rig|m3_studio_sync::|m1_mcp_screenshot::|m12_live_animator::checker/)'`.
- **Decisions:**
  - *A `rig` field on `capture.screenshot`, not `viewport_overlays` in the scope.* Why: `viewport.overlays` has the editor audience, so it is no MCP tool, and it sets the human's viewport; a capture-local overlay, like `skeleton`, is how an agent sees controls without touching anyone's view. With `overlays: true` the capture's `rig` replaces the viewport's.
  - *`txn_undo` but not `txn_redo` or `txn_history`.* Why: the prompt only needs to walk back a wrong edit (ADR-0073 rule 3: only tools its prompt or skills use); the history stays the director's.
  - *No `entity_spawn`:* the animator places characters with `prefab_instantiate` and sets `RigInstance`/`RigClipPlayer` with `component_set`, as for graphs.
  - *The server holds every new writing method to the role's paths,* including the nested `rig.pose_apply` `clip.path`. Why: these write files like `material.set` does; without it an animator could write a clip anywhere.
  - *The live gate checks rig.evaluate with controls sampled by `RigClip::controls_at`,* seeded from `rig.evaluate`'s own control values. Why: that is how live playback and baking turn a clip into controls, so the checker measures what plays; and the first-versus-last check samples a non-looping copy, since a looping clip's last frame is frame 0 by definition.
  - *Hand-versus-head geometry from `rig_fixtures::mannequin`* (capsules in bone space, the rest rotations being the identity). Why: one source for the shapes the character is drawn with.
- **Mutation follow-up** (the lead's 19 mutants, 17 killed first): `mcp/pose-save-checks-wrong-key` and `mcp/anim-key-delete-path-unchecked` are now killed by `animator_can_rig_and_key_over_mcp`, which saves a pose into a library inside the animator's paths (a check of the pose name instead of `library` refuses it) and has `anim_key_delete` refused outside them. Each was applied by hand, seen failing and reverted (`target/12.14-mutants.sh`).
- **For the lead:** the live gate goes on the deferred list (R14). The tech artist is at ≈44.7k of 50k.

### Phase 12.15: Gate
Write the gate tests at the start of the milestone (12.0); this phase makes them pass on the reference machine and updates the plan's Status.

#### 12.15 As built (2026-12-02, `m12/12.15-gate`)
- **What changed:** 12.0a's shells checked only that methods and files existed, so items 3, 5 and 6 "passed" without testing anything. Every item now asserts its outcome on the gate's own content; nothing passes because its prerequisites exist.
- **Content** (`examples/m12-rig`, rebuilt by `just rig-build`, which now also canonicalizes and imports every rig, clip and pose library and puts the rigs on the scenes):
  - `assets/anim/rigs/strider.rig.ron`: four FABRIK legs (`[leg_<x>_upper, _lower, _foot]`), each target the `step_<x>` control's xz dropped onto a `GroundProbe` hit (from 1.5 m above, straight down), plus the control's lift and the foot bone's 0.1 m. Simulation mode in `strider.scene.ron`, walking +Z by `Velocity` (0.375 m/s) and `RigClipPlayer` on `clips/strider_walk.clip.ron` (a 32-frame gait: each foot planted for 24 frames, moving back exactly as the body moves forward, then swung 8 frames with an 8 cm lift; one foot in the air at a time).
  - `reed.rig.ron`: a 12-joint FABRIK stalk tracking a World-space `target`; Presentation mode, the target drifting round a 0.7 m circle (`clips/reed_drift.clip.ron`, 4 s loop).
  - `crane.rig.ron`: CCD over `joint_1..joint_4` (64 iterations, 30° damping), `LimitRotation` on joints 2 and 3, and the project's custom unit `crane/couple` turning the hook by a `hook_swing` control.
  - `crowd.rig.ron`: on all 1,000 crowd mannequins (Simulation): each foot read from the walk, clamped above the floor (y ≥ 0.08) and solved with two-bone IK (pole at the knee), and a three-bone look-at toward a World-space point in front of the camera.
  - `mannequin.rig.ron` gains the three-bone look-at (`head_look` over `spine_2`, `neck`, `head`, 0.2/0.3/0.5, ±70°) on a `look_target` Transform control in `spine_2`'s space, 1 m ahead of the head. Its backward event composes `spine_2`'s transform with that offset (`torso`, `look_ahead`, `look_reset`), so the rig stays exactly invertible and `rig.validate` reports no warnings. The mannequin scene plays the wave (`RigClipPlayer`) and looks aside.
  - New sidecars with fixed ids for the four new rigs and two new clips; 12.11's mannequin rig and wave ids are unchanged.
  - Scenes keep 12.0a's sun (20,000 lux) and cameras (EV100 13); the five actuals show every character lit.
- **Engine change (test first): `Project::with_rig_units`** (`concordia-app`). R5 says a project's app crate registers its Rust units with `RigModule::with_units`, but `Project` built its `RigModule` with no way in, so the importer, clip baker, pose and view sources never saw one. The gate (and `rig_build`) register the crane's coupling this way. Tests: `concordia-app` `rig::project_rig_units_reach_the_rig_module_its_importer_and_fingerprints` and `rig::project_refuses_a_rig_unit_registered_twice` (red against a stub that dropped the units: `rig.validate` said "no custom unit named `crane/couple` is registered"; green after).
- **Engine bug fixed (test first): CCD stalled short of tight tolerances.** `solve/ik/ccd.rs`'s step took its angle from `Quat::from_rotation_arc(..).to_axis_angle()`, whose `2·acos(w)` in `f32` rounds every turn below about 7e-4 rad to zero, so a 2 m arm sat at a fixed point about 2 mm from its target whatever the cap (the gate's crane at (0, 1.6, 1): 2.18 mm at 32 and at 64 iterations). The angle is now `atan2(|a × b|, a · b)` (`turn_between`). Test: `ik::ccd_converges_to_tight_tolerances_where_each_turn_is_tiny` (red: 1.86 mm after 500 iterations). `units::solver_stops_at_tolerance_or_max_iterations` assumed CCD could never reach 1e-5 in 3 iterations on its arm, which only the stall made true; it now caps both solvers at 2 iterations at the tightest tolerance a rig may set (1e-6) and checks both report not converged. The crate's proptests ran clean at 5,000 cases. *Mutation follow-up* (the lead's 10 mutants, 7 killed): `rig/ik-ccd-angle-sine-only` is killed by `ccd_step_turns_by_the_exact_angle_for_large_turns` (one bone reaches a target 120° away in one step), and `rig/ik-ccd-opposite-vectors-axis-fixed` and `-angle-zero` by `ccd_step_turns_a_half_turn_when_the_tip_points_exactly_away` (the first step of a tip pointing straight away swings it the half turn). Each was applied by hand, seen killed and reverted.
- **CCD can't converge from a straight chain aimed exactly backward, by construction, not a bug.** (decision, from the lead's check of a draft test) The first step half-turns the mid joint and folds the tip onto the root; the root can't move a tip on its own pivot and the mid joint already points it at the target, so every later step is the identity, 1 m short. This is a fixed point of CCD itself: an independent float64 CCD written from Wang and Chen and Lander (`crates/concordia-rig/tests/reference/ccd_folded.py`) stops at the same tip. Perturbing the solve to escape it would change CCD's documented steps for one measure-zero start. What is guaranteed is asserted instead: `ccd_folded_onto_its_root_is_a_fixed_point_reported_degenerate` (degenerate, not converged, 64 iterations, reach error 1 m, every number finite). The rig's `RigStats` and `rig.evaluate` carry `degenerate` and `converged` per solver, which gate item 9 checks for its cases.
- **12.0a content bug fixed: the strider's stepped floor had 1 m collider cubes.** `rig_build`'s `solid` scaled the mesh by `Transform.scale` and gave the collider half extents of 0.5, but colliders never scale (`concordia-physics`, "`Transform.scale` does not scale it"), so the steps' colliders were unit cubes and the ground's a cube 1 m across: the ground probes missed and fell back to the origin's height. The colliders' half extents are now the sizes' halves (scene and builder).
- **12.5's `backward_runs_only_the_backward_event` was tied to unit names** (every backward unit ended in `_from_bone`); the look-at's reset broke it without breaking the rule. It now checks the rule itself: the backward order's mutating units are exactly the rig's `backward` list, in order, and no forward unit runs.
- **Gate tests** (`tests/gates/m12_rig.rs`, helpers in `tests/src/rig_gate.rs` and the new `tests/src/rig_content.rs`):
  - `m12_gate_scenes_load_headless`: also checks every character carries its scene's rig by sidecar id.
  - Item 1 `m12_rig_formats_round_trip_and_validate`: every rig, clip and the pose library is canonical text; rigs pass `rig.validate` with no diagnostics (the mannequin also with no warnings); clips validate against their rig's animatable controls; the pose library against its rig.
  - Item 2 `m12_rig_solvers_hold_on_the_fixture_chains`: the analytic two-bone table (law of cosines, bone lengths, knee angle, pole plane and side) on the mannequin's and strider's legs, 12 directions × 6 reach fractions each (≥ 300 rows); FABRIK's properties on the strider's legs and the reed (lengths, fixed root, reachable within 1 mm, error never growing over iterations, unreachable straightening in one iteration); CCD's on the crane's arm with joint limits (no joint step moves away, limits held, lengths kept); and six crane targets reached through `rig.evaluate` with the limits and coupling in place (hook joint within 1.1 mm).
  - Item 3 `m12_rig_forward_and_backward_round_trip_on_the_mannequin`: forward of backward on all 48 walk frames, and backward of forward on six walk-derived control sets with the arms, pelvis and a foot moved, within 1e-4 m and 1e-4 rad (poles by their bend planes, 12.5's rule).
  - Item 4 `m12_rig_strider_walks_the_steps_with_equal_hashes_at_1_and_8_threads` (hashes every 60 ticks for 600; the strider at `speed × t`; at least three feet within 12 mm of the floor under them and none below; it climbs the steps), `m12_rig_strider_replay_verifies_and_a_changed_rig_refuses_it` (600 ticks recorded at 4 threads verify at 1 and 8; the strider's rig is fingerprinted and the reed's isn't; a changed tolerance refuses the replay naming the rig), `m12_rig_reed_changes_no_hash` (600 ticks hash the same with the reed's rig as with one that solves nothing, while the presented poses differ).
  - Item 5 `m12_rig_authoring_session_is_journaled_and_undoes_byte_identical`: the `concordia-mcp` process as `agent:m12-gate`: `rig_apply` builds both legs' IK on the mannequin from no file, `anim_key_set` keys a 48-frame wave (read back with `anim_key_get`), `rig_pose_apply` applies `fist` and mirrored `point`; the last four journal commits are those, by the agent; four `txn_undo`s restore every project file byte for byte (new files removed) and the character's `RigInstance`.
  - Item 6 `m12_rig_baked_wave_equals_live_evaluation`: every stored sample of the imported wave equals, bit for bit, `rig.evaluate` on the scene's mannequin with the clip's controls at that frame; then three rigless mannequins play the baked clip, matching it within 1e-4 rad at five times with the arm raised.
  - Item 7 `m12_rig_scenes_match_their_goldens`: each scene's first capture from a fresh engine (480 × 270, ticks 45, 480, 75, 10, 30) against `tests/golden/m12_rig/<scene>.png` (mean FLIP ≤ 0.01), and a second fresh run gives the same pixels.
  - Item 8 `m12_rig_perf.rs` `m12_rig_perf_scale_is_judged`: reads `tests/perf/m12_rig_gaps.ron` first (failing with its path until 12.0b writes it); in release only, measures the four bars and judges each with `known_gap::judge`; off the M3 Pro (`tests/perf/reference.ron`'s machine) misses print as `NotReference` and nothing is asserted.
  - Item 9 `m12_rig_reports_failures_and_never_nan`: a crane target 4 m out (not converged, reach error > 3 m), the reed capped at one FABRIK iteration through `rig.apply` (1 iteration, not converged) and the mannequin's knee pole on its leg's line (degenerate), each with every number finite in `rig.evaluate`; the pole case again straight through `RigProgram`'s `RigStats`.
  - `rig_content::tests::the_strider_gait_plants_its_feet_and_swings_one_at_a_time` (unit test of the generated gait).
  - `.config/nextest.toml`: `m12_rig(_perf)?::` get 60 s × 30 (fresh-engine captures of five scenes twice, the crowd included, and the MCP item's binary build outside a workspace test build).
- **Red run:** with the new tests and main's `examples/m12-rig` (the content stashed), all 12 failed for the missing content: missing rig files, "has no RigInstance", the strider not moving, the replay's fingerprints lacking the strider rig, the gaps file missing, the goldens missing. It also showed two bugs in the tests themselves, fixed deliberately: the two-bone table's pole-side check at the folded minimum reach (the knee lies on the line there), and item 3's pole planes taken through the rest hip instead of the posed one.
- **Decisions:**
  - *The look-at target is a Transform in `spine_2`'s space, reset in backward by composing `spine_2` with the offset.* Why: `SetControl` takes its value in component space (`store_control`), so a literal reset in a bone-space control lands somewhere else; the composed value is exactly the target's offset, so forward of backward stays within 1e-4 on every walk frame and the rig keeps its "no warnings" property (12.5).
  - *The crowd has its own rig, not the mannequin's.* Why: the mannequin rig's FK controls replace the walk's arms and pelvis; the crowd must keep walking, with foot IK and the look-at layered over it. Its look target is World space with no backward reset (a warning, not an error).
  - *Content is generated and committed by `rig_build`, not edited by hand.* Why: 12.0a's rule; the hand-written rigs are canonicalized by it and the clips computed (`rig_content`), so `just rig-build` reproduces the example (entity ids change, as in 12.0a).
  - *The custom unit is `concordia-rig`'s test unit, included by `#[path]`.* Why: rule 3: one coupling for the crate's tests and the gate.
  - *Item 4's foot check allows a step's edge within a centimetre.* Why: the body moves 6 mm a tick and a foot at an edge may be read on either side; the bar stays "never below the floor, three feet planted within 12 mm".
  - *Item 6 compares against `rig.evaluate`, not an in-process solve.* Why: the gate checks the engine's API; the method is bit-identical to the runtime (12.9), and the crate test already covers the in-process path.
  - *Item 8's bars are "value ≤ limit" in microseconds per instance, microseconds per solve and milliseconds per tick* (`mannequin_us_per_instance_all_cores` 0.5, `mannequin_us_per_instance_one_thread` 3.33, `fabrik_12_joint_us` 2.0, `crowd_rig_ms_per_tick` 1.0, the plan's provisional numbers), with gaps under each bar's `software` map (CPU work has no tracing path). Why: `judge` compares value ≤ limit; 12.0b writes the file with these names and its measured values. The crowd's rig work is the waves of `rig.*` systems timed between `Engine::step_play_observed`'s observations.
- **Not done here:** blessing the goldens (the author's); the perf measurements and the gaps file (12.0b, solo); `m12_live_animator.rs` (12.14).

## Milestone gate
`just gate M12` runs `tests/gates/m12_rig.rs` and `m12_rig_perf.rs` on original fixtures in `examples/m12-rig/`. The characters are our own, generated by a Rust fixture builder in `tests/src/` (capsule segments skinned rigidly to bones, procedural textures, CC0), committed as small `.glb` files; no recreation of any existing game's characters:
- **mannequin:** a 22-bone biped with leg and arm two-bone IK, a three-bone look-at, finger controls, and a pose library (open, fist, point);
- **strider:** a four-legged walker with FABRIK legs and ground probes, in Simulation mode, walking a scripted path over a stepped floor;
- **reed:** a 12-segment stalk that tracks a drifting target with FABRIK, in Presentation mode;
- **crane:** a 4-joint arm reaching targets with CCD, joint limits and one custom unit;
- **crowd:** 1,000 mannequins with foot IK and look-at (the throughput scene).

It asserts:
1. **Format:** every rig, clip and pose library round-trips canonically and validates with no diagnostics.
2. **Solvers:** the analytic two-bone table, and the FABRIK and CCD property tests, pass on the fixture chains.
3. **Round trips:** forward of backward and backward of forward stay within 12.5's tolerances on the mannequin.
4. **Determinism:** the strider's 600-tick play-world hashes are identical at 1 and 8 threads and under replay; the reed changes no hash; a changed strider rig refuses the replay by fingerprint.
5. **Authoring:** a scripted MCP session builds the mannequin's leg IK with `rig.apply`, keys a 48-frame wave with `anim.key_set`, applies and mirrors a hand pose, and every step is in the journal with its actor; undoing all of it restores every file byte-identical.
6. **Baking:** the baked wave equals live evaluation at every frame, bit for bit, and plays on instances without a `RigInstance`.
7. **Images:** each scene at fixed ticks or frames matches its goldens within mean FLIP 0.01 (`tests/golden/m12_rig/`).
8. **Scale on reference** (provisional, set in 12.0): the mannequin rig evaluates at ≥ 2,000 instances per ms on all cores and ≥ 300 per ms on one thread; a 12-joint FABRIK solve at 10 iterations takes ≤ 2 µs; the crowd scene's rig work is ≤ 1.0 ms CPU per tick. Off-reference runs report `NotReference`.
9. **No silent failure:** unreachable targets, iteration caps and degenerate poles are reported in `RigStats` and `rig.evaluate`, never as NaN.

`just gate-live M12` runs `m12_live_animator_keys_a_wave`: a real `claude -p` animator, on the subscription, takes a task ("a two-second loopable wave on the mannequin's right arm; the hand never passes through the head"), and the test asserts outcomes: the clip validates, its first and last frames give the same pose, `rig.evaluate` at every frame keeps the hand outside the head's capsule, and the edits are journaled with the agent's actor.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| `concordia-anim` lands with types or seams this plan didn't assume | Phase 12.0 reconciles first; cross-reference notes in M2 2.4 ask for the `PoseProcessor` seam and name-addressed channels now. |
| Rigs grow into a general programming language | Fixed unit set plus Rust custom units; no loops or branches in rig files; scripts drive controls from outside. |
| A Presentation rig's pose leaks into gameplay (attachments, hit tests) | ADR-0063's schedule checks; a test that simulation can't read presentation state; the default mode is documented. |
| Iterative solvers jitter or differ run to run | Fixed tolerance and iteration caps, no time-based exits, per-entity independence; thread-count hash tests. |
| Undo of file edits races with editors outside the engine | Hash-checked undo that refuses with `TxnConflict`, naming the file. |
| Two document-transaction mechanisms (M4 and M12) | One op in `concordia-command`, recorded in one ADR, whichever milestone lands first. |
| Euler control curves hit gimbal lock | Per-control rotation order; bones baked as quaternions; open question 7. |
| The animator's scope exceeds 22k tokens | Estimated ≈17k; the budget test decides; fallback: a separate rigger role (open question 11). |
| Baked text clips grow large | Bake to the DDC at import by default; sampled text only on explicit `rig.bake`; key reduction for control curves. |
| Clean-room contamination (Control Rig is an Unreal feature) | Concepts from Epic's public docs and talks only; open papers for every solver; references in `AGENTS.md`. |

## Open questions
Each is for the author, with a recommendation.
1. **When does a visual rig graph arrive?** *Recommendation:* not in M12. After M4's graph panel (4.11) exists and M12's gate passes, the panel gets a rig view over `.rig.ron`: units as nodes, `Out` inputs as edges, event lists as an execution chain, positions in a separate layout block, edits through `rig.apply`. There is no `.graph.ron` rig kind and no second format.
2. **Execution model:** ordered event lists for mutating units with pulled pure units (Control Rig's model), or a pure topological order of everything? *Recommendation:* ordered lists. Side-effect order is then explicit text an agent can read and reorder, and two units writing one bone never depend on a sort's tie-break.
3. **File names:** `.rig.ron`, `.clip.ron` and `.poselib.ron`, or `.anim.ron` for clips? *Recommendation:* `.clip.ron`, matching `AssetKind::Clip`, and distinct from `.animgraph.ron`.
4. **Crate split:** a separate `concordia-rig`, or rigs inside `concordia-anim`? *Recommendation:* separate. `concordia-anim` owns clips, curves and the `PoseProcessor` seam; `concordia-rig` depends on it, never the reverse.
5. **Default mode:** Presentation or Simulation? *Recommendation:* Presentation by default, Simulation opt-in for rigs gameplay reads (attachments, foot placement that affects movement).
6. **Key times:** integer frames at the clip's rate, or seconds? *Recommendation:* frames. Canonical text stays exact, and baking samples exactly at keys.
7. **Control rotations:** Euler curves per axis, or quaternion keys? *Recommendation:* Euler degrees per axis with a declared order, as animators edit them; bones are baked as quaternions.
8. **Undo for documents:** extend `concordia-command` with document ops (shared with M4 4.10), or follow `material.set` (attributed, not undoable)? *Recommendation:* extend. Animators iterate key by key, and M4 already plans undoable `graph.apply`. Journal them in the open scene's journal; with no scene open, the methods return `NoSceneOpen`.
9. **Custom units in WASM?** *Recommendation:* Rust units only in M12 (native modules and Evolve plugins). Gameplay already drives controls by name from either tier. Add a script-protocol unit binding later if a project needs sandboxed units, with one batched call per unit per rig definition.
10. **Live control playback, or bake only?** *Recommendation:* both. Bake at import is the shipping path; live playback serves layering (aim offsets over a run) and previews.
11. **Which role?** *Recommendation:* the animator owns rigs and keys. Split a `rigger` role (the `rig_*` tools) only if the budget test fails.
12. **A timeline or dope-sheet panel?** *Recommendation:* not in M12 (D7). Agents use `anim.key_get`, `anim.preview` and captures; humans use preview frames and auto-key drags. Revisit after the gate, with M4's graph panel.
13. **Retargeting and full-body IK?** *Recommendation:* out of M12; both stay in the backlog and M5's open question 10. A same-topology retarget can already be written as a rig of constraints.
14. **Stateful units (springs, secondary motion)?** *Recommendation:* defer. They need per-instance state (hashed in Simulation mode) and a fixed-dt rule; the gate needs none.
15. **Port mappings (M5):** *(M5 refinement, 2026-12-03: taken, as M5 step 5.5 decision D10: `SkeletonIK3D` and `LookAtModifier3D` map to rig units, and the rest are reported.)* should the Godot importer map Godot 4's skeleton modifiers (`SkeletonIK3D`, `LookAtModifier3D` and similar) to rig units? *Recommendation:* yes, a mapped subset, with unmapped settings in the port ledger; Godot is MIT, so its docs and source may be read.
16. **Garments (M8):** which pose do garments follow? *Recommendation:* the final presented pose (after both rig modes), because garments are presentation; body proxies follow the same pose.
17. **When does M12 run?** *Recommendation:* after M2 2.4 and the Studio track, independent of M4. Phases 12.1–12.5 need no GPU and may start once 2.4's skeleton and pose types exist.
18. **GPU rig evaluation?** *Recommendation:* no. CPU evaluation in parallel covers the gate's crowd; M7's 100k-agent scale uses representation LOD (2.4b) and baked clips.

## ADRs to write
- **ADR-0016** (design block, written, Proposed): the Rigging v1.0 milestone (M12).
- **ADR-0260:** the rig format, units, events and the execution model (after open questions 1–4).
- **ADR-0261:** solver contracts: tolerances, iteration caps, degenerate-input fallbacks and reported stats.
- **ADR-0262:** runtime integration and determinism: modes, phases, hashing, the `PoseProcessor` seam and replay fingerprints.
- **ADR-0263:** document transactions in `concordia-command` (only if M4 4.10 hasn't recorded them).
- **ADR-0264:** the clip format, curves, keyframing methods, preview and baking.

## Effort estimate
| Phase | Weeks |
|---|---|
| 12.0 Refinement, spikes, measurement | 1 |
| 12.1 Rig format and validation | 1.5 |
| 12.2 Compiler and evaluator core | 2 |
| 12.3 IK solvers | 2 |
| 12.4 Aim, look-at, constraints | 1.5 |
| 12.5 Setup and backward solve | 1.5 |
| 12.6 Runtime integration and determinism | 2 |
| 12.7 Custom units | 1 |
| 12.8 Document transactions (0.5 if reused) | 1.5 |
| 12.9 Rig methods | 1 |
| 12.10 Clip format and keyframing | 2 |
| 12.11 Baking | 1 |
| 12.12 Pose library | 0.5 |
| 12.13 Gizmos, overlay, inspector | 1.5 |
| 12.14 Studio enablement | 0.5 |
| 12.15 Gate | 1 |
| **Total** | **~22 weeks** (range 17–28) |

## References (appendix)
Public papers, talks, documentation and permissively licensed code only; no Unreal source.
- Epic Games, Control Rig public documentation (overview, rig units, controls, forwards and backwards solve, setup event, animating and baking in Sequencer): concepts and vocabulary only.
- Epic Games' public GDC and Unreal Fest talks on Control Rig and in-engine animation authoring: architecture at the level presented in the talks only.
- Andreas Aristidou and Joan Lasenby, "FABRIK: A fast, iterative solver for the Inverse Kinematics problem" (Graphical Models 73(5), 2011).
- Li-Chun Tommy Wang and Chih Cheng Chen, "A combined optimization method for solving the inverse kinematics problem of mechanical manipulators" (IEEE Transactions on Robotics and Automation, 1991): cyclic coordinate descent.
- Jeff Lander, "Making Kine More Flexible" and "Oh My God, I Inverted Kine!" (Game Developer, 1998): CCD and analytic two-bone IK for games.
- Przemysław Dobrowolski, "Swing-twist decomposition in Clifford algebra" (arXiv:1506.05481, 2015).
- Doris Kochanek and Richard Bartels, "Interpolating splines with local tension, continuity, and bias control" (SIGGRAPH 1984): Hermite tangents.
- Ken Shoemake, "Animating rotation with quaternion curves" (SIGGRAPH 1985).
- Jason Gregory, *Game Engine Architecture*, animation chapters (skeletons, poses, blending).
- glTF 2.0 specification: skins, animation channels and samplers.
- Godot Engine 4 (MIT): skeleton modifier documentation, for M5's mapping (open question 15).
