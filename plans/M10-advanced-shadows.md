# M10: Advanced shadows (translucent shadows, SMRT, temporal stability, per-view caching)
Status: **Done (2026-12-02)**: `just gate M10` passed on Linux/Vulkan with VSM and with VSM masked off (12/12 each); the goldens blessed by the author 2026-12-01 and 2026-12-02; quality misses are M7 known gaps; Mac-only items are on the pre-release list (see 10.9's As built) · ADR-0014 (amended by ADR-0091), ADR-0220–0222 · **Refined 2026-11-29 against the code after M4, M8 and M9; S1 decided by the author 2026-11-29; S2–S11, Q2 and Q3 approved 2026-12-01, with particle shadows added as 10.3b; next: 10.0, 10.3, 10.5 and 10.6 in parallel** · Depends on: M4 (VSM for local lights 4.7c, `shadow_select`, the caster ledger and `Mobility`, `concordia-bvh`, the RHI's viewport, scissor, region copy and indirect draws 4.3a, PCSS 4.7d, per-pass timing 4.1), M9 (the translucent pass 9.8a1, the froxel fog 9.8a2, Photon's surface cache and far field 9.4/9.8b2, the known-gap mechanism 9.6c), M7 7.0b (perf measurement, for the budgets) · Detail level: **Refined; 10.0 ready to execute, later phases refined as each starts** · Estimated effort: ~10 weeks (range 7.5–12.5), author plus agents

> *(Original outline, 2026-11: the tiled-atlas milestone. **The atlas is dropped (S1)**; this text is kept for its references and for tests that VSM already meets. The refinement above wins everywhere.)* Outline plan with phase breakdowns and test lists. Refine in phase 10.0, once M2 has brought skinned meshes and the port's first levels (the content to measure against): measure the atlas's memory and tile-render cost on the reference machine, fix the gate budgets, and settle the open questions, above all how the atlas relates to M4's virtual shadow maps (open question 1).

## M10 refinement (2026-11-29, against the code after M4, M8 and M9)
**Scope chosen by the author on 2026-11-29: option A**, "Advanced shadows" around the shadow problems M4–M9 left open. **The tiled atlas is dropped** (the author, 2026-11-29: Concordia targets modern GPUs, all of which run VSM). **Decisions S1–S11 below are approved** (S1 on 2026-11-29; S2–S11 on 2026-12-01, as recommended). Where this section disagrees with the phase text further down, this section wins; the original outline is kept below for its tests and references.

> **How M10 runs (the author, 2026-12-01):** a team of subagents, one step each in its own worktree. TDD is mandatory. Run only the step's new tests and the tests for code it changes; the whole suite runs once, in 10.9. Decisions follow the lead's recommendations and are written down with their reason, in the step's As built under "Decisions" and in the PR body. Builds go through `cgate` (memory-capped) with sccache; at most four worktrees at once and under 100 GB of disk per phase; perf only when one agent is running. Every golden or reference M10 creates goes on the milestone's review artifact.
>
> **Implementing agent, start here.** Read `plans/README.md`, this section, then ADR-0091. Work one step at a time: one branch `m10/10.<n>-…` from `main`, one PR, test-first, with an *As built* entry and the Status line updated in the same PR. Perf is measured and reported, never a failing test; budgets go to M7 (S9). Cases that miss a quality bar are asserted as known gaps (`tests/src/known_gap.rs`) and their fixes listed in M7, never left out of the test.

### As built (newest first)
- **10.9: the gate** (2026-12-02; the lead, run alone on the RTX 3090, Vulkan, strict validation; branch `m10/10.9-gate`).
  - **The author's approvals.** The M10 goldens on the review page were blessed on 2026-12-01. Three older goldens that M10 changed on purpose were re-blessed on 2026-12-02, each after review. Each is a Vulkan image copied in, because the test kit blesses only on Metal (D4); Metal re-blesses are on the pre-release list.
    - `m4_meshlet/masked_meshlets`: 10.3's cutout casters shadow their cutout; it was 0.0373 against 0.015.
    - `m11_sparx/million_motes`: 10.5's still rejection thins the cloud's edge smear; it was 0.0118 against 0.010.
    - `m11_sparx/glass_and_fog` (0.0442 against its Vulkan 0.020; three steps by design: 10.5 to 0.0309, 10.3 to 0.0389 as the glass now shadows and tints, 10.7 to 0.0442 in the room's bounce light).
  - **The whole suite, once** (`just check full`, 3,757 tests): 3,751 passed. Every miss is accounted for:
    - **The meshlet golden and M11's item 4:** the re-blesses above. Bisected: `million_motes` to 10.5 (it passes at 10.6, 332c6c22); `glass_and_fog` built up over three steps, 0.0175 at M11's close to 0.0309 (10.5), 0.0389 (10.3) and 0.0442 (10.7). `main` and this branch render it byte for byte the same.
    - **`m9_fog_hall`'s "fog brings the frame nearer the path tracer"** failed on the iso view, bisected to 10.7. The fogged frame is unchanged (0.2134 before and after); 10.7's far card shadows moved the clear frame nearer (0.2156 → 0.2084).
      - *Decision:* a known gap, not a looser test. A new bar, `fog_over_clear` (the fogged frame's FLIP over the clear frame's, ≤ 1.0), goes in `m9_fog_hall_gaps.ron`. The iso view's hardware path is recorded at 1.0240 (M7 7.0d); the eye view meets it at 0.9033. The structure test now expects the two bars.
    - **`m10_perf::m10_shadow_cost_is_reported`** timed out at nextest's 2 minutes; it takes 116 s alone in a debug build. It gets M9's perf limit (20 minutes) in `.config/nextest.toml`.
    - **Setup, not code:**
      - `lamplight_showcase` and `graph_library` failed because this worktree had no `examples/m2-lamplight/build`; after `just lamplight-build`, both pass.
      - Tauri clippy failed on a missing `editor/ui/dist`; it is clean once that is built.
      - The 27 editor Playwright tests time out on Linux. That is M8 8.11f's known cold-shader first capture; they are Mac-only, in the regression workflow.
    - The studio-sync tests, which time out under load, passed.
  - **Q2, measured** (`smrt_vs_pcss_cost_report`, release, alone, validation off): SMRT's frame costs 1.67× PCSS's and its forward pass 2.61× (+4.2 ms), for FLIP 0.0051 / 0.0065 against PCSS's 0.0054 / 0.0067. *Decision:* **SMRT stays opt-in** (ADR-0222 item 5, as the author's Q2 rule required).
  - **`just gate-tests M10` with VSM masked off** (`CONCORDIA_CAPS_MASK=fragment_atomics`) first failed 7 of 12: the gate files asserted VSM's own results.
    - *Decision:* with VSM unavailable, each gate test asserts the fallback is reported and counted: technique `csm`, the reason, and `local_lights_unshadowed_by_fallback` equal to the scene's shadowed local lights (S2).
    - The checks that apply to CSM still run: the scenes' content, the glass hall's stained glass, the fog behind the screen and the smoke, and the glass-hall crate's trail on CSM.
    - Only local-light checks are skipped, each with a printed line: the views' FLIP, the foliage's spot-light shadow, the rubble penumbrae, SMRT, and the three VSM trail cases. No known gaps are recorded for "no local shadows without VSM".
    - Helpers are in `tests/src/shadow_gate.rs` (`vsm_unavailable`, the renderer's own `vsm::supported` under the env mask; `skip_on_csm`; `Opened::assert_csm_fallback`). The VSM path's assertions are unchanged.
  - **A real CSM bug found by the masked run (10.3b):** a frame after a particle frame reused the cascades (`shadow_key` ignores particles), and reuse skips the layer passes, so the smoke's shadow stayed in the kept transmittance layers (`m10_glass_hall_translucent_shadows`: the smoke let 1.0 through on CSM, 0.3164 wanted).
    - The fix: a frame that drew particles leaves no reusable key (`renderer.rs`).
    - The test, `particle_shadows_leave_no_trace_in_the_next_frame` (`translucent_shadows.rs`), runs play with smoke, then edit without. It failed first on CSM, reading [0.2194, 0.0752, 0.0143] where 1.0 was wanted.
    - VSM was never affected, since particles go to dynamic pages. All 21 `translucent_shadows` tests pass.
  - **The gate:** `just gate-tests M10` **12/12 with VSM** and **12/12 with VSM masked off**. Items 1–6 are as listed under "Milestone gate, revised".
    - Item 3's misses are known gaps (the glass hall's fog-filled eye view; the rubble close-up's ratio 0.880).
    - Item 4's glass-hall crate records are in M7 7.0g.
    - Item 5 is reported.
  - **Images:** the three re-blessed goldens above. The review page (private Claude artifact "M10 shadow goldens") holds every M10 image.
- **10.5 follow-up: still scenes keep their convergence** (2026-12-02). M1's gate frame (`tests/golden/gates/m1_physics_stack.png`) matched on Vulkan before 10.5 and failed after it (FLIP 0.0161 against 0.015); with still rejection off it was 0.00015 (the 6b colleague's measurement: VSM caching and view count changed nothing). The lead's decision: rejecting history where the lighting did *not* change is a 10.5 bug; fix, don't re-bless.
  - **Cause:** still rejection clipped every still pixel of a continuous surface on every frame, whether or not anything had changed. A still pose's history was clipped each frame to this frame's 3 × 3 (mean ± σ), so the jitter's and the shading's per-frame noise was no longer averaged (noise-like FLIP over M1's floor and box faces). Measured on M1 (temporal off, one frame per capture): after the renderer's first frame, which is lit differently (warm-up: mean channel change 1.51 to the second frame), every frame differs from the last by 0.235 per channel on average (noise), and the history stays outside the 3 × 3's range: the colour statistics alone can't tell M1 from a stale shadow.
  - **Fix:** still rejection runs only while lighting may have changed. `temporal::stillness::Stillness` counts the frames since a change: a drawn world, a joint palette or the camera (`MotionHistory::advance` now reports whether anything moved), a directional or punctual light, a rigid piece, the environment (sky light) or the fog differs from last frame's, or garments or effects animate. The resolve sets still rejection's flag only within a history's turnover (`phases` frames: 8 at 1×) of a change. The first frame and the frame after `reset_motion_history` change nothing. No shader change: while anything changes the resolve is exactly 10.5's.
  - **Decisions:**
    - *A frame-level change signal, not a per-pixel one.* Per-pixel gates in the resolve were measured first (the lead's suggestion) and none met every bar. Gating the clip on history beyond this frame's 3 × 3 mean ± kσ: k = 2 keeps the still yards bit for bit but M1 stays at 0.016; adding a luma term (5 %) gets M1 to 0.0013 but lets the yard's trail back (2.4 against the bar's 1); a hysteresis (start beyond 2σ + 5 % of luma, last until within 2σ) passes M1 (0.0013), the yards and the yard's trail (0.48), but the glass hall's crate regresses past its known gap (CSM 7.23 / VSM 6.41 after 4 frames, from 5.38 / 4.90); starting on history outside the 3 × 3's min–max, or after two frames of the same sign, leaves M1 at 0.016. The reason: M1's history really is outside its neighbourhood (its first frame's lighting differs), as a stale shadow's is, and in the glass hall's fog a moving shadow's change is as small as M1's. Whether the world changed is known exactly on the CPU.
    - *What counts as a change:* anything that moves or relights a surface: transforms and palettes of drawn meshes (shadow casters included, on screen or not), the camera, lights, rigid pieces, the environment and the fog (the lead, 2026-12-02: a sky or fog change relights still surfaces, as a moving shadow does; both are `PartialEq` in `RenderWorld`, so they are compared with the lights); garments and playing effects count every frame (they animate).
    - *A history's turnover after the change* (`phases` frames): the measured trails are 4 frames after the stop, within it; after it every pixel has been re-accumulated since the change.
    - *The motion history is per renderer, not per view*, as for motion vectors: views of different cameras drawn in turn count as changes (still rejection on, 10.5's behaviour).
    - *The gate's glass-hall known gaps are re-recorded (the lead, 2026-12-02)*, CSM 3.0000 → **4.0467**, VSM 2.4694 → **3.5578** (both still M7 7.0g; margin unchanged), each with a comment in `m10_taa_trail_gaps.ron`. Reason: the known-gap rule forbids loosening a record to hide a regression; here the measured frames didn't change, the baseline was wrong. Every case's moved frame 4 frames after the stop is bitwise 10.5's (hashes of the `m10_temporal` frames, fix against main: walker `ccc58a652cc8a8dd`, character `8ac40b636c989f5d`, crate VSM `ac2e173939c9989a`, crate CSM `103b0ad409a7e75f`, the same on both). What moved is the yardstick: the converged image (40 still frames) and the control (16 still frames) are now real still convergences instead of still rejection's clipped steady state. So the crate's error against it rose: CSM 5.38 → 6.25 (control 0.79 → 0.73; value 3.0000 → 4.0467, recorded 3.0 + 0.25), VSM 4.90 → 5.72 (0.81 → 0.72; 2.4694 → 3.5578, recorded 2.4694 + 0.25): `m10_moving_shadow_trail_is_within_the_bound` fails on these two. The character: 10.74 → 10.84 (control 1.06; 7.5474 → 7.6526, within the margin); the walker unchanged (13.1698; its hall's effects animate, so its converged image was already 10.5's). Re-recorded, they measure the same frames against the right yardstick.
  - **Why `still_scenes_keep_their_taa_convergence` missed it:** it compared each image's distance to the supersampled render (FLIP within +0.002), and a changed image can be as far from the reference as the right one: the still fence yard was 0.0198 against 0.0196 with it off, though 3893 pixels differed from that image (FLIP 0.0016 between them). It now also requires the image with still rejection on to equal the one with it off, bit for bit (stronger; the old checks stay).
  - **Changed with the behaviour:** `sub_pixel_wires_keep_their_history_under_still_rejection`'s still part would now pass with still rejection idle, so a box behind the camera moves every frame (unseen, the same in both runs) to keep still rejection running while the wires hold still: 1.178 / 1.178 still, 0.224 / 0.227 sliding, as before; with keep_depth's edge memory never set it fails as in 10.5's mutation run (0.092 still).
  - **Trail numbers** (RTX 3090, Vulkan; the moved frames are unchanged, the converged image and control are now still convergences): the VSM yard (`moving_shadow_does_not_ghost_under_taa`), path CSM 4.23 (control 0.70; value 2.1172, recorded 2.6138), VSM 3.81 (control 0.45; 2.4748, recorded 2.4245 + 0.25), trail CSM 0.39, VSM 0.35 (control 0; before 0.36 / 0.33); without still rejection 21.92 / 11.02 as before.
  - **Tests** (first run failing on main for the reason above): `still_rejection_leaves_unchanged_lighting_converged` (vsm.rs; the yard settled over 8 and 32 frames, CSM and VSM, on against off: 923 / 898 / 900 / 870 pixels differed, FLIP 0.0010–0.0011; now 0); `still_scenes_keep_their_taa_convergence` strengthened (3893 pixels, FLIP 0.0016; now 0); unit `motion::tests::advance_reports_whether_anything_moved` (didn't compile: `advance` returned nothing), `temporal::stillness::tests::{a_still_world_stops_rejecting_after_a_turnover, lights_and_animation_count_as_changes}`; for the environment and fog, `the_environment_and_fog_count_as_changes` (failed: the fog thickened, nothing counted) and `sky_and_fog_changes_leave_no_lag_under_taa` (environment.rs: a still ground filling the view, sky 4× brighter or fog 0 → 0.15; 4 frames later the error over the changed pixels against the new scene converged was 51.34 and 119.66, the same as with still rejection off; now 1.16 and 3.63, at most a tenth of the lag with it off. Not the yard trail's "control + 1": what is left is variance clipping's box along the sky's and fog's gradients, since each frame's history is clipped to within σ of its 3 × 3; with the temporal resolve off the change shows in full on the next frame).
  - **Test log** (Vulkan, RTX 3090): `concordia-render` `--test temporal --test capture --test motion`, `--test vsm` `moving_shadow_does_not_ghost_under_taa` and `still_rejection_leaves_unchanged_lighting_converged`, `--test environment` `sky_and_fog_changes_leave_no_lag_under_taa`, `--lib` `motion::` and `stillness::`: 70 of 70; `concordia-tests --test integration`: `m1_mcp_screenshot` (the physics stack against its unchanged golden: FLIP **0.00015**, p99 0.0033), `m4_lighting_quality` 11 of 11, `m4_meshlet_geometry` 4 of 4, `m10_temporal::m10_moving_shadow_trail_is_within_the_bound` passes with the re-recorded gaps; `--test environment` `sky_and_fog_changes_leave_no_lag_under_taa`; clippy `-p concordia-render --all-targets -D warnings` clean.
  - **Mutation follow-up** (2026-12-02; the lead's run killed 22 of 33, `target/m10/mutants-10.5b.json`). Each survivor was applied by hand: the test failed with it and passed after reverting it (Vulkan):
    - `stillness-punctual-ignored`, `stillness-pieces-ignored` → new `punctual_lights_and_rigid_pieces_count_as_changes` (a point light 100 → 400 lm, then a rigid piece's palette moved 1 m; each must start rejecting): fails at the lamp and at the piece.
    - `stillness-reset-noop` → new `a_reset_forgets_a_recent_change` (a move, then `reset`: rejecting must be off at once with an 8-frame window; the old test reset after a still frame, when the count was already past a 1-frame window).
    - `motion-advance-camera-ignored` → `advance_reports_whether_anything_moved` fixed: its "camera" step also changed a palette back, so it passed without the camera; now the step changes only the camera, after a still frame.
    - `renderer-effects-not-animated`, `renderer-garments-not-animated` → the flag is now `temporal::stillness::animated(world, cloth)` (the renderer calls it), unit-tested by new `garments_and_effects_animate` (a garment, then a playing effect). The mutants in their new place (`cloth.garments > 0 ||` → `false ||`; `|| !world.effects.is_empty()` → removed, in `stillness.rs`) fail it; the old definitions' text no longer exists in `renderer.rs`.
    - `renderer-reset-skips-stillness` → new `a_camera_cut_restarts_stillness` (vsm.rs: the box slides 6 frames, `reset_motion_history`, 8 still frames; on equals off bit for bit): with the mutant 762 pixels differ.
    - `stillness-moved-ignored-e2e`, `renderer-moved-not-passed`, `renderer-stillness-not-observed`: **wrong args** (they ran the temporal tests, where nothing moves). The existing `moving_shadow_does_not_ghost_under_taa` (vsm.rs) kills all three: the trail is back (CSM 11.02, VSM 10.14; the paths 19.81 / 19.76 against the gaps' 2.61 / 2.42 + 0.25).
    - `renderer-still-gate-window-one`: **wrong args** too (it ran the still-yard test, where a 1-frame window and an 8-frame one both stay idle). `moving_shadow_does_not_ghost_under_taa` kills it: with rejection stopping a frame after the stop, the trail is CSM 2.66, VSM 2.31 (bar: the control + 1), the path CSM 9.78 against 2.61 + 0.25. That the window then ends is pinned by `still_rejection_leaves_unchanged_lighting_converged` and `a_camera_cut_restarts_stillness`. Only the camera moving is pinned at the unit level (`motion-advance-camera-ignored` above); the renderer passes the same `moved` for it as for a mesh.
  - **M7 7.0h** (the trail behind local-light shadows): its frames are unchanged; the arena's value moves through the control only (7.5474 → 7.6526, within the margin), the walker's not at all.
  - **Images:** none created or re-blessed.
- **10.8: tooling: the transmittance view, the shadow counters, the tech artist's shadows section** (2026-12-01).
  - **View mode `shadow_transmittance`** (`ViewMode`, appended: `forward.slang` mode 32; tonemapped; the editor's View menu as "Shadow Transmittance"): the lit image's luminance × what the transmittance layers let through to the pixel (`transmittance_seen`: the sun's layer through `sun_through` when it has one, times `vsm_local_through` for each clustered light whose slot has a layer and reaches the pixel). Grey wherever no blended caster stands before a light, so the view's only colour is the layers'; CSM and VSM alike (local lights only under VSM, as their layers are).
  - **`render.stats.shadows`:** gains `cascades` and `cascade_resolution` (CSM's cost had no counter; 0 under VSM). `transmittance_layers` (10.3, Q3) and `view_tables` (10.6, S8) were already there. S2's `local_lights_unshadowed_by_fallback` is left to 10.0 (PR #301, open when this was written): not duplicated here. The struct and module docs now describe the whole block, not "the sun's shadows". Every field is documented (`every_shadow_stat_is_documented`) and the schema is a reviewed snapshot (`shadow_stats_schema_snapshot`); whichever of #301 and this lands second updates the snapshot with its field. `docs/guides/agents-engine-api.md`'s `render.set_shadows` row names the counters and the view.
  - **The tech artist:** `concordia-tune-gi` gains a **Shadows** section (title "Tuning GI and shadows"; description and `when_to_use` widened): `render_set_shadows`, the `shadow_mask`, `shadow_transmittance` and `vsm_cache` views, how to read each `shadows.*` counter and the `vsm.*` / `shadow layer` passes, when to mark a mesh `Movable` (with a `component_patch` example), `cast_shadows: false` on unseen glass, and SMRT phrased "if available". The prompt's Shadows bullet names the section, the view and `transmittance_layers`. No tool added: the role's scope is unchanged (ADR-0073). The M3 fixture copies (`tests/fixtures/m3-studio-game/studio/`) match the roster again.
  - **Decisions:**
    1. *The view greys the lit image and tints it by the transmittance* rather than tinting the colour image (the lit image already holds the tint, so a coloured base would show it twice and hide which colour is the layer's) or showing the transmittance alone (no scene to place it in). Under red glass it reads luma(T) × T of the open floor, which the test checks.
    2. *Every layered light's transmittance is multiplied*, the sun's and each local light's reaching the pixel, so one view covers both; `shadow_mask` stays the sun's opaque visibility.
    3. *A section in `concordia-tune-gi`, not a new skill*: one lighting skill the tech artist already preloads, no roster, sync-list or gate-snapshot changes for a new skill, and no new tool.
    4. *The skill names no counter that doesn't exist yet*: a test checks every `shadows.<name>` it mentions against `ShadowStats`' schema, so S2's fallback counter goes into the skill with or after #301 (the skill already says CSM leaves spot and point lights unshadowed, from `shadows.reason`).
    5. *CSM gets `cascades` and `cascade_resolution`*: with them an agent can explain a CSM frame's shadow cost as it can a VSM frame's from its pages; pass times stay in `passes` (perf mode), not duplicated.
  - **Tests (first, failing for the stated reasons):** `transmittance_view_shows_what_the_layers_let_through` (VSM and CSM sun, VSM spot; failed showing the lit tint (0.60, 0.20, 0.067) where luma(T) × T = (0.165, 0.055, 0.018) was wanted; now (0.1659, 0.0546, 0.0189) on both techniques, spot (0.1658, 0.0550, 0.0184)); `view_modes_render_goldens` (failed: no golden); `view_mode_order_is_stable` (the new name appended); `csm_reports_its_cascades` (failed with (0, 0) for (3, 1024)); `shadow_stats_schema_snapshot` (new snapshot); `every_shadow_stat_is_documented` (a guard, passes); `tune_gi_skill_teaches_shadows_with_real_params_and_counters` (failed: the skill showed no `render_set_shadows`); `tech_artist_reads_shadows_with_its_tool_and_skill` (failed: the prompt didn't name `shadow_transmittance`). Snapshots updated deliberately: `capture__capture_screenshot_schema_is_reflect_generated`, `integration__m1_mcp_screenshot__capture_screenshot_input_schema` (the new view mode), `sync_snapshots__agent_tech-artist` (the prompt).
  - **Images:** blessed on Vulkan (RTX 3090) from the missing-golden output after checking it by eye: `tests/golden/m10_views/shadow_transmittance.png` (256 × 256: the floor in grey; the red glass's sun shadow orange, the grey glass's grey, their overlap dark brown; the grey panel itself at the left edge; the suite's 0.02 tolerance in `tests/golden/m10_views/tolerances.ron`). Re-bless on Metal at review.
  - **Test log (2026-12-01, Vulkan RTX 3090, strict validation):** after merging main (10.7, #298): `concordia-render` `shadow_stats` (3), `translucent_shadows` (13, the 11 of 10.3 included), `view_modes` (all, the M1 view-mode goldens unchanged) and the `capture` schema snapshot, with `concordia-studio` `skills`, `roster` and `sync_snapshots`: 107/107. `concordia-tests` `m3_studio_sync::*` and `m3s_studio_sync::*`: before the merge 5 of 6 (`fixture_studio_is_the_default_roster` failing on the stale vfx copy, below), after it `fixture_studio_is_the_default_roster` passes and the other five timed out at 1200 s under four other agents' builds; re-run alone, `default_studio_sync_snapshots_match` passes (476 s); the other four passed before the merge, which changed no studio file of theirs. `concordia-mcp` `every_enabled_default_role_stays_under_its_tool_budget` (unchanged; tech artist 45 tools, ≈43,964 tokens of 50,000) and `tech_artist_can_tune_gi_over_mcp`: 2/2. `m1_gate_agent_captures_screenshot_over_mcp`: its schema snapshot updated (the new mode); the test then fails on its golden (`gates/m1_physics_stack`, the Metal golden on Vulkan, as recorded in M9's 9.10 notes; unrelated). `cargo fmt --all`, `cargo clippy -p concordia-render -p concordia-studio --all-targets -D warnings`: clean. `just editor-schemas` regenerated the four generated files committed (no fixture change), and `tsc --noEmit` accepts the View menu's list.
  - **After #301 merged:** S2's `local_lights_unshadowed_by_fallback` is in `render.stats.shadows`; the schema snapshot is updated with it, and the skill's shadows section names it (the skill test now requires it).
  - **Mutation follow-up** (the lead's run: 11 of 13 killed, `target/m10/mutants-10.8.json`). Both survivors applied by hand, the new tests failing, then reverted and passing:
    - `render/tool-shader-local-transmittance-overwrites` (`t *=` → `t =` for local lights): new `transmittance_view_multiplies_the_sun_and_local_layers` (VSM: the sun through amber glass and a spot light from the other side through blue glass onto the same floor; view / luma(lit) must be T_amber × T_blue). Today (0.2446, 0.2346, 0.1950) against (0.245, 0.2352, 0.196); with the mutant (0.3499, 0.5576, 0.6998), the blue glass's alone. The earlier tests couldn't see it: there the spot light and the sun shine through the same panel, so either layer alone gives the same tint.
    - `render/tool-view-mode-not-tonemapped`: the view is meant to be tonemapped (it is the lit image, greyed and tinted, like `vsm_pages`), so it stays in `tonemapped()`. New `transmittance_view_is_tonemapped_like_lit` (AgX camera; on the open floor the view's grey pixel must equal the lit image's within 2 steps): today equal; with the mutant 175 against 168. Both mutants were applied in one run; this scene has no local light, so the shader mutant can't reach it.
    - Log after merging #301: `translucent_shadows` (15), `view_mode_order_is_stable` and the capture schema test 15/15; `shadow_stats` 3/3 (snapshot gains the S2 field); `concordia-studio` `skills`, `roster`, `sync_snapshots` 86/86; clippy (render, studio, all targets) clean; `just editor-schemas` leaves no diff.
  - **Fixed on the way:** `concordia-author-vfx`'s M3 fixture copy and its `sync_snapshots__skill_author_vfx` snapshot were behind the skill since M7 7.0b2 (#291 changed the GPU-time paragraph), so `fixture_studio_is_the_default_roster` and `studio_sync_emits_the_vfx_skill_and_policy` failed on main; both are synced to the shipped skill (text only).
- **10.3b: particles cast through the transmittance layers** (2026-12-01; M11 V8, ADR-0221 amended).
  - **What:** a sprite renderer's new `cast_shadows` (`concordia-sparx` format; off by default; `validate` refuses it on `Additive`) writes the sprite's coverage into 10.3's layers, never into opaque depth: per fragment hue × (1 − alpha) of its unlit colour (material × particle colour, `blended_transmittance`), `AlphaClip` sprites fully where they clip in. The quad faces the light (the sun's direction, or a local light's position; `Velocity`/`Axis` facing keep their axis and turn across the light), so a sprite shades its whole area.
  - **Planning:** `sparx::shadow::caster_bounds` takes each instance's casting emitters' bounds from the extracted instances (before the simulation). Their spheres join the blended spheres (`LayerPlan`: a light gets a layer when particles are in its range) and their boxes join the shadow casters' bounds (CSM cascade fit, VSM depth range), so smoke above every mesh still lies inside the shadow volume.
  - **Drawing:** `Particles::prepare` gives one `ParticleCaster` per casting instance and sprite renderer, seen or not (off-screen smoke can shadow what is in view). The draws run after `sparx.sort`, on this frame's particles; the particle passes now come before fog, so `fog.inject` sees them.
    - CSM: two passes per cascade with a layer, `shadow particles depth n` (nearest depth, covering fragments only) and `shadow particles n` (optical depth, additive), loading what 10.3's layer passes drew. Casting particles turn off the cascades' reuse (they move every frame).
    - VSM: `vsm.particles` bins the casters (one unit per caster and view in range: the sun's levels, local maps' mips) to the pages due this frame and draws each caster over its pairs in a 128 × 128 attachment-less pass (`vsm_layer_write`). While caching, the casters' spheres join the dynamic spheres and they bin as dynamic, so they draw into dynamic pages over the composited static layer and cached pages never hold them.
    - Both draw six vertices per slot of the slice (`sparx_shadow_vs`, `sparx_page_vs`) and collapse those past its alive count, read from the pool's counters: the simulation's draw arguments are zero for an instance the camera doesn't see.
  - **Stats:** `render.stats.shadows.particle_casters` (casting draws this frame); their VSM pairs count in `page_draws`; their lights' layers in `transmittance_layers`. The editor's generated types gain the field (and `cast_shadows` on `RendererDesc`).
  - **Decisions:**
    1. *Off by default, per sprite renderer* (`cast_shadows: false`). A casting effect gives every light in its range a layer (on VSM the layer doubles pool memory while any blended caster casts) and redraws the pages under its bounds every frame; sparks, embers and motes rarely want shadows; and existing effects, scenes and goldens stay as they were (`particle_shadows_off_is_bitwise_unchanged`). Opting in is one field on the effects that should cast (dense smoke, dust). Per renderer rather than per effect, since one effect mixes flames (additive) and smoke.
    2. *Additive sprites never cast*, and `validate` says so: they add light and absorb none.
    3. *Sprites only.* Ribbons and mesh particles are later items (`later-backlog.md`).
    4. *The quad faces the light*, not the camera: a camera-facing sprite seen from a high sun is edge-on and would cast a sliver.
    5. *Canonical text always writes `cast_shadows`* (a `skip_serializing_if` broke the postcard artifact, whose decoder expects every field), so the example effects gained `cast_shadows: false`, and the `vfx` importer is version 2 (its artifact changed; stale DDC entries of version 1 can't decode).
    6. *Six vertices per slot over the slice's capacity, counted from the pool's counters,* rather than a second indirect argument buffer written by `sparx_finalize`: no kernel or pool change, and the cost follows the capacity (measured later, S9).
    7. *Particle passes moved before fog* (they were after it and Photon's capture, which neither reads particles): fog's in-scatter then takes the particles' shadows. Independent work reordered, so frames without casting particles are unchanged.
  - **Path tracer:** not used. It doesn't simulate particles, so the expectation is analytic: three stacked sprites of colour (1, 0.7, 0.4) and alpha 0.4 let (hue × 0.6)³ = (0.216, 0.0741, 0.0138) through.
  - **Tests (first, failing for the stated reasons):**
    - `concordia-sparx`: `sprite_shadow_casting_is_opt_in_and_checked` (validate) and `sprite_cast_shadows_round_trips` (format) failed to compile without the field; the schema and embers snapshots gained it.
    - `translucent_shadows.rs`: `particles_cast_shadows_through_the_transmittance_layer` (sun on VSM and CSM, spot on VSM; and the same particles in a fresh renderer give the same image, byte for byte), `particle_shadows_off_is_bitwise_unchanged` (smoke out of view whose shadow lands in view: with the opt-out, byte-identical to the scene without it, no layer and no particle caster; on, the floor darkens), `particle_shadow_cost_is_counted`, `cached_particle_shadows_equal_uncached` (VSM, four frames of moving smoke). With the renderer's casting turned off they failed with the floor at 1.0 under the smoke ("vsm sun through smoke: [1, 1, 1]"), `particle_casters` 0 and no shadow from the off-view smoke; the cache test is a guard and passed. The first run failed for a wrong reason, my `skip_serializing_if` (postcard "Hit the end of buffer"), fixed by decision 5.
    - `layout.rs` `sparx_shadow_push_matches_its_shaders`; `sparx::shadow` units (2).
    - The off-view case first passed on VSM and CSM with no shadow at all: the simulation's draw arguments hide unseen instances, hence decision 6.
  - **Measured (RTX 3090, Vulkan, strict validation):** sun through the smoke, VSM (0.2194, 0.0752, 0.0132), CSM (0.2194, 0.0752, 0.0143), spot (VSM) (0.2175, 0.0746, 0.0137), against (0.2160, 0.0741, 0.0138); the off-view smoke's shadow the same; two casting instances under the sun and a spot: `particle_casters` 2, layers 2 (VSM) and 1 (CSM). No pass timings (S9).
  - **Known gaps:** none.
  - **Not done here:**
    - Ribbons and mesh particles cast nothing; a particle inside a casting volume takes the whole volume's optical depth (one depth per layer texel), so lit casting smoke shades itself as if every particle stood in front of it. Both are in `later-backlog.md` (opacity or deep shadow maps for the second).
    - ~~Gate item 3's particle-shadow case~~: done after #301 merged (below).
    - Metal runs of the new shaders: written for both backends, run on Vulkan only.
  - **Images:** none created or re-blessed.
  - **Test log (2026-12-01, Vulkan RTX 3090, strict validation):**
    - `concordia-sparx` `validate`, `format`, `effect_import`: 27/27. `concordia-studio` `vfx` tests (the skill's snapshot, also stale on `main` before this step): pass.
    - `concordia-render` `layout`, `translucent_shadows`, `sparx_draw` (with its goldens), `sparx_ribbon`, `shadows` (with `opaque_shadows_are_bitwise_unchanged`) and lib `sparx::`, `shadow_layer`, `vsm::layer` units: 96/96.
    - `concordia-render` `vsm` (cache, dynamic, moving and uncached tests), `fog` (translucent and shadow tests), `vsm_local`, `sparx_reload`: 33/33.
    - `concordia-tests` `m11_item1_effects_round_trip_canonically_and_validate`, `quarry_small_debris_burst_effect_is_valid_and_canonical` (the example effects, canonical with `cast_shadows: false`) and `m11_item4_campfire_particles_are_drawn`: 3/3.
    - `cargo fmt --all`; `cargo clippy -p concordia-render -p concordia-sparx --all-targets -D warnings`: clean. Editor schemas regenerated (`concordia schema` + `gen-schemas.mjs` + prettier).
  - **Gate item 3: the glass hall's smoke** (after 10.0, #301, merged).
    - `just shadows-build` adds a casting `Smoke puff` to the glass hall: `vfx/smoke.vfx.ron` (four coincident grey sprites, 1.2 m, alpha 0.25, burst at one point, living for good) and a white `smoke` material. It stands 2.2 m up on the sun's line through the amber window's floor patch (`shadow_gate::smoke_puff`). The project gains `[vfx]`.
    - `m10_glass_hall_translucent_shadows` replaces the marker with a real check, on VSM and CSM, against an analytic expectation (the path tracer has no particles): (1 − 0.25)⁴ = 0.3164.
      - `shadow_gate::smoke_lets_through` compares the patch's luminance in play, after three drawn ticks (particles simulate only in drawn frames), with the same patch in the edit world, which holds none.
      - Before measuring it clears the fog and sets the camera to linear tone mapping at EV 11: AgX bent the first measurement to (0.57, 0.45, 0.23).
      - Bar: within 5%. Measured luminance 0.3107 (VSM) and 0.3190 (CSM); per channel (0.312, 0.310, 0.351) and (0.319, 0.319, 0.331). Blue is dim under amber light, so its ratio carries 8-bit noise, which is why the bar is on luminance.
    - **The references don't include the smoke**, and need not: the reference views, the stained glass, the fog-behind-screen and foliage checks, item 1's cached = uncached sequence and item 4's trail all render edit frames, where no particles spawn. Re-measured after the emitter, every glass-hall number is unchanged to the printed digit:
      - quality FLIP: eye 0.2787 (known gap), iso 0.0512;
      - stained glass: red (0.539, 0.074, 0.057), blue (0.119, 0.185, 0.497);
      - fog behind the screen 0.1043 against 0.0881; foliage 0.0049 against 0.0043;
      - trail: crate VSM 2.4694, CSM 3.0000;
      - item 1 passes.
      Only the casting bounds and layers are new in those frames, and they leave the images the same.
    - The builder writes scene ids anew (UUIDv7); the other three scenes changed only in ids and were left as they were.
  - **Other fixes on #302:**
    - `tests/fixtures/m3-studio-game/studio/skills/concordia-author-vfx/SKILL.md` now matches the roster (`fixture_studio_is_the_default_roster` failed). It was also stale on `main` by the 7.0b2 `gpu_us.draw` line.
    - `m11_item4_scene_images_match_their_goldens` (million_motes, FLIP mean 0.0118 against 0.0100) fails identically on `main` (ceaa78e7) on Vulkan, so it is not this branch's; left for the lead.
    - Editor UI: `vitest` 142/142, `tsc --noEmit`, `eslint` and `prettier --check` clean.
  - **Mutation follow-up** (2026-12-01; the lead's run killed 23 of 31, `target/m10/mutants-10.3b.json`). Each survivor was applied by hand: the named test failed, the mutant was reverted, and the test passed.
    - `sparx/pshadow-additive-validation-dropped`, `…-wrong-blend`: the test existed but its name (`sprite_shadow_casting_is_opt_in_and_checked`) missed the run's filter `test(/cast_shadows|validate|format/)`. It is renamed `sprite_cast_shadows_is_opt_in_and_refused_on_additive` (additive + `cast_shadows` refused at its path; `PremultipliedAlpha` and `AlphaClip` accepted) and fails under both mutants.
    - `render/pshadow-cascade-reuse-while-casting`: new `moving_particles_redraw_their_cascade_shadows` (VSM and CSM). Smoke moves 4 m aside; the casters' bounds don't change, so the cascades and their key don't either. Under the mutant the CSM floor stays at (0.2194, 0.0752, 0.0143) where 1 is wanted; after the revert it reads (1, 1, 1).
    - `render/pshadow-push-layout-swapped`: **argued equivalent.** `shader_struct!` takes field names only. Each field's offset and size come from `offset_of!` and `size_of` on the struct itself, and `check_layout` matches the shader's fields by name, so the order of the macro's list changes nothing. A swap in the struct itself or in `bytes()` would be caught.
    - `render/pshadow-shader-quad-fixed-plane`: new `particle_shadows_face_the_light` (VSM and CSM). A 1.6 m sprite under the sun at 56° from vertical shades 1.6 × 2.88 m: measured 1.62 × 2.86 (VSM) and 1.62 × 2.90 (CSM). Under the mutant (a flat quad) the footprint is 1.59 × 1.62.
    - `render/pshadow-passes-after-fog`: new `fog.rs` `particle_shadows_shade_the_fog` (VSM and CSM). It uses a row of near-opaque smoke where `scattering_scene`'s plate was. Fog under the row measures 0.0997 (VSM) and 0.0984 (CSM) casting, against 0.1627 not casting. Under the mutant it is 0.1627 either way.
    - `render/pshadow-shader-first-local-view-is-sun`: new `particle_shadows_face_a_local_light` (VSM). A spot straight above a 0.8 m sprite, with the sun slanted and unshadowed, a close camera and resolution bias −4, so the spot's finest mip (its first view) is read. It shades 1.07 m square; measured 1.066 × 1.074. Under the mutant it is 0.60 × 1.11.
    - `sparx/pshadow-importer-version-stale`: new `effect_import.rs` `effect_importer_version_follows_the_artifact_layout` (version 2, since the artifact changed). It fails at 1.
    - Test log: `concordia-sparx` `validate`/`format` filter 9/9 and `effect_import` 4/4; `concordia-render` `translucent_shadows` and `fog` `particle` tests 9/9.
- **10.4: SMRT for sized lights** (2026-12-01). S6 as approved, ADR-0222; SMRT stays opt-in (Q2: the lead times it alone before any default flip). Also fixes M4 4.7d's local PCSS, which never saw the light's radius.
  - **Built:** `[render.vsm] soft_shadows = "pcss" | "smrt"` (default `pcss`), `smrt_rays` (8, 1..=16), `smrt_steps` (8, 1..=32), errors naming the field; `render.set_shadows` takes `soft_shadows`; perf scenes take `soft_shadows` (only beside `shadows`). The setting reaches the shader as `VsmParams.soft.w` (`VsmSettings::smrt_word`: 0 = PCSS). `forward.slang`'s `vsm_local_smrt` (rays from the receiver, offset by the PCF biases, toward a Vogel disc on the light; each sampled from 60 % of the way to the light back to the receiver at t = 0.6·u² through the receiver's mip; a sample behind the stored depth blocks only when it is also behind the last surface seen in front, extrapolated along its slope; a first sample already behind blocks) for sized local lights only; the sun keeps PCSS. **The PCSS fix** (found by the 10.3 implementer): `vsm_local_shadow` passed `(dist, texel, radius, range)`, a Slang comma expression that splatted the range into all four terms, so the search was one texel and the penumbra ignored the radius; now a `float4`. With the radius in play the wide kernel shadowed the floor itself in page-shaped patches (FLIP 0.0150 iso), so each PCSS tap now allows for the receiver's slope over its distance (`vsm_local_blocks`). `concordia_tests::reference::render_scene_with_shadows`; perf scenes `m10-rubble-pcss`/`m10-rubble-smrt`; the gate file `tests/gates/m10_smrt.rs` with its bar file `tests/golden/m4_reference/m10_smrt_gaps.ron`.
  - **Quality** (mean FLIP against the 256-spp path-traced `spell_arena_soft` references, 0.4 m lights; Vulkan on the Linux machine; temporal off, so deterministic): | view | hard lights | PCSS before the fix | PCSS fixed | SMRT (8 × 8) | — iso: 0.0066 / 0.0065 / **0.0054** / **0.0051**; ground: 0.0085 / 0.0083 / **0.0067** / **0.0065**. SMRT / hard 0.775 and 0.757 (bar 0.8: met, no known gap); fixed PCSS / hard 0.820 and 0.781. So the "under-softening" of `later-backlog.md` was mostly the comma bug; with it fixed PCSS nearly matches SMRT, and SMRT is ahead by 0.0003 and 0.0002. SMRT's penumbrae are dithered per pixel (8 binary rays; IGN noise), and a faint dithered arc shows where a spot light's samples leave the marked pages (the ground view, bottom centre).
  - **Decisions:** (1) *SMRT for local lights only*: the sun's PCSS already beats hard shadows by 0.69–0.55× (4.7d) and no case needs it. (2) *Sampled from the light end back to the receiver with extrapolation* (Epic's public description, our own rule): marching from the receiver starts behind the occluder for every umbra and penumbra pixel and can't tell them apart; from the light end a ray sees a surface in front first and only a crossing of it blocks. (3) *Reach 60 %*: samples stay within the 64 texels marked around sized lights' pixels, so marking is unchanged. (4) *8 rays × 8 steps by default*: the measured quality; more rays only reduce dither (the lead's cost run decides). (5) *Fix PCSS here* (the lead's request) and keep it the default: SMRT is only marginally better than the fixed PCSS, so Q2's default flip hinges on the cost. (6) *The bar is SMRT/hard ≤ 0.8* (the courtyard's 4.7d guard, which PCSS missed on the arena) plus the 0.05 direct-light bound. (7) *The editor's generated `MethodRenderSetShadowsParams.ts`* regenerated with the repo's generator (run from a scratch copy).
  - **Tests** (first run failing): `smrt_settings_parse_and_reject_out_of_range` (didn't compile: no `SoftShadows`); with SMRT a stub returning 1, `smrt_never_lights_what_a_hard_shadow_occludes_fully` failed (5376 umbra pixels lit) and `sized_light_penumbra_matches_path_traced_rubble` failed (SMRT / hard 2.33 and 1.80); `pcss_penumbra_widens_with_the_local_lights_radius` failed on the comma bug (7 px of penumbra at 0.1 m and at 0.4 m; 3 and 7 after). `smrt_softens_a_sized_light_shadow` and `pcss_stays_the_low_tier` (the default equals explicit PCSS bit for bit, SMRT differs) passed against the stub (guards). `perf_scene_reads_optional_soft_shadows` was written alongside the field (**not test-first**). Changed by the fix: local PCSS images (by design; the sun's PCSS and zero-size lights are untouched, `soft_shadows_contact_harden` and `sized_local_lights_soften_their_shadows` pass). Checks: render `smrt` 5, `vsm_layout` all, `vsm` soft/sized/local, perf `scene`, `repo_files`, `runner`, `m9_fallbacks::photon_falls_back_by_the_caps_and_still_lights_the_door` (the reference helper's refactor), the gate test; fmt and clippy clean. M4's `soft_shadows_beat_hard_ones_on_soft_references` runs on Metal only; on Vulkan the fixed PCSS meets its arena guard (soft ≤ hard).
  - **Mutation follow-up** (the lead's run: 11 of 23 killed). Each survivor applied by hand to the merged tree, the new test failing with it and passing without (Vulkan): `smrt-reach-full`, `smrt-steps-off-by-one` → `smrt_umbra_holds_for_any_ray_and_step_count` (1–16 rays × 2–32 steps keep the tall wall's umbra dark; with only the light-side sample or the full reach, the umbra lights); `smrt-rays-off-by-one` → `an_unoccluded_sized_light_is_whole` (a bare floor under 0.4 m lights 1.5 m and 0.4 m up: SMRT and PCSS equal the unshadowed image; 7 of 8 rays darkened 56 880 px); `smrt-slack-added` → the same (PCSS darkened 28 576 px at 0.4 m); `smrt-zero-radius-lights` → `zero_radius_smrt_is_the_hard_shadow` (bit-equal to PCF); `smrt-word-swapped` → `smrt_rays_and_steps_mean_what_they_say` (1 ray × 16 steps grades 0 pixels, 16 × 1 grades 508; swapped, 508 and 0); `smrt-extrapolation-sign`, `smrt-slope-sign`, `smrt-slope-bias-sign-search` → `smrt_penumbra_follows_the_analytic_disc` (the wall's penumbra against the closed form, the unit disc's area above the wall's chord, read through a 33-level per-pixel calibration of the light: SMRT 0.101 mean error (+0.061 bias), PCSS 0.094; both sign flips 0.125 (+0.125), the search-bias flip PCSS 0.108; bars SMRT ≤ 0.115 and bias ≤ 0.09, PCSS ≤ 0.10); `smrt-slope-bias-dropped-lit` → `sized_light_penumbra_matches_path_traced_rubble`'s new bar `pcss_over_hard` ≤ 0.85 (fixed PCSS 0.820 / 0.781; without the filter's slope bias 0.879 on iso, though the analytic wall prefers it, 0.077: the rubble decides). **Argued equivalent:** `smrt-in-front-tolerance` (+eps) and `smrt-zero-depth-tolerance` (eps 0): every ray starts at the PCF path's biased point, a texel and more toward the light, so its samples sit in front of their own surface by more than eps and the tolerance only decides ties no test resolves: the rubble's SMRT/hard moves 0.7752 → 0.7794 / 0.7806, the analytic error 0.101 → 0.097 / 0.105, the bare floor and the umbra unchanged; any bar between those would sit inside cross-device noise. Kept for robustness against depth quantisation on other GPUs.
  - **M4's lighting gate on Vulkan** (the lead, 2026-12-01): its two `has_gpu` helpers and `reference_blessing`'s probed Metal only, so they passed in 0.01 s on Linux. All three now take `concordia_tests::has_device()` (the backend from `CONCORDIA_BACKEND`, required by `device_required`). Run alone on Vulkan, on `main`'s shader and with 10.4's: everything identical except the arena's soft views, which improve: `spell_arena_soft_iso` 0.0065 → **0.0054** (p99 0.124 → 0.095), `_ground` 0.0083 → **0.0067** (0.158 → 0.110); the courtyard's soft sun 0.0208 / 0.0201 both. No M4 soft-shadow case gets worse. One miss, on `main` and here alike (neither scene has a sized light): `gi_regression_goldens` against its Metal-blessed goldens, `cornell_spell` mean 0.0187 / p99 0.176 and `iso_arena` 0.0210 / 0.259 (against 0.005 / 0.1), now known gaps on Vulkan (`tests/golden/m4_reference/m4_gi_golden_gaps.ron`, M7 7.0d) through `known_gap::check_golden`, which M8's aftermath check now shares (moved from `m8_destruction.rs`, not copied).
  - **For the lead (perf, alone):** `smrt_vs_pcss_cost_report` (ignored) runs both perf scenes through `concordia perf run`'s runner and prints frame, `forward` and `vsm.*` medians and SMRT's ratio: `cargo nextest run -p concordia-tests --test integration --run-ignored only -E 'test(smrt_vs_pcss_cost_report)' --no-capture` (release for keeps), or `concordia perf run tests/perf/scenes/m10-rubble-{pcss,smrt}.perf.ron`.
  - **Images:** no golden or reference created or re-blessed. Review copies (`CONCORDIA_GOLDEN_KEEP=1`): `target/golden-review/m10_smrt/spell_arena_soft_{iso,ground}_{smrt,pcss,hard}.{expected,actual,flip}.png`.
- **10.7: Photon's card shadows beyond the clipmap (S10)** (2026-12-01).
  - **What:** the cards' sun and light shadow rays (`card_light.slang`) and their radiosity rays (`card_radiosity.slang`) now continue past the clipmap's coarsest level through 9.8b2's `far_trace`, as the gathers' distance-field tracer already did, so far geometry blocks the sun, the lights and the sky for the surface cache too. One shared entry point in `clipmap.slang`, `clip_trace_far` (with `clip_visible_far`, `clip_normal_far` and the `far_field` constructor), serves the cards and `trace_sdf`/`trace_normal`, which now call it instead of their own copy. `LightPush` and `GatherPush` grew to 20 words with the far field's five (`FarField::words`, also used by the tracers' push); `CardLightInputs.far` already carried it. Card rays now start clear of their surface by voxels of the level holding it (`clip_voxel_at`: two for shadow rays, one for radiosity; the coarsest's beyond the clipmap), and a radiosity hit's card lookup takes two voxels of slack of the level holding the hit and, beyond the clipmap, its normal from `far_normal`, as `trace_hit` does. With an empty far table and within the finest level nothing changes.
  - **Found and fixed on the way (since 9.4a):** card rays started two of the *finest* level's voxels off their surface on every level, while the march stops half a voxel of the level it is on from a surface, so on the default clipmap every card texel on the coarser levels (about ±16 to ±64 m from the eye) shadowed itself from the sun and lights, and its radiosity rays hit their own card. A 300 m ground showed it: a dark band between ±16 and ±64 m on main and before this fix, sunlit within 0.1% after.
  - **Decisions:**
    - *One tracing function for every far-reaching ray* (`clip_trace_far`), not a second copy in each card shader: the no-duplication rule, and the cards and gathers can't drift apart.
    - *Rays starting beyond the clipmap march the far field from their start* (t0 = 0); *rays starting within it from where they leave it* (`clip_exit`). From the exit, a far instance between a far start and the clipmap was skipped; from the start, a ray within the clipmap starting inside a far instance's field bounds (a ground reaching past the clipmap) hit its own surface, since the far trace stops half a coarsest voxel from a surface. This also applies to `trace_sdf` (gather rays from screen pixels beyond the clipmap), a fix there. Rays from beyond the clipmap still don't see what lies only within it (out of scope; such a card's light reaches the screen through the gathers' hits).
    - *Card rays start by the holding level's voxel* (`clip_voxel_at`, which already existed, rather than a new `clip_start_voxel`): it is the one rule that keeps every level, and the far field beyond, from self-shadowing, and it leaves finest-level cards bitwise unchanged.
    - *Two mutants argued equivalent* (the lead's mutation run, see the test log): **`far-start-voxel-one-not-two`** (shadow rays start one voxel out, not two): on every surface a level (or a far field) resolves, a start one voxel out reads a distance of one voxel, twice the half-voxel stop, so one and two give the same answer; two is 9.4a's margin for curved surfaces and trilinear error at edges, kept as it was. No reachable test configuration shows a difference (plane, box and sphere casters, both clipmaps). **`far-trace-finest-voxel-step`** (the far trace stops within half the *finest* voxel): this tolerance is a precision and cost choice, not a correctness one. Every case the tests can build still hits or misses alike; the only differences are a ray passing between 1/16 and 1/2 of a coarsest voxel from a far surface (the coarse tolerance counts it a hit, as the clipmap's coarsest level does) and more steps. Kept at the coarsest level's, as 9.8b2's `trace_sdf` had it, so the far field resolves surfaces as the clipmap's coarsest level does.
  - **Tests (first; `concordia-render`, `gi::photon::card_far_tests`; the tests' two-level clipmap, ±16 m round the eye, unless noted):**
    - `far_geometry_shadows_the_surface_cache` (a 60 × 40 × 4 m wall 40 m out hides a low sun from a 6 × 6 m ground; every inner texel of the ground's top card at most 5% of the sunlit radiance; the wall's own sunlit face within 5% of the CPU's) failed first: the ground read 0.2561 against the sunlit 0.2562 (its shadow ray left the clipmap unhit); now 0, and the wall's face 0.5122 against 0.5125.
    - `far_geometry_occludes_the_sky_for_card_radiosity` (a 200 × 10 × 200 m roof 40 m up under a uniform 0.5-nit sky: the ground's gathered irradiance within 10% of π · sky · (1 − F) + F · π · ρ · sky, F = 0.885 the roof's view factor) failed first at 1.5703 (the open sky, 1.5708) against 1.0150; now 1.0069 (−0.8%).
    - `cards_with_nothing_beyond_the_clipmap_are_unchanged` (the open ground within 1% of the CPU's, and bitwise unchanged with the wall moved behind the eye) passed before and after, as it should.
    - Added for the mutation run's survivors: `far_geometry_shadows_punctual_lights_for_the_surface_cache` (a 2,000,000 lm point light 90 m out behind the far wall: the open ground within 10% of the CPU's 1.672, now 1.673; behind the wall 0); `light_passes_beside_far_geometry` (sun rays passing 0.5 to 4.1 m beside a 20 m far sphere, through its field's brick band, stay sunlit within 1%; aimed at it, dark; each scene makes a 3D texture before Photon's, so the atlas isn't in bindless slot 0, as in the renderer); `far_geometry_between_a_far_card_and_the_clipmap_shadows_it` (a far slab 40 m out under a sun over +Z, a far box between it and the clipmap: open within 5%, blocked 0); `cards_on_geometry_reaching_past_the_clipmap_stay_lit` (the default clipmap; a 300 × 20 × 300 m ground, its field's bounds metres over its top: every inner texel within 2% of sunlit, worst error 0.0004; failed first, on main too, with the coarse levels dark: mean 0.298 against 0.539).
  - **Known gaps moved** (`tests/golden/m4_reference/m9_quality_gaps.ron`, by the coarse-level fix; main measured with the same runs): three gallery iso gaps now meet their bars and are removed: indirect with hardware RT 0.0801 → 0.0743 (bar 0.08), and masked full 0.1068 → 0.0931 (bar 0.10) and contact 0.0074 → −0.0082 (bar 0). Every other gate value is within its record (masked indirect gallery iso 0.1258 → 0.1120, gallery eye 0.0944 → 0.1000 within the 0.01 margin; the rest within ±0.01). `open_sky_visibility_with_the_radiance_cache_is_a_known_gap` (`m9_sky_gaps.ron`) passes unchanged. M7 7.0d's list should drop these three (the lead edits `plans/M7-terra.md`).
  - **Test log (Vulkan, RTX 3090, 2026-12-01, under `cgate`):** the new tests and those of the code changed (`-E 'test(/card_far_tests|card_light_tests|card_radiosity_tests|card_lookup_tests|tracer_tests|sky_occlusion_darkens_interiors|open_sky_visibility|card_schedule|furnace|light_leak|no_light_leaks/)'`, `--lib --test sky`): 25/25. M9's quality gate comparisons (`m9_quality::{photon_gi_matches_path_traced_indirect, photon_full_frame_matches_path_traced, photon_beats_probes_by_thirty_percent, photon_beats_ddgi_on_contact_gi, mirror_reflection_matches_path_traced, glossy_reflection_matches_path_traced, m9_quality_gaps_name_gate_views}`) with hardware RT and with `CONCORDIA_CAPS_MASK=ray_tracing`: all pass with the three gaps removed. `repo_hygiene` 40/40. `cargo fmt --all` and clippy `-D warnings` (`concordia-render`, all targets) clean. No goldens or references created or re-blessed. No perf measured (10.9).
  - **Mutation follow-up** (the lead's run: 12 of 18 killed; each survivor applied by hand, the new test seen failing, reverted, seen passing): `far-punctual-ignores-far` killed by `far_geometry_shadows_punctual_lights_for_the_surface_cache`; `far-trace-origin-always-exits` by `far_geometry_between_a_far_card_and_the_clipmap_shadows_it`; `far-trace-start-at-origin-inside` by `cards_on_geometry_reaching_past_the_clipmap_stay_lit`; `far-light-push-atlas-dropped` by `light_passes_beside_far_geometry` (it survived first because the atlas was the tests' only 3D texture, slot 0, so a zeroed word read it anyway); and the old 9.4a bias put back (`2.0 * clip_level(push.clip, 0).voxel`) by `cards_on_geometry_reaching_past_the_clipmap_stay_lit`. `far-start-voxel-one-not-two` and `far-trace-finest-voxel-step` survive, argued equivalent above. The `clip_start_voxel` mutants now apply to `clip_voxel_at` (it is gone). **The lead's re-run** (2026-12-01; 19 mutants, the 16 originals refreshed plus 3 for the 9.4a fix): 18 of 19 killed. `clip-voxel-at-next-finer-level` survives and is accepted as equivalent by the lead: two of the next finer level's voxels are one voxel of the level holding the card, which already clears the half-voxel stop (the reasoning that makes `far-start-voxel-one-not-two` equivalent).
- **10.3: translucent and coloured shadows** (2026-12-01; S5, Q3, ADR-0221).
  - **The oracle (`concordia-pathtrace`):** shadow rays carry colour. A blended surface lets its hue × (1 − alpha) through (`concordia_material::blended_transmittance`, with a Slang twin in `material.slang`: the unlit colour over its brightest channel, white when black), so grey and black glass still pass 1 − alpha. This holds on the CPU and on the GPU's hardware and software traversals, for surfaces and for fog's scattering points.
  - **Transmittance layers (`shadow_layer.rs`, `vsm/layer.rs`):** a blended caster no longer writes depth. It writes the light's layer: the nearest blended depth, and the summed optical depth (−log2 T per channel) over it. Opaque depth is unchanged.
    - CSM: per cascade a depth texture plus an `Rgba16Float` target, both drawn after the cascade's depth pass (`shadow layer depth n`, then `shadow layer n`, which is `shadow_optical_fs` with additive blending).
    - VSM: two words per page texel in chunk buffers that mirror the pool's. The depth goes in by `InterlockedMax`; optical depth goes in as 10 bits per channel in 1/64 stops (1023 means nothing gets through), by a saturating compare-and-swap add (`vsm_layer_write`). Blended casters bin and draw like any caster (`vsm_page_translucent_fs`), and the layer is cleared and composited beside the pool (`vsm_layer_clear`, `vsm_layer_composite`). Caching, invalidation and dynamic pages therefore cover it.
    - Receivers behind the nearest blended caster take `layer_light`, filtered over the opaque test's PCF taps (`sun_through`, `vsm_local_through`; CSM and VSM share their tap set-up with the opaque functions: `csm_tap`, `vsm_sun_tap`, `vsm_local_tap`). Surfaces, lit particles and `fog.inject` all read it, which closes 9.8a2's recorded fog difference.
  - **Cut-outs:** `shadow_cutout_fs` and `vsm_page_cutout_fs` discard below the cutoff. Masked meshes on the meshlet path cast through the M1 cut-out pipelines; their camera draws stay on the meshlet path.
  - **Q3:** `LayerPlan` gives the sun a layer when it casts and some blended caster casts. A shadowed local light gets one when its range reaches a blended caster's sphere (the slot's `VsmLocal` bias.w). The count is `render.stats.shadows.transmittance_layers`. The CSM textures are freed when the sun has no layer; the VSM chunks only when no blended caster casts (see decision 8).
    - Frame block: new rows `layer`, `layer_depth` and `layer_optical`.
    - The editor's generated `MethodRenderStatsResult.ts` gains the field.
  - **Seam for 10.3b:** particles write coverage as optical depth into the same layers (the CSM target's additive blend; `vsm_layer_write` on VSM) from their own draws in the shadow passes. Their bounds join `LayerPlan::new`'s blended spheres, so their lights get layers.
  - **Decisions:**
    1. Hue × (1 − alpha), not colour × (1 − alpha). Darker glass shouldn't block more of the light it doesn't cover, and grey surfaces keep the old 1 − alpha.
    2. Summed optical depth, not a product. The sum is order-free, so VSM's atomics and CSM's blending are deterministic and cached frames can equal uncached ones; the RHI also needs no multiply blend.
    3. VSM stores two words per texel at 1/64-stop steps. That is 0.55% per caster; 16 stops counts as none.
    4. The renderer tints by the first slab and the tracer by the whole program; these are the same for one slab.
    5. Masked meshlet-path casters use the M1 pipelines rather than a meshlet cut-out pipeline: one cut-out path, no meshlet shader changes.
    6. Layered lights take a separate shader branch, so lights without a layer run the opaque code unchanged; the layer's light is exactly 1 where no blended caster stands.
    7. A comma expression in 4.7d's `vsm_local_shadow` (the sized local light's soft shadow gets the range in every component) was kept as is, since fixing it changes sized local lights' images. It is recorded in FINDINGS for 10.4.
    8. With 10.6's per-view tables (merged mid-step), the VSM layer is one pool keyed by physical page, shared by the views as the pool is: each view's pages carry their layer words through the same clear, composite and draw lists. A per-view layer would duplicate what the physical-page key already separates. The chunks stay while any blended caster casts, not only while this view's lights have a layer, so a view looking away can't free another view's kept layer pages (`a_second_view_keeps_the_first_views_layer` fails under the per-frame rule: view 0's glass shadow vanished after view 1's frame).
  - **Tests (first, failing for the stated reasons):**
    - `concordia-material` `tests/shadow.rs` (3).
    - Pathtrace `shadow_rays_pass_through_blended_and_cut_out_surfaces`, extended with grey, black and red cases and the hue. It first failed on the CPU with grey 0.7 where the hue was wanted.
    - Renderer `tests/translucent_shadows.rs`: `half_transparent_panel_lets_half_the_light_through`, `stacked_translucent_casters_multiply`, `tinted_glass_casts_a_coloured_shadow_matching_the_path_tracer`, `alpha_cutout_casters_shadow_their_cutout`, `lights_without_blended_casters_allocate_no_layer`. They failed first with shadows of 0 under the panels, all cut-out quadrants dark, and 0 layers.
    - `fog.rs` `translucent_screen_shadows_the_fog_as_the_path_tracer_does`.
    - `shadows.rs` `opaque_shadows_are_bitwise_unchanged`: the box golden with 0 layers; and a blended panel inside the casters' bounds, with the box's shadow byte-identical to the panel-not-casting image and only the panel's shadow darker.
    - `layout.rs` `shadow_material_push_matches_forward_slang`; `shadow_layer` unit tests (3).
    - After 10.6 merged: `a_second_view_keeps_the_first_views_layer` (view 0's spot-light glass shadow byte-identical after a frame of view 1 looking away). It failed with the layer freed per frame, and passes with the world-level rule.
    - Every case runs on VSM and on CSM (VSM masked off with `CapsMask::fragment_atomics`); the spot light runs on VSM only.
    - Two of my own tests were wrong at first and were fixed deliberately:
      - The fog test asked for a strong orange under the screen, but the sun lights only part of that fog. It now compares the red-to-blue ratio with the tracer's.
      - The glass test's baseline turned off `cast_shadows`, which the path tracer ignores. The baseline is now an opaque panel.
  - **Measured (RTX 3090, Vulkan, strict validation):**
    - Half panel: 0.5005 sun (both techniques), 0.5009 spot.
    - Stacked: grey 0.1990 (0.2); tinted (0.1066, 0.0697, 0.0478) against (0.105, 0.070, 0.0467).
    - Tinted glass against the tracer:
      - VSM: FLIP 0.0211 (opaque panel 0.1100); shadow (0.2553, 0.0844, 0.0284) against (0.2542, 0.0844, 0.0284).
      - CSM: FLIP 0.0103 (opaque 0.0121); the same 8-bit values as the tracer.
    - Cut-out quadrants: 1, 1, 0, 0.
    - Fog screen:
      - VSM: mean (0.1101, 0.0925, 0.0830) against (0.1118, 0.0938, 0.0841); FLIP 0.028 / p99 0.054.
      - CSM: FLIP 0.038 / p99 0.083.
      - Tint 1.287 / 1.285 against 1.291.
    - Bitwise: the box's shadow is equal on 1254 px (VSM) and 1247 px (CSM).
    - No pass timings (S9; 10.9).
  - **Known gaps:** none.
  - **Not done here:**
    - A receiver between two stacked blended casters takes both, since the layer keeps one depth.
    - The VSM layer doubles pool memory while any light has a layer; a sparse layer is an M7 option.
    - Metal runs of the new shaders: written for both backends, run on Vulkan only.
  - **Images:** none created or re-blessed (`CONCORDIA_GOLDEN_KEEP=1` writes the tests' comparisons only).
  - **Test log (2026-12-01, Vulkan RTX 3090, strict validation):**
    - Before the merge of #295:
      - `concordia-render` tests: `shadows`, `vsm`, `vsm_local`, `translucency`, `fog`, `layout`, `lights`, `translucent_shadows` and lib `vsm::`/`shadow` units: 98/98.
      - `sparx_draw` `lit_` tests: 5/5.
      - `concordia-pathtrace` `translucency` and `fog`, `concordia-material` `shadow` and `shader_module`: 15/15.
    - After merging #295 and 10.6 (#296):
      - `concordia-render` `translucent_shadows`, `vsm` (including 10.6's per-view tests), `translucency`, the fog screen, `opaque_shadows_are_bitwise_unchanged`, layout and `shadow_layer` units: 56/56.
      - `concordia-pathtrace` and `concordia-material` translucency, fog, shadow and shader-module tests, with render layout and `translucent_shadows` again: 32/32.
    - `cargo fmt --all` and `cargo clippy -D warnings` (render, pathtrace, material, all targets): clean.
    - The editor schemas, regenerated (`concordia schema` + `gen-schemas.mjs` + prettier), match the generated types committed.
  - **Mutation follow-up** (the lead's run: 24 of 33 killed). Each survivor was applied by hand, the new test failed, the mutant was reverted, and the test passed (`target/m10` definitions; script in the PR):
    1. `render/transl-blended-writes-opaque-depth` (`whole = casts && kind != Cutout`) is **equivalent**. The line is on the meshlet-path branch only, and blended draws never take that path (`meshlet::takes_path` refuses `blend`), so there `kind` is Opaque or Cutout and the two conditions agree. That is also why the half-panel tests, whose blended panels draw on the M1 path, can't see it. A `debug_assert_ne!(kind, Translucent)` now states the invariant. The M1 path's blended casters are what `half_transparent_panel_lets_half_the_light_through` covers: there a depth write would give 0, not 0.5.
    2–4. The cut-out boundary follows glTF's `alphaCutoff`: alpha at or above the cutoff is opaque, so cut-out means alpha < cutoff, as the code had it. `shadow_rays_pass_through_blended_and_cut_out_surfaces` gains "masked at its cutoff" (alpha 0.5, cutoff 0.5 → 0). Under `<=` it fails on the CPU (got the open floor, 3.049) and on the GPU (3.049). `alpha_at_the_cutoff_casts_a_full_shadow` (VSM and CSM) fails under the renderer's `<=` with VSM 1.0 where 0 is wanted.
    5–6. `cached_layers_equal_uncached` (VSM): cached frames are byte-identical to uncached ones through 5 steps. A `Movable` box gives the glass shadow's pages dynamic pages, the glass changes to a darker material over the same pages, then it moves away. The clear mutant fails at step 1 (stale optical depth added under the redraw) and the composite mutant at step 0 (the dynamic pages lose the glass).
    7. Fresh-layer zeroing now counts its words from the same `chunk_bytes` as the buffers it zeroes (`zero_counts`). `fresh_layers_zero_every_word` (unit, pools of 64–16 384 pages) checks every word of every chunk, two per texel. The mutant in its new form (zeroing the pool chunk's word count) fails: 4 194 304 against 8 388 608. Through the GPU no test could see it, since freshly allocated memory reads as zero on the test devices; the arithmetic is now tested directly.
    8. `translucent_screen_tints_a_spot_lights_fog_as_the_path_tracer_does` (VSM: [`screen_scene`] lit by a shadowed spot light above the screen; mean within 6%, tint within 3% of the tracer). With the fog's local light ignoring the layer, the fog's mean was 0.139 against the traced 0.035.
    9. `lit_smoke_under_tinted_glass_takes_its_tint` (`sparx_draw.rs`, VSM and CSM): lit sprites under a red glass slab take (hue × 0.5)² per channel. Without the particles' layer they let 0.997 through on CSM, where (0.25, 0.028, 0.003) is wanted.
    - The mutant author's note, that point lights and sized (soft) local lights never sample the layer, does not hold. `vsm_local_through` is called for every layered slot, and `vsm_local_tap` picks the map, face and mip for point and sized lights as the opaque test does. `point_and_sized_local_lights_take_the_layer` (a point light and a spot of source radius 0.1 through a half panel) passes at 0.5 and was added as a guard. No M7 item is needed.
- **10.5: the TAA trail behind moving shadows, fixed in the temporal resolve ("still rejection")** (2026-12-01).
  - **What:** one new switch, `TemporalSwitches::still_rejection` (on by default; flag bit 3 of `temporal.slang`'s push), with two terms. (1) **Lighting changed on a continuous surface:** a still pixel is clipped to this frame's neighbourhood, as a moving one is, unless a depth edge is in its 3 × 3 now or a still one was near it lately. A depth edge is a second difference of reverse-Z past half the larger step (a plane's depth is affine on screen, so its second differences are zero). `temporal.keep_depth` remembers edges in the kept target's blue (`KEPT` is now `Rgba16Float`): 1 at a still depth edge, otherwise last frame's value at the reprojected pixel × 0.85, so a sub-pixel wire the jitter hits once in a cycle stays remembered; below 0.25 the memory no longer protects; where anything in the 3 × 3 moves a pixel a frame or more the memory is 0 (moving pixels are clipped anyway, and their edges are found again once they stop). (2) **Just stopped:** a pixel whose own surface slowed by a pixel a frame or more since last frame restarts its history (its count goes to 0), since history built while moving was resampled every frame; steady motion, however slow, keeps its history. Neither term runs where the neighbourhood holds a non-finite sample. CSM and VSM are fixed alike; no shadow code changed.
  - **Trail numbers** (RTX 3090, Vulkan; mean error per pixel, RGB summed, 4 frames after the box stops; the test's "trail" is the swept path more than 8 pixels from where the box stopped): before, path CSM **21.92** against a control's 0.70 (VSM 21.0 in 4.7b), trail CSM **11.02** against 0; after, path CSM **4.41** (control 0.60), VSM **3.63** (control 0.40); trail CSM **0.36**, VSM **0.33** (control 0) (as first pushed: 4.64 / 4.27 and 0.39 / 0.35; see the mutation follow-up). The still fence yard: FLIP against 16× SSAA 0.0198 against 0.0196 with still rejection off, flicker 0.00890 against 0.00877 (+1.5 %).
  - **Known gap (M7 7.0g):** S7's bound on the whole path (≤ 3 × the control's) is not met: CSM 4.41 against 1.80, VSM 3.63 against 1.21. What is left is where the box stopped, not the trail: its own edges and the floor it uncovered on its last step restart their history and hold only 4 frames of samples, against a control converged over 8. Recorded in `tests/golden/m4_reference/m10_taa_trail_gaps.ron` (bar `swept_path`, value error − 3 × control, Vulkan: CSM 2.6138, VSM 2.4245, margin 0.25; repeated runs give the same value to the last digit) and judged by `known_gap::judge`.
  - **Decisions:**
    - *Depth continuity gates the clip, over a luminance term or a shadow mask.* A luminance-change term (history's 3 × 3 mean luma against this frame's, beyond both spreads) was tried first: the path went to 18.3 (CSM) and 13.2 (VSM), and the still fence yard got worse (FLIP 0.0226, flicker +15 %). The trail is mostly shadow-edge pixels, where history's spread hides the change, and a spread test can't tell a shadow edge that moved from a wire the jitter missed this frame. A shadow-change reactive mask needs a visibility channel on the motion target (every pass that writes motion, its MSAA resolve, MetalFX's input) and last frame's visibility, which CSM doesn't keep. Clipping only erases sub-pixel geometry (4.6's Q5), and that can only hide near a depth edge, so on a continuous surface clipping is safe whatever changed the lighting: shadows, lights, emission. The change stays inside `temporal/`.
    - *Just-stopped restart, at count 0, from the pixel's own motion.* With the lighting term alone the path stayed at 17.6: the box's own dark face kept history blurred while it moved. Measured alternatives: capping the count while moving (4) gave 16.4 (panning improved, 0.0486 → 0.0442, but the stop was untouched); restarting at count 1 gave 8.5; restarting from the 3 × 3's Gaussian-filtered samples gave 7.2; restarting at 0 from the 3 × 3's largest motion gave 5.3; from the pixel's own motion, 4.64.
    - *The test measures the trail on its own as well as the whole path.* The trail away from where the box stopped is held to the control + 1 (it was 11.0, now 0.39); the whole path keeps S7's bound through the known gap. The companion turns still rejection off and requires the trail back (over 5).
    - *`still_scenes_keep_their_taa_convergence` compares with still rejection off in the same run* (FLIP at most +0.002, flicker at most 1.1 ×, by testkit's `temporal_flicker` over each pixel's luminance), so it holds on any backend without stored numbers.
    - *`taa_reactive_mask_prevents_translucent_smearing`'s companion turns still rejection off too:* on the flat wall still rejection also clips the spark's smear, which fell to 0.0587 against the companion's 0.06 with only the reactive mask off. The main bound is unchanged.
    - *The known gap is read through a `#[path]` include of `tests/src/known_gap.rs`*, as Photon's test support does (the tests crate isn't a dependency of `concordia-render`).
  - **Tests:** `moving_shadow_does_not_ghost_under_taa` (rewritten around the trail and the whole path; failed first with the old resolve: "csm: the trail 21.92 against the control's 0.70"); `still_scenes_keep_their_taa_convergence` (new; a guard, so it passes before and after). Changed with the behaviour: `taa_reactive_mask_prevents_translucent_smearing`'s companion (above). `non_finite_input_does_not_poison_history` failed (FLIP 0.0213) until still rejection skipped neighbourhoods with non-finite samples.
  - **Test log** (Vulkan, RTX 3090): `concordia-render --test temporal` 22 of 22; `--test vsm` `moving_shadow_does_not_ghost_under_taa`; `--test capture` `render_set_temporal_switches_the_resolve_and_validates`, `capture_screenshot_settles_temporal_history`; clippy clean. Other users of the temporal resolve (the canyon, Lamplight and gate goldens) run in 10.9's full suite.
  - **Mutation follow-up** (2026-12-01; the lead's run killed 7 of 14, `target/m10/mutants-10.5.json`). Each survivor applied by hand, the test failing, then reverted and passing:
    - `taa-switch-default-off`: `trailing_error` now runs the "on" case with `TemporalSwitches::default()`; `moving_shadow_does_not_ghost_under_taa` fails with it ("swept path csm: known gap regressed: 19.8138", "vsm: the trail 10.14 against the control's 0").
    - `taa-still-threshold-doubled`: new `history_moving_a_pixel_a_frame_is_fully_clipped` (a lit wall, the camera sliding 1.5 pixels a frame, measured 1.51 by the motion readback, the sun going out, still rejection off): the next frame's bias 0.0000, with the mutant 0.0574 (bound 0.01); companion, the camera still: 0.2581 (bound ≥ 0.05).
    - `taa-edge-forgotten-high`, `taa-keep-memory-never-set`, `taa-keep-prev-ignored`, `taa-edge-memory-center-only`: new `sub_pixel_wires_keep_their_history_under_still_rejection` (wires 0.15–0.35 pixels thick before a dark wall, 32 still frames with tilted wires, and 24 frames with the camera sliding across level wires half a pixel a frame; the wires' light against the supersampled render must be at least 97 % of what it is with still rejection off). Today 1.178 / 1.178 still and 0.224 / 0.227 sliding. Mutants: forgotten-high 0.916 still; never-set 0.092; prev-ignored 0.354; centre-only 0.217 sliding (0.957 of off; the bound sits between it and today's 0.987, and the render is deterministic).
    - `taa-keep-prev-reproject-sign`: **argued equivalent.** With the old code it changed `moving_shadow_does_not_ghost_under_taa` for the better (path CSM 4.64 → 4.41, VSM 4.27 → 3.63): the box carried the memory of its still first frame along its path. So the memory is now 0 wherever the 3 × 3 moves a pixel a frame or more, which gives those better numbers with the right sign (the known gap re-recorded: 2.6138 / 2.4245). The memory is now carried only below a pixel a frame, where a wrong sign misplaces the read by under 2 pixels, inside keep_depth's 3 × 3 edge test and the resolve's 3 × 3 read, and the edge is found again whenever the jitter hits it. Measured with the sign flipped: the sliding wires, the still fence yard and the moving shadow give the same values to the last digit.
    - The just-stopped term changed from "moved last frame and still now" to "slowed by a pixel a frame or more": the old form also cut the count by up to a quarter every frame of steady slow motion (half a pixel a frame: 0.466 of the wires' light against 0.259 with still rejection off). The moving shadow is unchanged by it. `taa-just-stopped-restart-dropped`'s old text needs updating to `count *= 1.0 - saturate((was - now) / STILL_PIXELS);`.
  - **Images:** none created or re-blessed; the `m4_temporal` goldens (`fence_taa`, `fence_no_aa`, `fence_taau_1_5x`, `fence_taau_2x`, `disocclusion_frame_4`, `reactive_frame_24`) pass unchanged.
- **10.6: VSM caching per view** (2026-12-01). S8 as approved: each view drawn keeps its own page table over the shared physical pool, so a second editor viewport or a capture no longer clears the main view's cache.
  - **Built:** `vsm/views.rs` (`ViewTables`, `ViewSlot`): per view slot its table (`PageStore`, now one buffer each), `CacheState`, clipmap origins, `LocalSlots` and the stale spheres it missed; the pool, the owners buffer, the depth range and the caster ledger stay shared. `[render.vsm] views` (1..=16, default 2; errors name the field; in `concordia new`'s template) bounds the slots; a view beyond them takes the least recently drawn view's slot and reports `CacheReset::View` (its meaning is now "another view took this view's table"). Owner words carry the slot (`slot << 24 | entry + 1`, `OWNER_VIEW_SHIFT`); the eviction kernels read each owner's table through per-frame view rows (table index, idle frames), aging another view's pages by its idle frames, so eviction is LRU across views; a view's reset frees only its own pages (`vsm_release_view`). `ShadowStats::view_tables` counts the slots (editor schema regenerated). `render.set_shadows` is unchanged.
  - **Decisions:** (1) *Owner words name their view's slot* rather than a pool per view or a single table with view offsets: the entry-side kernels (marking, residency, allocation, binning, sampling) run unchanged on the drawn view's table, and only the three owner-side kernels (histogram, ties, evict) and allocation change. (2) *Other views' pages age by their idle frames in eviction* (`kept_age`): the least recently drawn view gives pages up first, and the drawn view's requested pages are never evicted, so residency stays history-free. (3) *Invalidations are queued per view*: the ledger runs once per frame (it describes the world, not a view); its stale spheres are applied to the drawn view and queued for the others until their next frame; past 65,536 queued spheres a view resets instead (`CacheReset::View`) so memory stays bounded. (4) *Light, depth-range and settings changes reset each view lazily* through its own key; scene and technique resets mark every view; new owners (pool or `views` changed) drop every slot. (5) *Default 2, at most 16*: a table is up to ~10 MB (24 levels and 64 local lights), and owner words have 7 bits for the slot. (6) The 4.7b test `camera_cut_keeps_the_cache_and_a_view_change_resets_it` asserted the behaviour S8 replaces (another view clears the cache); it is now `camera_cut_keeps_the_cache_and_a_new_view_starts_its_own`, which also checks that the first view's pages survive the second view (stronger, not weaker).
  - **Measured** (the VSM yard, 320 × 180, Vulkan, not perf): one view, after its first frame a still scene draws 0 pages per frame (unchanged). Two views alternating (eyes at (0, 3, 6) and (9, 5, 2)): before, every frame cleared the cache and redrew all its pages (31 and 22 per frame); now each draws 0 per frame after its first frame, with 2 tables held. A third view takes the least recent table and draws its 27 pages; the other view still draws 0.
  - **Tests** (first run failing: the four renderer and settings tests, each for the missing behaviour: `cache_reset` was `View` where the second view should start its own table, `view_tables` 0, and `views = 0` accepted): `second_view_keeps_the_first_views_cache`, `view_count_bounds_the_page_tables`, `casters_moved_under_another_view_invalidate_its_pages` (two views alternating against an uncached renderer, byte-identical every frame; fails with the per-view queue removed), `camera_cut_keeps_the_cache_and_a_new_view_starts_its_own`, `views_parse_and_reject_out_of_range`; unit `vsm::views::tests::*` (3); GPU `eviction_reaches_other_views_tables_least_recent_first` (written after the kernels, as device code may be). Log: `cargo nextest run -p concordia-render --test vsm --test vsm_layout` 59/59 (including the unchanged `cached_frames_equal_uncached`, `local_cached_frames_equal_uncached` and the VSM goldens); `--lib -E 'test(/vsm::/)'` 19/19; the other `vsm`-named render tests 3/3; `concordia-cli --test cli_new` 5/5; clippy `-p concordia-render -p concordia-cli --all-targets -D warnings` clean. No images created or re-blessed.
  - **Mutation follow-up** (the lead's 10.6 run: 18 of 20 killed): two tests added for the survivors, each failing with its mutant applied and passing without. `scene_reset_clears_every_views_cache` kills `render/views-reset-all-first-only` (with only the first slot reset, view 1's next frame doesn't report `CacheReset::Scene`). `view_count_bounds_keep_the_other_views_pages` kills `render/job-store-reset-swapped` (a taken table clearing every owner leaves `pool_used` at the third view's pages alone, without view 1's kept ones); it also checks view 1 against an uncached render after the takeover. Its name matches the mutant's `test(/view_count_bounds/)` filter.
- **10.0: gate scenes, the gate's failing files, the CSM fallback report, ADR-0220** (2026-12-01).
  - **Gate scenes** (`examples/m10-shadows`, CC0; `just shadows-build`, `tests/tools/shadows_build.rs` on the shared `SceneBuilder`): the **lantern hall** (48 × 28 m, 13 crate rows: 2,136 still casters; 20 shadowed lanterns; 32 `Movable` walkers in the aisles), the **spell arena** (M4's arena geometry, now `concordia_tests::arena`, shared with `lighting_build`; 24 shadowed spots and 24 shadowed points, 16 named `Moving …`; 64 `Movable` characters; M4's isometric view), the **glass hall** (fog 0.05/m; the sun through red, amber and blue stained glass and one open window; a lamp behind a translucent screen; three alpha-cutout foliage panels under a spot light; a `Moving glass` pane and a `Moving crate`) and the **rubble** (M4's `spell_arena_soft`: the arena under its eight 0.4 m lights, the camera low over the rubble). Generated: a rock and a column (M4's recipes), a capsule and a Worley leaf texture (sidecars only in git). `SceneBuilder` gained `open_project`, `write_material`/`Slab` (moved from `sparx_build`), `import`, `room` (from `photon_build`), `rows` and `screenshot`.
  - **References** (direct light, `max_bounces` 1, 640 × 360, `tests/golden/m4_reference/`): `m10_lantern_hall_eye`, `m10_lantern_hall_iso`, `m10_spell_arena_iso`, `m10_rubble_close` (4,096 spp) and `m10_glass_hall_eye`, `m10_glass_hall_iso` (16,384 spp, firefly cap 10). Traced on the RTX 3090 in 2–24 s each; noise FLIP 0.0008–0.0074.
  - **Gate files** (`tests/gates/m10_*.rs`, shared helpers in `concordia_tests::shadow_gate`: each gate opens a temporary copy of the project, since engines on one project share its scenes' journals; `just gate-tests M10` selects them):
    1. `m10_correctness`: 300 scripted frames (every `Walker`, `Character` and `Moving` entity moves) in the lantern hall, the spell arena and the glass hall, byte-identical with `[render.vsm] cache` on and off: **holds today**; fails on its translucency guard (the stained glass doesn't tint the floor) naming 10.3.
    2. `m10_caching`: the lantern hall's still phase redraws no still caster's page (`pages_invalidated` and `static_hint_moved` 0 each frame: **holds**); two views alternating, each a capture continuing its own offscreen view, may not find more than 5 % of their pages new: every frame's pages are all new (`cache_reset: View`), so it fails naming 10.6. (Moving one view's camera keeps the cache: a free-view alternation in one history drew 247 new pages once, then 0–3.)
    3. `m10_quality`: every view's mean FLIP against its reference within the bar in `m10_quality_gaps.ron` (0.1; no gaps yet; the glass hall's misses name 10.3); the stained glass's colour on the floor (10.3), the fog behind the screen and the foliage's shadow on the west wall within 25 % of the path tracer's (regression guards: both hold today), particle shadows (10.3b; no emitter yet); the rubble's 0.4 m lights at least half-way from the point lights' FLIP to the noise floor (10.4).
    4. `m10_temporal`: the TAA trail 4 frames after a mover stops within 3× a control run's, on VSM (a walker, a character, the crate in the open sunbeam) and CSM (the crate): fails naming 10.5.
    5. `m10_perf`: `concordia perf run` on `tests/perf/scenes/m10-*.perf.ron`, the shadow passes and frame printed, the spell arena against the outline's 3.0 ms, never failing (S9; not run in 10.0: perf runs alone, in 10.9).
    6. `m10_fallbacks`: the spell arena with fragment atomics masked counts and logs its 48 lights as unshadowed by the fallback; with `max_local_lights` 16, 32 are counted as dropped and logged: **passes**.
  - **S2, the fallback is never silent:** `ShadowStats::local_lights_unshadowed_by_fallback` (the shadowed spot and point lights when `vsm` was asked for and fell back; 0 when `csm` was asked for) and one warning per renderer naming the reason and the lights (up to 16, then a count; `vsm::notices::ShadowNotices`). Lights beyond `max_local_lights` are logged once too (they were only counted).
  - **`capture.screenshot` `history`** (new param): continue offscreen view `n`'s temporal history (and its virtual shadow maps' view) instead of settling a fresh one, `temporal_frames` frames (default 1) per call (`Renderer::render_continued`). Captures settle a fresh history each, so without it the trail can't be measured through the Engine API (a first run measured 0 everywhere) and a headless second view doesn't exist.
  - **ADR-0220** (M10's scope after M4; supersedes ADR-0014, amends ADR-0091 item 6); `docs/design.md`'s M10 entry rewritten.
  - **The TAA trail, measured on the gate scenes** (320 × 180, own TAA, error per channel along the shadow's swept path against a converged image, as M4 4.7b's `trailing_error`; for 10.5):

    | case | 4 frames after the stop | 8 frames after | control | S7 bound (3× control) |
    |---|---|---|---|---|
    | lantern hall, `Walker 1` under a lantern (VSM) | 15.21 | 10.13 | 0.64 | 1.92 |
    | spell arena, `Character 0` (VSM) | 14.31 | 9.77 | 1.06 | 3.19 |
    | glass hall, `Moving crate` in the open sunbeam (VSM) | 29.91 | 21.06 | 0.86 | 2.59 |
    | glass hall, `Moving crate` (CSM) | 32.79 | 23.17 | 0.76 | 2.29 |

    As M4's yard (about 21 after 4 frames, 15 after 8, control 0.5): every case is 5–13× over S7's bound, on VSM and CSM alike. The first run, through settled captures, measured 0 everywhere (each capture starts a fresh history); the gate now fails on an all-zero measurement too.
  - **Decisions:**
    - *The rubble case is its own scene* built from the shared arena code (not a second view of `examples/m4-lighting`), so every gate scene lives in `examples/m10-shadows`; the M4 scene and references are unchanged.
    - *Items needing later steps fail on a check of the missing behaviour*, not a bare "pending" panic, wherever one can be measured today (the stained glass's tint, the second view's cache, the trail, the rubble's penumbrae), so they pass by themselves when the step lands; only particle shadows (no emitter until 10.3b) is a marker.
    - *The path tracer passes 1 − alpha, grey,* through blended surfaces, so the glass hall's references have white sun patches, not coloured ones; coloured transmission in the path tracer is 10.3's (S5), which re-blesses the glass hall's two references.
    - *Dropped lights are logged too* (gate item 6 asks for counted and logged); one line per renderer for each kind of loss.
    - *Gate engines journal to a copy* (`tempfile`): parallel gate tests on one project corrupted its scene journal (`journal line 2216 is corrupt`).
    - *The perf gate measures with GI off*, so the shadow passes aren't hidden behind Photon's.
  - **Found:** the lantern hall's first frame drops 13,881 of 147,796 caster-page pairs (`page_draws_dropped`: the pair buffers are full on a cold frame with 20 point lights over 2,136 casters; those pages lose shadows for a frame); later frames draw 2,849 pairs and drop none. For M7.
  - **Test log:** `csm_fallback_reports_unshadowed_local_lights` first failed to compile (no field), then on the count (0, not 2); `lights_beyond_max_local_lights_are_logged_once` on the missing log line; `m10_gate_scenes_load_headless` on the missing scene file; `capture_screenshot_can_continue_a_views_history` on the unknown `history` field. All pass, with `vsm::notices`'s unit tests and `shadow_gate`'s. The gate files fail as listed above. Snapshots of `capture.screenshot`'s schema updated (render and the M1 gate's, the latter by hand).
  - **After 10.3, 10.5 and 10.6 merged** (2026-12-01, RTX 3090, Vulkan):
    - *References re-traced* with 10.3's coloured shadow rays: `m10_glass_hall_eye`, `m10_glass_hall_iso` (16,384 spp; noise FLIP 0.0059 and 0.0043). The sun patches are now red, amber and blue.
    - *Item 1 passes:* 300 frames byte-identical with the cache on and off in all three scenes, and the stained glass tints the floor (red patch (0.539, 0.074, 0.057), blue (0.119, 0.185, 0.497), shade 0.008).
    - *Item 2 passes:* two views alternating (captures continuing views 1 and 2) draw their pages once (324 and 267 new), then 0–3 new pages a frame; the still phase redraws none.
    - *Item 3:* lantern hall 0.0093 / 0.0659, spell arena 0.0071, rubble 0.0230, glass hall iso 0.0512 (was 0.1183) meet the 0.1 bar; **glass hall eye 0.2787 is a known gap** (`m10_quality_gaps.ron`, Vulkan, M7 7.0d: a fog-filled view; the froxel fog lifts the shaded half and thins the coloured shafts, and the windows show the clear colour where the tracer sees sunlit fog, as M9's fog hall). Stained glass tinted (passes); the fog behind the screen 0.1043 against the tracer's 0.0881, the foliage's shadow 0.0049 against 0.0043 (within 25 %). Still failing, unmerged steps only: particle shadows (10.3b) and the rubble's penumbrae (soft 0.0230, hard 0.0234, bar 0.0127: 10.4).
    - *Item 4, the trail re-measured* (4 frames after the stop / 8 after / control): lantern hall walker (VSM) 15.09 / 10.11 / 0.64; spell arena character (VSM) 10.74 / 6.89 / 1.06; glass hall crate VSM 4.90 / 2.49 / 0.81, CSM 5.38 / 2.83 / 0.79. Still rejection took the sun's trail from about 30 to 5, as in 10.5's yard, but barely touched the local lights' (15.2 → 15.1, 14.3 → 10.7). Every case is a known gap in `m10_taa_trail_gaps.ron`, bar `gate_scenes` (error − 3 × control): the crate's under M7 7.0g (where it stopped, as 10.5 recorded), the local lights' under a new M7 item (the trail behind local-light shadows).
    - *`m1_mcp_screenshot` run* (binaries prebuilt): its `capture.screenshot` schema snapshot, edited by hand for `history`, passes; the test then fails on the M1 physics-stack golden, FLIP mean 0.0161 against 0.0150, a render change from main (that scene runs Photon by default; 10.7 changed card shadows), not 10.0's.
    - *Gate scenes load in one engine:* `m10_gate_scenes_load_headless` opens the four scenes in turn in one engine (`Opened::switch`), from 106 s to 46 s under load.
  - **Mutation follow-up** (13 of 17 killed in the first run; the four survivors now killed, each checked by applying the mutant):
    - `render/gate-history-capture-view-accepted`, `render/gate-history-ignores-temporal-frames`: new `capture_screenshot_history_takes_temporal_frames_and_refuses_the_capture_view` (three frames per call advance the phase to 2, then 5; `history: u64::MAX` is refused at `/history`).
    - `render/gate-continued-view-not-restored`: new `continued_frames_leave_the_selected_view_selected` (`Renderer::render_continued` on view 7, then an ordinary frame continues view 0 at phase 3; with the mutant it is view 7's phase 2).
    - `tests/gate-pixel-of-behind-eye-kept`: new `pixel_of_leaves_out_points_beside_the_view`.
    - The measurement helpers gained unit tests: `srgb_to_linear`, `luminance`, `mean_rgb`, `floor_pixels`, and the tint check, now `tinted_and_lit` with named thresholds (`TINT_RATIO` 1.5, `LIT_RATIO` 2.0), each tested on both sides of its threshold.

### What is built (checked in code, 2026-11-29)
Most of what the outline below plans to build already exists, because M4 arrived first (ADR-0091):
- **Local-light shadows, under VSM:** spot lights and point lights' six cube faces in virtual shadow maps (M4 4.7c), with caching, PCSS soft shadows from sized lights (4.7d; `source_radius` on point and spot lights, `DirectionalLight.angular_radius`), and tests such as `local_lights_cast_shadows_under_vsm`, `shadowed_local_lights_mark_their_pages`, `local_cached_frames_equal_uncached`, `sized_local_lights_soften_their_shadows` and `unshadowed_lights_cost_no_pages`.
- **The outline's 10.1:** `LocalShadowSettings` and `shadows` on `PointLight` and `SpotLight` (`concordia-render-types::shadow_settings`); `MeshRenderer.mobility` as `Auto | Static | Movable` (default `Auto`; `concordia-assets`).
- **The outline's 10.2 selection:** `concordia-render::shadow_select`: the top N lights by view coverage × candela, 10 % hysteresis, stable slots. Its header already says M10's atlas reuses it.
- **The outline's 10.6 invalidation model:** VSM's caster ledger (moving, added and removed casters invalidate only the pages they overlap; `static_hint_that_moves_invalidates_and_is_reported`, `moving_caster_invalidates_only_overlapping_pages`, `cached_frames_equal_uncached`).
- **`concordia-bvh`** (the crate the outline proposes, M4 G3): CPU build and refit, two-level instances, ray, nearest and closest-point queries, a GPU layout and hardware acceleration structures (M9 9.0b1). It has **no frustum or sphere-overlap query** yet.
- **The RHI:** `SetViewport`, `SetScissor`, `CopyTexture` (2D regions; 3D volumes since M9 9.0b3), `DrawIndirect` and `DrawIndexedIndirect` (M4 4.3a, D5). Caps can be masked in tests (`RhiCaps::masked`).
- **Perf:** per-pass GPU timing, `concordia perf run`, budget files (M4 4.1, M8 8.13); `render.stats.shadows` (technique, reason, pages, `local_lights_shadowed`, `local_lights_dropped`).
- **Where the gaps are:** VSM runs only where the device has bindless resources, fragment-shader atomics and 16,384-pixel attachment-less passes (`vsm::supported`). Elsewhere the renderer falls back to CSM, which **shadows only the sun**: local lights get no shadows at all there. Shadow maps hold **opaque casters only** (M9 9.8a1, 9.8a2 As built). The path tracer already lets 1 − alpha through blended surfaces, for surfaces and for fog (`transmittance_from`, 9.8a2), so the oracle for translucent shadows exists.

### What is left to build
Five shadow gaps found in M4–M9:
1. **Translucent and coloured shadows.** Blended casters shadow fully. In M9 this shows twice: translucent surfaces cast no partial shadow (9.8a1), and they don't shadow the fog in the renderer while the path tracer does (9.8a2), which the fog hall's translucent screen sits right on.
2. **Large local lights under-soften** (`later-backlog.md`, M4 4.7d): PCSS over the VSM estimates the penumbra from the blockers' average depth; for 0.4 m lights near short occluders (the spell arena's rubble) the path tracer's shadows nearly vanish while ours stay firm. M9 also wanted shadow-map ray tracing (SMRT).
3. **A trail behind moving shadows under TAA** (`later-backlog.md`, M4 4.7b): four frames after a box stops, the error along its swept path is about 21 (CSM 22.5, VSM 21.0) against 0.5 for a control run, and about 15 after eight frames. Neighbourhood clipping doesn't remove the stale history where the floor's motion vectors are zero. Today `moving_shadow_does_not_ghost_under_taa` only checks that VSM adds nothing to the trail.
4. **VSM caching for one view only** (`later-backlog.md`, M4 4.7b Q7): a frame for another view (a second editor viewport, an offscreen capture) clears the cache.
5. **Photon's card shadows stop at the clipmap** (M9 9.8b2, Not done): card radiosity and card shadow rays trace the clipmap only, so geometry beyond it doesn't block the sky or lights for the surface cache, while the gathers now reach it through `far_trace`.

### Decisions (S1–S11; approved: S1 2026-11-29, S2–S11 2026-12-01)
- **S1: M10 becomes "Advanced shadows" (the author's option A), and the tiled atlas is dropped** (the author, 2026-11-29). Concordia targets modern GPUs, and every current desktop GPU and Apple silicon has what VSM needs (bindless resources, fragment-shader atomics, 16,384-pixel attachment-less passes). VSM is the shadow technique for every light; CSM stays the sun's fallback. ADR-0014 is superseded and ADR-0091's item 6 amended to say so. The outline's phases 10.1–10.7 below are not built; their tests that describe VSM behaviour already exist in M4. CPU-only games (M14) are a separate milestone and unaffected.
- **S2: the fallback is never silent.** On a device without VSM, local lights render unshadowed. `render.stats.shadows` already reports the technique and the reason; M10 adds a one-time log line naming the reason and the shadowed lights left unshadowed, and a `local_lights_unshadowed_by_fallback` counter, with `csm_fallback_reports_unshadowed_local_lights` (VSM masked off with `RhiCaps::masked`).
- **S3:** *(dropped with the atlas: masked-VSM testing of an atlas tier.)* The other phases still run their tests with VSM masked off where they touch CSM (translucent shadows, S5; the TAA trail, S7).
- **S4:** *(dropped with the atlas: no MDI path.)* ADR-0222 is reused for SMRT (S6).
- **S5: translucent shadows store transmittance, not depth.** Blended casters render into a separate **transmittance layer** beside each shadow map (VSM pages, CSM cascades, atlas tiles): colour × (1 − alpha), multiplied front to back (a min-depth plus product, as in Unity HDRP's and McGuire & Enderton's public descriptions of coloured stochastic or translucent shadow maps). Opaque depth stays as is, so opaque shadows are unchanged bitwise. Layers exist for VSM pages and CSM cascades. Receivers multiply their light by the transmittance in front of them. Fog's in-scatter (9.8a2's `fog.inject`) samples the same layer, closing the renderer/path-tracer difference 9.8a2 recorded. Alpha-masked (cutout) casters get a cutout pipeline into the depth layer, which the outline left to 10.4.
- **S6: SMRT for sized lights, behind a setting.** Shadow-map ray tracing (marching a few rays per pixel through the stored depth toward the light's area, with depth extrapolation behind blockers; from Epic's public talks only, under `docs/clean-room.md`) replaces PCSS where it measurably matches the path tracer better: the spell arena's rubble case first. PCSS stays the default until the gate shows SMRT winning, and stays the low tier either way.
- **S7: the TAA trail is fixed in the temporal resolve, not in shadows.** Reject or reduce history where the lighting changed under a still surface (a luminance or shadow-change term in the clip, or a shadow-change reactive mask written by the shadow pass), so it fixes CSM and VSM alike. `moving_shadow_does_not_ghost_under_taa` gains an absolute bound: the swept-path error after four frames within 3× the control run's.
- **S8: VSM caches per view.** One page table per view over the shared physical pool, with a per-view LRU, so a second editor viewport or a capture keeps the main view's cache. Bounded by a `[render.vsm] views` setting (default 2).
- **S9: perf is measured and reported, never asserted** (as M9's P4). The outline's gate item 4 (3.0 ms / 6.0 ms p95 / 1.0 ms CPU) becomes a reported target; budgets are written with M7 7.0b's measurement on both reference machines and live in M7.
- **S10: Photon's card shadows reach the far field.** Card radiosity and card shadow rays continue through 9.8b2's `far_trace` past the clipmap, so far geometry blocks the sky and lights for the surface cache too. Small; it lands with the gate scenes that need it (the spell arena's distant towers).
- **S11: ADR numbers.** ADR-0220: M10's scope after M4 (supersedes ADR-0014's atlas; amends ADR-0091 item 6); ADR-0221: translucent and coloured shadows (transmittance layers); ADR-0222: SMRT for sized lights (was "indirect shadow draws", dropped with the atlas).

### Phases, revised
| Phase | Status | Change |
|---|---|---|
| 10.0 Refinement and measurement | **done** (2026-12-01; As built above) | this section; measure translucent casters in the port's content and the TAA trail on the gate scenes; gate scenes and failing gate files; S2's fallback report |
| **10.3 Translucent and coloured shadows** (new) | **done** (2026-12-01; As built above; every mutant killed or argued equivalent) | S5; VSM and CSM; fog samples it; layers only where a blended caster is in range (Q3) |
| **10.3b Particle shadows** (new, added 2026-12-01) | **done** (2026-12-01; As built above; sprites only, opt-in) | Sparx particles write their coverage into 10.3's transmittance layers (M11 V8; was in `later-backlog.md`) |
| **10.4 SMRT for sized lights** (new) | **done** (2026-12-01; As built above; SMRT stays opt-in, Q2 measured in 10.9) | S6 |
| **10.5 TAA trail behind moving shadows** (new) | **done** (2026-12-01; As built above; the whole-path bound is a known gap, M7 7.0g) | S7 |
| **10.6 VSM caching per view** (new) | **done** (2026-12-01) | S8 |
| **10.7 Photon's card shadows beyond the clipmap** (new) | **done** (2026-12-01; As built above; also fixes 9.4a's coarse-level card self-shadowing) | S10 |
| 10.8 Tooling | **done** (2026-12-01; As built above) | a transmittance view mode; `render.stats.shadows` gains the transmittance and fallback counters (S2); the tech artist's skill |
| 10.9 Gate | **done** (2026-12-02; As built above) | below |
| ~~10.1 components and settings~~, ~~10.2 selection~~ | **done in M4** (4.7b, 4.7c) | VSM uses them |
| ~~10.2 allocator, 10.3 culling, 10.4–10.6 atlas tiles and caching, 10.7 MDI~~ | dropped | S1 |

### Tests first, by step (in addition to the outline's tests that still apply)
- **10.0:** `m10_gate_scenes_load_headless`; the gate files exist and fail; `csm_fallback_reports_unshadowed_local_lights` (S2).
- **10.3:** `tinted_glass_casts_a_coloured_shadow_matching_the_path_tracer` (FLIP, direct light only); `half_transparent_panel_lets_half_the_light_through` (exact within a tolerance); `stacked_translucent_casters_multiply`; `opaque_shadows_are_bitwise_unchanged` (every existing shadow golden); `translucent_screen_shadows_the_fog_as_the_path_tracer_does` (the fog hall, closing 9.8a2's recorded difference); `alpha_cutout_casters_shadow_their_cutout`; on VSM and on CSM (VSM masked off).
- **10.3b:** `particles_cast_shadows_through_the_transmittance_layer`; `particle_shadows_off_is_bitwise_unchanged`; `particle_shadow_cost_is_counted`.
- **10.4:** `sized_light_penumbra_matches_path_traced_rubble` (the 4.7d case); `smrt_never_lights_what_a_hard_shadow_occludes_fully`; `pcss_stays_the_low_tier`.
- **10.5:** `moving_shadow_does_not_ghost_under_taa` with the absolute bound (S7) on CSM and VSM; `still_scenes_keep_their_taa_convergence` (the fix mustn't reject history everywhere).
- **10.6:** `second_view_keeps_the_first_views_cache` (pages drawn per frame stay at the still scene's count with two views alternating); `view_count_bounds_the_page_tables`.
- **10.7:** `far_geometry_shadows_the_surface_cache` (a far wall beyond the clipmap blocks the sun for a card; it didn't before).

### Milestone gate, revised
`just gate M10` on `examples/m10-shadows/` (procedural, CC0): the outline's **lantern hall** and **spell arena** (now lit through VSM), plus a **glass hall** (stained-glass panels, a translucent screen in fog, alpha-cutout foliage) and M4's **rubble** case for sized lights. It asserts:
1. **Correctness:** over a scripted 300-frame sequence, images byte-identical with caching on and off, on VSM, including translucent casters.
2. **Caching:** in the lantern hall's still phase VSM draws no pages for still casters; with two views alternating, neither view's cache is cleared.
3. **Quality against the path tracer:** coloured and translucent shadows, particle shadows (10.3b) and fog shadowed through the screen in the glass hall; sized-light penumbrae in the rubble case. Misses are known gaps for M7, never left out.
4. **Temporal:** the moving-shadow trail within S7's bound on CSM and VSM.
5. **Perf (reported, S9):** shadow GPU and CPU time per scene against the outline's targets, listed, never failing.
6. **No silent loss:** lights beyond the selection, and local lights left unshadowed by the CSM fallback (S2), are counted and logged.

### Effort, re-estimated
| Phase | Weeks |
|---|---|
| 10.0 Refinement and measurement | 0.5 |
| 10.3 Translucent and coloured shadows | 2.5 |
| 10.3b Particle shadows | 0.5 |
| 10.4 SMRT | 2 |
| 10.5 TAA trail | 1 |
| 10.6 VSM per-view caching | 1 |
| 10.7 Photon card shadows past the clipmap | 0.5 |
| 10.8 Tooling | 0.5 |
| 10.9 Gate | 1 |
| **Total** | **~10 weeks** (range 7.5–12.5) |

The outline's ~11 weeks were all atlas; with the atlas dropped, the milestone is the five gaps.

### Open questions for the author
- **Q1: answered (2026-11-29):** no devices without VSM are targeted; the atlas is dropped (S1).
- **Q2: answered (2026-12-01): SMRT becomes the default only if 10.4's measurements show it matching the path tracer better at an acceptable cost; otherwise opt-in for the high tier.** PCSS stays the low tier.
- **Q3: answered (2026-12-01): a transmittance layer only for lights whose range holds a blended caster, counted in `render.stats`.**


## Goal & context
M1 shadows only the sun. Point and spot lights are clustered and shaded, but they cast no shadows. The reference port is an isometric ARPG full of torches, lanterns and spell lights, so it needs many shadowed local lights per frame.

M10 adds a **tiled shadow atlas** for local lights:
- one large depth atlas, with one whole tile per light: 512² or 1024² for a spot light, and 6 tiles for a point light's cube faces;
- frustum and occlusion culling per tile, on the CPU;
- **static shadow caching**: static casters are drawn once and kept, and only moving casters inside a light's range are drawn each frame.

The aim is about 80% of virtual shadow maps' benefits at 20% of their architectural complexity. VSM (M4 4.7) shifts hundreds of 128² pages every frame and needs page marking from the depth buffer and GPU-driven page culling. The atlas culls per light instead, so a plain CPU frustum culler over a BVH handles 20–50 shadowed lights per frame. And a light that hasn't moved costs nothing for its static casters: the CPU never submits them.

**No meshlet pipeline is required.** The atlas works with M1's CPU-driven draws. An optional MultiDrawIndirect (MDI) path (10.7) serves GPU-driven renderers, including M4's meshlet path once it exists.

**What M1 leaves us** (in `crates/concordia-render`):
- `shadow.rs`: `CascadeSettings`, `PcfKernel`, `fit_cascades`, `split_distances` (stabilized cascades).
- `shadow_pass.rs`: `ShadowMaps` (persistent depth textures), `ShadowPush`, `ShadowDraw`, `ShadowJob`, `add_shadow_passes`, `world_bounds`.
- `renderer.rs`: `prepare_shadows`, and the whole-map cache `shadow_key` behind `RenderStats::shadows_cached` (reuse only when no caster, light or cascade changed).
- `forward.slang`: `sun_shadow` (filtered PCF; bias = constant + normal offset + slope-scaled, capped).
- `cull.rs`: `Frustum::new(view_proj)` and `Frustum::sees(world, lo, hi)`, used for camera culling.
- `lighting.rs`: `punctual_lights` packs four `float4` rows per light; `cluster.rs` assigns them to clusters.
- `extract.rs`: `DrawItem { cast_shadows, .. }` and `PunctualLight`; `scene_cache.rs`: `SceneCache`, which already knows which entities changed.
- `stats.rs`: `FrameStats` behind `render.stats`; `view_mode.rs`: `ViewMode` (including `shadow_cascades`).

**What the RHI lacks** (`concordia-rhi` `Command`): a viewport/scissor rect inside a render pass, a texture-to-texture region copy, and indirect draws (only `DispatchIndirect` exists). M10 adds the first two, and 10.7 adds the third.

**Clean room.** Shadow atlases and cached shadow maps are long-established techniques with public descriptions (see References). Epic's public VSM documentation is read for comparison only. No Unreal source is read, ported or paraphrased (`docs/clean-room.md`).

## Scope / Non-goals
**Scope**
- Shadows for spot and point lights, in one atlas, with tile sizes chosen per light by importance.
- Per-tile CPU culling: light range, tile frustum, and receiver-aware culling.
- Static and dynamic casters in separate layers, with explicit invalidation rules.
- Filtering consistent with the sun's PCF and bias model.
- The CPU draw path on every backend; an optional MDI path behind `RhiCaps`.
- `render.stats` counters and debug view modes for agents and the editor.
- Perf on the reference machine for 20–50 shadowed lights.

**Non-goals (deferred; see `later-backlog.md`)**
- The sun. It keeps M1's cascades; its static/dynamic split comes with M4's VSM clipmap (open question 6).
- Meshlets and GPU page marking (M4 4.3, 4.4, 4.7).
- Soft shadows beyond PCF: PCSS, shadow-map ray marching (M4 4.7 stage 2) and ray-traced shadows.
- Translucent and colored shadows, and alpha-masked casters beyond a cutout test (decided in 10.4).
- Dual-paraboloid or tetrahedral point-light maps. The author chose six cube faces.
- Skinned meshes as *static* casters. They are always dynamic.

## Dependencies (what must already exist, from which milestone)
| Needed | From |
|---|---|
| Render graph, imported persistent textures, depth-only pipelines | M1 1.5–1.6 |
| CSM: `CascadeSettings`, `PcfKernel`, the bias model, `shadow_key` caching | M1 1.6 |
| Clustered punctual lights (`lighting.rs`, `cluster.rs`), `PointLight`, `SpotLight` | M1 1.6 |
| `render.stats` (`FrameStats`), `ViewMode`, `capture.screenshot` | M1 1.16 |
| Golden images with FLIP (`concordia-testkit`), the self-hosted GPU runner | M1 |
| Incremental extraction (`SceneCache`) for change detection | M1 |
| Skinned meshes (always dynamic casters) | M2 |
| Per-pass GPU timing (`PassTimer`), `tests/perf/reference.ron`, budget files | M4 4.1, if it has landed (else 10.0 builds the minimum and 4.1 extends it) |
| Indirect draws in the RHI | M4 4.3, if it has landed (else 10.7 adds them and 4.3 reuses them) |

## Crates, modules & directories (created / touched)
**Created**
- `crates/concordia-bvh/` *(proposed; open question 8)*: CPU AABB trees with frustum and sphere queries, refit and deterministic builds. It has no renderer dependency. M4's shared ray `bvh` module (4.8) should grow from it, not beside it.
- `concordia-render::shadow_atlas` (module): `settings.rs`, `select.rs` (importance), `alloc.rs` (the atlas allocator), `cull.rs` (per-tile caster lists), `cache.rs` (layers and invalidation), `pass.rs` (graph passes), `mdi.rs` (10.7).
- `examples/m10-shadows/`: original gate scenes (below), procedural, CC0.
- `tests/gates/m10_shadow_atlas.rs`, `tests/gates/m10_shadow_perf.rs`; `tests/golden/m10_shadows/`.

**Touched**
- `concordia-rhi` (+ Metal and Vulkan backends): `Command::SetViewport` and `Command::SetScissor`, `Command::CopyTexture` (region copy, depth formats), and in 10.7 `Command::DrawIndexedIndirect` with a draw count.
- `concordia-render`: `PointLight` and `SpotLight` gain `shadows: Option<LocalShadowSettings>`; `cull.rs` gains world-space AABB and sphere tests; `lighting.rs` packs a shadow index; `forward.slang` gains `local_shadow`; `FrameStats` and `RenderStats` gain `ShadowAtlasStats`; `ViewMode` gains two modes; `AGENTS.md` invariants and references.
- `concordia-assets`: `MeshRenderer` gains `mobility: Mobility` (open question 3).
- `concordia-cli`: `concordia new` writes a commented `[render.shadow_atlas]` table.
- `editor/ui`: regenerated schemas (`just editor-schemas`).
- `concordia-studio`: the tech artist's skill text mentions the new view modes; no new MCP tools (open question 9).

## Phases
### Phase 10.0: Refinement and measurement
- **Objective:** reconcile with the renderer as built and with M4's state, and fix the gate's numbers.
- **Deliverables:**
  - an updated plan, with the author's answers to the open questions;
  - measurements on the reference M3 Pro: tile-render cost per 1,000 caster draws, atlas memory at 4096² and 8192² in `Depth32Float` (and `Depth16Unorm`), a region copy's cost, and the cost of one render pass over a large atlas with scissored tiles (TBDR load and store);
  - the gate scenes in `examples/m10-shadows/`, loading headless;
  - perf plumbing: reuse M4 4.1's harness if it exists; otherwise the minimum it would build first (`tests/perf/reference.ron`, `NotReference`, budget files), so 4.1 extends it rather than duplicating it;
  - ADR-0220 (atlas architecture) drafted.
- **Tests first:**
  - `m10_gate_scenes_load_headless`;
  - the gate test files exist and fail (`tests/gates/m10_*.rs`).
- **Done criteria:** budgets are written to `tests/perf/budgets/m10-*.budget.ron`, never to code; the open questions are answered or deferred by name.

### Phase 10.1: Local-light shadow components and atlas settings
- **Objective:** let a scene ask for shadows on a point or spot light, and let a project size the atlas.
- **Deliverables:**
  - `LocalShadowSettings` (reflected, `deny_unknown_fields`): `resolution: TileResolution` (`Auto` or a fixed power of two, 128–2048), `depth_bias`, `normal_bias`, `pcf: PcfKernel` (reused from `shadow.rs`), `near` (clip distance), `priority` (importance weight);
  - `PointLight.shadows` and `SpotLight.shadows`: `Option<LocalShadowSettings>`, off when absent, like `DirectionalLight.shadows`;
  - `ShadowAtlasSettings` in `concordia.toml` `[render.shadow_atlas]`: `size` (default 4096, set in 10.0), `min_tile`, `max_tile`, `max_shadowed_lights` (default 64, M4's figure), `static_cache` on or off;
  - `Mobility` (`Static`, `Movable`) on `MeshRenderer`, carried into `DrawItem`;
  - extraction carries the settings into `PunctualLight`.
- **Tests first:**
  - `local_shadow_settings_reject_out_of_range_values` (each bound; a descriptive `RenderError`, no panic);
  - `tile_resolution_rejects_non_powers_of_two`;
  - `lights_without_shadows_extract_exactly_as_before` (`PunctualLight` equality with M1);
  - `shadow_atlas_settings_parse_from_concordia_toml` and `unknown_atlas_keys_are_errors`;
  - `mobility_defaults_and_roundtrips_in_scene_text` (`insta`);
  - `schema_snapshots_include_local_shadow_settings` (`insta`).
- **Implementation notes:** validation mirrors `CascadeSettings::validate`. Bias lives in the settings but is applied at sampling (as for the sun), so bias changes never invalidate the cache (10.6). Run `just editor-schemas` after the reflected types change.
- **Done criteria:** a scene with shadowed lights saves, loads and renders exactly as M1 did (no shadows drawn yet).

### Phase 10.2: Light selection and the atlas allocator (CPU)
- **Objective:** each frame, decide which lights get shadows and where their tiles go, deterministically and stably.
- **Deliverables:**
  - `select::importance(light, camera)`: projected screen size of the light's influence sphere × luminous intensity × `priority`, zero when the sphere is outside the camera frustum;
  - `select::choose(lights, settings) -> Selection`: at most `max_shadowed_lights`, by importance, ties broken by entity id;
  - tile size from importance (`Auto`) or the fixed resolution, clamped to `min_tile..=max_tile`, with hysteresis so sizes change only when importance moves past a threshold by a margin;
  - `alloc::AtlasAllocator`: a power-of-two quadtree (buddy) allocator over the atlas; a point light's six faces share one size; lights keep their tile while their size is unchanged; eviction of tiles unused for N frames; when demand exceeds the atlas, the least important lights step down one size first, then drop to unshadowed;
  - `ShadowAtlasStats` begins: `lights_shadowed`, `lights_dropped`, `tiles`, `atlas_used` (fraction), `reallocations`.
- **Tests first:**
  - `allocated_tiles_never_overlap` (`proptest`, random light sets and frame sequences);
  - `tiles_stay_inside_the_atlas` (`proptest`);
  - `tile_sizes_are_powers_of_two_within_bounds` (`proptest`);
  - `point_light_faces_share_one_size`;
  - `more_important_light_never_gets_a_smaller_tile` (`proptest`);
  - `atlas_layout_is_deterministic_for_the_same_inputs` (two runs; and input order shuffled);
  - `stable_lights_keep_their_tiles_across_frames` (the cache depends on it);
  - `hysteresis_stops_size_flapping` (importance oscillating ±5% around a threshold keeps one size);
  - `over_budget_downsizes_least_important_first`;
  - `lights_that_do_not_fit_are_counted_never_silent` (`lights_dropped`, plus a log line, like `cluster_overflow`);
  - `freeing_everything_returns_the_whole_atlas` (no fragmentation leak after churn);
  - `off_screen_lights_get_no_tile`.
- **Implementation notes:** M4 4.7 lists `many_local_lights_select_top_64_by_importance`. This phase writes that selection once, as `shadow_atlas::select`, and VSM reuses it. References: Knowlton's buddy allocator; Jylänki's rectangle-packing survey; Godot 4's positional shadow atlas (MIT, documented quadrant subdivision).
- **Done criteria:** all tests green; allocation of 64 lights takes ≤ 50 µs (criterion bench, `crates/concordia-render/benches/BASELINE.md`).

### Phase 10.3: Caster index and per-tile culling (CPU)
- **Objective:** for each tile, list exactly the casters that can affect it, fast enough for 50 lights over 10,000 casters.
- **Deliverables:**
  - `concordia-bvh`: an AABB tree (binned SAH build, refit, deterministic leaf order) with frustum and sphere queries;
  - two indexes in the renderer: a static BVH (rebuilt or refit only when a static caster changes, driven by `SceneCache` changes) and a small per-frame dynamic list (or BVH) for `Movable` casters;
  - `cull.rs` grows world-space `Frustum::sees_aabb(lo, hi)` and a sphere test; the corner transform moves to the index, so no allocation per test;
  - per tile: range sphere query → tile frustum (spot, or each cube face) → **receiver-aware culling**: a caster is kept only if its shadow, extruded away from the light to the range, can reach the camera frustum;
  - per-tile caster lists split by layer (static, dynamic), sorted by pipeline then entity id (the M1 draw-order rule);
  - `ShadowAtlasStats` gains `casters_tested`, `casters_culled`.
- **Tests first:**
  - `bvh_frustum_query_matches_brute_force` (`proptest`);
  - `bvh_sphere_query_matches_brute_force` (`proptest`);
  - `bvh_refit_after_a_move_matches_a_rebuild` (same query results);
  - `bvh_build_is_deterministic`;
  - `casters_outside_light_range_are_never_listed`;
  - `spot_tile_culls_casters_outside_the_cone`;
  - `cube_face_lists_only_casters_in_its_frustum` (a caster on a face seam is in both);
  - `receiver_aware_culling_has_no_false_negatives` (`proptest`: every caster whose shadow volume meets the view frustum is kept);
  - `cast_shadows_false_is_never_listed`;
  - `tile_caster_lists_are_deterministic_and_ordered`;
  - `cull_50_lights_over_10k_casters_within_budget` (criterion; ≤ 0.5 ms on reference, provisional; also in `just perf-smoke`).
- **Implementation notes:** occlusion culling on the CPU path is receiver-aware culling only. True occlusion (casters hidden behind other casters from the light) comes in the MDI path, against the cached static depth (10.7); masked software occlusion is a measured option (open question 7). References: Ericson, *Real-Time Collision Detection* (AABB trees, frustum tests); Wald 2007 (binned SAH); Assarsson & Möller 2000 (frustum-box tests).
- **Done criteria:** all tests green; the bench numbers are recorded in `BASELINE.md`.

### Phase 10.4: Spot shadows in atlas tiles
- **Objective:** the first shadowed local light on screen, sampled with the sun's filter and bias model.
- **Deliverables:**
  - RHI: `Command::SetViewport` and `Command::SetScissor` on Metal and Vulkan (and the recording test backend);
  - a persistent atlas texture (`ShadowAtlas`, like `ShadowMaps`), imported into the graph;
  - spot projection: perspective, reverse-Z, field of view = 2 × outer angle plus a guard band of PCF-radius texels, `near` to `range`;
  - one depth pass per frame over the atlas (`LoadOp::Load`, tiles cleared by a scissored clear or a depth-writing quad), drawing each tile's casters with a viewport per tile; `ShadowPush` gains a view-projection index instead of `cascade`;
  - shading: `lighting.rs` packs a shadow index in the light's fourth row; a shadow buffer holds each light's matrices and tile rects; `forward.slang`'s `local_shadow` samples with `PcfKernel` and the same bias terms as `sun_shadow`, with the texel size taken at the receiver's distance; taps are clamped to the tile's inner rect.
- **Tests first:**
  - `set_viewport_and_scissor_limit_rasterization` (RHI conformance, every backend);
  - `spot_shadow_footprint_matches_analytic_projection` (a box over a plane: the shadow mask's IoU against the CPU-projected silhouette ≥ 0.98);
  - `pcf_taps_never_read_a_neighbor_tile` (neighbor tiles filled with a near-depth pattern: the image is unchanged);
  - `spot_shadow_has_no_acne_or_peter_panning` (a lit plane is fully lit; a box's contact shadow starts within one texel);
  - `local_bias_terms_match_the_sun_formula` (CPU reference of the shader's bias, against `sun_shadow`'s);
  - `x5_kernel_is_softer_than_x3` (penumbra width);
  - `unshadowed_lights_render_byte_identical_to_m1` (the M1 light goldens, unchanged);
  - `spot_shadow_regression_goldens` (`tests/golden/m10_shadows/spot_*.png`, mean FLIP ≤ 0.01);
  - `atlas_texture_is_reused_across_frames` (`RenderStats::allocations` = 0 once warm).
- **Implementation notes:** keep one render pass over the atlas per frame if 10.0 shows that a scissored pass over a large attachment is cheap on TBDR; otherwise group tiles by region. Alpha-masked casters use a cutout pipeline only if 10.0 finds them in the port's content.
- **Done criteria:** goldens blessed by eye and passing; the spot-light test scene is in the editor's viewport.

### Phase 10.5: Point shadows (six cube faces)
- **Objective:** omnidirectional shadows from six tiles, with no seams.
- **Deliverables:**
  - six face projections (90° plus the guard band), one tile each, all one size;
  - face selection in the shader by the major axis of light-to-receiver; taps stay inside the chosen face's tile;
  - faces whose frustum cannot reach the camera's view are skipped (no draws; the tile still exists so its cache survives).
- **Tests first:**
  - `point_shadow_covers_all_six_directions` (a box on each axis: each casts);
  - `cube_face_seams_are_invisible` (receivers across a face boundary: no discontinuity above a threshold; a golden with a seam mask);
  - `face_selection_matches_cpu_reference` (`proptest` over directions);
  - `faces_outside_the_view_are_not_drawn` (counter);
  - `point_shadow_regression_goldens` (mean FLIP ≤ 0.01).
- **Implementation notes:** references: Gerasimov, "Omnidirectional Shadow Mapping" (GPU Gems, ch. 12); King & Newhall, "Efficient Omnidirectional Shadow Maps" (ShaderX3).
- **Done criteria:** goldens pass; a torch-lit test room looks right by eye.

### Phase 10.6: Static caching and invalidation
- **Objective:** a light that hasn't moved costs nothing for its static casters: the CPU never submits them.
- **Deliverables:**
  - two layers per tile: the **static** layer holds only `Static` casters and persists; the **active** tile is what the forward pass samples;
  - a tile with no dynamic casters in range is its own cache: when nothing changed, it is reused as is (zero draws), like M1's `shadow_key` reuse;
  - a tile with dynamic casters: copy its static layer into the active tile (`Command::CopyTexture`, or a depth-writing quad; 10.0 picks), then draw only the dynamic casters;
  - static copies live in a smaller static-copy pool (open question 4), allocated by the same `AtlasAllocator`;
  - a cache key per tile: light pose, range, angles, near, tile rect and size, and a hash of the static casters listed for it;
  - invalidation rules (all of them; nothing else invalidates):
    1. the light moved, rotated, or changed range, angle or `near`;
    2. a static caster was added, removed, moved, changed mesh or toggled `cast_shadows`, and its old **or** new bounds overlap the light's range;
    3. the tile was reallocated, resized or evicted, or the atlas was resized;
    4. a mesh asset used by a listed static caster was hot-reloaded;
  - not invalidating: bias and PCF changes (applied at sampling), color and intensity, camera motion;
  - a moving light draws everything straight into its active tile and keeps no static layer until it has been still for one frame;
  - a dynamic caster that leaves a light's range triggers one more copy, so its shadow is erased;
  - a `Static` caster that moves on many consecutive frames is logged once (it should be `Movable`), and counted;
  - `ShadowAtlasStats` gains `tiles_drawn`, `tiles_reused`, `static_hits`, `static_draws`, `static_draws_skipped`, `dynamic_draws`, `static_churn`.
- **Tests first:**
  - `static_draws_skipped_when_no_light_moved` (frames 2..N of a static-light scene with walkers: `static_draws` = 0 and `static_draws_skipped` = the static casters in range, every frame);
  - `cached_frames_match_uncached_frames` (a scripted 300-frame sequence with lights and casters moving: images byte-identical with `static_cache` on and off; the key oracle);
  - `cache_invalidation_matches_a_reference_model` (`proptest`: random operations on lights and casters; the set of redrawn tiles equals a brute-force model of the rules above, and no tile is stale);
  - `moving_a_light_redraws_only_its_tiles`;
  - `moving_a_static_caster_invalidates_only_lights_it_overlaps` (old and new bounds);
  - `adding_or_removing_a_static_caster_invalidates_overlapping_lights`;
  - `toggling_cast_shadows_invalidates`;
  - `mesh_hot_reload_invalidates_its_users`;
  - `tile_reallocation_invalidates_its_cache`;
  - `bias_change_does_not_invalidate_the_cache`;
  - `dynamic_caster_redraws_its_tile_without_static_draws`;
  - `dynamic_caster_leaving_a_light_clears_its_shadow_next_frame`;
  - `static_caster_that_keeps_moving_is_reported_once`.
- **Implementation notes:** change detection comes from `SceneCache` (what changed per entity), never from a per-frame scan of every caster. References: Sousa & Geffroy, "The Devil is in the Details: idTech 666" (SIGGRAPH 2016 Advances; a shadow atlas with cached static shadows); Unity HDRP's public documentation on cached and mixed cached shadows; Godot 4 (MIT).
- **Done criteria:** all tests green; in the lantern hall scene, a still frame submits no static draws.

### Phase 10.7: The MDI path (optional, behind caps)
- **Objective:** the same shadows from GPU-written draw lists, for GPU-driven renderers, with occlusion culling of dynamic casters.
- **Deliverables:**
  - RHI: `Command::DrawIndexedIndirect { buffer, offset, count }` (multi-draw; a loop of single draws where the backend lacks a count), shared with M4 4.3's compute + indirect fallback and M11 11.7's particle renderers (ADR-0015; whichever lands first adds it);
  - per-instance data in one buffer (the 4.3 layout if it exists) and a compute pass that culls instances per tile (range, frustum) and writes indirect arguments;
  - **occlusion of dynamic casters against the static layer:** a max-depth pyramid built from each tile's cached static depth; a dynamic caster entirely behind static depth from the light's view adds no shadow and is culled;
  - path choice: `ShadowDrawPath::{Cpu, Indirect}` from `RhiCaps`, overridable in `[render.shadow_atlas]`; cap masking in tests.
- **Tests first:**
  - `indirect_path_matches_cpu_path` (byte-identical images on the gate scenes, or FLIP ≤ 0.001 if draw order differs);
  - `indirect_path_falls_back_to_cpu_when_masked`;
  - `gpu_tile_culling_matches_cpu_lists` (readback of the per-tile instance lists vs 10.3's);
  - `dynamic_casters_hidden_behind_static_depth_are_culled` (counter);
  - `static_depth_occlusion_has_no_false_negatives` (images identical with occlusion on and off);
  - `indirect_draw_calls_are_bounded_by_tiles` (one indirect call per tile and layer).
- **Implementation notes:** references: Haar & Aaltonen, "GPU-Driven Rendering Pipelines" (SIGGRAPH 2015); Wihlidal, "Optimizing the Graphics Pipeline with Compute" (GDC 2016); Greene et al., "Hierarchical Z-Buffer Visibility" (SIGGRAPH 1993).
- **Done criteria:** tests green; the gate runs on both paths.

### Phase 10.8: Tooling: stats, view modes, agents
- **Objective:** agents and the editor can see what the atlas does and why.
- **Deliverables:**
  - `FrameStats.shadow_atlas: Option<ShadowAtlasStats>` in `render.stats` (null when no light is shadowed);
  - view modes, appended to `ViewMode` (the shader index order stays stable):
    - `shadow_tiles`: the lit image tinted by the tile size of the light shadowing each pixel (a `forward.slang` branch, like `shadow_cascades`);
    - `shadow_atlas`: the atlas itself, tiles outlined and tinted by light, static and dynamic layers marked (a separate debug pass; `AGENTS.md`'s view-mode invariant is updated);
  - the tech artist's skill text: how to read the counters and when to mark meshes `Movable`;
  - no new MCP tool: `render_stats` and `capture_screenshot` (with `view_mode`) are already in the tech artist's scope (open question 9).
- **Tests first:**
  - `render_stats_reports_shadow_atlas_counters` (schema snapshot, `insta`; values from a known scene);
  - `shadow_tiles_view_mode_golden`;
  - `shadow_atlas_view_mode_golden`;
  - `view_mode_order_is_stable` (the existing modes keep their numbers);
  - the ADR-0073 role-budget test passes unchanged;
  - editor schemas are fresh (`just editor-schemas` leaves no diff).
- **Done criteria:** an agent can explain a frame's shadow cost from `render.stats` alone.

### Phase 10.9: Gate
Write the gate tests at the start of the milestone (10.0); this phase makes them pass on the reference machine and updates the plan's Status.

## Milestone gate
`just gate M10` runs `tests/gates/m10_shadow_atlas.rs` and `m10_shadow_perf.rs` on original scenes in `examples/m10-shadows/` (our own content, procedural):
- **lantern hall:** 20 static point lights, about 2,000 static casters, 32 walking capsule characters;
- **spell arena:** 48 shadowed lights (24 spot, 24 point: 168 tiles), 16 of them moving, 64 moving characters, isometric camera;
- **analytic bench:** single spot and point lights over boxes and planes, for footprints and seams.

It asserts:
1. **Correctness:** over a scripted 300-frame sequence in each scene, images are byte-identical with the static cache on and off, on both draw paths (CPU, and MDI where caps allow).
2. **Caching:** in the lantern hall's still phase, `static_draws` = 0 every frame, and `dynamic_draws` equals the dynamic casters in range; when one light moves, only its tiles are redrawn.
3. **Quality:** spot footprint IoU ≥ 0.98; no visible cube seams; regression goldens within mean FLIP 0.01.
4. **Scale on reference** (provisional, set in 10.0; 1920×1080): in the spell arena, shadow GPU work ≤ 3.0 ms median in the steady state and ≤ 6.0 ms p95 on a frame where every light moves; CPU shadow preparation (selection, allocation, culling, draw lists) ≤ 1.0 ms for 50 lights. Off-reference runs report `NotReference`.
5. **No silent loss:** lights beyond the atlas or `max_shadowed_lights` are counted in `lights_dropped` and logged.

If M4 4.1's path tracer exists by then, the analytic bench also gets direct-only reference goldens against `concordia-pathtrace`.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Atlas memory: two 8192² `Depth32Float` layers are 512 MB | Default 4096²; static copies only for tiles that also have dynamic casters (open question 4); 10.0 measures `Depth16Unorm`. |
| Tile sizes flapping as the camera moves, which empties the cache | Hysteresis and the `stable_lights_keep_their_tiles` test; `reallocations` in `render.stats`. |
| Meshes marked `Static` that actually move, so caches thrash | Invalidation stays correct regardless; `static_churn` and a one-time log tell the author which entity to mark `Movable`. |
| One render pass over a large atlas is slow on Apple's tile-based GPUs | Measured in 10.0; fall back to grouped passes by region. |
| Cube-face seams and PCF reading neighbor tiles | Guard bands, tap clamping, and dedicated seam and neighbor tests. |
| Duplicating M4's VSM work (selection, invalidation, stats, BVH) | One `shadow_atlas::select`, one invalidation model and one `concordia-bvh`; M4 4.7 reuses them (see M4's note). |
| CPU culling cost grows with casters | BVH queries, receiver-aware culling, static caching (statics aren't even listed for unchanged tiles), and the MDI path. |
| Clean-room contamination (VSM is an Unreal feature) | Atlases are older public techniques; Epic's public VSM docs are read for comparison only; every module's `AGENTS.md` lists its references. |

## Open questions
Each is for the author, with a recommendation.
1. **How does the atlas relate to M4's VSM?** Options: an *alternative* (VSM is dropped for local lights), a *precursor* (the atlas ships first and VSM replaces it), or a *fallback tier* (VSM is the default and the atlas serves devices without it). *Recommendation:* a precursor that stays as the default local-light tier. The atlas becomes the local-light shadow path for every project, and the only one without meshlets. M4 4.7 keeps the sun's VSM clipmap, and VSM for local lights becomes an opt-in high tier, kept only where it measurably beats the atlas on the gate scenes. Both share the light selection, the invalidation model and the stats. M4's "spot and point lights in VSM" and "VSM default, CSM fallback" ADR would be updated to say so.
   *Amended (2026-11-27, M4 4.7c, ADR-0091):* M4 arrived first, so the relation flips: **VSM is the default local-light shadow path wherever the device runs it**, and the atlas becomes the fallback tier for devices or projects without VSM (as CSM is for the sun). Already shared and to be reused, not rewritten: `LocalShadowSettings` and `shadows` on `PointLight`/`SpotLight`, the selection (`concordia-render::shadow_select`: top N by view coverage × candela, 10 % hysteresis, stable slots), the invalidation model (the caster ledger and `MeshRenderer.mobility`) and the `render.stats.shadows` counters (`local_lights_shadowed`, `local_lights_dropped`). M4's `spell_arena_direct` and `point_seams` and their references can serve the atlas's tests.
2. **When does M10 run?** *Recommendation:* the CPU phases (10.1–10.3) may start any time after M1; the whole milestone runs before M4 4.7, because the port needs local shadows first and VSM can then build on it.
3. **How is `Mobility` decided?** *Recommendation:* an explicit field on `MeshRenderer`, default `Static`; skinned meshes and bodies with a dynamic or kinematic `RigidBody` are always treated as `Movable`. The Godot importer (M5) maps the source's flags.
   *Amended (2026-11-26, M4 4.7b):* `MeshRenderer.mobility` exists now as `Auto | Static | Movable`, **default `Auto`**: M4's virtual shadow maps classify casters automatically (skinned, or moved in the last 60 frames, is dynamic), so `Static` would be a worse default. A wrong hint never changes the picture, only the cost (`render.stats.shadows.static_hint_moved`). The atlas reuses the field and the ledger's classification; reading `RigidBody` for `Auto` is still M10's.
4. **Static-cache layout:** a full second atlas copied into the active one, two layers sampled with a min in the shader, or a smaller static-copy pool only for tiles that also have dynamic casters? *Recommendation:* the pool (half the atlas by default). Tiles without dynamic casters are their own cache, so most tiles need no copy, and the shader samples once per tap.
5. **Depth format:** `Depth32Float` (shared with the sun) or `Depth16Unorm` (half the memory)? *Recommendation:* `Depth32Float` unless 10.0 shows D16 passes the goldens with reverse-Z.
6. **The sun:** should its cascades move into the atlas, or gain a static/dynamic split now? *Recommendation:* no. Keep M1's cascades and their whole-map cache; the split arrives with M4's VSM clipmap.
7. **Occlusion culling on the CPU path:** receiver-aware culling only, or masked software occlusion (Hasselgren et al., HPG 2016) too? *Recommendation:* receiver-aware only, plus static-depth occlusion in the MDI path; add software occlusion only if 10.0's measurements on the port's levels show many hidden casters.
8. **Where does the BVH live?** *Recommendation:* a small proposed crate, `concordia-bvh`, with no renderer dependency, so M4's ray `bvh` module and M7's spatial queries grow from it instead of writing a second one.
9. **MCP exposure:** is `render.stats` plus the view modes enough, or should there be a `render.shadow_report` (per-light tiles, cache state, reasons for drops)? *Recommendation:* no new tool in M10. If one is needed later, it goes only into the tech artist's scope and must keep that role under its 22k budget (ADR-0073).
10. **Atlas settings location:** `[render.shadow_atlas]` in `concordia.toml`, or a scene-level component? *Recommendation:* `concordia.toml`, because the atlas is a project-wide device resource, like M4's `render.shadows`.

## ADRs to write
- **ADR-0014** (design block, written, Proposed): the Advanced shadows milestone (M10, tiled shadow atlas).
- **ADR-0220:** shadow atlas architecture: tile sizes, the allocator and eviction, the layers, the shading data, and its relation to VSM (after open question 1).
- **ADR-0221:** static shadow caching: `Mobility`, the invalidation rules, and the static-copy pool.
- **ADR-0222:** indirect shadow draws: the RHI indirect command and its sharing with M4 4.3 (only if 10.7 is built).

## Effort estimate
| Phase | Weeks |
|---|---|
| 10.0 Refinement and measurement | 0.5 |
| 10.1 Components and settings | 0.5 |
| 10.2 Selection and allocator | 1.5 |
| 10.3 Caster index and culling | 1.5 |
| 10.4 Spot shadows in tiles | 2 |
| 10.5 Point shadows | 1 |
| 10.6 Static caching | 2 |
| 10.7 MDI path (optional) | 2 |
| 10.8 Tooling | 1 |
| 10.9 Gate | 1 |
| **Total** | **~11 weeks** without 10.7, **~13** with it (range 9–16) |

## References (appendix)
Public papers, talks, documentation and permissively licensed code only; no Unreal source.
- Lance Williams, "Casting Curved Shadows on Curved Surfaces" (SIGGRAPH 1978).
- Reeves, Salesin, Cook, "Rendering Antialiased Shadows with Depth Maps" (SIGGRAPH 1987): percentage-closer filtering.
- Holbert, "Saying goodbye to shadow acne" (GDC 2011 poster); Michal Valient, "Stable Rendering of Cascaded Shadow Maps" (ShaderX6): the M1 bias and stability model this milestone keeps.
- Philipp Gerasimov, "Omnidirectional Shadow Mapping" (GPU Gems, 2004, ch. 12); King & Newhall, "Efficient Omnidirectional Shadow Maps" (ShaderX3, 2004).
- Olsson, Billeter, Sintorn, Kämpe, Assarsson, "Efficient Virtual Shadow Maps for Many Lights" (I3D 2014) and "More Efficient Virtual Shadow Maps for Many Lights" (IEEE TVCG 2015): many shadowed lights with clustered shading.
- Tiago Sousa, Jean Geffroy, "The Devil is in the Details: idTech 666" (SIGGRAPH 2016, Advances in Real-Time Rendering): a shadow atlas with cached static shadows.
- Unity, High Definition Render Pipeline documentation, "Shadows" (shadow atlases, cached and mixed cached shadows): public documentation, feature expectations only.
- Godot Engine 4 (MIT): the positional shadow atlas and its documentation; permissively licensed.
- Kenneth Knowlton, "A Fast Storage Allocator" (CACM 1965): the buddy allocator; Jukka Jylänki, "A Thousand Ways to Pack the Bin" (2010).
- Christer Ericson, *Real-Time Collision Detection* (2004): AABB trees and frustum tests; Ingo Wald, "On fast Construction of SAH-based Bounding Volume Hierarchies" (IEEE RT 2007); Assarsson & Möller, "Optimized View Frustum Culling Algorithms for Bounding Boxes" (JGT 2000).
- Hasselgren, Andersson, Akenine-Möller, "Masked Software Occlusion Culling" (HPG 2016).
- Greene, Kass, Miller, "Hierarchical Z-Buffer Visibility" (SIGGRAPH 1993); Haar & Aaltonen, "GPU-Driven Rendering Pipelines" (SIGGRAPH 2015); Wihlidal, "Optimizing the Graphics Pipeline with Compute" (GDC 2016).
- Epic Games, "Virtual Shadow Maps" (public Unreal Engine 5 documentation): for comparison only.
