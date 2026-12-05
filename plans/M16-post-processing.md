# M16: Post-processing
Status: **In progress (wave 1: 16.1 bloom, 16.2 auto-exposure, 16.3a LUT assets, 16.4 depth of field)**; 16.0 refinement done and approved 2026-12-04 (ADR-0018) · Depends on: M4 (the temporal resolve, `FrameExposure` and pre-exposure, the tonemap pass, per-pass timing, goldens), M9 (emission in nits, Photon, the translucent pass, the flicker metric), M11 (Sparx particles, drawn in the translucent pass) · Detail level: **Refined (16.0 done 2026-12-04, approved by the author); every step ready to execute** · Estimated effort: ~7 weeks (range 5–10), author plus agents

> Added on 2026-12-01 by the author's decision: Concordia had no bloom and almost no post-processing, and an Unreal-class image needs the whole post stack. Bloom comes first, and it is physically based: energy-conserving, with no threshold by default, plus an optional soft threshold for an artist's look and for Godot glow parity at the port.

> Refined on 2026-12-04: the **Refinement** section below wins over the older phase text wherever they differ.

## Goal & context
**What the frame does today:** it ends in one tonemap pass (`add_tonemap`, `crates/concordia-render/src/renderer.rs`; `shaders/tonemap.slang`, with CPU references in `concordia-render-types::tonemap`). That pass reads the pre-exposed HDR image:
- the temporal resolve's history at output size when TAA is on (`temporal/mod.rs`);
- the HDR target otherwise.

The pass then draws the in-game UI and the editor overlays over the tonemapped result.

**Exposure** is a fixed EV100 on the `Camera` component (`concordia-render-types/src/components.rs`). It is folded into lights, the sky and emission on the CPU, so the HDR target is already pre-exposed (M4; `FrameExposure` in `temporal/exposure.rs` rescales TAA history when it changes).

**Missing:** bloom, auto-exposure, colour grading, depth of field, motion blur, and vignette and lens effects.

**Why now:**
- Bloom was meant to be "the first post effect to add in M2" (`plans/M1-see-it.md`), and M4's per-pass budget table already counts it in `post` (tonemap, bloom, UI composite) at 0.8 ms. Nothing built it.
- Since then, emission in nits (ADR-0102), Photon's emissive-lit rooms (M9) and Sparx sparks (M11) all read flat without it.
- The reference port (M5) also needs somewhere for Godot's `WorldEnvironment` glow, auto-exposure and adjustments to land.

M16 builds the post stack in the order a camera sees it (ADR-0018, amended by 16.0; the full order is in the Refinement):

> pre-exposed HDR (forward, translucency and particles) → depth of field → the temporal resolve → motion blur → **bloom** → tonemap pass (bloom composite, white balance and grading, the operator, the LUT, lens effects) → UI and overlays

**Auto-exposure** changes the exposure that pre-exposure uses, not the image after the fact.

## Refinement (approved by the author 2026-12-04)
This section wins over the older phase text below wherever they differ. It comes from reading the code as built (M4's `FrameExposure` and tonemap, M9's pre-exposure, translucency and flicker metric, M11's particles, M5's `WorldEnvironment` mapping), Epic's and Godot's public docs, and the sibling plans.

### What the code tells us
- **Pass order** (`renderer.rs` `execute`): prepass → VSM → GI → Sparx sim → fog → `forward` (opaque, then blended draws, **particles included**, in the same pass) → temporal resolve (output size) → `tonemap` (output size; the UI and overlays draw inside it). The tonemap's input is chosen in `execute`.
- **Exposure** is fixed on the CPU once per frame (`render_frame`): the sun, punctual lights and IBL are pre-multiplied; the GPU multiplies emission, GI reads, particles and fog at read time. **GI caches store unexposed values** (`gi/gpu.rs`, `photon/gather.rs`, `surface_cache.rs`), so Photon needs no rescale. `FrameExposure` (`temporal/exposure.rs`) rescales only TAA history and MetalFX's `pre_exposure`. Auto-exposure is therefore just "pick the next frame's EV": no GI changes.
- **No luminance measurement exists.** The readback-with-latency pattern exists in Sparx telemetry (`sparx/telemetry.rs`, ring 3, latency 2) and in the culling and VSM `retire()` readbacks.
- **Motion vectors:** `Rg16Float`, internal size, camera plus objects plus skinning; **particles and the grid write 0**. Depth is internal size, sampleable only when temporal, split or replay keeps it.
- **Tonemap** writes linear [0,1] into an sRGB format; nothing sits after it but the UI. The RHI has `TextureDimension::D3`, so 3D LUTs are possible.
- **Timing:** every graph pass is timed under its name automatically (`graph/compile.rs`). The 0.8 ms `post` line exists only in docs, never in a budget file.
- **Studio:** the tech artist already has `component_set`, `component_patch` and `render_stats`, so settings on `Camera` need no new tool (about 6k tokens of its 50k budget remain). `concordia-tune-gi` exists; there is no post skill.
- **M5 importer** (`concordia-import-godot/src/map/world/environment.rs`): the prefixes `glow_`, `tonemap_`, `adjustment_`, `ssao_`, `ssil_`, `ssr_`, `sdfgi_`, `exposure` and `camera_attributes` report `NeedsAgent` naming M16. SSAO, SSIL, SSR and SDFGI aren't post effects.
- **Unreal (public docs):** bloom on by default; threshold −1 means all pixels; auto-exposure on by default (the 64-bin histogram is the default method; speeds in f-stops per second; Low/High percent guidance 70–80 and 80–95; Min = Max disables adaptation). **Grading runs in scene-referred linear space before the tonemapper; the Color Grading LUT runs after it, in LDR.** Aperture doesn't drive exposure (ISO and shutter count only in Manual with "Apply Physical Camera Exposure"). Post-process volumes (Unbound, Priority, Blend Radius and Weight) plus camera overrides.
- **Godot (public docs):** glow off by default, blend mode **Screen** by default (Additive, Screen, Softlight, Replace, Mix); adjustments after the tonemap; auto-exposure off; order DoF → auto-exposure → glow → tonemap → adjustments.

