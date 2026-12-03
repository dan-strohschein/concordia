# M13: Advanced Godot features
Status: Planned (ADR-0017); **Refined (2026-12-03, approved by the author)**; waves 1–4 below · Depends on: M2 (animation graphs 2.4.3, `anim.*` tools 2.4.4, the animator role 2.4.5, `SimRng` and replay 2.8); M5's AnimationTree import is the main consumer · Detail level: **Refined (Phase 13.0, 2026-12-03)** · Estimated effort: ~5 weeks (range 4–7), author plus agents

> Outline plan with phase breakdowns and test lists. Refine in phase 13.0, once 2.4.4 and 2.4.5 have landed: reconcile with `concordia-anim` and the `.animgraph.ron` format as built, settle the open questions, and set the gate's fixtures.

> **Cross-reference notes from M12's refinement (2026-12-02; M12 R16–R20).** M12 runs first and leaves M13 these pieces and rules, so neither milestone redoes the other's work:
> - **Curves (13.1):** M12 12.10a builds one `concordia-anim::curve` module: keyed scalar Hermite curves with `Auto` (clamped), `Flat` and `User(in, out)` tangents, holding outside the keys, with the glTF cubic sampler refactored onto the same basis. `FadeCurve::Curve(points)` should be a thin wrapper over it (points on 0..=1 with `User` tangents), not a new Hermite.
> - **Additive (13.3):** M12 makes `concordia-anim`'s per-bone blend public (`blend_transform`) and adds no additive pose op; 13.3 owns the additive API in `pose.rs`.
> - **Graph format and evaluator:** M12 changes nothing in `.animgraph.ron`, `graph.rs`, `graph_eval.rs` or `graph_player.rs` (its control clips play through a rig-side `RigClipPlayer`). Version 2 is M13's alone. Blending control clips inside graphs is a backlog item for after M13's version 2.
> - **Fixtures:** use M12's Rust skinned-`.glb` builder (`concordia-gen::write_glb` with skins and clips, `tests/src/rig_fixtures.rs`) instead of the Blender script, so CI needs no Blender.
> - **Order:** M13 runs after M12 (both edit the animator's roster entry, editor schemas and Studio snapshots), and before M5's AnimationTree phase.
> - **Stale dependency:** `anim.set_param` / `anim.travel` were dropped in 2.4.3 for `component.patch` with `world: "play"` (ADR-0075); 13.0 should use that.

## Refinement (Phase 13.0, approved by the author 2026-12-03)
This section supersedes the outline below wherever they differ. It is the result of reading the code as built (M2 2.4.3–2.4.5, M12), the sibling plans, and the Godot 4.7 class reference.

**Godot for the oracle.** The official prebuilt Godot **4.7.2** stable Linux binary (SHA-512 checked) lives at `target/toolchain/godot/4.7/godot`: git-ignored, user-level, never system-wide. **Never build Godot from source, and never put its source on the machine** (author, 2026-12-03: a local copy could be used for a task by accident). Semantics come from the class reference and the oracle's measured output. Where both are silent, a named file of Godot's MIT source may be read online; it is recorded in the crate's `AGENTS.md`, and never checked out or vendored.

**The reference port.** Its sources aren't on the Linux box. M2's plan records generic usage only (state machines, blend trees, `OneShot`, `TimeScale`, `Transition`, `TimeSeek`; some trees built in code). OQ2 is settled against class counts the author runs on the Mac.

### Amendment A1: match Unreal (the author's ruling, 2026-12-03; ADR-0282)
13.0's oracle found three differences between Godot 4.7 and M2's evaluator. The author ruled: **on every decision where engines differ, match Unreal** (public docs only, never its source). ADR-0282 records each point. It overrides the refinement below where they differ:
- **13.1:** `break_loop_at_end` defaults to `true` (Unreal measures remaining time within the current cycle).
- **New step 13.1b, `unreal-blend`** (after 13.1 merges, alone, before wave 2):
  - nlerp N-way graph blending (`blend_transform` stays slerp for rigs);
  - Unreal's `EAlphaBlendOption` fade shapes, with custom curves normalized and clamped to 0..1;
  - `AtEnd` fires when the time remaining in the cycle is ≤ `trigger_time` (default: the cross-fade);
  - oracle tick alignment for the switch-timing difference;
  - the v1 baseline re-recorded on purpose, with the diff reviewed;
  - ADR-0282's Consequences as built.
- **13.2:** a fade-out request blends out from the current weight, a second request during a blend-out is ignored, and abort stops at once (Unreal montages).
- **13.3b:** additive scale is multiplicative, base·(1 + w·(shot/ref − 1)), replacing 13.3a's Godot difference. The rotation order is unchanged (undocumented).
- **Kept as they are:** switch timing (advance by dt on the switch tick) and clamped blend amounts. Both are Godot by-design differences that the oracle lists.

### Gaps between the outline and the code (with evidence)
| # | Gap | Evidence | Resolution |
|---|---|---|---|
| G1 | `.animgraph.ron` has **no version field**; only the importer's `version()` returns 1. | `concordia-assets/src/anim_graph.rs:13-22`, `anim_graph_importer.rs:17` | ADR-0281 adds a top-level `version: u32`. A missing field means 1, read through a v1→v2 migration. |
| G2 | `FadeCurve::Curve` can't wrap `concordia-anim::curve::Curve`, because the dependency runs anim → assets. `FadeCurve` is `Copy + Eq`. | `anim_graph.rs:38-45`, `concordia-anim/Cargo.toml:16`, `curve.rs:103` | Assets holds plain `CurvePoint { x, y, left, right }`. `bind_node` builds a `curve::Curve` (Cubic, `Tangent::User(left,right)`), and `shape()` takes the bound curve. `FadeCurve` becomes `Clone + PartialEq`. No second Hermite (R16). |
| G3 | The outline's 13.1 tests `unit_curve_matches_hermite_between_points` and `curve_holds_outside_its_points` duplicate M12's curve tests. | `concordia-anim/tests/curve.rs:61` | 13.1 tests only the 0..=1 fade wrapper, its validation (x in 0..=1, increasing, finite) and the oracle. |
| G4 | Godot has **split** `fadein_curve` and `fadeout_curve` on OneShot; ours has one `curve`. | Godot 4.7 docs; `graph.rs:265` | v2 uses `fade_in_curve` and `fade_out_curve`. Migration copies v1's `curve` into both. |
| G5 | Every wrap of a looping clip sets `ended`. `Playback` has no `looping` flag, so `break_loop_at_end` can't be told apart. The v1 rule also covers **OneShot** (M2:1302) and Transition inputs, not just state transitions. | `graph_eval.rs:147-148, 20-27` | Add `Playback.looping`, plus `break_loop_at_end` on OneShot, `TransitionInput` and `StateTransition`. Migration writes `true` (OQ4). |
| G6 | Blend2/BlendN playback pass-through **already exists** but has no test. | `graph_eval.rs:171, 203-213` | 13.0 adds only `blend_playback_passes_through_like_godot`. |
| G7 | Auto-advance clashes with the persistent `select` int: the next tick would switch back. | `graph_eval.rs:275` | On an auto-advance, the evaluator writes the new index back to `AnimGraphPlayer.ints[select]`. `evaluate` already takes `&mut player` (`graph.rs:150`). |
| G8 | No anim code reads `SimRng`, and there is no fire counter. | `processors.rs:78-86`; `NodeState` `graph_player.rs:35-54` | `SAMPLE` declares `reads_resource::<SimRng>()`. `evaluate` receives `(seed, entity)`, and `NodeState` gains `fires` and `restart_in`. This follows the pattern in `concordia-ai/src/engine.rs:168,234`. |
| G9 | No additive op exists. M12's constraint offsets already compute `driver⁻¹·driven` and scale ratios. | `pose.rs:49`; M12 plan :552 | 13.3 adds the op in `pose.rs` on top of `blend_transform` (R17), reusing or sharing M12's offset math. |
| G10 | Validation names the transition only in message text; there is no column for expressions. | `anim_graph.rs:478-528` | Add `AnimGraphError::Transition { node, index, reason }` and `Expression { node, index, column, reason }`. |
| G11 | **Replay doesn't record play writes** (ADR-0075:18), so the gate crowd can't be steered by `component.patch`. | ADR-0075 | The gate crowd is steered by scene data: initial `triggers` and per-entity parameters in the scene file. Item 5 (the MCP session) uses patches but no replay. |
| G12 | Stale text: the dependency line still names `anim.set_param`/`anim.travel`, and the gate still says "Blender fixture script". | M13 plan :40, :93 | Fix: `component.patch` with `world: "play"` (ADR-0075), and M12's `concordia_gen::glb::write_glb_model` + `tests/src/rig_fixtures.rs` (R19). |
| G13 | New defaulted fields change canonical text: the writer writes defaults. This changes the insta snapshot, the `anim.inspect` schema snapshots and the generated editor types. | `anim_graph__character_canonical.snap`; `inspect_schema__*.snap`; `editor/ui/src/api/generated/AnimGraph*.ts` | Re-accept each with review in the step that causes it. 13.6 runs `just editor-schemas`. |
| G14 | Godot 4.7 OneShot also has `abort_on_reset`, which M2 left out without listing it. | Godot docs | Taken into 13.2. It is small, and its absence would be an "unmapped" report. |
| G15 | `tests/fixtures/anim/`, `tools/godot-oracle`, `just godot-oracle` and ADR-0280/0281 don't exist. | surveys | Created in 13.0, 13.1 and 13.5a. |

### Sibling milestones: overlaps resolved
- **M12 (done):**
  - R16: G2 and G3.
  - R17: 13.3 owns the additive op in `pose.rs`.
  - R18: v2 is M13's alone.
  - R19: fixtures come from `write_glb_model`/`rig_fixtures`, not Blender. The gate text is amended.
  - R20: M13 adds **no MCP tools**, so the animator stays at 35. `role_tool_budget` is re-run whenever the `anim_inspect` or `component_patch` schemas grow.
  - Expected snapshot re-accepts: `sync_snapshots__agent_animator`, `m3_fixture_agents_and_skills` / `m3s_agents_and_skills` (only if the skill text or description changes), and the M3 fixture's `studio/` copy of the graph skill.
- **M5:**
  - Its ADR-0048 banner lists only part of M13's features. The plans PR rewrites it to point at M13's feature table.
  - Requirements added to M5's AnimationTree phase:
    - Write `version: 2` and `break_loop_at_end` explicitly.
    - Map Godot's single `request` enum (`FIRE`/`ABORT`/`FADE_OUT`) onto our three triggers.
    - Resolve `TANGENT_LINEAR` curve points to slopes.
    - Map a clip's `RESET` track onto the additive reference (see Q7).
    - Report as unmapped any node OQ2 leaves out.
  - Its Unity `blend_trees_1d_2d` mapping would gain a target only if OQ2 takes blend spaces.
- **M2:**
  - The 2.4.3 open test → G6.
  - Event shares on the tick a shot ends (M2:1446/1458): 13.2 and 13.3b add event-share tests for abort, fade-out requests and additive.
  - The skill-examples test `animation_skill_examples_are_real_params_and_a_valid_graph` checks 13.6's v2 example.
- **Backlog:**
  - :96 "control clips blended inside graphs" is re-assessed after v2 lands (in 13.6). v2 reserves no clip-node variant, so the backlog row says what v2 changed.
  - :123 "curve assets": OQ3 stays inline, and the row records that one future curve asset format serves both VFX and graphs.
- **M7:** no M13 perf bars. A gap goes to 7.0i only if the gate crowd shows one.
- **M16:** no overlap. **M4:74** is a consumer note only.

### Open questions: decisions
- **OQ1 Ordering:** run M13 now, after M12 and before M5's AnimationTree phase. *Why:* M5 needs the target shapes.
- **OQ2 Wider scope:**
  - Recommended: take **`TimeSeek`** into M13 as step 13.7. M2 records that the port uses it; it is small (a `seek_request` float, −1 = none, cleared after use; `explicit_elapse`); and without it the port imports unmapped.
  - Backlog: blend spaces (1D/2D), `Add2`/`Add3`/`Sub2`, `Sync`, end states, nested and grouped machines, and `start`/`stop`/`next`.
  - The author's class counts from the port (run on the Mac, counts only) confirm this before wave 2. If they show a blend space or `Add2`, I'll add a step for it then and tell you.
- **OQ3 Shared curves:** inline only. The backlog row :123 notes one future curve asset format for VFX and graphs.
- **OQ4 Loop ends in v1 files:**
  - v1 files are migrated on read: OneShots, Transition inputs and `AtEnd` state transitions get `break_loop_at_end: true`, and `curve` becomes both fade curves.
  - v2 defaults to Godot's `false`. The writer always writes v2. **Changed in 13.1:** v2 defaults to `true` (author 2026-12-03: match Unreal; Unreal's automatic rule ends a looping state at each cycle); `false` is Godot's option, written explicitly by M5.
  - *Why:* one evaluator path, and v1 behavior is kept by data, not by branches. The gate proves it against baseline poses recorded **before** the change.
- **Q5 Version field form:** a top-level `version: 2`, where absent means 1. `deny_unknown_fields` stays. Importer version 2 re-imports caches. *Why:* the explicit-version precedent (`CLIP_VERSION`, `clip_text.rs:23`).
- **Q6 OneShot requests:** keep `request` (fire), and add optional `abort` and `fade_out_request` trigger parameters, as the outline has it. *Why:* triggers already have exact one-tick semantics. M5 maps Godot's enum request onto them.
- **Q7 Additive reference pose:** the skeleton's **rest pose**. Bones a clip doesn't animate stay at rest, so they add zero. The oracle confirms this against Godot with no `RESET` animation. A clip's `RESET` track is M5's to map.
- **Q8 Expression grammar (ADR-0280):**
  - Grammar: literals (bool, int, float), parameter names, `+ - * /`, unary `-`, `== != < <= > >=`, `&& || !`, and parentheses. No calls, members or assignment. At most 256 characters, depth 32.
  - Types:
    - Bool parameters and triggers are bool; a trigger is "fired this tick".
    - Int is i32 with wrapping arithmetic; float is f32.
    - int op float promotes to float; int/int truncates toward zero.
    - Bools only in `&& || !` and `== !=`.
  - Type-checked at import, with errors giving node, transition index and 1-based column.
  - At run time, int ÷ 0 makes the expression false for that tick, and `anim.inspect` reports `expression_error`. This matches Godot, where a failed `execute` doesn't advance.
  - An `Auto` transition needs both its `condition` and its `expression` (Godot).
- **Q9 Random restart delay:**
  - extra = `blake3(sim_seed ‖ entity id ‖ node index ‖ fires)` mapped to [0, 1) × `autorestart_random_delay`.
  - *Why:* it doesn't depend on thread order and replays exactly (ADR-0063). Godot's `randf` isn't reproducible, so the oracle covers only `random_delay = 0`.
- **Q10 Transition auto-advance and self:**
  - Auto-advance writes back the select int (G7) and wraps after the last input.
  - `allow_transition_to_self` + an optional `request` trigger restarts the current input (when the input has `reset`).
- **Q11 `anim.inspect`:** new read-only fields appear on `NodeReport`:
  - OneShot: `restart_in`, `fires`, `fading_out`;
  - transitions: the expression result or error;
  - Playback: `looping`.
  Each step re-accepts the inspect schema snapshot and re-runs `role_tool_budget`.
- **Q12 Curve tangents:** slopes (dy/dx), as Godot stores them in `.tres`. The docs say "degrees", so the oracle settles it in 13.0 and the step records it in ADR-0281.

### The Godot oracle (13.0)
- `tools/godot-oracle/`: a headless Godot 4.7 project (GDScript; MIT-safe, our own code).
  - It reads `tests/fixtures/anim/oracle/<case>.spec.json`: a small skeleton, keyed clips, a graph, and a per-tick parameter script.
  - It builds `Skeleton3D`, `Animation` and `AnimationTree` in code, steps with manual `advance(1/60)`, and writes `<case>.json`: bone translation, rotation and scale at fixed ticks.
- `just godot-oracle` regenerates the files using `GODOT_BIN` (default `target/toolchain/godot/4.7/godot`). The committed JSON is the truth, so **CI never needs Godot**.
- On the Rust side, `tests/src/anim_oracle.rs` loads the same spec, builds the clips with `write_glb_model` and a `.animgraph.ron`, evaluates it, and compares within 1e-4.
- 13.0 checks the harness against features that **already exist**: Blend2, a linear OneShot fade, AtEnd and xfade. A harness bug can't then hide behind a new feature.
- Each later step adds its own specs. If Godot isn't installed yet, a step commits a spec with **hand-computed** values that cite the Godot source lines read. Regenerating then swaps in the oracle values, and any difference is investigated, never loosened.

### Steps and waves (≤4 implementers per wave; tests listed first)
Branches are `m13/13.<n>-<slug>`, one PR each, based on `main`.

**Wave 1 (parallel; disjoint files):**
- **13.0 `godot-oracle`:** the tool, the recipe, the spec format, the Rust harness, the existing-feature oracle cases, and `blend_playback_passes_through_like_godot`. Tests: `oracle_harness_matches_godot_on_existing_features`, `oracle_spec_roundtrips`, `blend_playback_passes_through_like_godot`. It records the Godot files read in `concordia-anim/AGENTS.md`.
- **13.1 `animgraph-v2`:** ADR-0281 written; `version`; the v1→v2 migration; `FadeCurve::Curve` with `CurvePoint` and binding to `curve::Curve`; split OneShot curves; `Playback.looping`; `break_loop_at_end` on OneShot, TransitionInput and StateTransition; importer v2; `AnimGraphError::Transition`.
  - Tests, written first: `v1_graphs_keep_their_sampled_poses` (baseline JSON recorded from `main` **before** any code change, for `tests/fixtures/character/` and both Lamplight graphs), `v1_files_migrate_with_break_loop_at_end_true`, `unit_curve_fade_wraps_the_anim_curve`, `curve_fades_match_godot_oracle`, `bad_curves_are_errors_naming_the_node`, `break_loop_at_end_waits_for_the_loop_end_only_when_set` (state machine, OneShot and transition input), `animgraph_v2_roundtrips_canonical` (insta, reviewed).
- **13.3a `additive-pose`:** the additive op in `pose.rs`, with a mask, on `blend_transform`. Tests: `additive_adds_the_offset_from_rest` (hand-computed T/R/S), `additive_at_zero_weight_is_the_base`, `additive_respects_the_mask`.
- **13.5a `expressions`:** `concordia-assets::anim_graph::expr` (lexer, parser, AST, type check, evaluator) and ADR-0280 written. Tests: `expressions_parse_the_adr_0280_grammar`, `expressions_are_type_checked` (unknown parameter, bool/number mismatch, a syntax error with its column), `expression_evaluation_is_exact_and_deterministic` (int, float and promotion rules; ÷0), `expressions_reject_over_long_or_deep_input`.

**Wave 2 (after 13.1 merges; each rebases before labelling):**
- **13.2 `one-shot`:** `abort`, `fade_out_request`, `abort_on_reset`, `autorestart` with its delay and random delay, the `SimRng` plumbing, and the `NodeState` fields. Tests: `abort_stops_the_shot_at_once`, `fade_out_request_fades_from_now_over_fade_out`, `autorestart_replays_after_its_delay`, `abort_cancels_a_pending_restart_but_fire_resumes_it`, `random_restart_delay_is_deterministic_across_thread_counts_and_replays`, `one_shot_requests_match_godot_oracle`, `abort_and_fade_out_event_shares`.
- **13.4 `transition-extras`:** auto-advance (with write-back), transition to self, and its request trigger. Tests: `auto_advance_moves_to_the_next_input_after_one_play_and_wraps`, `auto_advance_with_break_loop_at_end_ends_a_looping_input`, `transition_to_self_restarts_only_when_allowed`, `transition_extras_match_godot_oracle`.
- **13.5b `machine-expressions`:** `StateTransition::expression` wired to 13.5a; import errors carry the column. Tests: `advance_expression_gates_an_auto_transition`, `expression_errors_name_node_transition_and_column`, `expression_transitions_match_godot_oracle`.
- **13.7 `time-seek`** (if OQ2 confirms): a `TimeSeek { input, seek_request }` node. Tests: `time_seek_seeks_once_then_plays_on`, `time_seek_matches_godot_oracle`, `negative_seek_request_is_idle`.

**Wave 3:**
- **13.3b `additive-mix`:** `OneShot.mix: Blend | Add` wired to 13.3a. Tests: `additive_one_shot_adds_the_shots_offset_to_the_base`, `additive_matches_godot_oracle`, `additive_event_shares`.
- **13.6a `docs-studio`:** after 13.3b merges, it rebases and gives its examples `mix: Add`.
  - Content: the agent guide's graph section, the `concordia-animation-graphs` skill (widened; M12's rig skill untouched), a new reviewed skill snapshot, crate `AGENTS.md` (Godot files read), `just editor-schemas`, and review of the Studio snapshots in `tests/gates/snapshots/` and the m3s snapshots.
  - The backlog row :96 is re-assessed.

**Wave 4:**
- **13.6b `gate`:** `tests/gates/m13_godot_graphs.rs` plus fixtures in `tests/fixtures/anim/m13/`.

### Milestone gate (amended)
`just gate-tests M13` runs every `m13_*` test, on our own rigs from `tests/src/rig_fixtures.rs` (the mannequin) and `write_glb_model`. No Blender and no game content.
1. **Format:** every fixture round-trips canonically at v2. Every v1 file (`tests/fixtures/character/`, `examples/m2-lamplight/anim/*`) migrates and samples the baseline poses 13.1 recorded, within 1e-6.
2. **Semantics:** each feature's fixture matches its oracle JSON within 1e-4.
3. **Determinism:** a 100-character crowd uses autorestart with random delays, expressions and auto-advance. It is steered only by scene data (G11). Its hashes are identical at 1, 3 and 8 threads, and `replay.run` of its recording passes.
4. **Errors:** each invalid fixture's import error names its node, and for expressions the transition and the column.
5. **Agents:** an MCP session (modelled on `m12_rig_authoring_session_…`) imports a graph that uses every new feature, steers it with `component_patch` (`world: "play"`), steps it with `sim_step`, and reads the expected states and the new fields through `anim_inspect`.