### Open questions, answered
1. **Grading space: scene-referred, before the tonemap (match Unreal).** White balance (temperature and tint) and Unreal's grading set (saturation, contrast, gamma, gain, offset; global plus shadows, midtones and highlights, with the shadows-max and highlights-min bounds) act on pre-exposed linear HDR in the tonemap pass, before the operator. The **3D LUT runs after the tonemap**, on display values, with an intensity (Unreal's Color Grading LUT). This amends ADR-0018's stack order; ADR-0342 records it. Godot's adjustments run after the tonemap: a by-design difference the importer reports as Approximated. Per-channel curves move to the backlog (Unreal's basic grading has none).
2. **Physical camera: separate from exposure (match Unreal).** DoF gets `aperture` (f-stop), `focus_distance` and a sensor size (default 36 × 24 mm). The focal length is **derived from the existing `fov_y`**, so there is never a second FoV. Exposure stays EV100. A pure helper `ev100_from_camera(aperture, shutter, iso)` (Lagarde and de Rousiers) serves importers for Godot's `CameraAttributesPhysical` and Unreal's "Apply Physical Camera Exposure". There is no third exposure mode. ADR-0343.
3. **Post-process volumes: not in M16.** Settings stay on `Camera`. A backlog item records Unreal's semantics (unbound, priority, blend radius, blend weight, camera override weight) and which settings blend (scalars lerp; LUTs blend by weight; enums take the higher priority). Importers: Unreal's highest-priority **unbound** volume maps onto the level camera; bounded volumes report `NeedsAgent` naming the backlog item. Godot's `WorldEnvironment` is global, so it maps cleanly (a `Camera3D`'s own environment or attributes override it).
4. **Godot glow blend modes: Additive and Screen map; the rest need an agent.** Additive maps onto bloom, reported Approximated: Godot's levels, `glow_intensity`·`glow_strength`, and `glow_hdr_threshold`/`glow_hdr_scale` map to threshold and knee; `glow_bloom` > 0 maps to threshold 0. Screen (Godot's default) maps the same way, reported Approximated, with screen against add recorded as by design. Softlight, Replace and Mix report `NeedsAgent`. Which modes the port uses is checked in 16.7c: the implementer runs the importer report on the port through `CONCORDIA_PORT_SRC` and keeps the result in `private/`.

### Overlaps with sibling milestones
| Sibling | Owns | M16 does |
|---|---|---|
| M7 7.0b | the perf harness, run spread, the budget rule (worst of 3 × 1.25) | reports `post.*` pass times only; no budget files, no second harness. The `post` 0.8 ms line becomes a budget row only through 7.0b. |
| M7 7.0d | the atrium budgets, `m9_quality_gaps.ron` | leaves them alone: the atrium and every path-traced-reference scene are **pinned post-off** at the flip, so their budgets and quality bars don't move. |
| M7 7.0g/7.0h | TAA reconvergence and trails | doesn't touch `temporal.slang` rejection. 16.2 and 16.4 keep `still_scenes_keep_their_taa_convergence`, `taa_panning_camera_converges`, `exposure_change_does_not_flash` and the `m4_temporal` goldens green (in their scoped tests). |
| M4 | `FrameExposure`, history rescale, tonemap operators | 16.2 writes the next frame's EV into the existing `FrameExposure`; no new rescale path. |
| M9 | the flicker metric, view modes, emission in nits, unexposed GI caches | reuses `temporal_flicker` and the view-mode list (respecting `tonemapped()`); no Photon change. |
| M10 | the `tonemapped()` rule for views | new post views follow it. |
| M11 | particles in `forward`, zero motion for particles | particles bloom for free. Motion blur doesn't blur particles (they write zero motion): a by-design limit recorded in 16.5; particle motion vectors go to the backlog. |
| M5 D6 | `NeedsAgent` for glow, exposure and adjustments | 16.7c maps them (Godot and Unreal). SSAO, SSIL, SSR and SDFGI are re-pointed to Photon (Approximated or Dropped, naming M9), not M16. |
| Backlog | — | gains post-process volumes, per-channel grading curves, a metering mask texture and particle motion vectors. Lens flares and god rays stay non-goals. |