Gaps use `known_gap::judge` with a GateGaps RON, and their fixes go to M7. No bar here is perf. **Goldens:** the gate is pose-numeric, so I expect no images and the "M13 animation graph goldens" artifact stays empty. The lead says so at the end, and creates it only if a step produces an image. The live gate is never run by an agent.

## Goal & context
M2 2.4.3 built native blend graphs and state machines (`.animgraph.ron`) with Godot 4's `AnimationTree` semantics as the compatibility target, and deliberately left out the Godot features that nothing in M2 needed (M2 plan, 2.4.3 As built):
- `AnimationNodeOneShot`: the **abort** and **fade-out** requests, **autorestart** (with its delay and random delay), and the **additive** mix mode;
- `AnimationNodeTransition`: per-input **auto-advance**, **transition to self**, and per-input **break loop at end**;
- `AnimationNodeStateMachineTransition`: **advance expressions** and **break loop at end** (2.4.3 treats every wrap of a looping state as its end);
- **`Curve` resources** for fades and cross-fades (2.4.3 has `Linear` and `Smooth` only).

M13 adds them, so a Godot project's animation trees (M5's AnimationTree import, and the reference port's characters) map onto `.animgraph.ron` without "unmapped" reports for these features. Agents author them as text, as they do the rest of the graph.

**Clean room.** Godot is MIT-licensed open source: its documentation and source may be read for semantics (ADR-0006, `docs/clean-room.md`). We still implement from the semantics and write our own code; each crate's `AGENTS.md` records the Godot classes and files read. Running a Godot 4 binary headless to produce oracle values (phase 13.0) is allowed.

## Scope / Non-goals
**Scope**
- The features above, with Godot 4's documented behavior, in `.animgraph.ron` (format version 2) and `concordia-anim`'s evaluator.
- Validation for every new field, errors naming the node (and transition index or expression column).
- Determinism: everything at the fixed step in `FrameEnd`; random restart delays derived from hashed state, never from thread order.
- Docs: the agent guide, the animator skill (`concordia-animation-graphs`, 2.4.5), crate `AGENTS.md`, editor schemas.

**Non-goals**
- Godot's A* travel weighted by editor graph positions (our text has no positions; 2.4.3 chose fewest transitions with deterministic ties).
- Godot nodes 2.4.3 never had (blend spaces, `Add2`/`Add3`/`Sub2`, `TimeSeek`, `Sync`, end states, nested and grouped machine types, `start`/`stop`/`next` playback calls): see open question 2.
- A general scripting language in advance expressions (ADR-0280 fixes a small grammar).
- The Godot importer itself (M5).

## Dependencies (what must already exist, from which milestone)
- M2 2.4.3: `AnimGraph`, `read_animgraph` / `write_animgraph`, `AnimGraphImporter` v1, `BoundGraph`, `AnimGraphPlayer`, `AnimGraphState`, `anim.sample` in `FrameEnd`, play-world writes (ADR-0075).
- M2 2.4.4: `anim.inspect` (to report read-only one-shot outputs such as `active`). Parameters and travel requests are set with `component.patch` and `world: "play"` (ADR-0075; `anim.set_param` / `anim.travel` were dropped in 2.4.3).
- M2 2.4.5: the animator role and its graph skill, which this milestone extends.
- M2 2.0 / 2.8: `SimRng` and replay checkpoints (the autorestart delay's randomness must replay).

## Crates, modules & directories (created / touched)
- `crates/concordia-assets`: `anim_graph.rs` (new fields, `Curve`, the expression AST and its parser, validation), `AnimGraphImporter` version 2.
- `crates/concordia-anim`: `graph.rs` and `graph_eval.rs` (the new behavior), `graph_player.rs` (`NodeState` fields: restart countdown, transition-to-self request, loop counts), tests.
- `tools/godot-oracle/` (new, optional): a Godot 4 headless project that plays fixture graphs and writes sampled values to committed JSON; CI never needs Godot.
- `tests/fixtures/anim/`, `tests/gates/m13_*.rs`, `docs/guides/agents-engine-api.md`, the Studio animator skill, `editor/ui` generated schemas.

## Phases
### Phase 13.0: Refinement and the Godot oracle
- **Objective:** reconcile with 2.4.3–2.4.5 as built, settle the open questions, and pin Godot's behavior where its documentation is ambiguous.
- **Deliverables:** the refinement in this plan; `tools/godot-oracle` (a Godot 4.x headless project and a `just godot-oracle` recipe) producing `tests/fixtures/anim/oracle/*.json` for each feature's fixture graph; the test 2.4.3 left open for playback pass-through (`Blend2` reports `b`'s playback above 0.5, `BlendN` its heaviest input's).
- **Tests first:** `blend_playback_passes_through_like_godot` (an `AtEnd` transition over a `Blend2` fires when the heavier input ends).
- **Done criteria:** each later phase has oracle values or hand-computed values for its tests; open questions answered or deferred in writing.
- **As built, 13.0 (the Godot oracle, `m13/13.0-godot-oracle`):**
  - `tools/godot-oracle/` (our GDScript: `oracle.gd`, `graph_case.gd`, `curve_case.gd`; README with the spec format; AGENTS.md with the class reference pages used), `just godot-oracle [case]` (`run.sh`; `GODOT_BIN`, default the 4.7.2 binary; fails clearly without it). Reruns give the same bytes.
  - `concordia_tests::anim_oracle`: spec and output types (validated), the `.glb` built with `write_glb_model` and imported by the glTF importer, the graph through `write_animgraph`/`read_animgraph`, played with `BoundGraph::evaluate` at 1/60, compared within 1e-4 (q ≡ −q). `CONCORDIA_ORACLE_DUMP=<dir>` writes the engine's samples for investigation.
  - 12 cases in `tests/fixtures/anim/oracle/` (spec + Godot JSON): Blend2 (ramp, filter, rotation axes, out-of-range amount), BlendN, OneShot (linear fades), TimeScale (including backwards), Transition (xfade, a non-reset input), StateMachine (Immediate xfade on a trigger, AtEnd over a non-looping state, travel), the G6 pass-through for Blend2 and BlendN, and `curve_tangent_units`.
  - Tests: `anim_oracle::oracle_spec_roundtrips`, `anim_oracle::oracle_harness_matches_godot_on_existing_features`, `anim_oracle::oracle_curve_tangents_are_slopes` (integration binary, `test(/anim_oracle/)`); `blend_playback_passes_through_like_godot` (`concordia-anim --test graph`).
  - **Q12 settled: Godot 4.7.2 stores `Curve` tangents as slopes (dy/dx)**, not degrees: a Hermite reading them as slopes matches `Curve.sample` to ~1e-7 (as degrees it misses by ~0.1), and `curve::Curve` with `Tangent::User(left, right)` reproduces Godot's samples within 1e-4. 13.1 wraps it with no conversion; ADR-0281 records it.
  - **Known differences** (`known_differences.ron`, judged by `known_gap::judge`; engine unchanged, for the lead to place):
    1. Switch timing: on the tick a Transition switches, a OneShot fires or a state machine transitions, Godot plays the entered input from time 0 (no delta) and starts the fade at 0; concordia-anim advances both by dt that tick. Godot therefore runs one tick behind after each switch (two after an AtEnd chain); its one-shot fade-in uses the shot's time before the tick's advance. Cases `transition_xfade` (0.40), `state_machine_immediate_at_end` (0.94), `one_shot_linear_fade` (0.66). This touches every 13.x timing oracle.
    2. Rotation blending: Godot accumulates rotations as deltas from the rest, rest · Π slerp(1, rest⁻¹·qᵢ, wᵢ); we slerp in parent space. Equal only when the rotations share the rest's axis. `blend2_rotation_axes` (0.016); BlendN's nlerp sum differs slightly even on one axis: `blend_n_weights`, `blend_n_playback_pass_through` (2e-4).
    3. Godot doesn't clamp `blend_amount` (it extrapolates); we clamp to 0..=1. `blend2_amount_out_of_range` (0.97).
  - **Decisions:**
    - The spec's `graph` is the `.animgraph.ron` serde shape in JSON (clip names for references), so the Rust side deserializes it into `AnimGraph` and later fields (13.1's) pass through with their defaults; the GDScript reads the fields it knows. *Why:* one description for both sides, convertible by construction, and no coupling to struct literals that 13.1 changes.
    - The harness binds through the glTF importer (`AssetDb` in a temp dir) rather than hand-built `ClipData`. *Why:* "as the engine does" includes the import; it stays in milliseconds.
    - The oracle primes the tree with `advance(0)` before tick 1 and sends each Transition its first request then. *Why:* Godot's first process after activation ignores its delta and a Transition plays no input until requested; neither is graph semantics, and without the prime every case would be one tick off from the start.
    - Godot `Blend2`/`OneShot` use `sync = true`. *Why:* concordia-anim always advances both inputs (and the base under a shot); sync mode is a non-goal, so the oracle matches our rule instead of reporting it.
    - BlendN maps to a chain of Blend2 with amounts wᵢ / (w₀ + … + wᵢ). *Why:* Godot has no N-way blend; the chain gives each input its normalized weight and the heaviest input's playback.
    - Clip lengths sit off the tick grid (length × 60 not an integer within the case). *Why:* at an exact boundary f32 (ours) and f64 (Godot) time can wrap on different ticks, a false difference.
    - The G6 cases switch to a state holding one pose, so they compare only the switch tick, not the entry-timing difference above.
    - Differences are their own cases with a reason, never a looser bar. *Why:* the brief's rule; each stays visible until fixed (judge fails once one passes).
    - After 13.1 (v2) merged, the specs carry `version: 2` and OneShot's `fade_in_curve`/`fade_out_curve`; the GDScript maps `{"Curve": [points]}` to a Godot `Curve` and gives `break_loop_at_end` the format's default `true` (ADR-0281) unless the spec sets it. Godot's output didn't change (no 13.0 case depends on loop ends). The known differences stand for 13.1b to re-judge under ADR-0282.

### Phase 13.1: Unit curves
- **Objective:** Godot `Curve` resources for one-shot fades, transition-node cross-fades and state machine cross-fades.
- **Deliverables:** `FadeCurve::Curve(points)` (each point: `x`, `y`, left and right tangents) evaluated as Godot's cubic Hermite between points, holding the end values outside them; validation (x in 0..=1 and strictly increasing, finite values, at least one point); `Linear` and `Smooth` unchanged.
- **Tests first:** `unit_curve_matches_hermite_between_points` (hand-computed values at four progress points, unequal spacing), `curve_holds_outside_its_points`, `curve_fades_match_godot_oracle`, `bad_curves_are_errors_naming_the_node`, `animgraph_v2_roundtrips_canonical` (insta, reviewed).
- **Implementation notes:** curves are inline in the node in M13 (open question 3: shared `.curve.ron` assets).
- **As built, 13.1 (`.animgraph.ron` version 2, `m13/13.1-animgraph-v2`):**
  - **Baseline first:** `crates/concordia-anim/tests/graph_v1_baseline.rs` played four v1 graphs on `main`'s unchanged evaluator and committed every bone's TRS, every 4 ticks over 300 ticks of a fixed parameter script, to `tests/fixtures/anim/v1-baseline/*.json`. The graphs: the fixture character, both Lamplight graphs, and `loops.animgraph.ron` (AtEnd from looping states, a looping one-shot, a transition node over the character's clips). `v1_graphs_keep_their_sampled_poses` compares within 1e-6, and the ignored `record_v1_baseline` must never be re-run to pass a change.
  - **Format** (`concordia-assets`): `AnimGraph.version` (`ANIMGRAPH_VERSION = 2`; text without it is 1, other values are errors); `anim_graph_migrate.rs` (v1 → v2 as a JSON rewrite before schema check and deserialization); `FadeCurve::Curve(Vec<CurvePoint { x, y, left, right }>)`; `OneShot { fade_in_curve, fade_out_curve, break_loop_at_end }` replaces `curve`; `break_loop_at_end` on `TransitionInput` and `StateTransition`; `AnimGraphError::Transition { node, index, reason }`; importer version 2; `AnimNode` gains `deny_unknown_fields`.
  - **Evaluator** (`concordia-anim`): `Fade` (bound curve: `Linear`, `Smooth`, `Curve(curve::Curve)`), `Input`, `Edge.break_loop_at_end`; `Playback { looping }` with `ends` and `remaining_until_end`; `NodeState.looping`.
  - **Tests:** `v1_graphs_keep_their_sampled_poses`, `v1_files_migrate_with_break_loop_at_end_true`, `bad_curves_are_errors_naming_the_node`, `animgraph_v2_roundtrips_canonical` (new snapshot `character_v2_canonical`; `character_canonical` re-accepted with `version: 2` and the new default fields), `unit_curve_fade_wraps_the_anim_curve`, `break_loop_at_end_waits_for_the_loop_end_only_when_set`. `curve_fades_match_godot_oracle` (with the overlap and equal-ramp tie cases) moved to step 13.1b, which reworks fade curves and their oracle alignment (lead, 2026-12-03).
  - **Decisions:**
    - *Migrate the JSON, not the types.* The RON is converted against the v2 schema (unknown v1 fields pass through untyped), the three changed fields are rewritten, and then the usual schema check runs. *Why:* this avoids a second copy of every graph type to keep in step. A v1 file that uses a v2 field is an error asking for `version: 2`, so the version is never inferred from fields (ADR-0281).
    - *In-memory graphs are always version 2* (`validate` rejects other values; `Default` is 2). *Why:* one evaluator path, and a writer that can't emit a stale version.
    - *Overlapping one-shot fades:* the lower ramp wins and is shaped by its own curve. *Why:* with equal curves it is bit-for-bit v1's `curve(min)`, which the baseline proves. The 13.0 oracle spec includes an overlapping case with different curves; if Godot differs, follow Godot and record why here.
    - *A looping shot without `break_loop_at_end` has infinite remaining time:* no fade-out and no end. *Why:* Godot's remaining time for a loop that doesn't break is unbounded; 13.2's `abort` and `fade_out_request` stop such shots.
    - *A transition input's flag doesn't change the node's playback.* It is bound for 13.4's auto-advance, and a machine above uses its own transition's flag. *Why:* Godot's transition node passes its input's time info up unchanged.
    - *`NodeState.looping`* carries last tick's loop flag to `AtEnd`. *Why:* the flag is per edge and decided the tick after the end. The cost: graph state hashes change.
    - *Tangents are slopes (dy/dx)* (Q12; the lead approved). If 13.0's Godot `Curve` case shows degrees, the binding and ADR-0281 change then.
    - *Ties between equal fade ramps go to the fade-in curve* (`overlapping_fades_tie_goes_to_the_fade_in_curve`). *Why:* `w_in ≤ w_out` keeps v1's `curve(min)`. The 13.0 oracle spec includes this tie with different curves, and Godot decides it.
    - *Mutation follow-up:* `graphs_in_memory_must_be_version_2`, plus refusal cases for v2 fields on v1 transition inputs and state transitions (in `v1_files_migrate_with_break_loop_at_end_true`), pin the version check and `reject_v2`. 13.0 (#338) confirmed that Godot 4.7.2 stores `Curve` tangents as slopes.
    - *`break_loop_at_end` defaults to `true`* on OneShot, TransitionInput and StateTransition. *Why:* author 2026-12-03: match Unreal; Unreal's automatic rule ends a looping state at each cycle. This is also v1's behavior, so migration now writes `true` on every state transition too (it matters only for `AtEnd`). `false` is Godot's default and stays available; M5 writes it explicitly. `at_end_switch_mode_waits_for_clip_end` is unchanged, and `break_loop_at_end_waits_for_the_loop_end_only_when_set` covers `false`. The `character_v2_canonical` snapshot was re-reviewed: unchanged, because the writer emits every field.

- **As built, 13.1b (Unreal blend semantics, ADR-0282, `m13/13.1b-unreal-blend`):**
  - **Blending** (`concordia-anim::pose`): `PoseBlend` (`new(bones)`, `add(&Pose, weight)`, `finish()`) is the N-way graph sum: translations and scales weighted and summed, each quaternion flipped into the running sum's hemisphere, one normalize at the end, weights not renormalized. `Pose::nlerp_toward(to, w, mask)` is the two-way form (bones outside the mask keep `self`'s), replacing the private `blend_toward`. Blend2, the one-shot mix and every cross-fade (transition node and state machine) call it; `BlendN` is one `PoseBlend` sum (the private `weighted_sum` is gone). `blend_transform` (slerp) is unchanged and now only the rig's.
  - **Fades** (`concordia-anim::fade::BoundFade`, replacing the private `Fade`): `bind(&FadeCurve)`, `weight(x)`. `FadeCurve` gains `HermiteCubic`, `Cubic`, `Sinusoidal`, `QuadraticInOut`, `CubicInOut`, `QuarticInOut`, `QuinticInOut`, `CircularIn`, `CircularOut`, `CircularInOut`, `ExpIn`, `ExpOut`, `ExpInOut` (closed forms in ADR-0282 point 4). Progress is held to 0..1 and every weight is clamped to 0..1, custom curves included.
  - **AtEnd** (ADR-0282 point 6): `StateTransition.trigger_time: Option<f32>` and `trigger_seconds()`; `Edge.trigger`; `NodeState.remaining: Option<f32>`; `Playback::near_end(edge)`: an `AtEnd` edge fires when last tick's end counted, or when at most its trigger time was left in the state's cycle. Validation: finite, and only on `AtEnd` (`AnimGraphError::Transition` names the machine and index); `trigger_time` is a v2-only field for migration.
  - **Tests** (red first: `target/13.1b-red*.log` in the worktree): `nlerp_blend_is_a_normalized_weighted_sum`, `nlerp_aligns_signs_to_the_running_sum`, `nlerp_toward_is_a_two_way_sum_that_keeps_masked_out_bones`, `nlerp_rejects_bad_inputs`, `nlerp_with_no_weight_keeps_the_first_rotation_and_sums_to_zero`, `rig_blend_transform_is_unchanged` (`concordia-anim/tests/nlerp.rs`); `fade_shapes_match_their_closed_forms`, `custom_curve_output_is_clamped`, `a_bad_custom_curve_does_not_bind` (`tests/fade.rs`); `blend_n_is_one_n_way_sum`, `at_end_fires_a_crossfade_before_the_end` (`tests/graph.rs`); `trigger_time_errors_name_the_node_and_transition`, `every_fade_shape_round_trips` (`concordia-assets/tests/anim_graph.rs`). Re-specified for nlerp: `blend2_at_half_weight_is_normalized_average_pose` (a quarter is now 21.598°, not slerp's 22.5°) and `blend_n_clamps_weights_and_aligns_hemispheres` (was `blend_n_normalizes_weights_…`).
  - **Decisions:**
    - *`Smooth` stays, and `HermiteCubic` is a second variant with the same shape.* *Why:* the reflection derive refuses serde aliases, and renaming `Smooth` would change every written file and the v1 migration for no gain.
    - *BlendN weights are clamped to 0..=1* (they were only clamped to ≥ 0 and then normalized). *Why:* ADR-0282 point 2 (Unreal alphas are clamped), and without renormalization a weight above 1 would extrapolate scale. All-zero weights still play the first input in full, as M2 did. *Why:* a zero sum has no pose; the first input is the least surprising.
    - *A sum with no rotation weight keeps its first input's rotation.* *Why:* a zero quaternion can't be normalized.
    - *Sign alignment is to the running sum, not to the first input.* *Why:* ADR-0282 point 1; it differs when the first input has weight 0 (`nlerp_aligns_signs_to_the_running_sum`).
    - *`AtEnd` also fires on an end that counts* (as in 13.1), so a trigger time of 0 behaves exactly as before. *Why:* a loop's wrap leaves almost a whole cycle remaining, so "remaining ≤ 0" alone would never fire for it.
    - *`trigger_time` is refused on non-`AtEnd` transitions.* *Why:* it would silently do nothing.
    - *Fade shapes reuse `tween::ease`* for the sine, power and circular families; the exponential ones are written out. *Why:* no duplicate easing code; Godot's tween exponentials carry ±0.001 offsets that don't reach exactly 0 and 1.
    - *Mutation follow-up (50 of 56 killed at e461864c):* `nlerp_toward_weights_the_target_by_w`, `a_rotation_sum_with_no_weight_keeps_the_first_inputs_rotation`, `a_filtered_blend2_leaves_bones_outside_the_filter_at_its_first_input`, exact endpoint asserts in `fade_shapes_match_their_closed_forms`, and 13.0's `blend_playback_passes_through_like_godot` (BlendN's heaviest input, on main after the rebase) cover four survivors. Two were equivalent and their code was removed: `take`'s `remaining = None` (the entered state always plays on the same tick and overwrites it before any `AtEnd` check; the teleport's reset stays, since `choose` runs after it), and `BoundFade::weight`'s endpoint pins (every closed form is exactly 0 at 0 and 1 at 1, which the test now asserts with `assert_eq!`).
  - **The oracle** (`concordia_tests::anim_oracle`, after 13.0 merged): `SampleSpec.align: Vec<AlignSpec { from, to, lag }>` compares Godot's tick t with the engine's t − lag inside each window (validated: inside the run, `1 ≤ lag < from`, no overlap); `GraphSpec::engine_tick`, `check_graph`. New cases `switch_alignment` (a pure one-tick switch lag, aligned to 0) and `curve_fades` (OneShot with split custom curves that overlap, the exact 0.5 tie at 1/64 s ticks, and a custom-curve Transition; aligned two ticks for the one-shot and one for the transition). `graph_case.gd` accepts `HermiteCubic`. `known_differences.ron` re-judged: every entry is "by design (ADR-0282 point n)" with its measured value; `blend2_amount_ramp` (0.00101), `blend2_filter` (0.00020), `blend_playback_pass_through` (0.00159) are new under point 1 and `blend_n_weights` rose to 1.118 (unnormalized weights, points 1 and 2). Tests: `oracle_alignment_removes_the_switch_tick`, `curve_fades_match_godot_oracle`; `oracle_harness_matches_godot_on_existing_features` now also asserts every entry cites ADR-0282.
    - *Decision: the 13.0 switch-timing cases stay listed, not aligned.* *Why:* their outgoing inputs keep moving through the cross-fade, so Godot lags on the incoming input only and no tick lag fits (`transition_xfade` aligns at lag 1 only on 75..99). The alignment is for cases built for it.
    - *Decision: `curve_fades`' remaining differences are by design.* *Why:* after the tie Godot keeps the fade-in curve and drops the shot at its end, where the engine follows the lower ramp so the weight never jumps (point 8, 13.1's rule); and Godot shapes a cross-fade by the outgoing weight, 1 − c(1 − p), where Unreal's curve gives the incoming weight c(p) (point 4). The test checks both Godot readings against those closed forms within 1e-4, so neither is a guess.