### Design decisions
- **Stack order (amends ADR-0018):** pre-exposed HDR → **depth of field** (before the resolve, at internal size, so TAA smooths its jittered gather; Unreal also places DoF before temporal AA) → temporal resolve → **motion blur** (output size, after the resolve; reads internal-size motion and depth) → **bloom** (reads the motion-blurred image, so blur and bloom agree) → tonemap pass: bloom composite → white balance and grading (scene-referred) → operator → LUT (display) → lens effects → UI and overlays. Chromatic aberration samples the HDR input with per-channel offsets before the operator; vignette and grain follow the LUT; lens dirt is weighted by the bloom.
- **Auto-exposure loop:**
  - a `post.exposure_histogram` compute pass (64 bins of log2 luminance, Unreal's default method) over the pre-exposed HDR, converted back to absolute luminance through the frame's exposure;
  - read back through a **shared readback ring generalised from Sparx telemetry** (no second ring);
  - CPU adaptation, pure, in `concordia-render-types::exposure`: percentile clip, metering-mode weights, compensation, min and max EV, Unreal-style speeds up and down in f-stops per second, linear in EV so it can't overshoot;
  - the result is the next frame's EV, written into `FrameExposure`.
  - **Priming:** a fresh view or a camera cut meters synchronously once, so single-frame captures and first frames are converged and deterministic. Adaptation uses the frame's delta time; headless captures use a fixed 1/60 s step.
- **Settings:** each effect is its own reflected struct on `Camera` (`bloom`, `exposure`, `grading`, `depth_of_field`, `motion_blur`, `lens`), validated and `#[serde(default)]`, so a future volume can hold the same structs. `exposure: Exposure { mode: Manual | Auto { min_ev100, max_ev100, speed_up, speed_down, low_percent, high_percent, metering }, compensation }`; Manual keeps using `exposure_ev100`.
- **Pin, then flip (16.8):** a tool pass writes explicit `bloom.intensity: 0` and `exposure: Manual` into every committed scene and code-built fixture whose tests compare radiometry (path-traced references, `m4_reference`, the M9 quality and fallback gates, the atrium perf scenes, tonemap and energy tests). Then `Camera::default()` (and so `concordia new` and any scene that doesn't pin) flips to bloom on and auto-exposure on, matching Unreal. Showcase scenes (Lamplight, the m9-photon dark room and fog hall, the Sparx goldens) take the new defaults, and their goldens are re-blessed once with the author. Pinned scenes stay bit for bit. ADR-0345.
- **Defaults when on** (guided by Unreal, recorded in the ADRs):
  - bloom: threshold 0; the intensity is chosen so the dark room's look holds at the flip (measured in 16.8, not guessed);
  - auto-exposure: min and max EV100 −4 and 16, speed up 3 and down 1 f-stops per second, low and high percent 80 and 95 (inside Unreal's documented ranges), compensation 0, average metering;
  - vignette, grain and chromatic aberration stay off. Unreal turns a vignette on by default: a recorded difference, since the gate flips only bloom and auto-exposure.

### Waves
At most four implementers per wave; one PR per step, from `main`, squash-merged.
- **Wave 1:** 16.1 bloom, 16.2 auto-exposure, 16.3a LUT assets, 16.4 depth of field.
- **Wave 2** (after 16.1 merges): 16.3b grading, 16.5 motion blur, 16.7a view modes and stats.
- **Wave 3:** 16.6 lens effects, 16.7b Studio, 16.7c importer mappings (after 16.6 merges, so vignette and grain map too).
- **Wave 4:** 16.8 gate.

After each wave, on `main`: the `concordia-studio` skills and sync snapshots, testkit tolerances, `graph_library`, and the m3/m3s studio sync tests. Goldens go to the private artifact "M16 Post-processing goldens" as before and after pairs; each goldens change adds a Metal row to the pre-release list.

## Scope / Non-goals
**In scope:**
- **Bloom:** energy-conserving, with an optional soft threshold.
- **Auto-exposure:** a luminance histogram, eye adaptation, metering modes and exposure compensation, keeping pre-exposure.
- **Colour grading:** white balance, Unreal's grading set (saturation, contrast, gamma, gain, offset; global and per tonal range), and 3D LUTs as derived data.
- **Depth of field:** circle of confusion from a physical camera, and a gather-based bokeh.
- **Motion blur:** from the existing motion vectors.
- **Lens effects:** vignette, chromatic aberration, film grain, and lens dirt on the bloom.
- **Agent tooling:** settings an agent can set and read, view modes, `render.stats` per pass, a skill and the tech artist's scope.
- **The default flips** at the gate.

**Not in scope:**
- **Post-process volumes** with blending between them. Settings live on the camera, as exposure and tonemapping do; see open question 3 (backlog).
- **Per-channel grading curves** (backlog; Unreal's basic grading has none).
- **Lens flares with ghosts and halos, and screen-space god rays.** M9's froxel fog already gives volumetric shafts.
- **Film-emulation and stylised (non-photoreal) effects.**
- **A node-graph post editor,** for the same reason M11 dropped Niagara's editor: agents edit text.

## Dependencies (what must already exist, from which milestone)
- **M4:** the temporal resolve and its history, `FrameExposure` and pre-exposure, the tonemap pass and its CPU references, motion vectors, per-pass GPU timing (`render.stats`), FLIP goldens with `tolerances.ron`, and the perf harness.
- **M9:** emission in nits on every surface, the translucent pass (composited before the resolve, with its reactive mask), `concordia_testkit::flicker::temporal_flicker` (9.7c), the gate scenes in `examples/m9-photon` (the dark room's emissive panels suit a bloom golden), and the view-mode mechanism.
- **M11:** Sparx particles, drawn in the translucent pass, so they bloom.
- **M7 7.0b:** perf measurement (CPU, GPU and wall clock, with runs' spread), for the budgets.

## Crates, modules & directories (created / touched)
- **`concordia-render-types`:** `bloom` (the CPU reference beside `tonemap`), `exposure` (metering and adaptation), and CPU references for grading, LUT sampling, DoF, motion blur and lens effects.
- **`concordia-render`:**
  - `src/bloom.rs` and `shaders/bloom.slang` (16.1);
  - `src/post/` modules for exposure, grading, depth of field, motion blur and lens effects, each with its Slang shader;
  - the tonemap pass gains each composite's inputs;
  - a shared readback ring, generalised from Sparx telemetry (16.2).
- **`concordia-assets`:** the `.cube` importer (`AssetKind::Lut`) and the LUT's derived data (16.3a).
- **`concordia-render-types::components::Camera`:** the settings, one reflected struct per effect.
- **`concordia-studio` roster:** a `concordia-tune-post` skill and the tech artist's scope (16.7b).
- **`concordia-import-godot` and the Unreal import path:** the post mappings (16.7c).
- **Tests:** in-crate tests, plus `tests/gates/m16_*.rs` for the gate.

## Phases
Each step: one implementer in its own worktree, test-first; a scoped `check-runner` pass; `mutant-author` into `target/pending-mutants/M16.json`, with the mutants run from the worktree before merge. Every effect ships off and is bit for bit transparent when off until 16.8.

### Phase 16.0: Refinement against the code
Done 2026-12-04: see Refinement.

### Phase 16.1: Bloom (ready to execute)
> **Amendment (16.0):** the composite is `hdr + intensity·(bloom − prefilter(hdr))`. At threshold 0 it equals `lerp(hdr, bloom, intensity)`; with a threshold it still conserves energy and doesn't darken dim pixels. ADR-0340 records it, and records Unreal's intensity mapping as a Decision only (the importer applies it in 16.7c; Epic's current docs give a default Intensity of 1, old 4.26 docs give 0.675).

**Branch:** `m16/16.1-bloom`.

**Where it sits:**
- a `post.bloom` compute chain in `concordia-render` (new `src/bloom.rs`, `shaders/bloom.slang`), added to the render graph like other compute passes;
- it reads the same pre-exposed HDR image the tonemap pass reads (after the temporal resolve, so translucency and particles are included and the UI is not);
- the tonemap pass composites the result (`add_tonemap` gains a bloom texture input);
- it is skipped for view modes that aren't tonemapped (`view_mode.tonemapped()`), which show their data as is.

**Method** (Jimenez, SIGGRAPH 2014; clean room):
- **Downsample:** a half-resolution mip chain of about six levels, stopping before a level is smaller than a few texels, built with the 13-tap downsample filter. The first level uses a Karis luminance-weighted average, so a single-pixel firefly doesn't bloom.
- **Upsample:** a 3×3 tent filter at a set radius, each level added into the next larger.
- **Composite:** `lerp(hdr, bloom, intensity)` in the tonemap pass, a mix rather than an add, so the total energy is conserved.
- **Threshold:** an optional soft-knee threshold on the first downsample; with the threshold at 0 it does nothing.
- **Exposure:** the input is pre-exposed, so bloom follows exposure without special handling.

**Settings:** on the `Camera` component, next to `exposure_ev100` and `tonemap`:
- `bloom: Bloom { intensity, threshold, knee, radius }`, reflected and validated (finite, in range; errors name the field);
- the editor's inspector and `component.set` cover it with no new API method;
- `just editor-schemas` regenerated;
- **default off in 16.1** (`intensity: 0`), so no golden changes; the default flips at the gate (16.8), as M9's P8 did for TAA and VSM.

**CPU reference:** the downsample, upsample and composite mirrored in `concordia-render-types::bloom`, matched by GPU tests, as `tonemap.slang` is today.

**Tests first:**
- `bloom_off_is_bitwise_unchanged` (intensity 0 gives today's image, bit for bit);
- `bloom_conserves_energy` (total luminance before and after the composite, within ε);
- `bloom_gpu_matches_cpu_reference`;
- `a_point_light_glows_symmetrically_and_falls_off_monotonically`;
- `karis_average_keeps_a_firefly_from_blooming`;
- `soft_threshold_keeps_dim_pixels_clean`;
- `bloom_follows_exposure` (EV and emission scaled together give the same image);
- `bloom_is_stable_under_camera_motion` (`temporal_flicker`, against a bound measured and justified in the As built);
- `debug_view_modes_skip_bloom`;
- `bad_bloom_settings_are_errors_naming_the_field`;
- a golden of an emissive scene with bloom on (the m9-photon dark room, or a smaller scene of its own);
- **perf:** `post.bloom` is timed and recorded against the 0.8 ms `post` line, reported rather than asserted (M9's P4).

**How to build it:**
- one implementer in a worktree, test-first;
- `check-runner` before the PR;
- `mutant-author` on the phase's code, with the mutants run straight away so the tests are shown to catch injected bugs.
- Mac-only checks (re-blessing the Metal golden) go on the pre-release testing list (`plans/README.md`).

**ADR:** 0340 (bloom's method and composite).

### Phase 16.2: Auto-exposure
**Branch:** `m16/16.2-auto-exposure`. Wave 1.

**Objective:** metering, eye adaptation and compensation that pick the next frame's EV, with manual exposure unchanged bit for bit.

**Where it sits:**
- a `post.exposure_histogram` compute pass (64 bins of log2 luminance) over the pre-exposed HDR, converted to absolute luminance through the frame's exposure;
- a shared readback ring, generalised from Sparx telemetry (Sparx moves onto it; no second ring);
- CPU adaptation and a metering reference in `concordia-render-types::exposure` (percentile clip, average, centre-weighted and spot metering, compensation, min and max EV, speeds up and down in f-stops per second, linear in EV);
- the result is written into the existing `FrameExposure` as the next frame's EV; priming meters synchronously on a fresh view or a camera cut;
- settings: `exposure: Exposure { mode: Manual | Auto { .. }, compensation }` on `Camera`, Manual by default until 16.8.

**Tests first:**
- `manual_exposure_is_bitwise_unchanged`;
- `histogram_gpu_matches_cpu_reference`;
- `dark_to_bright_step_converges_within_n_frames_without_overshoot` (N analytic from the speed and the step);
- `percentile_clip_ignores_a_few_bright_pixels`;
- `metering_modes_weight_as_documented`;
- `compensation_shifts_by_whole_stops`;
- `min_equal_max_disables_adaptation`;
- `primed_first_frame_is_converged`;
- `exposure_step_stays_under_flicker_bound` (TAA and Photon on);
- kept green in the scoped run: `still_scenes_keep_their_taa_convergence`, `taa_panning_camera_converges`, `exposure_change_does_not_flash` and the `m4_temporal` goldens.

**Done when:** the tests pass; Manual is bit for bit; no existing golden changes; `post.exposure_histogram` is timed.

**ADR:** 0341 (auto-exposure and pre-exposure).

### Phase 16.3a: LUT assets
**Branch:** `m16/16.3a-lut-assets`. Wave 1.

**Objective:** `.cube` LUTs as assets, ready for 16.3b to sample. No renderer composite yet.

**Where it sits:** a `.cube` importer (`AssetKind::Lut`); the 3D texture as derived data in the DDC; upload as a `TextureDimension::D3` texture; a CPU trilinear reference in `concordia-assets` beside the data (moved from `concordia-render-types` when built; see the As built).

**Tests first:**
- `cube_parses_sizes_domain_and_comments`;
- `malformed_cube_errors_name_the_line`;
- `identity_lut_samples_to_identity`;
- `lut_gpu_sample_matches_cpu_reference`;
- `lut_reimport_is_deterministic`.

**Done when:** the tests pass; the LUT imports, caches and uploads; no image changes.

**ADR:** none (an asset kind under existing rules); the LUT's place in the stack is ADR-0342.

### Phase 16.3b: Colour grading
**Branch:** `m16/16.3b-grading`. Wave 2 (after 16.1 merges).

**Objective:** white balance and Unreal's grading set in scene-referred space, and the LUT on display values.

**Where it sits:** the tonemap pass, after the bloom composite: white balance and grading (saturation, contrast, gamma, gain, offset; global plus shadows, midtones and highlights, with the shadows-max and highlights-min bounds) before the operator; the LUT with an intensity after it. A separate pipeline variant, so the identity grade is bit for bit. Settings: `grading` on `Camera`.

**Tests first:**
- a CPU reference test per operator;
- `identity_grade_is_bitwise_unchanged`;
- `white_balance_6500k_is_identity`;
- `known_lut_reproduces_reference_image`;
- `grading_runs_before_tonemap` (an HDR value above 1 graded down survives).

**Done when:** the tests pass; identity is bit for bit; no existing golden changes.

**ADR:** 0342 (grading space).

### Phase 16.4: Depth of field
**Branch:** `m16/16.4-depth-of-field`. Wave 1.

**Objective:** a physical-camera depth of field with gather bokeh, smoothed by TAA.

**Where it sits:**
- `DepthOfField { aperture, focus_distance, sensor, max_coc }` on `Camera`; the sensor defaults to 36 × 24 mm and the focal length comes from `fov_y`;
- the circle of confusion from depth (thin lens);
- near and far gather bokeh at half internal size, composited by coverage **before the temporal resolve**;
- depth stays sampleable when DoF is on;
- the pure helper `ev100_from_camera(aperture, shutter, iso)` for importers.

**Tests first:**
- `dof_off_is_bitwise_unchanged`;
- `coc_matches_thin_lens_reference`;
- `in_focus_plane_stays_sharp`;
- `blur_grows_with_analytic_coc`;
- `no_halo_at_depth_edges` (golden);
- `dof_is_stable_under_taa` (flicker);
- kept green in the scoped run: the M4 and M7 TAA tests listed under 16.2.

**Done when:** the tests pass; off is bit for bit; no existing golden changes.

**ADR:** 0343 (depth of field and the physical camera).

### Phase 16.5: Motion blur
**Branch:** `m16/16.5-motion-blur`. Wave 2.

**Objective:** per-pixel motion blur from the existing motion vectors (McGuire et al. 2012: tile max velocity, neighbour max, reconstruction).

**Where it sits:** after the temporal resolve, at output size, before bloom; reads internal-size motion and depth. Settings: `motion_blur` on `Camera`, with a shutter angle (Unreal's Amount 0.5 = 180°) and the maximum blur as a percentage of the screen width. Particles write zero motion, so they aren't blurred: by design, with particle motion vectors on the backlog.

**Tests first:**
- `still_frame_is_bitwise_unchanged`;
- `blur_length_matches_velocity_times_shutter`;
- `no_leak_across_static_foreground_edge`;
- `motion_blur_stays_under_flicker_bound_while_strafing`;
- `particles_are_not_blurred` (by design).

**Done when:** the tests pass; off and still frames are bit for bit; no existing golden changes.

**ADR:** 0344 (motion blur).

### Phase 16.6: Lens effects
**Branch:** `m16/16.6-lens`. Wave 3.

**Objective:** vignette, chromatic aberration, film grain and lens dirt.

**Where it sits:** the tonemap pass. Chromatic aberration samples the HDR input with per-channel offsets before the operator; vignette and grain follow the LUT; lens dirt is a texture weighted by the bloom. Grain is deterministic noise from the frame index. Settings: `lens` on `Camera`, all off by default (also after the flip).

**Tests first:**
- `vignette_off_is_bitwise_unchanged`, `chromatic_aberration_off_is_bitwise_unchanged`, `grain_off_is_bitwise_unchanged`, `lens_dirt_off_is_bitwise_unchanged`;
- each effect matches its CPU reference;
- `grain_is_deterministic_per_frame_index`.

**Done when:** the tests pass; off is bit for bit; no existing golden changes.

**ADR:** none (covered by ADR-0018 and ADR-0342's stack order).

### Phase 16.7a: View modes and stats
**Branch:** `m16/16.7a-post-views`. Wave 2.

**Objective:** agents can see what post does.

**Where it sits:** `bloom`, `exposure_histogram` (a metering overlay) and `coc` view modes, following the `tonemapped()` rule (velocity already exists as `motion`); a `post` block in `render.stats` with each post pass's time and the live settings (for example the adapted EV).

**Tests first:**
- `view_modes_render_goldens` for the new modes;
- `render_stats_reports_post_passes`.

**Done when:** the tests pass; existing view-mode goldens don't change.

**ADR:** none.

### Phase 16.7b: Studio
**Branch:** `m16/16.7b-tune-post-skill`. Wave 3.

**Objective:** the tech artist can tune post over MCP.

**Where it sits:** a `concordia-tune-post` skill; the tech artist's prompt and scope mention the post settings (no new MCP tool, ADR-0073); `just studio sync` snapshots updated.

**Tests first:**
- the skill tests;
- `tech_artist_can_tune_post_over_mcp` (scripted);
- `role_tool_budget` stays green.

**Done when:** the tests pass and the snapshots are current.

**ADR:** none.

### Phase 16.7c: Importer mappings
**Branch:** `m16/16.7c-import-post`. Wave 3, after 16.6 merges.

**Objective:** imported environments land on the camera's post settings instead of `NeedsAgent`.

**Where it sits:**
- Godot `WorldEnvironment` glow, tonemap, adjustments and `camera_attributes` (practical and physical, through `ev100_from_camera`) map onto the camera settings; Additive and Screen glow map, Softlight, Replace and Mix report `NeedsAgent`;
- Unreal post settings (the highest-priority unbound volume, the camera, physical camera exposure) map onto the camera settings, with bloom's intensity mapping from ADR-0340; bounded volumes report `NeedsAgent` naming the backlog item;
- by-design differences are reported as Approximated;
- SSAO, SSIL, SSR and SDFGI are re-pointed to M9 (Approximated or Dropped);
- the implementer runs the importer report on the port through `CONCORDIA_PORT_SRC` and keeps the result in `private/`.

**Tests first:**
- `world_environment_glow_maps_to_bloom` (replaces the `NeedsAgent` assertion deliberately, not by weakening it);
- `softlight_glow_needs_an_agent`;
- `camera_attributes_physical_maps_exposure_and_dof`;
- `unreal_unbound_volume_maps_to_camera`;
- `bounded_volume_needs_an_agent`.

**Done when:** the tests pass; the mapping tables and their decisions are in the As built.

**ADR:** none (mapping tables; decisions in the As built).

### Phase 16.8: Gate
**Branch:** `m16/16.8-gate`. Wave 4.

**Objective:** pin, then flip the defaults, and pass the gate.

**Where it sits:**
- a tool pass pins `bloom.intensity: 0` and `exposure: Manual` into every committed scene and code-built fixture whose tests compare radiometry (see the Refinement);
- `Camera::default()` flips to bloom on and auto-exposure on, with the defaults in the Refinement (bloom intensity measured on the dark room);
- `tests/gates/m16_*.rs`.

**Tests first:** the gate tests below, red before the flip.

**Done when:** the lead runs the perf report; the showcase goldens are re-blessed once with the author; `just check full` runs once without sccache; `just gate-tests M16` is green.

**ADR:** 0345 (post defaults: pin, then flip).

## Milestone gate
`just gate-tests M16` on Linux/Vulkan with strict validation:
1. **Each effect matches its CPU reference** within tolerance (both tracing paths, where GI is involved). Metal re-blessing goes on the pre-release list.
2. **Every effect turned off is bit for bit today's image; every pinned scene renders bit for bit as before the flip.**
3. **Energy:** bloom conserves total luminance; the identity grade and the identity LUT are transparent.
4. **Stability:** bloom, auto-exposure, depth of field and motion blur stay under the flicker bound while the camera strafes.
5. **Auto-exposure:** a dark-to-bright step converges within the analytic N frames without overshoot; a primed first frame is converged.
6. **Defaults:** `concordia new` renders with bloom and auto-exposure on.
7. **M5 mapping:** importing a Godot `WorldEnvironment` with Additive or Screen glow, adjustments and `camera_attributes` reports no `NeedsAgent` for them; the Unreal fixture's unbound volume maps.
8. **Reference scenes unaffected:** the M9 quality and fallback gates still pass with their scenes pinned.
9. **Performance (reported, not asserted):** each `post.*` pass and the whole stack against the 0.8 ms `post` line on the RTX 3090; the M3 Pro goes on the pre-release list. Misses become M7 known gaps.

An optional live gate (unchanged) has the Studio tech artist tune bloom and exposure on the dark room over MCP to meet a stated look target.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Bloom at low resolution shimmers under TAA jitter | Karis average on the first level; the flicker metric is a test |
| Auto-exposure fights pre-exposure (history and Photon caches pumping) | Exposure changes only between frames, through `FrameExposure`; GI caches are unexposed; 16.2 tests stability through a step |
| Post passes add up past the 0.8 ms `post` line | Measured per pass from 16.1 on; the half- and quarter-resolution chains are tunable; misses go to M7 |
| Golden churn when defaults flip | Every effect ships off until the gate; radiometric scenes are pinned post-off; the showcase goldens re-bless once with the author |
| Grading before vs after tonemapping changes every look | Settled in 16.0: before the tonemap, LUT after (ADR-0342; ADR-0018 amended) |

## Open questions
All four are answered in the Refinement (2026-12-04).
1. **Grading space:** grade in scene-referred HDR (before the tonemap, ACES-style) or on display values (after it)? *Answered: before the tonemap, the LUT after it; see Refinement, question 1.*
2. **Physical camera:** should depth of field's physical camera also derive the exposure (aperture, shutter, ISO), or stay separate from EV100? *Answered: separate; see Refinement, question 2.*
3. **Post-process volumes:** are per-region looks (a cave darker than the valley) needed before the port? If so, which settings blend? *Answered: not in M16, backlog; see Refinement, question 3.*
4. **Godot parity:** do the reference port's environments use glow's additive or screen blend modes? M5's mapping decides whether the soft threshold is enough. *Answered: Additive and Screen map, the rest need an agent; the port is checked in 16.7c; see Refinement, question 4.*

## ADRs to write
- **ADR-0018:** the post-processing milestone: the stack's order, settings on the camera, defaults off until the gate (written with this plan; amended by 16.0).
- **ADR-0340:** bloom's method and its composite (16.1 writes it).
- **ADR-0341:** auto-exposure and pre-exposure (Proposed stub; completed by 16.2).
- **ADR-0342:** the grading space (Proposed stub; completed by 16.3b).
- **ADR-0343:** depth of field and the physical camera (Proposed stub; completed by 16.4).
- **ADR-0344:** motion blur (Proposed stub; completed by 16.5).
- **ADR-0345:** post defaults: pin, then flip (Proposed stub; completed by 16.8).

## Effort estimate
| Phase | Weeks |
|---|---|
| 16.0 Refinement | 0.5 |
| 16.1 Bloom | 0.5–1 |
| 16.2 Auto-exposure | 1–1.5 |
| 16.3a LUT assets and 16.3b Colour grading | 1 |
| 16.4 Depth of field | 1.5–2 |
| 16.5 Motion blur | 1 |
| 16.6 Lens effects | 0.5 |
| 16.7a–c Views, Studio and importer mappings | 0.5–1 |
| 16.8 Gate | 0.5 |

## As built
#### 16.1
_Not started._

#### 16.2
- **16.2: Auto-exposure** (2026-12-04, branch `m16/16.2-auto-exposure`, ADR-0341). Off by default (Manual); Manual is bit for bit.
  - **Built:** `Camera.exposure: Exposure { mode: Manual | Auto(AutoExposure { min_ev100, max_ev100, speed_up, speed_down, low_percent, high_percent, metering: Average | CenterWeighted | Spot }), compensation }` (reflected, `#[serde(default)]`, `validate` naming the field; editor schemas regenerated). `concordia-render-types::exposure`: the metering histogram reference (64 bins of log2 cd/m² over −8..16, integer weights ≤ 16), the percentile-clipped metered EV100 (mean log2 L + 3), `target_ev100` (clamp), `adapt` (linear in EV at the speed limit, exact landing, clamped; min = max is fixed), `start_ev100` (midway), and `ev100_from_camera` (Lagarde & de Rousiers 2014). `Camera::exposure()` subtracts the compensation (0 is bit for bit). `concordia-render`: `exposure.slang` (`exposure_clear`, `exposure_histogram` with group-shared bins) as the `post.exposure_histogram` pass over the HDR the tonemap reads, `lit` view of an Auto camera only; `crate::readback::ReadbackRing<T>`, generalised from Sparx telemetry, which now uses it; `ViewExposure` per view (ring, EV, target, camera, last present) in `ViewHistory`; `Renderer::auto_exposure` and `prime`; `Renderer::adapted_ev100()`.
  - **Loop and latency:** frame N meters into its ring slot; frame N + 1 (captures) or the first frame after N retires (presented, up to the frames in flight) reads the newest finished slot, sets the target and adapts one step; the frame renders a camera copy at that EV, so `FrameExposure` rescales TAA and MetalFX history as for any EV change and Photon's unexposed caches need nothing. Steps: 1/60 s for captures and offscreen frames, the time since the view's last present (≤ 0.25 s) for windows.
  - **Tests (red first: `target/m16-16.2-red*.log` in the worktree, then green):** `concordia-render-types --test exposure` (10): `percentile_clip_ignores_a_few_bright_pixels`, `metering_modes_weight_as_documented`, `compensation_shifts_by_whole_stops`, `min_equal_max_disables_adaptation`, `bad_exposure_settings_are_errors_naming_the_field`, `ev100_from_camera_matches_lagarde`, plus `luminance_bins_cover_the_documented_range`, `metering_reads_absolute_luminance`, `adaptation_is_linear_in_ev_and_never_overshoots`, `cameras_without_exposure_load_as_manual`. `concordia-render`: `exposure::tests::histogram_gpu_matches_cpu_reference` (three sizes × three modes: totals equal, ≤ 0.2 % of the weight one bin over, metered EV within 0.01); `tests/auto_exposure.rs`: `manual_exposure_is_bitwise_unchanged` (no pass for Manual; auto at min = max = the manual EV renders the manual image bit for bit), `dark_to_bright_step_converges_within_n_frames_without_overshoot` (8 stops at 30 f-stops/s: N = 1 + ⌈7.875 / 0.5⌉ = 17, measured converged at exactly frame 17, monotonic, ≤ the speed a frame, no overshoot), `primed_first_frame_is_converged` (first frame at the settled EV, within 2 steps of frame 91's image, deterministic across renderers; a `forget_history` cut primes again), `exposure_step_stays_under_flicker_bound`; `layout.rs` `exposure_push_matches_exposure_slang`; `readback::tests::readback_ring_reads_finished_slots_once`. Kept green: `temporal.rs` (all, with `still_scenes_keep_their_taa_convergence`, `taa_panning_camera_converges`, `exposure_change_does_not_flash` and the `m4_temporal` goldens), the Sparx telemetry tests (`sparx_reload` `stats_counts_match_a_readback_two_frames_later`, `ribbon_emitters_reach_the_telemetry`).
  - **Flicker bound:** with own TAA and Photon on, the 60 frames after a 4-stop brightening (the EV ramping at 3 f-stops/s) measure 0.0085 (`temporal_flicker` over 15 pixels' display luminance); the bound is 0.02. A smooth ramp has almost no second difference; one frame popping a whole stop would add about 0.07 over those frames, so the bound catches flashes and pumping. No known gap.
  - **Unreal parity (public docs):** histogram method, 64 bins, speeds in f-stops per second, low and high percent, compensation in stops, min = max disables adaptation. Unreal's adaptation is not documented as linear; ours is, for the analytic N.
  - **Godot differences (by design, for 16.7c):** auto-exposure off by default in Godot; one `auto_exposure_speed` (not separate up and down); `auto_exposure_scale` is a middle-grey target, not stops of compensation; the range is ISO-based min and max sensitivity; no percentile clip or metering mode.
  - **Decisions:** (1) *`Auto(AutoExposure)`, a newtype variant*, not a struct variant: `Auto(())` in RON takes every default, and the settings are one type a future volume can hold. (2) *Compensation in `Camera::exposure()`*, for Manual too (EV100 − compensation, Unreal's "Exposure Compensation" applies in both modes); at 0 the subtraction is exact, so Manual is bit for bit. (3) *The adapted EV is pre-compensation* and is what `adapted_ev100()` reports; metering reads absolute luminance, so compensation never feeds back. (4) *Histogram range −8..16 log2 cd/m²* (0.375 stops a bin): covers starlight to direct sun; pixels outside clamp into the end bins, NaN and infinity are skipped. (5) *Integer weights* (average 16, centre-weighted 1 + ⌊15 · (1 − d²)⌋, spot 16 within 0.2 half-heights; distances in half image heights so the circles stay round): deterministic atomics, no overflow at 8K. (6) *Metered EV100 = mean log2 L in the percentile window + 3* (S = 100, K = 12.5), the window weighted fractionally at its edge bins. (7) *Adaptation linear in EV, landing exactly on the target* once within a step (summed f32 steps can't creep past it). (8) *Only the `lit` view meters*; other views keep the adapted EV (or the start EV before any metering), so debug views never meter their false colours. (9) *Priming renders a whole readback frame at the start EV* (midway between min and max) under the same view, with callbacks and particle steps set aside and temporal history reset after; triggered by a fresh view, `forget_history` (cuts, scene switches) or another camera. It costs one extra frame (and one Photon step) per cut. (10) *Per-view rings, newest finished slot wins*; the shared ring reads either a given frame (Sparx, latency 2) or the newest finished one (exposure). (11) *Presented frames step by wall-clock time since the view's last present, capped at 0.25 s*, measured in the renderer rather than passed from the render thread, so every caller gets it; captures use 1/60 s. (12) *`ev100_from_camera` lives in `exposure`* (with `ExposureError`), re-exported at the crate root; 16.4's branch has a stub of the same name in `units.rs`, and whichever merges second keeps this one.
  - **Reused:** `FrameExposure` and the TAA/MetalFX rescale (no new rescale path), Sparx's telemetry ring (generalised, not duplicated), `Camera::exposure()`, the render graph's pass timing (the pass is timed under its name), `test_gpu` and `temporal_flicker`.
  - **Images (for review, not goldens):** manual vs auto on the m9-photon dark room and atrium (`target/m16-16.2-images/` in the worktree). Goldens: none.
  - **Perf:** not measured here (idle machine needed): the lead times `post.exposure_histogram` against the 0.8 ms `post` line (`[render] perf_mode`, an Auto camera).
  - **Mutant follow-up:**
    The first sweep killed 45 of 69 mutants. A re-run of the 24 survivors (`target/m16/mutants-16.2-followup.json`) killed 22 of 22. The remaining 2 survivors are handled as follows:
    - **Killed by tests:**
      - CPU reference (`concordia-render-types --test exposure`):
        - low percentile ignored: `percentile_clip_ignores_a_few_bright_pixels`, which now has a dark-half case;
        - green weight uses blue: `histogram_weights_rec709_luminance`;
        - pixel row uses the height: `histogram_places_pixels_row_by_row`;
        - image size lenient, min = max refused, percent excludes 100: `bad_exposure_settings_are_errors_naming_the_field`.
      - Renderer (`auto_exposure`):
        - metering mode ignored: `renderer_meters_with_the_camera_metering_mode`. It measured average 10.56, centre-weighted 10.93 and spot 14.31.
        - only the lit view meters, and debug views prime: `debug_views_neither_meter_nor_prime`.
        - invalid settings accepted: `invalid_exposure_settings_are_refused_by_render`.
        - Manual keeps the adapted EV: `manual_after_auto_reports_no_adapted_ev`.
        - priming keeps temporal history, and the priming frame is not counted: `priming_counts_its_frame_and_resets_temporal_history`.
        - priming drops particle steps or callbacks: `priming_keeps_particle_steps_and_callbacks`.
        - idle-view ring leaked: `idle_views_free_their_exposure_rings`. `ReadbackRing` now `debug_assert!`s when it is dropped while still holding buffers.
      - Unit tests:
        - hitch uncapped: `exposure::tests::presented_steps_follow_the_clock_up_to_the_cap`.
        - camera cut not primed: `exposure::tests::another_camera_is_a_cut`.
        - big-endian readout: `exposure::tests::histogram_bytes_are_little_endian_words`.
        - oldest wins: `readback::tests::readback_ring_reads_finished_slots_once`.
      - Sparx telemetry with `dst_offset: 0`: `sparx_reload::telemetry_rows_land_in_their_own_slots`, a test with two emitters.
    - **Merged into one site:** the advance and primer "unfinished frame" mutants (`f < finished` changed to `<=`) were two copies of the same predicate. All three readback users (advance, primer and Sparx telemetry) now call `readback::finished_before`. Its `<=` mutant is killed by `readback::tests::finished_before_excludes_the_clocks_frame`. That mutant replaces both of the old ones.
    - **Argued, not killed (`exposure-clear-barrier-dropped`):** this mutant removes the compute barrier between `exposure_clear` (one 64-thread group) and `exposure_histogram`, both in the same command buffer.
      - Without the barrier, the result depends only on whether the GPU schedules the two dispatches so that they overlap.
      - On the hardware we test, the overlap never shows up. The driver serialises back-to-back dispatches that touch the same buffer, so the histogram is correct and the existing tests pass.
      - The harness runs core validation (`strict`), not synchronization validation, so the missing dependency is never reported.
      - A test can only kill this mutant through synchronization validation (`VK_VALIDATION_FEATURE_ENABLE_SYNCHRONIZATION_VALIDATION`). Adding that to the RHI is out of scope for 16.2 and goes to the M16 close-out as a follow-up.
      - The barrier stays, because the Vulkan memory model requires it.

#### 16.3a
`.cube` 3D LUTs as assets (PR: `m16/16.3a-lut-assets`). `concordia-assets`: `parse_cube` → `LutData` (`cube.rs`, `lut.rs`), `LutImporter` (`lut`, version 1, extension `cube`, registered by `AssetDb::new`), `AssetKind::Lut`, `AssetDb::load_lut`, `AssetSource::lut`, `builtin:lut/identity`. `concordia-render`: `Uploads::lut` (a bindless RGBA16F `D3` texture) and `shaders/lut.slang` (`LutDomain`, `lut_sample`). Fixture: our own `tests/fixtures/lut/warm_17.cube` from `tools/fixtures/make_lut.py`. No pass uses a LUT yet, so no image changes (16.3b applies it).

Tests: `cargo nextest run -p concordia-assets --test lut` (`cube_parses_sizes_domain_and_comments`, `malformed_cube_errors_name_the_line`, `one_d_cube_is_rejected_clearly`, `identity_lut_samples_to_identity`, `lut_sample_is_trilinear_between_texels`, `lut_reimport_is_deterministic`, `lut_asset_round_trips_through_sidecar`; proptests `cube_parser_never_panics`, `samples_stay_within_their_cell`) and `cargo nextest run -p concordia-render --lib -E 'test(lut_gpu_sample_matches_cpu_reference)'` (Vulkan). Red first: the asset tests failed to compile (no `parse_cube`, `LutData`, `load_lut`); the GPU test ran against a stub `lut_sample` and failed on all 1024 points.

**Decisions:**
- **RGBA16F, not RGBA32F.** Linear filtering of RGBA16F is mandatory in Vulkan (RGBA32F's is optional), it halves the memory (a 64³ LUT is 2 MiB), and half precision is ample for display-referred grades. The derived data holds the GPU-ready texels (red fastest, alpha 1), and the CPU reference reads the same f16 values, so CPU and GPU agree on every texel.
- **Data and CPU reference in `concordia-assets`, not `concordia-render-types`.** The importer, the derived data and its sampler belong together; `concordia-render-types` already depends on `concordia-assets`, so every renderer-free consumer (the path tracer, tools, importers) reaches it, and the reverse placement would need a dependency cycle.
- **Domain-aware sampling, Adobe's mapping.** Each channel maps through `DOMAIN_MIN..DOMAIN_MAX` (default 0..1; Resolve's `LUT_3D_INPUT_RANGE` sets all three), is clamped to it (NaN reads as the minimum), and lands on texel centres, `(t · (size − 1) + 0.5) / size`, so the domain's ends hit the end entries exactly.
- **A strict parser.** Sizes 2..=64; exactly three finite values per row, within f16's ±65504; unknown keywords, keywords after the table, rows before `LUT_3D_SIZE`, a duplicate size, an empty or reversed domain, and a short or long table are errors naming the 1-based line. Any `LUT_1D_*` keyword (a 1D LUT or a shaper) is refused as `CubeError::OneDimensional`, asking for a `LUT_3D_SIZE` export. Strict over lenient so a mis-exported grade fails at import rather than looking wrong.
- **The DDC key is the existing import key** (importer name and version, platform, settings, source bytes); the artifact is the postcard `LutData`. `load_lut` validates what it decodes, so a bad DDC entry is an error, never a panic.
- **`builtin:lut/identity` is 33³:** its grid points `k / 32` are exact in f16, and a fine grid keeps the error from the GPU's 8-bit filtering weights small.
- **GPU tolerance: 3 × the LUT's largest neighbour step / 256 + 1e-4.** Vulkan filtering hardware may quantise each axis's weight to 8 bits, so each axis can be off by 1/256 of a step.
- **No RHI change.** 3D textures, RGBA16F and whole-mip 3D uploads were already there and conformance-tested (M9 9.0b3); a device without 3D textures refuses the upload through `texture_supported`.
- **`AssetSource::lut` serves only the built-ins by default** (`MemoryAssets`); `AssetDb` serves imported LUTs too. 16.3b loads a camera's LUT through it.
- **`project.files` still lists `.cube` as kind `other`** (with importer `lut`): a new `FileKind` changes the editor schemas, which 16.7a's editor work can do with its other changes.
- **No 2D strip importer yet.** Unreal's Color Grading LUT is a 256×16 strip (a 16³ LUT unrolled) and Godot's `adjustment_color_correction` takes a `Texture3D` or a strip; 16.7c's importer mappings need one (converting the strip into a `LutData` at import), so it belongs there, not here.

#### 16.3b
_Not started._

#### 16.4
_Not started._

#### 16.5
_Not started._

#### 16.6
_Not started._

#### 16.7a
_Not started._

#### 16.7b
_Not started._

#### 16.7c
_Not started._

#### 16.8
_Not started._

## References (clean room)
- Jorge Jimenez, *Next Generation Post Processing in Call of Duty: Advanced Warfare* (SIGGRAPH 2014): bloom's downsample and upsample filters and the Karis average.
- Sébastien Lagarde and Charles de Rousiers, *Moving Frostbite to Physically Based Rendering* (SIGGRAPH 2014): physical camera exposure (already used for EV100), and `ev100_from_camera` (EV100 from aperture, shutter and ISO).
- Brian Karis, *High-Quality Temporal Supersampling* (SIGGRAPH 2014): luminance weighting against fireflies.
- Morgan McGuire et al., *A Reconstruction Filter for Plausible Motion Blur* (I3D 2012).
- Epic's public Unreal documentation, for which settings users expect and how they behave: the pages on Bloom, Auto Exposure, Color Grading and the Filmic Tonemapper, Cinematic Depth of Field, and Post Process Effects. No Unreal source is read (`docs/clean-room.md`).
- Godot's public class reference: `Environment` and `CameraAttributes` (with `CameraAttributesPractical` and `CameraAttributesPhysical`), for the importer's mappings.