### Phase 13.2: One-shot requests and autorestart
- **Objective:** Godot's full one-shot request set and its autorestart.
- **Deliverables:** optional `abort` and `fade_out_request` trigger parameters on `OneShot` (abort stops the shot now; fade-out fades it over `fade_out` from now); `autorestart`, `autorestart_delay` and `autorestart_random_delay` (the shot replays after the delay plus a random extra; abort cancels the pending restart, a later fire restarts it); `NodeState` keeps the countdown.
- **Tests first:** `abort_stops_the_shot_at_once`, `fade_out_request_fades_from_now_over_fade_out`, `autorestart_replays_after_its_delay`, `abort_cancels_a_pending_restart_but_fire_resumes_it`, `random_restart_delay_is_deterministic_across_thread_counts_and_replays`.
- **Implementation notes:** the random extra is a hash of (the play world's `SimRng` seed, entity id, node index, fire count) mapped into 0..=`autorestart_random_delay`, so it never depends on evaluation order and replays exactly (ADR-0063).
- **As built, 13.2 (`m13/13.2-one-shot`):** `AnimNode::OneShot` gains `abort` and `fade_out_request` (optional trigger parameters), `abort_on_reset` (default false), `autorestart` (false), `autorestart_delay` (1.0) and `autorestart_random_delay` (0); validation names the node and the field (unknown or non-trigger parameter, negative or non-finite delay). The v1 migration writes `abort_on_reset: true` and lists the six fields as version 2 only. `NodeState` gains `fires`, `restart_in: Option<f32>` and `fading_out: Option<f32>` (the weight a requested fade-out started from; `fade` counts its seconds), all covered by `sanitize`/`fits`. `GraphSeed { sim, entity }` (public) is `BoundGraph::evaluate`'s new second argument; `anim.sample` declares `reads_resource::<SimRng>()` and passes the world's seed and the entity. `anim.inspect`'s `NodeReport` gains `fires`, `restart_in` and `fading_out` (bool). Tests: `concordia-anim/tests/one_shot.rs` (the seven listed below plus `random_restart_delay_is_seeded_by_world_entity_node_and_fire`, `a_corrupt_one_shot_state_is_reset_not_trusted`), `concordia-assets/tests/anim_graph_one_shot.rs` (defaults, errors, migration), and the engine-level `random_restart_delay_is_deterministic_across_thread_counts_and_replays` in `concordia-app/tests/anim.rs` (six characters, 600 ticks, 1/3/8 threads, `replay.run` matching all 11 checkpoints) plus `random_restart_delay_depends_on_the_sim_seed` (one saved scene, the same entity, sim seeds 7, 7 and 8). `fade_out_request_fades_from_now_over_fade_out` was renamed `fade_out_request_fades_from_the_current_weight_over_fade_out` (Amendment A1). Semantics were measured on the Godot 4.7.2 binary with a throwaway probe (not committed): abort, fade-out, autorestart timing, abort-on-reset.
  - **Decisions:**
    - **One request per tick, abort over fade-out over fire.** Why: Godot's `request` is one enum, so it can't express two at once; the order picks the strongest stop.
    - **A fade-out request blends from the weight the shot has on the request tick (after that tick's advance), scaled by the fade-out curve of the remaining fraction: w = min(natural, w₀ · shape(1 − fade/fade_out)).** Why: ADR-0282 point 8 (Unreal's montage stop; Godot jumps back to 1, measured). Taking the min with the shot's own fade-out keeps a request near the end from raising the weight, so the shot reaches 0 at its end without a pop. A second request is ignored, a zero fade-out stops at once, and a request with nothing playing starts nothing.
    - **A fade-out request with nothing playing cancels a pending replay, and the end of a requested fade-out arms autorestart; a fire during a fade-out plays the shot again from its start.** Why: measured in Godot 4.7.2 (`time_to_restart` reset by the request; re-armed at the fade's end; fire restarts with a new fade-in).
    - **Abort stops at once without arming autorestart, and clears a pending replay; autorestart stays on, so the next fire's end arms it again.** Why: the brief and Godot (measured).
    - **`abort_on_reset`, defined:** a *reset* is the node's parent restarting it (a state machine or transition entering it with `reset`, a travel teleport, or an outer one-shot's fire). On a reset, a shot fading out on request stops either way; a playing shot stops when `abort_on_reset` is true and otherwise carries on where it was (its shot input isn't reset); the base restarts; `fires` and a pending replay are kept, and the countdown resumes on the reset tick. Why: each point measured in Godot 4.7.2 (its reset clears a fade; a pending `time_to_restart` survives). Godot doesn't count down on the reset tick; we do, by the switch-timing convention (ADR-0282 point 3). The v2 default is Godot's false (a montage also survives graph resets in Unreal); v1 files migrate with true, since v1's reset always stopped the shot.
    - **Autorestart timing:** `restart_in = delay + extra` is set on the tick the shot ends; each later tick starts the replay if `restart_in ≤ 1e-4`, else subtracts |dt|. A 0.5 s delay after a shot ending on tick 4 replays on tick 9 (start time 1.0 s under our convention that a started node advances by dt on its first tick), as Godot's `time_to_restart -= dt; if < 0` does. The 1e-4 s tolerance keeps f32 drift (~1e-6 over a second of 1/60 steps) from moving the replay a tick.
    - **The random extra** is `random_delay × u`, u = the first 24 bits of blake3(SimRng seed (32 bytes) ‖ entity UUID (16 bytes) ‖ node index (u32 LE) ‖ fires (u32 LE)) / 2²⁴, in [0, 1). `fires` counts starts (fires and replays), so each play draws once. Why: Q9; the 24-bit mapping is `SimRng::next_f32`'s. Worlds without a `SimRng` draw from an all-zero seed.
    - **Event shares:** shares are the blend weight on every tick of a requested fade-out; on the tick it ends the shot's share is 0 (its events are dropped) and the base's is 1. On an abort tick the shot isn't played, so only the base raises, at share 1. A filtered one-shot's base keeps share 1 (the M2 rule).
    - **Oracle:** `tests/fixtures/anim/oracle/one_shot_requests.spec.json` (random delay 0; Godot's `randf` isn't reproducible) and `one_shot_requests_match_godot_oracle` (`tests/integration/anim_oracle.rs`). `graph_case.gd` maps `abort` → `ABORT` and `fade_out_request` → `FADE_OUT` (one request per node and tick, as ours) and copies `abort_on_reset` and the autorestart settings. The fade-out request comes at full weight, where Unreal's "from the current weight" and Godot's "from 1" agree. After 13.1b the clips hold constant poses (the arm one rotation in both, as rotation mixing is 13.1b's), so the switch timing (ADR-0282 point 3) is a pure lag and `sample.align` removes it: a fire is two ticks behind in Godot, and so are its natural fade-out, re-arm and replay; a requested fade-out is one tick behind; the abort is exact. The case matches within 1e-4 and has no `known_differences.ron` entry.
    - **Inspect:** `anim::inspect_reports_a_fade_out_request_and_the_replay_countdown` (`concordia-app`) checks `fading_out: true` one tick into a requested fade-out (with `fade` = 1/60), `restart_in` = 5.0 exactly when the fade ends, and 5.0 − 6/60 six ticks later.

### Phase 13.3: Additive mix mode
- **Objective:** `OneShot`'s `mix: Add` (Godot's `MIX_MODE_ADD`, "similar to AnimationNodeAdd2").
- **Deliverables:** an additive blend in `concordia-anim`: the shot's difference from the rest pose (translation offset, rotation `rest⁻¹ · shot`, scale ratio), weighted and applied on top of the base pose, respecting the filter.
- **Tests first:** `additive_one_shot_adds_the_shots_offset_to_the_base` (hand-computed translation, rotation and scale), `additive_at_zero_weight_is_the_base`, `additive_matches_godot_oracle`.
- **Implementation notes:** Godot computes additive animation against the animation's own reset pose; 13.0 confirms whether the rest pose is the right reference for imported clips.
- **As built, 13.3a (the additive pose op, `m13/13.3a-additive-pose`):** `Pose::add_offset(&mut self, shot, reference, weight, mask) -> Result<(), AnimError>` and the per-bone `add_transform(base, shot, reference, w)` in `concordia-anim/src/pose.rs` (exported). Per bone: the offset `shot − reference` (translation and scale differences, rotation `reference⁻¹ · shot`) is scaled by `blend_transform(no offset, offset, w)` and applied as translation `base + w·Δt`, rotation `base · slerp(1, reference⁻¹·shot, w)` (normalised), scale `base + w·Δs`. The mask reads as in `blend_toward` (a bone past its end is left out). A non-finite weight is `AnimError::Weight` (new variant), a shot or reference of another length `AnimError::PoseSize`; a refused call changes nothing. Weights outside 0..=1 are allowed (Godot's `AnimationNodeAdd2` amplifies above 1 and inverts below 0). Tests (`concordia-anim/tests/additive.rs`, all hand-computed): `additive_adds_the_offset_from_rest`, `additive_at_zero_weight_is_the_base`, `additive_respects_the_mask`, `additive_of_the_reference_is_the_base`, `additive_refuses_poses_of_other_sizes`, `additive_refuses_a_non_finite_weight`.
  - **Decisions:**
    - **Scale adds a weighted difference, `base + w·(shot − ref)`, not the outline's ratio `base · lerp(1, shot/ref, w)`.** Why: Godot's class reference (`AnimationNodeAdd2`, `AnimationNodeOneShot.MIX_MODE_ADD`) gives no formula, so per the clean-room rule one MIT file was read online, `scene/animation/animation_mixer.cpp` (4.7.2-stable, `AnimationMixer::_blend_process`): its mixer accumulates position *and scale* as `init + Σ w·(sample − init)`, with `init` the bone rest for `Skeleton3D` bones. A ratio would miss 13.3b's oracle whenever a scale differs from 1. Ratio and difference agree when the reference scale is 1 and the base scale is 1. Zero reference scales need no special case (no division).
    - **Rotation is `base · slerp(1, ref⁻¹·shot, w)` (the offset on the right, in the bone's local frame).** Why: with the offset defined as `ref⁻¹·shot` (so `shot = ref · offset`), applying it on the right is the consistent inverse (`base = ref` gives back `shot` exactly), and it matches Godot's mixer, whose rotation accumulation is relative to the rest rotation (`interpolate_via_rest`; the internals of that helper live in another file, not read). The test separates the two orders (they differ in the sign of x). 13.3b's oracle case confirms it, and 13.3b carries the order into ADR-0281.
    - **The reference is the caller's pose (the skeleton's rest pose, Q7)**, passed in, not looked up, so the op stays a pure pose function and 13.3b decides where the rest pose comes from.
    - **No helper shared with `concordia-rig`'s `constraint_offset`/`goal`.** Why: the rig's maintain-offset math has different semantics: scale is a *ratio* (Maya-style constraints), `Parent` offsets are affine (`driver⁻¹ ∘ driven`, coupling the channels), each kind computes one channel, and it validates through `OrientError` (invertible scales). Only the translation difference and `a⁻¹·b` coincide, each a one-line glam expression; a shared helper would couple Godot's additive semantics to constraint semantics. The weighted part does reuse `blend_transform` (R17).
    - **In place on the base (`&mut self`), like `blend_toward`**, so 13.3b's evaluator can apply it where it blends today; validation happens before any bone changes.
- **As built, 13.3b (the additive mix, `m13/13.3b-additive-mix`):** `MixMode { Blend (default), Add }` in `concordia-assets` and `AnimNode::OneShot.mix`, a version 2 field (`anim_graph_migrate.rs`'s V2-only list refuses it in v1 text, naming the node; v1 one-shots read as `Blend`, and canonical text writes `mix: Blend` explicitly, so the `character_canonical` and `character_v2_canonical` snapshots gained that one line). `BoundGraph::bind` binds a one-shot's mix as `Mix::Blend` or `Mix::Add { reference }`, the skeleton's rest pose taken once there; the one-shot applies its shot with `Pose::nlerp_toward` or `Pose::add_offset` at the fade weight with its filter mask, the fades and `break_loop_at_end` unchanged. An additive shot's base keeps share 1 for clip events (as a filtered base does); the shot's share is its weight. `anim.inspect`'s `NodeReport` gains `mix: Option<MixMode>` (one-shots only); the `anim_inspect_result` schema snapshot was re-accepted after review (the field and the `MixMode` definition only). The oracle: `graph_case.gd` sets `MIX_MODE_ADD` for `mix: "Add"`, and two cases: `additive_one_shot` (every scale 1) and `additive_one_shot_scale` (unequal rest, base and shot scales). Tests: `additive_scale_is_multiplicative` (in `concordia-anim/tests/additive.rs`), `additive_one_shot_adds_the_shots_offset_to_the_base`, `additive_one_shot_respects_its_filter`, `additive_event_shares`, `blend_one_shot_at_partial_weight_respects_its_filter` (`concordia-anim/tests/additive_one_shot.rs`), `inspect_reports_each_one_shots_mix` (`concordia-app/tests/anim.rs`, added for the mutant sweep), `mix_is_validated_and_migrates_from_v1` (`concordia-assets/tests/anim_graph_mix.rs`), `additive_matches_godot_oracle` (`tests/integration/anim_oracle.rs`).
  - **Decisions:**
    - **Scale is Unreal's multiplicative `base · (1 + w·(shot/ref − 1))` per component (ADR-0282 point 7), replacing 13.3a's difference.** Why: the author's ruling (match Unreal). 13.3a's tests `additive_adds_the_offset_from_rest` and `additive_respects_the_mask` had their hand-computed scales changed on purpose ((2.5, 3.25, 4.5) → (3, 3.375, 8) and (3, 3.5, 5) → (4, 3.75, 12)): a semantics change by ADR, not a weakened test. The op still goes through `blend_transform` (R17): the offset's scale is now the ratio, and the no-offset scale is 1.
    - **A zero reference-scale component counts as a ratio of 1 (that axis keeps the base's scale).** Why: there is no ratio to scale by, and an error would refuse the whole pose every tick inside the evaluator (where the call can't fail) for one degenerate rest; NaN or infinity would poison the pose. A rest scale of exactly 0 isn't a usable bone anyway.
    - **The rest pose is bound once per one-shot at `bind`**, not looked up per tick. Why: the brief's no-per-tick-allocation rule; the bound graph is already tied to its bind skeleton (filter masks are per joint of it), so the same skeleton supplies the reference.
    - **The mix is applied in one place (`Mix::apply`) where the one-shot blended before**, and the event-share rule reads `keeps_base`. Why: keeps the change local to the mix path, so 13.2's one-shot request changes rebase cleanly.
    - **Two oracle cases, not one.** Why: `known_differences.ron` is per case; `additive_one_shot` (scales 1, where Godot and Unreal agree) must match within 1e-4 and does (aligned two ticks from the request, ADR-0282 point 3); `additive_one_shot_scale` is listed `by design (ADR-0282 point 7)` at 7.0 (Godot's hip scale.z 5 = 4 + (1.5 − 0.5) against the engine's 4·3 = 12). `additive_matches_godot_oracle` also checks that case's translation and rotation within 1e-4 with scales masked, and at every tick that Godot's scale is the difference and the engine's the ratio, at the weight read from Godot's translation.
    - **The rotation order `base · (ref⁻¹·shot)` is confirmed by the oracle** (the shot turns about X, the base about Y, the rest about Z; the case matches within the bar).
    - **`graph_case.gd` builds each rest as `Basis(rotation) * Basis.from_scale(scale)`** instead of `Basis(rotation).scaled(scale)`. Why: `scaled` scales along the parent's axes, which mixed a non-uniform rest scale into the rotation (first measured as a 2.876 scale where 3 was due). Every earlier case has unit rest scales, and regenerating them all gave identical bytes.

### Phase 13.4: Transition node extras
- **Objective:** Godot `AnimationNodeTransition`'s per-input auto-advance and break-loop, and transition to self.
- **Deliverables:** `TransitionInput::auto_advance` (after the input plays once, move to the next, wrapping after the last) and `break_loop_at_end`; `allow_transition_to_self` with an optional `request` trigger (an int parameter can't signal "the same value again"; firing the trigger restarts the current input when it resets).
- **Tests first:** `auto_advance_moves_to_the_next_input_after_one_play_and_wraps`, `break_loop_at_end_ends_a_looping_input_for_auto_advance`, `transition_to_self_restarts_only_when_allowed`.
- **As built, 13.4 (`m13/13.4-transition-extras`):**
  - Format (`concordia-assets`): `TransitionInput::auto_advance` (default false); the `Transition` node's `allow_transition_to_self` (default false) and `request: Option<String>` (a Trigger parameter). Version 1 text using any of them is refused, asking for `version: 2`. New `AnimGraphError::Input { node, index, reason }`: an input naming a missing node, or the same node as an earlier input. A `request` that isn't a Trigger is a node error naming `request`.
  - Evaluation (`graph_eval.rs`): `transition` is split into `switch_input`, `restart_input` and `auto_advance`. After the current input plays, if it auto-advances, no cross-fade runs, and its end that counts (`Playback::ends` / `remaining_until_end` with the input's `break_loop_at_end`, from 13.1) is within `xfade`, the node asks for `(current + 1) mod n`: it writes the index to `select` (G7) and to `NodeState.pending`, and switches next tick. A transition to self (the `request` trigger fired, or a lone input advancing to itself) with `allow_transition_to_self` ends any cross-fade and restarts the input if it resets; without it, nothing happens.
  - Write-back: `Eval` collects int writes; `BoundGraph::evaluate` stores them in `AnimGraphPlayer.ints` (it already takes `&mut player`). `anim.inspect`'s `NodeReport` gains `pending` (the input asked for, by name).
  - Tests: `concordia-anim` `graph_transition` (`auto_advance_moves_to_the_next_input_after_one_play_and_wraps`, `auto_advance_writes_the_select_parameter_back`, `auto_advance_with_break_loop_at_end_ends_a_looping_input`, `transition_to_self_restarts_only_when_allowed`); `concordia-assets` `anim_graph` `transition_extras_are_validated_naming_the_node_and_input`; `concordia-app` `anim` `auto_advance_writes_select_and_inspect_reports_the_pending_input`. Re-accepted snapshots: `anim_graph__character_canonical`, `anim_graph__character_v2_canonical`, `inspect_schema__anim_inspect_result`.
  - Oracle (`transition_extras`, after 13.0 merged): `graph_case.gd` maps `auto_advance` and `allow_transition_to_self`, and sends a `request` trigger as a request for `current_state`. When Godot switches on its own, its `current_index` becomes the case's `select`, mirroring the write-back; the other cases' output is byte-identical. `transition_extras_match_godot_oracle` (`concordia-tests` integration) checks two things:
    - Ticks 1–50 match within 1e-4, so the auto-advance asks on Godot's tick.
    - The whole case matches within 1e-4 with no known difference (after 13.1b, using its `sample.align`). The clips hold their pose over their first 0.05 s and over the tail a cross-fade plays out; `a` returns to its start, so its wrap is invisible. So nothing outgoing moves through a switch, and ADR-0282 point 3's switch timing is a pure lag: one tick after the a→b switch and after the `select` at tick 130, two after the auto-advance to c. The restarts at ticks 70 and 140 show their held start at lag 0.
  - **Decisions:**
    - **Auto-advance fires when remaining ≤ `xfade` (or the input's end counts this tick), not only at the end.** Why: Godot's `_process` does this (the docs are silent; `animation_blend_tree.cpp` was read, as recorded in `concordia-anim/AGENTS.md`). It is also ADR-0282 point 6's Unreal rule for `AtEnd` (trigger time = the cross-fade), so the fade completes as the input ends. The `ends` clause covers a looping input with no fade, whose remaining time after a wrap is a full cycle.
    - **The switch happens on the next tick, through the written-back `select`.** Why: Godot sets its own `transition_request` and takes it on the next process. Our machine's `AtEnd` also acts on last tick's end. Writing `select` makes the request ordinary state that gameplay can see and override, so there is no second switch path.
    - **`NodeState.pending`** records the asked-for input. Why: a lone input advancing to itself can't be signalled through `select`, and `anim.inspect` reports it. A sanitize check keeps it in range.
    - **A self request with `reset: false` still cuts a running cross-fade.** Why: this is Godot's behaviour (it clears the fade before checking `reset`). Godot defines the feature, and Unreal has no equivalent.
    - **Self-restart advances by dt on the request tick**, as every switch does (ADR-0282 point 3). Godot's start at 0 is the known difference that the harness aligns for.
    - **Writes are applied after evaluation and aren't visible to other nodes that tick.** Why: this keeps evaluation order-independent. Every reader of `select` sees the new value next tick.
    - **No auto-advance during a cross-fade** (Godot), so a fade is never interrupted by its own destination's advance.

### Phase 13.5: State machine extras
- **Objective:** advance expressions and break-loop-at-end on state machine transitions.
- **Deliverables:**
  - `StateTransition::expression`: a condition over graph parameters in the small grammar ADR-0280 fixes (literals, parameter names, `+ - * /`, comparisons, `&& || !`, parentheses), parsed and type-checked at import, with errors naming the node, the transition and the column. An `Auto` transition needs its `condition` and its `expression` (when present) to hold, as in Godot.
  - `StateTransition::break_loop_at_end`: an `AtEnd` transition from a looping state fires at the end of a loop only when set (Godot's behavior; see open question 4 for 2.4.3 files).
- **Tests first:** `advance_expression_gates_an_auto_transition`, `expressions_are_type_checked_at_import` (unknown parameter, bool-number mismatch, a syntax error with its column), `expression_evaluation_is_exact_and_deterministic` (integer and float rules fixed), `break_loop_at_end_waits_for_the_loop_end_only_when_set`.
- **As built, 13.5a (the expression module and ADR-0280, `m13/13.5a-expressions`):**
  - `concordia_assets::anim_graph_expr`: `Expr::parse` (lexer and recursive-descent parser; `Node { column, kind }`), `Expr::check(&parameters) -> CheckedExpr` (type rules, unknown names with `did_you_mean`), and `CheckedExpr::eval(&impl ParamValues) -> Result<bool, EvalError>`. ADR-0280 is written in full: the EBNF, the precedence table, the type rules, evaluation, errors and limits.
  - Tests (`crates/concordia-assets/tests/anim_graph_expr.rs`): `expressions_parse_the_adr_0280_grammar` (with a reviewed insta snapshot of two full trees and their columns), `expressions_are_type_checked`, `expression_evaluation_is_exact_and_deterministic`, `expressions_reject_over_long_or_deep_input`, and the proptest `well_typed_expressions_never_panic_and_evaluate_the_same_twice` (run once at 5000 cases).
  - **Decisions:**
    - *A sibling module `anim_graph_expr`, not `anim_graph::expr`:* 13.1 edits `anim_graph.rs` in parallel, and a submodule would need a line there. 13.5b can re-export it.
    - *`check` returns a `CheckedExpr` rather than `()`:* the type check lowers the tree into one arena per type with promotions explicit, so `eval` is total over well-typed programs, checks no types per tick and allocates nothing (it runs per character per tick).
    - *No existing parser reused:* `concordia-assert` parses a language of units, selectors and temporal operators without arithmetic or int/float types, and `concordia-scene`'s lexer reads scene text; sharing either would couple unrelated languages and their messages.
    - *Comparisons don't chain* (`a < b < c` is a syntax error): left-to-right chaining would compare a bool with a number, so the parser says what to write instead.
    - *Two comparison levels (`== !=` looser than `< <= > >=`), as in C:* with chaining refused this differs from Godot's single level only for `a < b == c < d`, which Godot rejects as a type error.
    - *Depth is the tree's height (parentheses add none):* it bounds evaluation's recursion, which is what the limit protects. A chain of 33 `||` terms is therefore too deep.
    - *Names are `[A-Za-z_][A-Za-z0-9_]*`:* graph names may contain `-`, which an expression can't tell from minus; such a parameter must be renamed to be used. `nan`, `inf` and `infinity` (any case) are refused as non-finite literals.
    - *The least int literal is written `-2147483647 - 1`:* `-` is always the unary operator, so a literal is at most `i32::MAX`.
    - *A parameter with no value is `EvalError::MissingParameter`, not a default:* the caller (the player, in 13.5b) owns the defaults.
    - *Float ÷ 0 follows IEEE (±inf or NaN), as Godot does;* only int ÷ 0 is an error.
    - *Mutant `promoted-operands-swapped` (check.rs) is equivalent:* it promotes the same two operands to the same two floats and changes only the order they are pushed into the float arena, which no result depends on.
- **As built, 13.5b (advance expressions on state machine transitions, `m13/13.5b-machine-expressions`):**
  - Format: `StateTransition::expression: Option<String>` (v2 only: a v1 file using it is asked for `version: 2`; the writer writes `expression: None`, like `condition`). `StateTransition::checked_expression(&parameters) -> Result<Option<CheckedExpr>, ExprError>` is the one parse-and-check, used by validation and by binding. `check_machine` reports a bad expression as `AnimGraphError::Expression { node, index, column, reason }`.
  - Runtime: `Edge` holds the `CheckedExpr` (compiled at bind). Each tick, before choosing, the machine evaluates the expression of every `Auto` transition out of the current state into `NodeState::expressions: Vec<ExpressionResult { transition, value, error: Option<ExpressionError> }>` (cleared and refilled, so no allocation once warm). An `Auto` transition is taken only when its condition and its expression hold. An int ÷ 0 (`ExpressionError::DivisionByZero { column }`) is false for that tick.
  - `GraphParams<'a>` (new, public): the player's values over the graph's defaults, implementing `anim_graph_expr::ParamValues`. `Eval`'s `float`/`int`/`fired`/`condition` now read through it, so defaults are resolved in one place.
  - `anim.inspect`: `NodeReport::expressions: Vec<ExpressionReport { transition, from, to, expression, result, expression_error }>` on state machines.
  - Tests: `concordia-assets/tests/anim_graph_expressions.rs` (`expression_errors_name_node_transition_and_column`, `a_parameter_named_with_a_dash_cant_be_used_in_an_expression`, `a_version_1_file_cant_use_an_expression`, `advance_expressions_roundtrip_in_canonical_text`); `concordia-anim/tests/graph_expressions.rs` (`advance_expression_gates_an_auto_transition`, `condition_and_expression_must_both_hold`, `travel_ignores_advance_expressions`, `division_by_zero_is_false_and_reported`); `concordia-anim/tests/graph_expression_alloc.rs` (`expression_evaluation_allocates_nothing`, `a_machine_taking_expression_transitions_allocates_nothing_per_tick`, a counting global allocator); `concordia-app/tests/anim.rs` `division_by_zero_is_false_and_reported_by_inspect`.
  - Oracle (after #338 merged): `graph_case.gd` sets `advance_expression` and an `advance_expression_base_node`, a `Node` with one typed property per parameter, where a trigger reads true on its tick only. The cases `state_machine_expressions`, `state_machine_auto_chain` and `state_machine_travel_chain` were regenerated with `just godot-oracle`. `tests/integration/anim_oracle_machines.rs` (`expression_transitions_match_godot_oracle`, `auto_chains_match_godot_oracle`, `travel_chains_match_godot_oracle`) checks each case within 1e-4. Godot decides each switch on the same tick we do and shows it one tick later (ADR-0282 point 3); the trigger case proves it, since `jump` is true on tick 20 only. After 13.1b merged, each spec aligns the ticks from its first switch (the tick it is decided) to its end with one `sample.align` window, lag 1 (ticks 10-40 for expressions, 5-20 for each chain). With that, the cases need no `known_differences.ron` entry.
  - **Decisions:**
    - *A separate `Expression` error variant, not `Transition` plus a column:* the column means something only for expressions, and agents can match the variant without parsing text.
    - *Expressions don't gate travel:* the class reference ties `advance_condition` and `advance_expression` to `ADVANCE_MODE_AUTO` only and says `ENABLED` is "only used during travel()". Our conditions never gated travel either. Measured on Godot 4.7.2: travelling along an `Enabled` transition whose expression is `false` cross-fades over that transition, where a teleport would cut.
    - *Every `Auto` expression out of the current state is evaluated each tick, even when its condition is false:* expressions are pure, so this changes no decision, and `anim.inspect` can show all of them. Godot evaluates an expression only after its condition passes. The two differ only in what is reported.
    - *An expression that errors is false as a whole* (an error on the left of `||` isn't rescued by the right), as a failed Godot `execute` is.
    - *Results live in `NodeState` (hashed simulation state), not in a side table:* `anim.inspect` runs after triggers are cleared, so it can't evaluate again. The list holds only one tick's results, so it stays small and deterministic.
    - *Parameter names must also avoid `Node`'s members in the oracle* (e.g. `ready`): its expression base is a `Node` with one property per parameter. This is only an oracle limit, not one in the engine.
    - *Transitions per tick (added at the lead's request, ADR-0282 Consequences):* `AnimNode::StateMachine::max_transitions_per_tick: u32` is Unreal's "Max Transitions Per Frame".
      - Unreal's public docs define it as "how many transitions or decisions can occur in a single frame or tick".
      - The default is 3: the default the Unreal editor shows; not stated on the public pages we could load (UE 5.0, 5.3 and 5.9 "State Machines"; the API member page came back empty and the 4.27 pages returned 403). Accepted by the lead.
      - Version 1 machines migrate with 1, and the field is version 2 only. 0 is a validation error naming the node.
      - Each tick runs up to that many `Auto` transitions or travel steps in a chain, and stops after one that starts a cross-fade. Unreal's docs are silent on blended transitions inside a chain, so this follows the lead's rule, and Godot 4.7.2 measures the same.
      - Advance expressions are evaluated again from each state the chain enters. `NodeState::expressions` keeps every result of the tick, in order, and each choice reads only the current state's results. `anim.inspect` also reports `max_transitions_per_tick` on machines.
      - Tests (`concordia-anim/tests/graph_chains.rs`): `machine_takes_up_to_max_transitions_per_tick`, `a_chain_stops_after_a_transition_that_starts_a_cross_fade`, `travel_chains_up_to_max_transitions_per_tick`, `v1_machines_take_one_transition_per_tick`; `concordia-assets`: `max_transitions_per_tick_must_be_at_least_one`.
      - The oracle cases `state_machine_auto_chain` and `state_machine_travel_chain` are committed for 13.0's harness. Godot chains a -> b -> c -> d, with the last transition starting a cross-fade, all on one tick, as we do at the default 3.
      - Existing tests that were written for one transition a tick now set `max_transitions_per_tick: 1` explicitly.
      - Mutants (the mutant author's predictions): `chain-expressions-cleared-each-hop` and `chain-expressions-first-hop-only` are killed by `a_chain_that_revisits_a_state_judges_its_expressions_again_and_keeps_every_hop` and `an_expression_on_a_later_hop_gates_the_chain`, both checked by hand. `chain-expressions-hop-ignored` and `chain-expressions-read-from-start` are **equivalent**: parameters can't change within a tick and expressions are pure, so every evaluation of a transition in one tick gives the same value. Each hop also evaluates every expression out of its own state again. So looking up transition `e` anywhere in the list gives the same answer as looking in this hop's slice. The slice is kept so the rule stays local to each hop.
      - Mutation sweep at e240dbb5: 41 killed, five survived. Four are now killed by tests, each checked by hand: `params-float-nonfinite-kept` by `a_non_finite_float_reads_as_its_default`; `params-fired-any-parameter` by `a_bool_reads_its_value_never_a_fired_name` (which reads `GraphParams` directly, because expressions and conditions read a Bool through `bool()` and never ask `fired` about it); `eval-expressions-non-auto` by `only_auto_transitions_record_expressions`; and `player-error-variant-swapped` by `eval_errors_keep_their_kind_and_column`. In that last case `MissingParameter` can't happen in the engine, since binding type-checks against the same parameters, but `ExpressionError` and its `From<EvalError>` are public, so the test reaches the conversion directly. `expression-field-required` is equivalent: serde's derive reads a missing `Option` field as `None` even without `#[serde(default)]`. `a_v2_transition_without_an_expression_line_has_none` pins that contract.
      - `bind` no longer clamps `max_transitions_per_tick` with `.max(1)`. It now has a `debug_assert!`, because `bind` calls `validate` first and validation rejects 0.
    - *Transitions mid-fade are by design (the lead's ruling, ADR-0282 point 10):* Godot waits for a cross-fade to finish before taking the next `Auto` transition (d -> e in the first version of `state_machine_auto_chain`), and we take it on the next tick, mid-fade. Unreal lets a new transition start while a blend is running (blends stack), so ours matches Unreal. Godot's unlimited chain length is ADR-0282 point 11.

### Phase 13.6: Docs, Studio and the gate
- **Objective:** agents can use every new feature, and the gate proves it.
- **Deliverables:** the agent guide's graph section, the animator skill's examples, crate `AGENTS.md` (references: the Godot classes and files read), editor schemas, the gate tests and fixtures.
- **Tests first:** the gate (below); the animator skill snapshot (reviewed).

### Phase 13.7: TimeSeek (added by the refinement, OQ2)
- **Objective:** Godot's `AnimationNodeTimeSeek`, which the reference port uses (M2's port survey), so imported trees don't report it unmapped.
- **Deliverables:** a `TimeSeek { input, seek_request }` node. `seek_request` is a float parameter: −1 means idle, and a value ≥ 0 seeks the input once, then the evaluator resets it to −1, as Godot does. Plus `explicit_elapse`, validation, and an `anim.inspect` report.
- **Tests first:** `time_seek_seeks_once_then_plays_on`, `negative_seek_request_is_idle`, `time_seek_matches_godot_oracle`.
- **Condition:** taken if the author's class counts from the port confirm `TimeSeek` (expected). Otherwise it goes to the backlog.
- **As built (13.7, branch `m13/13.7-time-seek`):**
  - Format: `AnimNode::TimeSeek { input, seek_request, explicit_elapse }` (`explicit_elapse` defaults to true). Validation needs `seek_request` to name a Float parameter, and the error names the node. Canonical text writes all three fields. Version 1 text using a TimeSeek is an error that names the node and asks for `version: 2`.
  - Evaluator: a request ≥ 0 sets the innermost seek for this tick, and the input is evaluated with dt 0. Each clip evaluated under it jumps to the request, wrapped if it loops and clamped if not (`seek_clip`). `BoundGraph::evaluate` then writes −1 to each request it used. A request that is negative or non-finite does nothing and is left as it is.
  - `anim.inspect`: `NodeReport` gains `seek_request` (the pending value) and `explicit_elapse`, filled only for TimeSeek nodes.
  - Oracle: the `time_seek_looping` and `time_seek_clamped` specs, with output measured by the 4.7.2 binary. Seeks go forward, backward, past the end (wrapped or clamped) and to 0. The oracle's GDScript maps TimeSeek to `AnimationNodeTimeSeek` and writes the request only when the script sets it. It then reads the value back after each advance, which measures Godot's reset to −1. `just godot-oracle` regenerates both byte-identical, and `time_seek_matches_godot_oracle` holds them within 1e-4 with no known difference.
  - Tests: `time_seek_seeks_once_then_plays_on`, `negative_seek_request_is_idle`, `seek_request_is_reset_after_use`, `explicit_elapse_controls_events_between_seeks`, and, for the mutation sweep, `seek_tick_takes_no_time_below_the_time_seek`, `a_seek_to_a_clips_end_ends_it_only_when_it_does_not_loop` and `time_seek_is_inspected` (`concordia-anim` binary `time_seek`; `graph_report` is now public so the report can be tested without a play world); `time_seek_errors_name_the_node`, `time_seek_roundtrips_canonical_with_explicit_elapse_defaulting_to_true` and `time_seek_is_a_version_2_node` (`concordia-assets` binary `anim_graph_time_seek`); `time_seek_matches_godot_oracle` (`tests/integration/anim_oracle.rs`).
  - **Decisions:**
    - *The seek tick takes no time.* What: the input lands exactly on the request and plays on from there on the next tick. Why: measured in Godot 4.7.2 (a 1/20 s probe and the oracle: the seek tick's pose is the request's, with no dt added). Unreal's explicit-time players also pose at exactly the explicit time.
    - *`explicit_elapse` fires the events between the old and new times.* What: each clip fires the events from its old time to the new one, as one signed step (backward when it seeks back), at the clip's normal share; false fires nothing. Why: the engines differ. Godot 4.7.2 (measured) fires only the one method key nearest at or before the target when true, and only a key exactly at the target when false. Unreal's `FAnimNode_SequenceEvaluator::bTeleportToExplicitTime` (public API docs) documents teleport = no notifies, and advance = notifies fire. ADR-0282 says to match Unreal. The step never wraps a loop: it is the signed difference. In both modes the next tick's step starts at the new time, so an event exactly there fires once, then (2.4.4's `[from, to)` rule).
    - *Unreal has no direct equivalent node.* What: TimeSeek is Godot's node with Godot's request protocol (−1 idle, reset after use). Why: Unreal's nearest equivalents are its explicit-time players (Sequence Evaluator), which take a time every update instead of a one-off request. They settle only the events question above.
    - *The default stays `explicit_elapse: true`.* What: true, as Godot's default and the plan say. Why: Godot defines the feature. Unreal's teleport default (on) is a per-node choice that an import writes explicitly.
    - *Only the clips played this tick seek.* What: clips in states or transition inputs that aren't playing are not seeked, and a TimeSeek that isn't played keeps its request until it is. Why: Godot's seek travels with processing. This also differs from `Sync`'s whole-subtree `seek`, which sets clips that aren't playing.
    - *The request is consumed through the evaluation, not through `&mut` parameters.* What: `Eval` records the requests it used, and `evaluate` writes −1 after the walk. Why: the walk borrows the player immutably, and each node's code stays as it is.
    - *A TimeSeek is version 2 only.* What: v1 text that uses one is an error, not a migration. Why: version 1 never had the node, and ADR-0281 rejects every version 2 field in v1 text.
    - *A seek never ends a loop.* What: a seek sets `ended` only for a clip that doesn't loop and lands on its end. Even a zero-length loop, where every time is its end, isn't ended: a one-shot playing one keeps playing. Why: a seek is a jump, not a wrap, so `break_loop_at_end` (which counts wraps) doesn't see one. After 13.1b, a state machine's `AtEnd` also fires when no time is left in the cycle (ADR-0282 point 6), so its tests use a one-shot for the end cases.
    - *−0 seeks* (Godot's `>= 0`). *Non-finite requests are idle*, as every non-finite float parameter falls back to its default.

## Milestone gate
`just gate M13` runs `tests/gates/m13_godot_graphs.rs` on original fixtures in `tests/fixtures/anim/m13/` (our own rigs from M12's Rust builder, `concordia_gen::glb::write_glb_model` and `tests/src/rig_fixtures.rs` (R19), CC0; no Blender and no existing game's characters or graphs; the items are as amended in the Refinement's "Milestone gate (amended)"). It asserts:
1. **Format:** every fixture graph round-trips canonically at version 2, and every 2.4.3 (version 1) file reads with unchanged behavior.
2. **Semantics:** for each feature's fixture, sampled poses at fixed ticks match the Godot oracle JSON (or hand-computed values) within 1e-4.
3. **Determinism:** a 100-character crowd using autorestart with random delays, expressions and auto-advance has identical hashes at 1, 3 and 8 threads, and `replay.run` of its recording passes.
4. **Errors:** each invalid fixture's import error names its node (and transition and column for expressions).
5. **Agents:** an MCP session imports a graph using every new feature, plays it with `sim.step`, and reads the expected states through `anim.inspect`.

## Risks & mitigations
- **Godot's documentation leaves behavior open** (fade timing on abort, additive reference pose, loop ends). *Mitigation:* the headless oracle in 13.0, and its values committed.
- **The expression grammar grows into a scripting language.** *Mitigation:* ADR-0280 fixes the grammar; anything more belongs in gameplay scripts that set parameters.
- **Changed defaults alter existing graphs.** *Mitigation:* version 1 files keep 2.4.3 behavior (open question 4), and the gate checks it.
- **Randomness breaks replays.** *Mitigation:* derived from hashed state, never from evaluation order; tested across thread counts and replays.

## Open questions
1. **Ordering.** M13 is numbered after M12 but is small, and M5's AnimationTree import needs it to avoid unmapped features. *Recommendation:* run it before M5's AnimationTree phase.
2. **Wider scope.** Godot nodes 2.4.3 never had: blend spaces (1D, 2D), `Add2` / `Add3` / `Sub2`, `TimeSeek`, `Sync`, end states, nested and grouped machine types, and `start` / `stop` / `next` on playback. Should M13 take any of them? *Recommendation:* decide in 13.0 from the reference port's trees: take what they use, backlog the rest.
3. **Shared curves.** Inline curves only, or also `.curve.ron` assets shared between graphs? *Recommendation:* inline in M13; assets only if fixtures repeat curves.
4. **Loop ends in version 1 files.** 2.4.3 ends a looping state at every wrap, which is Godot's `break_loop_at_end = true`. *Recommendation:* version 1 files read with `break_loop_at_end: true` so they keep their behavior, version 2 files default to Godot's `false`, and the M5 importer writes the field explicitly.

## ADRs to write
- ADR-0017: the milestone (written with this plan, Proposed).
- ADR-0280: the advance-expression grammar, its types and evaluation rules (phase 13.5).
- ADR-0281: `.animgraph.ron` version 2 and how version 1 files keep their behavior (phase 13.1, if open question 4 changes ADR-0074's contract).

## Effort estimate
| Phase | Estimate |
|---|---|
| 13.0 Refinement and oracle | 0.5–1 week |
| 13.1 Unit curves | 0.5 week |
| 13.2 One-shot requests and autorestart | 1 week |
| 13.3 Additive mix mode | 0.5–1 week |
| 13.4 Transition node extras | 0.5 week |
| 13.5 State machine extras | 1–1.5 weeks |
| 13.6 Docs, Studio and the gate | 0.5–1 week |
| **Total** | **~5 weeks (range 4–7)** |

## References (appendix)
- Godot Engine documentation (MIT): `AnimationTree`, `AnimationNodeOneShot`, `AnimationNodeTransition`, `AnimationNodeStateMachineTransition`, `AnimationNodeStateMachinePlayback`, `AnimationNodeAdd2`, `Curve`, `Expression`.
- Godot Engine source (MIT), for semantics where the docs are silent: `scene/animation/animation_blend_tree.cpp`, `animation_node_state_machine.cpp`, `scene/resources/curve.cpp`; each file read is recorded in the crate's `AGENTS.md`.
- Jason Gregory, *Game Engine Architecture* (3rd ed.), ch. 12: additive blending.
