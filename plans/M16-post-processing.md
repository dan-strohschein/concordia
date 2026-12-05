# M16: Post-processing
Status: **Done (2026-12-05)**: every step merged (16.3a #380, 16.1 #381, 16.4 #382, 16.2 #383, 16.3b #384, 16.5 #386, 16.6 #388, 16.7b #389, 16.7a #387, 16.7c #390, 16.8 #392); bloom and auto-exposure on by default (pin, then flip; ADR-0345); `just check full` run once (5,039 workspace tests green; the editor e2e gap is M7 7.0j); `just gate-tests M16` green on Linux/Vulkan strict (289 of 289 on main 0b26550f); ADRs 0340–0345 accepted; known gaps → M7 7.0l; Mac checks on the pre-release list; 16.0 refinement done and approved 2026-12-04 (ADR-0018) · Depends on: M4 (the temporal resolve, `FrameExposure` and pre-exposure, the tonemap pass, per-pass timing, goldens), M9 (emission in nits, Photon, the translucent pass, the flicker metric), M11 (Sparx particles, drawn in the translucent pass) · Detail level: **Refined (16.0 done 2026-12-04, approved by the author); every step ready to execute** · Estimated effort: ~7 weeks (range 5–10), author plus agents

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
Physically based bloom, off by default (ADR-0340, Proposed). `concordia-render-types::bloom` holds `Bloom { intensity, threshold, knee, radius }` (on `Camera` beside `tonemap`, reflected with ranges, `#[serde(default)]`, `validate` → `BloomError` naming the field) and the CPU reference (`level_sizes`, `prefilter`, `chain`, `composite`). `concordia-render::bloom` and `shaders/bloom.slang` build the `post.bloom` compute chain (at most six levels from half resolution, stopping before a side drops under 4 texels; one float4 levels buffer per frame from the frame's buffer pool), and the tonemap pass composites it through a `tonemap_bloom` pipeline variant (`tonemap.slang`'s shared `display()`; the plain `tonemap` entry point is unchanged). The renderer validates `Camera::bloom` every frame, names the post stack's input once (`post_input`, where 16.5's motion blur goes) and adds the pass only while bloom is on and the view is tonemapped.

Tests (red first: CPU stubs failed by assertion; on the GPU no pass ran, no validation, no golden): `concordia-render-types --test bloom` (`level_sizes_halve_from_half_resolution_and_stop_small`, `bloom_conserves_energy`, `a_point_light_glows_symmetrically_and_falls_off_monotonically`, `karis_average_keeps_a_firefly_from_blooming`, `soft_threshold_keeps_dim_pixels_clean`, `bloom_is_off_by_default_and_bypassed_while_off`, `bad_bloom_settings_are_errors_naming_the_field`); `concordia-render` in-crate `bloom::tests` (`bloom_gpu_matches_cpu_reference` at 1e-4 on 64 × 48, 37 × 23 and 200 × 120, with and without a threshold; `bloom_layout_places_every_level_then_the_upsampled_ones`); `--test bloom` (`bloom_off_is_bitwise_unchanged`, `bloom_follows_exposure`, `debug_view_modes_skip_bloom`, `bad_bloom_settings_are_errors_naming_the_field`, `bloom_is_stable_under_camera_motion`, `bloom_emissive_golden`, `bloom_is_timed_as_post_bloom`, and the ignored `bloom_post_line_is_reported`); `--test layout` `bloom_pushes_match_bloom_slang`.

**Mutant follow-up:** three validation mutants in `concordia-render-types` survived the first sweep (radius's upper bound raised, ranges made exclusive at the top, the image-size check loosened); `bloom_setting_bounds_are_inclusive` and `hdr_image_refuses_pixels_that_dont_fill_it` (`--test bloom`) kill them.

**Flicker bound, measured** (RTX 3090, Vulkan, 2026-12-04; small emissive cubes on black, orthographic camera strafing a fifth of a pixel per frame, 128 × 96, `temporal_flicker` over pixels lit only by bloom, 8-bit luma): a linear chain (the first level without Karis weights) gives 0.036 with TAA off and 0.036 with the own TAA, which is 8-bit steps plus the emitters' own aliasing. The bar is that plus about 40%: **0.05**. The Karis-weighted chain meets it with the own TAA (0.038) and misses it without TAA (**0.0953**): the per-texel weights follow aliased edges as they cross pixels. Recorded as a known gap (`tests/golden/m4_reference/m16_bloom_gaps.ron`, bar `halo_flicker`, Vulkan `temporal_off`, margin 0.01) and judged by `known_gap::judge`; the fix goes to M7.

**Perf** (reported, not asserted; the lead runs it on an idle machine): `cargo nextest run -p concordia-render --release --test bloom --run-ignored only --no-capture -E 'test(bloom_post_line_is_reported)'` prints `post.bloom` and the tonemap's median GPU time at 1920 × 1080 against the 0.8 ms `post` line.

**Golden:** `bloom_emissive` (`tests/golden/render/`), an emissive room with bloom 0.3 at EV100 4, not blessed; its before and after pair is written under `CONCORDIA_REVIEW_DIR`.

**Decisions:**
- **Composite `hdr + intensity · (bloom − prefilter(hdr))`** (the lead's answer): with threshold 0 it is exactly the plan's `lerp(hdr, bloom, intensity)`; with a threshold only the light above it is redistributed, so energy is still conserved and dim pixels are never darkened (a plain lerp would dim them by `intensity`).
- **Karis weights per texel inside each 2 × 2 tap of the first level** (Karis 2014's original form). Jimenez's partial average (weights per box of four taps) does not suppress a firefly that falls inside all five boxes: in the CPU reference it kept about 25% of a same-energy patch's bloom, against the test's 1%. Weights per tap suppress it but lost 2.5% of a smooth HDR image's energy; per texel loses under 1%. The cost is the TAA-off flicker gap above, and that emitters a pixel or two wide bloom much less than their energy suggests.
- **`chain` returns the upsampled sum of the levels; the composite divides by the level count**, as the GPU buffer holds it (the GPU test compares the buffer directly).
- **Bloom input at output size**, the HDR the tonemap reads, named once as `post_input`. The `post.bloom` pass is added just before the tonemap pass; the graph runs the earliest-inserted ready pass, so it runs first, and its final barrier makes the levels visible to fragment reads.
- **Off is bit for bit by construction:** with `intensity` 0 or a non-tonemapped view no pass, no buffer, and the tonemap pass keeps its old pipeline and its 8-byte push constants. The shader edit only moved the operator code into `display()`.
- **Pipelines compiled lazily** on the first frame that blooms, so renderers that never bloom pay nothing at startup.
- **Bad settings fail the frame** with `RenderError::InvalidCamera` carrying `BloomError`'s message, which names the field.
- **Flicker test scene:** the halo is measured around about 5-pixel cubes, not 1.5-pixel specks: specks are fireflies, which the Karis average keeps from blooming, so they left only 33 halo pixels to measure.
- **Unreal parity:** Epic's public docs describe bloom as added (`scene + bloom × intensity`); current docs give the default Intensity as 1, the 4.26 docs 0.675. Concordia keeps ADR-0018's mix. Mapping for importers (16.7c): with Unreal's add, bloom's share of the result is `i / (1 + i)` of a scene whose energy is also scaled by `1 + i`, so an Unreal intensity `i` maps to our `intensity = i / (1 + i)` (1 → 0.5, 0.675 → 0.40) and, if the importer wants Unreal's overall brightness too, an exposure log2(1 + i) stops brighter (`exposure_ev100` lowered by that much); record it as Approximated (Unreal's per-level sizes and tints are not mapped). Threshold off by default (Unreal's −1) matches our 0.
- **Godot differences (by design, for M5's `WorldEnvironment` mapping):** glow is off by default and its blend modes are Additive, Screen (the default), Softlight, Replace and Mix, all brightening or replacing rather than conserving energy; it thresholds in HDR with `glow_hdr_threshold`/`glow_hdr_scale` (our `threshold`/`knee`) and weights seven levels individually (`glow_levels/*`), where ours weighs every level equally. Additive and Screen map onto our bloom (Approximated); Softlight, Replace and Mix need an agent (16.0's recommendation).
- **Levels are f32 float4** (about 22 MB at 1080p, down and up levels together): exact against the CPU reference; half floats would halve it if the budget asks.

#### 16.2
- **16.2: Auto-exposure** (2026-12-04, branch `m16/16.2-auto-exposure`, ADR-0341). Off by default (Manual); Manual is bit for bit.
  - **Built:** `Camera.exposure: Exposure { mode: Manual | Auto(AutoExposure { min_ev100, max_ev100, speed_up, speed_down, low_percent, high_percent, metering: Average | CenterWeighted | Spot }), compensation }` (reflected, `#[serde(default)]`, `validate` naming the field; editor schemas regenerated). `concordia-render-types::exposure`: the metering histogram reference (64 bins of log2 cd/m² over −8..16, integer weights ≤ 16), the percentile-clipped metered EV100 (mean log2 L + 3), `target_ev100` (clamp), `adapt` (linear in EV at the speed limit, exact landing, clamped; min = max is fixed), `start_ev100` (midway), and `ev100_from_camera` (Lagarde & de Rousiers 2014). `Camera::exposure()` subtracts the compensation (0 is bit for bit). `concordia-render`: `exposure.slang` (`exposure_clear`, `exposure_histogram` with group-shared bins) as the `post.exposure_histogram` pass over the HDR the tonemap reads, `lit` view of an Auto camera only; `crate::readback::ReadbackRing<T>`, generalised from Sparx telemetry, which now uses it; `ViewExposure` per view (ring, EV, target, camera, last present) in `ViewHistory`; `Renderer::auto_exposure` and `prime`; `Renderer::adapted_ev100()`.
  - **Loop and latency:** frame N meters into its ring slot; frame N + 1 (captures) or the first frame after N retires (presented, up to the frames in flight) reads the newest finished slot, sets the target and adapts one step; the frame renders a camera copy at that EV, so `FrameExposure` rescales TAA and MetalFX history as for any EV change and Photon's unexposed caches need nothing. Steps: 1/60 s for captures and offscreen frames, the time since the view's last present (≤ 0.25 s) for windows.
  - **Tests (red first: `target/m16-16.2-red*.log` in the worktree, then green):** `concordia-render-types --test exposure` (10): `percentile_clip_ignores_a_few_bright_pixels`, `metering_modes_weight_as_documented`, `compensation_shifts_by_whole_stops`, `min_equal_max_disables_adaptation`, `bad_exposure_settings_are_errors_naming_the_field`, `ev100_from_camera_matches_lagarde`, plus `luminance_bins_cover_the_documented_range`, `metering_reads_absolute_luminance`, `adaptation_is_linear_in_ev_and_never_overshoots`, `cameras_without_exposure_load_as_manual`. `concordia-render`: `exposure::tests::histogram_gpu_matches_cpu_reference` (three sizes × three modes: totals equal, ≤ 0.2 % of the weight one bin over, metered EV within 0.01); `tests/auto_exposure.rs`: `manual_exposure_is_bitwise_unchanged` (no pass for Manual; auto at min = max = the manual EV renders the manual image bit for bit), `dark_to_bright_step_converges_within_n_frames_without_overshoot` (8 stops at 30 f-stops/s: N = 1 + ⌈7.875 / 0.5⌉ = 17, measured converged at exactly frame 17, monotonic, ≤ the speed a frame, no overshoot), `primed_first_frame_is_converged` (first frame at the settled EV, within 2 steps of frame 91's image, deterministic across renderers; a `forget_history` cut primes again), `exposure_step_stays_under_flicker_bound`; `layout.rs` `exposure_push_matches_exposure_slang`; `readback::tests::readback_ring_reads_finished_slots_once`. Kept green: `temporal.rs` (all, with `still_scenes_keep_their_taa_convergence`, `taa_panning_camera_converges`, `exposure_change_does_not_flash` and the `m4_temporal` goldens), the Sparx telemetry tests (`sparx_reload` `stats_counts_match_a_readback_two_frames_later`, `ribbon_emitters_reach_the_telemetry`).
  - **Flicker bound:** with own TAA and Photon on, the 60 frames after a 4-stop brightening (the EV ramping at 3 f-stops/s) measure 0.0085 (`temporal_flicker` over 15 pixels' display luminance); the bound is 0.02. A smooth ramp has almost no second difference; one frame popping a whole stop would add about 0.07 over those frames, so the bound catches flashes and pumping. No known gap.
  - **Unreal parity (public docs):** histogram method, 64 bins, speeds in f-stops per second, low and high percent, compensation in stops, min = max disables adaptation. Unreal's adaptation is not documented as linear; ours is, for the analytic N.
  - **Godot differences (by design, for 16.7c):** auto-exposure off by default in Godot; one `auto_exposure_speed` (not separate up and down); `auto_exposure_scale` is a middle-grey target, not stops of compensation; the range is ISO-based min and max sensitivity; no percentile clip or metering mode.
  - **Decisions:** (1) *`Auto(AutoExposure)`, a newtype variant*, not a struct variant: `Auto(())` in RON takes every default, and the settings are one type a future volume can hold. (2) *Compensation in `Camera::exposure()`*, for Manual too (EV100 − compensation, Unreal's "Exposure Compensation" applies in both modes); at 0 the subtraction is exact, so Manual is bit for bit. (3) *The adapted EV is pre-compensation* and is what `adapted_ev100()` reports; metering reads absolute luminance, so compensation never feeds back. (4) *Histogram range −8..16 log2 cd/m²* (0.375 stops a bin): covers starlight to direct sun; pixels outside clamp into the end bins, NaN and infinity are skipped. (5) *Integer weights* (average 16, centre-weighted 1 + ⌊15 · (1 − d²)⌋, spot 16 within 0.2 half-heights; distances in half image heights so the circles stay round): deterministic atomics, no overflow at 8K. (6) *Metered EV100 = mean log2 L in the percentile window + 3* (S = 100, K = 12.5), the window weighted fractionally at its edge bins. (7) *Adaptation linear in EV, landing exactly on the target* once within a step (summed f32 steps can't creep past it). (8) *Only the `lit` view meters*; other views keep the adapted EV (or the start EV before any metering), so debug views never meter their false colours. (9) *Priming renders a whole readback frame at the start EV* (midway between min and max) under the same view, with callbacks and particle steps set aside and temporal history reset after; triggered by a fresh view, `forget_history` (cuts, scene switches) or another camera. It costs one extra frame (and one Photon step) per cut. (10) *Per-view rings, newest finished slot wins*; the shared ring reads either a given frame (Sparx, latency 2) or the newest finished one (exposure). (11) *Presented frames step by wall-clock time since the view's last present, capped at 0.25 s*, measured in the renderer rather than passed from the render thread, so every caller gets it; captures use 1/60 s. (12) *`ev100_from_camera` lives in `exposure`* (with `ExposureError`), re-exported at the crate root; 16.4's copy in `units.rs` was removed when 16.4 merged, and its test (`dof.rs`'s `ev100_from_camera_matches_lagarde`) now tests this one. (13) *Metering reads `post_input`*, the HDR before bloom is composited (after the temporal resolve and depth of field), so bloom's glow doesn't brighten the meter and the histogram doesn't wait on the bloom chain.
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
Colour grading, off by default (PR: `m16/16.3b-grading`, ADR-0342). `concordia-render-types::grading` holds `Grading { white_balance: WhiteBalance { temperature, tint }, global, shadows, midtones, highlights: ColorCorrection { saturation, contrast, gamma, gain, offset }, shadows_max, highlights_min, lut, lut_intensity }` (on `Camera` beside `bloom`, reflected, `#[serde(default)]`, `validate` → `GradingError` naming the field path) and the CPU reference: `white_balance`, `white_rgb`, `correct`, `range_weights`, `GradeConstants::apply`, `apply_lut`, `display` (grade → operator → LUT); `tonemap::srgb_decode` joins `srgb_encode`. `concordia-render::post::grade` holds `TonemapFeatures` (`BLOOM | GRADE | LUT`), `TonemapPostPush`, `GpuLut` and `grade_data`; `shaders/grade.slang` (`grade_hdr`, `grade_lut`, the `grade_check` test kernel) is the GPU twin, and `tonemap.slang`'s new `tonemap_post` entry is the whole family (16.1's `tonemap_bloom` entry and `Pipelines::tonemap_bloom` are gone). The renderer validates `Camera::grading` every frame, resolves cameras' LUTs with the frame's assets (`MemoryAssets::insert_lut`, `AssetSource::lut`, reload as `AssetKind::Lut`), holds them in `GpuAssets::luts`, writes a 336-byte grade buffer per graded frame and picks the pipeline by features.

Tests (red first, against CPU stubs and a stub `grade.slang` that graded nothing: every CPU operator test failed by assertion, the frames were unchanged, no validation, no `tonemap_post` entry; `grade_gpu_matches_cpu_reference` and `graded_frame_matches_cpu_reference` passed against the stubs, both being the identity): `cargo nextest run -p concordia-render-types --test grading` (`grading_is_the_identity_by_default`, `white_balance_6500k_is_identity`, `white_balance_cools_below_6500k`, `saturation_zero_is_luminance`, `contrast_pivots_at_middle_grey`, `gamma_gain_offset_per_channel`, `shadows_midtones_highlights_weight_by_luminance`, `grading_runs_before_tonemap`, `lut_applies_after_tonemap_with_intensity`, `bad_grading_settings_are_errors_naming_the_field`, `grading_settings_round_trip_and_default_when_absent`); `cargo nextest run -p concordia-render --lib --test grading --test layout -E 'test(/grade|grading|tonemap/) | binary(grading)'` (in-crate `grade::tests::{grade_gpu_matches_cpu_reference, grade_data_places_every_row, tonemap_features_name_entries_and_defines, tonemap_variants_share_one_family}`; `--test grading`: `identity_grade_is_bitwise_unchanged`, `grading_runs_before_tonemap`, `graded_frame_matches_cpu_reference`, `lut_applies_after_tonemap_with_intensity`, `known_lut_reproduces_reference_image`, `bad_grading_settings_are_errors_naming_the_field`, `a_missing_lut_is_an_error_naming_it`, `debug_view_modes_skip_grading`, `grading_review_captures`; `--test layout`: `tonemap_post_push_matches_tonemap_slang`). Bloom's tests stay green on the family (`--test bloom`).

**With 16.2:** auto-exposure's metering reads `post_input` (the resolved HDR, before bloom and the grade), so grading never feeds back into the exposure.
**Mutant follow-up:** 50 of 64 hand-written mutants were killed in the first sweep. The 14 survivors are handled below; 13 now have killing tests and 1 is argued equivalent.
- In `concordia-render-types --test grading`:
  - `apply_balances_first_and_weighs_the_balanced_luminance` kills `grade-apply-skips-white-balance`, `grade-weights-from-unbalanced-luma` and `grade-wb-alone-not-a-grade`.
  - `grading_bounds_are_exact` kills `grade-highlights-end-edge`, `grade-highlights-min-upper-bound`, `grade-tint-range-widened`, `grade-overlap-allows-equal` and `grade-zero-intensity-lut-applied`.
  - `srgb_decode_is_linear_up_to_its_threshold` kills `srgb-decode-threshold`.
- In `concordia-render` (`grade::tests`):
  - `tonemap_features_name_entries_and_defines` kills `grade-bloom-only-plain-entry` (bloom alone is `tonemap_post` with only `TONEMAP_BLOOM`).
  - `grade_data_places_every_row` kills `grade-data-wb-w-nonzero`.
  - `grade_gpu_matches_cpu_reference` kills `shader/grade-no-upper-clamp-contrast`. It gained a contrast-2-then-gamma-2 grade and points up to 6e4.
  - The new `grade_lut_matches_cpu_reference` (with a `grade_lut_check` kernel) kills `shader/grade-decode-threshold`. It compares in encoded space with dark points in the sRGB curve's linear segment.
- `--test grading`: `white_balance_alone_grades_the_frame` guards the white-balance-only frame on the GPU.
- **Equivalent mutant, `grade-tint-normal-flipped`:** it mutated the `du >= 0` arm of the locus normal. CIE 1960 u falls monotonically as the temperature rises over the whole fit (1667–25000 K), so `du < 0` always and that arm could never run. I removed the arm (a `debug_assert!(du < 0.0)` records the invariant), so the mutation site no longer exists. `tint_pushes_towards_magenta_at_every_temperature` checks the tint's direction at both ends of the range.

**Images:** no golden. Review captures (before and after, the bloom room with a warm grade and 16.3a's warm LUT) are written under `CONCORDIA_REVIEW_DIR` by `grading_review_captures` and `known_lut_reproduces_reference_image`; the m9-photon dark room's pair (identity, the warm grade, the grade plus the warm LUT) was captured through `concordia headless` from an untracked copy of the scene with `Camera::grading` set, for the lead's goldens page.

**Decisions:**
- **White balance follows Unreal's default Temperature Type, White Balance:** the temperature names the scene light, which the balance neutralises, so below 6500 K the image cools and above it warms (Epic's docs: "a value higher than the light in the scene … yields warm"). The brief's test name `white_balance_warms_below_6500k` described the opposite (Unreal's "Color Temperature" type), so the test is `white_balance_cools_below_6500k` and also checks warming above 6500 K and that a 3200 K light's own colour is balanced to 6500 K's white. An importer maps Unreal's Color Temperature type by inverting the temperature.
- **Adaptation:** Bradford von Kries from the locus white of (temperature, tint) to the locus white of 6500 K (not D65's xy, so 6500 K and no tint is exactly the identity, shortcut on equal chromaticities); locus by Kim et al.'s cubic fit, so `temperature` is validated to its range, 1667–25000 K. Tint moves the white `tint · 0.05` Duv across the locus in CIE 1960 uv, positive towards green, so a positive tint pushes the image towards magenta (Unreal's docs give no scale).
- **Operators in linear Rec. 709 with Rec. 709 luminance** (our working space; Unreal grades in ACES AP1). Per range: saturation around luminance, contrast `(x / 0.18)^c · 0.18`, `x^(1/gamma)`, `· gain`, `+ offset`. Global and range combine as Unreal's: products of `rgb · w` for the multiplicative four, a sum for offset; folded on the CPU into three sets, so the shader runs three corrections, not four.
- **Weights:** shadows `1 − smoothstep(0, shadows_max, Y)`, highlights `smoothstep(highlights_min, 1, Y)` (1 is Unreal 5's default `HighlightsMax`, not modelled), midtones the rest; `shadows_max ≤ highlights_min` is required (`GradingError::Overlap`), so weights stay in 0..1. Defaults 0.09 and 0.5 (Unreal's).
- **Ranges** (Unreal's slider ranges): saturation, gain 0..2; contrast and gamma 0.01..2 (0 would make `pow(0, 0)` undefined on the GPU or divide by zero); offset −1..1; `shadows_max`, `highlights_min` 0.001..0.999 (and 1 for `shadows_max`); `lut_intensity` 0..1. Each correction step is clamped to `0..=65504` (half float's largest, the HDR target's): with gamma 0.01 a bright pixel's power overflowed, and a zero range weight times infinity gave NaN (found by `grade_gpu_matches_cpu_reference`'s extremes).
- **LUT on sRGB-encoded values**, blended there by `lut_intensity`, decoded back to linear for the sRGB target: `.cube` grades are authored on display code values (16.3a's warm fixture too). `known_lut_reproduces_reference_image` holds a frame with the warm LUT to the frame without it run through `LutData::sample` on its 8-bit pixels, within 2 steps (the reference reads quantised values; the GPU filters with 8-bit weights).
- **One pipeline family, refactoring 16.1's variant:** `tonemap_post` with `TONEMAP_BLOOM`, `TONEMAP_GRADE`, `TONEMAP_LUT` defines, fragment shaders cached by features and pipelines by (features, format), compiled on first use; 16.6 adds its bit. Bloom alone now runs `tonemap_post` with `TONEMAP_BLOOM` (the same arithmetic as `tonemap_bloom`). With no feature the plain `tonemap` entry and its 8-byte push run, so off is bit for bit by construction.
- **`post/grade.rs`**, beside 16.4's `post/dof.rs` (the plan's `src/post/` modules); `grade.slang` beside `lut.slang`.
- **Grade constants in a per-frame buffer** (21 float4, `Upload` memory from the frame's recycled pool, like the overlays'), not push constants: 56 floats plus bloom's inputs exceed 128 bytes. The push is bloom's composite inputs plus one index (60 bytes).
- **Only what changes the image runs:** `grades()` compares white balance and the four sets with their defaults (the bounds alone change nothing); a LUT needs an intensity above 0; debug views (`!tonemapped()`) get neither.
- **LUTs are resolved for every camera in the world** (cheap; the view's camera is one of them, and the editor view copies the scene camera), uploaded once, replaced when re-sent, dropped by `forget`. A LUT the assets don't hold fails the frame naming it, as a missing texture does.
- **Godot (by design, for 16.7c):** its adjustments (brightness, contrast, saturation) and `adjustment_color_correction` run after its tonemap, on display values; map them as Approximated. Its 1D/2D-strip and `Texture3D` LUTs need 16.3a's noted strip importer.


#### 16.4
Depth of field (branch `m16/16.4-depth-of-field`, ADR-0343). `concordia-render-types::dof`: `DepthOfField { enabled, aperture, focus_distance, sensor: Sensor, max_coc }` on `Camera` (off by default; reflected ranges; `validate` → `DofError` naming the field), `lens(fov_y)` → `ThinLens` (`focal_length_mm`, `coc_mm`), `terms(w, h)` → `CocTerms::diameter` (the CPU reference); `ev100_from_camera` in `units`. `concordia-render`: `post/dof.rs` and `shaders/dof.slang`, passes `post.dof_prepare`, `post.dof_tiles`, `post.dof_dilate`, `post.dof_gather`, `post.dof_composite` between the forward pass and the temporal resolve; `add_forward` keeps depth sampleable (`ForwardTargets::sampled_depth`); `Renderer::dof_job` validates and skips debug views and orthographic cameras; pipelines compile on first use.

Tests: `cargo nextest run -p concordia-render-types --test dof` (`focal_length_follows_fov_and_sensor`, `coc_matches_thin_lens_reference`, `aperture_widens_the_circle_but_not_the_exposure`, `bad_dof_settings_are_errors_naming_the_field`, `ev100_from_camera_matches_lagarde`); `cargo nextest run -p concordia-render -E 'binary(dof) | test(dof_push) | test(/post::dof/) | test(/forward_pass::tests/)'` (`dof_off_is_bitwise_unchanged`, `in_focus_plane_stays_sharp`, `blur_grows_with_analytic_coc`, `no_halo_at_depth_edges` (goldens `m16_dof/sharp_post_far_wall`, `blurred_post_sharp_wall`, to bless), `dof_is_stable_under_taa`, `dof_with_msaa_and_without_temporal_works`, `renderer_refuses_bad_dof_settings`, the mutant follow-up's five scene tests below, `dof_push_matches_dof_slang`, four unit tests); the CPU file also has `focus_at_the_focal_length_is_an_error` and `coc_of_no_depth_is_zero`. Measured (Vulkan, 320 × 180): edge 10–90 % widths 0.97 / 3.54 / 5.28 / 7.83 px at f/8 / 4 / 2 / 1.4 against a uniform disc's 1.47 / 2.60 / 5.01 / 7.10 px; strafing flicker under TAA 0.0411 with DoF against 0.0499 without.

**Decisions:**
- **Focal length from `fov_y` and the sensor height only**, so there is never a second FoV; the sensor width is kept for importers (Unreal's filmback). Why: the refinement's answer to Q2.
- **`max_coc` is a radius as a fraction of the image width, default 0.025** (Unreal's documented default for its maximum). The CoC is a signed diameter clamped to twice it. Why: Unreal's unit, so 16.7c maps it directly.
- **Aperture never changes exposure; `ev100_from_camera` is for importers only.** Why: Unreal keeps aperture out of exposure.
- **Scatter-as-gather at half the internal size, near and far fields, composited before the resolve** (Jimenez 2014). The far field is blended by each pixel's own full-resolution CoC, so in-focus pixels never take a neighbour's blur (the focus plane is bit for bit sharp); far taps behind the centre spread no further than the centre's own circle (no background bleeding over a nearer far surface); each tap weighs its area over its own circle's area, so coverage is physical. Why: fixed cost per texel, no halo at depth edges, and TAA smooths the half-resolution grid.
- **A fixed 81-tap disc, not rotated per frame.** Why: the jitter already varies the sampling; a rotating pattern adds flicker. Measured: DoF lowers the strafing flicker (0.0411 against 0.0499).
- **Depth availability:** sampleable and stored without temporal; with MSAA, min-resolved by every pass that ends the depth into the split's `depth_resolved` target. Why: reuses the existing resolve rather than a new pass; off changes nothing.
- **Runs only in the lit view of a perspective camera; enabled settings are validated each frame.** Why: debug views show raw data (M10's `tonemapped()` rule); an orthographic camera has no thin lens.
- **Pipelines compile on the first frame with DoF.** Why: projects without it never pay the compile.
- **By design:** blended draws (particles) write no depth and take the CoC behind them; a near object's blur spreads outward only (its hidden background isn't available), so its inner edge stays opaque. Circular aperture only (Unreal's blade count and curvature aren't modelled).
- **Godot (for 16.7c):** `CameraAttributesPractical` (far/near distance, transition, amount) is an artist's ramp, mapped Approximated by fitting a focus and an aperture; `CameraAttributesPhysical` maps focal length → `fov_y` through the sensor height, f-stop → `aperture`, focus → `focus_distance`, exposure through `ev100_from_camera`. Godot blurs after the opaque pass with no TAA step: a by-design difference.

**Mutant follow-up** (36 of 46 killed on the first run; the 10 survivors):
- Killed by new tests:
  - `types/dof-focus-equal-focal-allowed`: `focus_at_the_focal_length_is_an_error`.
  - `types/dof-diameter-zero-depth-clamped`: `coc_of_no_depth_is_zero`.
  - `render/dof-depth-not-stored`: `forward_pass::tests::sampled_depth_is_stored_without_temporal`. This is a CPU recording of the forward pass that checks the depth store op; `msaa_sampled_depth_is_min_resolved` checks the MSAA resolve the same way.
  - `render/dof-reach-not-pushed`: `near_circles_cross_tiles`.
  - `render/dof-shader-defocus-wide-ramp`: `surfaces_within_half_a_pixel_of_focus_stay_sharp`.
  - `render/dof-shader-dilate-ignores-gap`: `near_circles_dont_widen_gathers_they_cannot_reach`.
  - `render/dof-shader-far-no-background-limit`: `far_background_spreads_only_within_the_nearer_circle`.
  - `render/dof-shader-near-threshold`: `small_near_circles_are_gathered`.
  - Each was confirmed locally by applying the mutant and running its test.
- Argued equivalent:
  - `render/dof-shader-far-blend-near-pixels` (`c > 0` → `c != 0`). For a near pixel (`c < 0`) the blend is `defocus(c · 0.5)`, which is `smoothstep(0.5, 1.5, negative) = 0`. So `far_blend` is 0 either way, and the output doesn't change.
  - `render/dof-shader-far-takes-focused-taps` (`s.a <= 0` → `s.a < 0`). This only admits taps whose CoC is exactly 0. Such a tap's reach is `own = 0`, so its weight is `covers(0, dist) = saturate(0.5 − dist)`, which is non-zero only for `dist < 0.5`. But a tap loads a different half texel only when `round(offset · 0.5)` is non-zero in some axis, which needs `|offset| ≥ 1`, so `dist ≥ 1`. Any closer tap loads the centre texel, whose CoC is positive (the far gather runs only for `centre > 0`). So an exactly-zero tap always weighs 0, and the output doesn't change.

#### 16.5
Motion blur, off by default (ADR-0344, Proposed). `concordia-render-types::motion_blur` holds `MotionBlur { amount, max, target_fps }` (on `Camera` after `bloom`, reflected, `#[serde(default)]`, `validate` → `MotionBlurError` naming the field; `is_on`, `shutter`, `terms` → `BlurTerms { half_shutter, max_radius }`, `reach`) and the CPU reference of the tile passes (`TILE` = 20, `tile_count`, `internal_pixel`, `velocity`, `clamp_length`, `tile_max`, `neighbour_max`, `VectorField`). `concordia-render::post::motion_blur` and `shaders/motion_blur.slang` add `post.motion_blur_tiles`, `post.motion_blur_neighbours` and `post.motion_blur_gather` after the temporal resolve; their output is `post_input`, so bloom blooms the blurred image. Pipelines compile on the first frame that blurs. With temporal off, `add_forward` keeps the depth sampleable through 16.4's `sample_depth`, now asked for by depth of field or motion blur.

Tests (red first: the CPU stubs failed by assertion, the GPU tile kernels disagreed with the stubbed reference, and the renderer ran no pass and validated nothing): `concordia-render-types --test motion_blur` (`motion_blur_is_off_by_default`, `bad_motion_blur_settings_are_errors_naming_the_field`, `shutter_follows_the_target_frame_rate`, `terms_give_half_the_shutter_and_the_longest_radius`, `velocity_is_motion_times_half_the_shutter_in_output_pixels`, `internal_pixels_scale_with_the_output`, `tile_max_keeps_each_tiles_longest_velocity`, `tile_max_reads_internal_pixels_for_an_upscaled_output`, `neighbour_max_spreads_the_longest_tile_within_reach_and_clamps`, `field_refuses_values_that_dont_fill_it`); `concordia-render` in-crate `post::motion_blur::tests` (`motion_blur_gpu_matches_cpu_reference` at 1e-4 on 64 × 48, 137 × 75 and 200 × 120 from 100 × 60, reach 1 and 3; `push_bytes_follow_the_struct`, `push_carries_the_sizes_tiles_and_terms`) and 16.4's `forward_pass::tests` (`sampled_depth_is_stored_without_temporal`, `msaa_sampled_depth_is_min_resolved`); `--test motion_blur` (`motion_blur_off_is_bitwise_unchanged`, `still_frame_is_bitwise_unchanged` (no temporal at 1 and 4 samples, own TAA at 1× and 2× upscale), `blur_length_matches_velocity_times_shutter`, `blur_is_clamped_by_max`, `no_leak_across_static_foreground_edge`, `particles_are_not_blurred`, `bad_motion_blur_settings_are_errors_naming_the_field`, `motion_blur_runs_after_the_resolve_and_before_bloom`, `motion_blur_stays_under_flicker_bound_while_strafing`); `--test layout` `motion_blur_push_matches_motion_blur_slang`. Filter: `cargo nextest run -p concordia-render --lib --test motion_blur -E 'test(motion_blur) | test(push_bytes_follow) | test(push_carries) | test(sampled_depth) | binary(motion_blur)'`. The TAA (`binary(temporal)`, `binary(motion)`) and bloom tests stay green.

**Smear length, measured** (RTX 3090, Vulkan, 2026-12-04; a 12-pixel white bar on black, orthographic, 128 × 96, lit pixels per row with blur less without): 7.72 for 8, 14.84 for 16, 11.12 for 12, 9.44 for 10, and 14.84 / 29.78 clamped to 16 / 32. The tolerance is 1 pixel + 8%: the tip pixels' cone weight falls to zero, so they are lit only when one of the 7 stratified taps a side lands close enough.

**Flicker bound, measured** (same machine; unlit cubes over a grey floor, orthographic camera strafing 8.6 pixels a frame, 128 × 96, amount 0.5, `temporal_flicker` over every pixel's 8-bit luma): without motion blur 0.1372 (TAA off) and 0.1321 (own TAA); with it 0.1269 and 0.1239. The bar (`tests/golden/m4_reference/m16_motion_blur_gaps.ron`, `strafe_flicker`) is 0.13, the sharp strafe rounded down: motion blur must not make a strafe flicker more than the sharp image. Both cases meet it, and the test also checks blurred ≤ sharp per case. No known gaps.

**Perf:** not measured here (the lead runs perf on an idle machine). The passes are timed as `post.motion_blur_*` in `render.stats` like every graph pass.

**Images:** a before and after strafe pair for review, written by `motion_blur_stays_under_flicker_bound_while_strafing` under `CONCORDIA_REVIEW_DIR` (`motion_blur_strafe_temporal_{off,own}_{off,on}.ppm`). No golden.

**Mutant follow-up** (first sweep: 50 of 66 killed). New tests:
- `render-types/field-size-lt`: `field_refuses_values_that_dont_fill_it` now also refuses too many values.
- `render-types/internal-pixel-no-half`: `internal_pixels_scale_with_the_output` maps 40 → 27 pixels (a ratio that isn't a power of two).
- `render-types/tile-max-partial-row-uses-width`: `tile_max_covers_tall_outputs` (an output taller than wide, the vector in the last tile row).
- `render/bloom-reads-unblurred`: `bloom_blooms_the_blurred_image` (bloom at intensity 1, so the frame is all bloom; with blur it must differ from the sharp frame).
- `render/frame-seconds-30fps`: `target_fps_scales_the_smear` (30, 60 and 120 fps targets give 2×, 1× and ½× the smear at the renderer's 1/60 s frames).
- `shader/cylinder-weight-halved`, `sky-not-far`, `jitter-dropped`, `centre-weight-one`, `tap-velocity-unclamped`, `centre-velocity-unclamped`, `alpha-dropped`, `neighbour-tile-lookup-off`: `motion_blur_gather_matches_cpu_reference` (in-crate) runs the three kernels on synthetic colour, depth and motion (sky rows past `FAR_Z` and behind the camera, one pixel in seven moving past the longest radius, a still band, random alpha), upscaled and not, against a new CPU reference of the whole gather, `motion_blur::reconstruct`, colour and alpha. To make the jitter comparable bit for bit, the per-pixel jitter is now an integer hash (`noise`) instead of interleaved gradient noise. `reconstruct` itself is checked by `reconstruct_copies_still_pixels_and_smears_moving_ones` (still is a copy, a bar smears both ways and no further, alpha kept, short inputs refused) and `noise_is_in_the_unit_interval_and_varies`.

Argued equivalent:
- `shader/tiles-hi-unclipped`: rows and columns past the image read `internal_pixel`, which clamps to the last internal pixel, and the last output pixel already maps there (`(w − ½)·i/w > i − 1`); `load` clamps too. The extra pixels are duplicates of pixels earlier in the same tile in scan order, and the strict `>` never picks a later duplicate, so every tile's vector is the same, bit for bit.
- `shader/neighbours-ignore-border-check`: a tile past the far border loads clamped to the last row or column, which lies inside the same `reach` window (`id ≤ size − 1 < t ≤ id + r`) and comes earlier in the scan (same row for x, an earlier row for y); with strict `>` the duplicate never wins. The near border check is kept, so negative indices never load. Same result, bit for bit.
- `shader/still-shortcut-never`: it sends pixels with `0 < |vn| ≤ ½` through the gather. Every tap is then within half a pixel, so it lands on the pixel itself (`floor(x + vn·t + ½) = x`), except when `|vn · t| = ½` exactly, which needs `|vn| = ½` and `t = ±1`. Such a tap lands on a neighbour whose radius is at most `|vn|` = ½ (the neighbourhood max bounds it), so `cone(1, ½) = 0` and `cylinder(1, ½) = 0`: its weight is 0. The result is `c · W / W` with `W > 0`, within one f32 ulp of `c`. In the renderer `c` is read from an RGBA16F target and written back to one, and a value one f32 ulp from an f16-representable `c` rounds back to `c`, so the image is unchanged bit for bit. The CPU-reference test compares at 1e-3, so it can't see the difference either.

**Decisions:**
- **McGuire et al. 2012, with a reach:** tiles of 20 output pixels, and the neighbour max looks `reach = ceil(max radius / 20)` tiles out (at least one, McGuire's 3 × 3), so any radius `max` allows is covered without bigger tiles. At 1080p Unreal's default Max (5%) is a 48-pixel radius, three tiles.
- **Velocity in output pixels, radius = motion × shutter / 2,** clamped to `max · width / 2`: the smear is centred on the frame's position, as the paper's half-vector. `max` is a whole smear's length (Unreal's Max), not a radius.
- **Tile max keeps the unclamped vector; neighbour max clamps:** clamping is monotonic in length, so the result is the same, and choosing among raw lengths keeps the GPU and the CPU reference from tie-breaking differently among vectors clamped to the same length. Ties go to the first in row order (strict `>`), on both.
- **Tile textures RGBA32F:** exact vectors, so the GPU matches the reference at 1e-4; they are one texel per 400 pixels.
- **Taps stratified out to the vector's tip, cone measured to the tap pixel's near edge:** McGuire's published placement (taps at `(i + j + 1)/(S + 1)`) and centre-to-centre distances smeared 2 pixels short on every length (6 for 8, 14 for 16). Seven taps a side, tap k in ((k − 1)/7, k/7] of the radius, and `cone = 1 − (d − ½)/r` reach the true length (still 3–7% short at the tip, see above). A still pixel's half-pixel radius still covers no neighbour, so a static occluder keeps its edge.
- **Jitter fixed per pixel,** an integer hash (`motion_blur::noise`): random per frame would flicker; a fixed pattern keeps the strafe under the sharp image's flicker. It was interleaved gradient noise until the mutant follow-up; the hash's integer maths gives the CPU reference the GPU's bits, so the whole gather is tested against `reconstruct`.
- **Still is bit for bit:** a pixel whose neighbourhood moves under half a pixel is copied, alpha included; the passes still run (tested with and without TAA, MSAA and upscaling).
- **Lit view only** (as 16.4's DoF): debug views, tonemapped or not, show their data as is.
- **Depth:** the raw reverse-Z target, linearized with `temporal::depth_terms` (as DoF and TAA do), not the kept linear depth: the kept depth is last frame's history slot and exists only with the own TAA. With temporal off, 16.4's `sample_depth` keeps the depth: one mechanism, asked for by either effect (`dof.is_some() || motion_blur.is_some()`).
- **`target_fps` and the frame interval:** the shutter is `amount / (target_fps · frame_seconds)`. No frame clock reaches the renderer yet, so it assumes 1/60 s (`FRAME_SECONDS`, 16.2's capture step): exact for captures and at 60 fps. With `target_fps` none (the default) the shutter is exact at any rate, since motion vectors span the real frame. 16.2's presented-frame clock (`ViewExposure::step`, now merged) should feed it; that wiring is left to the lead.
- **Auto-exposure meters the image before motion blur** (merged with 16.2): metering reads the resolved `hdr`, not `post_input`. Epic's public Auto Exposure, Motion Blur and Post Process Effects docs don't state the order of the two (engine source is off limits), so the pre-blur image is metered, as 16.2 did before this merge. Blur moves light without adding or removing much, so the choice changes the histogram little, and metering stays independent of the blur settings.
- **Settings ranges:** `amount` and `max` 0..=1 (Unreal's 0–100%), `target_fps` 1..=1000 when set; `max` 0 is off too. Defaults: amount 0 (off until the gate), max 0.05 (Unreal's 5%), target_fps none.
- **Particles aren't blurred** (they write zero motion): by design, tested. Particle motion vectors are a backlog item.
- **Unreal parity:** Amount, Max and Target FPS map one to one (importer, 16.7c); Unreal's Target FPS has a default of its own where ours is none (the real rate; the importer writes Unreal's value explicitly), and Per Object Size isn't mapped. **Godot** has no built-in motion blur: nothing to map (for 16.7c).

#### 16.6
Lens effects, off by default (branch `m16/16.6-lens`; no ADR: ADR-0018 and ADR-0342's stack order cover it). `concordia-render-types::lens` holds `Lens { vignette: Vignette { intensity }, chromatic_aberration: ChromaticAberration { intensity, start_offset }, grain: Grain { intensity, response, size }, dirt: LensDirt { texture, intensity } }` (on `Camera` beside `grading`, reflected with ranges, `#[serde(default)]`, `validate` → `LensError` naming the field path; `is_on(bloom)`) and the CPU reference: `radius`, `vignette`, `bilinear`, `chromatic_aberration`, `pcg3d`, `grain_noise`, `grain`, `dirt`, `dirt_mask` and `tonemap_pass` (the whole pass in order: chromatic aberration, bloom's composite plus dirt, grade, operator, LUT, vignette, grain). `bloom::glow` and `bloom::composite_pixel` were split out of `bloom::composite` for it (same arithmetic). `concordia-render`: a `TonemapFeatures::LENS` bit (`TONEMAP_LENS`) in the `tonemap_post` family, `shaders/lens.slang` (`LensSettings`, the effects, the `lens_check` test kernel), `post/lens.rs` (`LensConstants`), nine more words on `TonemapPostPush` (96 bytes), `bloom.slang`'s composite split into `bloom_glow` and `bloom_mix`, `grade.slang`'s sRGB transfer functions made public for grain. The renderer validates `Camera::lens` every frame, resolves cameras' dirt masks as textures with the frame's assets, and sets `LENS` only while an effect changes the lit view.

Tests (red first against stub functions and a stub `lens.slang`, `target/m16-16.6-red-*.log` in the worktree: every CPU shape test failed by assertion, the frames were unchanged; `lens_gpu_matches_cpu_reference`, `lens_frame_matches_cpu_reference` and `vignette_and_grain_follow_the_operator` passed against the stubs, both sides being the identity): `cargo nextest run -p concordia-render-types --test lens` (`lens_is_off_by_default_and_round_trips`, `radius_is_zero_at_the_centre_and_one_at_the_corners`, `vignette_darkens_corners_not_centre`, `chromatic_aberration_offsets_channels_radially`, `bilinear_samples_between_texel_centres_and_clamps`, `grain_response_weights_by_luminance`, `grain_noise_is_deterministic_centred_and_varies_by_frame_and_cell`, `lens_dirt_scales_with_bloom`, `chromatic_aberration_runs_before_tonemap`, `vignette_and_grain_follow_the_operator`, `bad_lens_settings_are_errors_naming_the_field`); `cargo nextest run -p concordia-render --lib --test lens --test layout -E 'test(/post::lens/) | binary(lens) | test(tonemap_post_push)'` (in-crate `post::lens::tests::{lens_all_off_uses_plain_entry, lens_constants_carry_the_settings, lens_gpu_matches_cpu_reference}`; `--test lens`: `vignette_off_is_bitwise_unchanged`, `chromatic_aberration_off_is_bitwise_unchanged`, `grain_off_is_bitwise_unchanged`, `lens_dirt_off_is_bitwise_unchanged`, `lens_frame_matches_cpu_reference`, `grain_is_deterministic_per_frame_index`, `chromatic_aberration_runs_before_tonemap`, `lens_dirt_frame_scales_with_bloom`, `debug_view_modes_skip_lens`, `bad_lens_settings_are_errors_naming_the_field`, `a_missing_dirt_texture_is_an_error_naming_it`, `lens_review_captures`). Kept green (after merging 16.5): bloom's, grading's, depth of field's, motion blur's, auto-exposure's and the tonemap family's tests (`--test bloom`, `--test grading`, `--test dof`, `--test motion_blur`, `--test auto_exposure`, `--test tonemap`, `grade::tests`, `bloom::tests`; `tonemap_variants_share_one_family` now compiles 16 feature sets × 2 formats).

**Images:** no golden. `lens_review_captures` writes before and after captures of the bloom room under `CONCORDIA_REVIEW_DIR` (plain; vignette plus grain; chromatic aberration; bloom; bloom plus dirt); the same set on the m9-photon dark room was captured through `concordia headless` from an untracked copy of the scene.

**Perf:** not measured here (idle machine needed): the lead times the `tonemap` pass with every lens effect on against the 0.8 ms `post` line (`[render] perf_mode`).

**Decisions:**
- **One `LENS` feature bit, each effect branched on its own intensity inside it** (uniform branches). Why: the brief's one bit; four bits would multiply the family by 16. Off stays bit for bit because the bit is clear unless an effect changes the frame; inside the variant an effect at 0 is skipped, never computed as an identity (grain's encode and decode would not be).
- **Lens settings in the push constants, not the grade buffer.** Why: nine words fit (96 of 128 bytes), and lens alone then needs no buffer.
- **Normalised radius over the half-diagonal, round** (0 at the centre, 1 at the corners, the same in x and y). Why: a round falloff, aspect-independent, as a lens's.
- **Vignette: the cos⁴ law with the corners at a 45° field angle,** `1 − i · (1 − 1 / (1 + r²)²)`, multiplying display values after the LUT. Why: the documented natural-vignetting falloff; intensity 1 leaves a quarter at the corners; exactly 1 at the centre. Unreal's falloff isn't documented; its intensity range 0..1 is matched.
- **Chromatic aberration: red sampled at `(1 − s)`, blue at `(1 + s)` of the pixel's offset from the centre, green unshifted,** `s = intensity · 0.005 · ramp`, the ramp linear from `start_offset` to the corners; intensity 0..5 and start offset 0..1 (Unreal's ranges). It samples the HDR input (pre-exposed, before bloom's composite), so fringes of bright edges tonemap as HDR. Samples are exact bilinear loads, not the filtering hardware, so the GPU equals the CPU reference to float rounding. Bloom's chain reads the unshifted input; the composite's prefilter acts on the shifted pixel.
- **Grain: monochrome pcg3d noise** (Jarzynski & Olano 2020) of the grain cell and the **renderer's frame counter**, added to the sRGB-encoded display value with amplitude `intensity · (1 − response · luma)`, decoded back. Why: deterministic (no `rand`; two fresh renderers' first frames are identical), perceptually even, and `response` weighs it by luminance as the brief asks. **`size` is whole pixels (1..8)** so the cell is an integer division on both sides: Unreal's Film Grain Texel Size is fractional, but a float division is not exact on the GPU and cells would disagree with the reference at their edges. Unreal 5's per-range grain intensities (shadows, midtones, highlights) aren't modelled; an importer maps them onto `response` (Approximated).
- **Lens dirt: mask × the glow bloom adds (glow · bloom intensity) × dirt intensity, added after bloom's composite.** With bloom off there is no glow, so **dirt shows nothing** and the `LENS` bit isn't set for dirt alone: Unreal's dirt mask is driven by bloom the same way. The mask is a texture asset stretched over the frame (linear, clamped), resolved like the environment map; a mask the frame's assets don't hold fails the frame naming it. Dirt intensity 0..16; Unreal's dirt tint isn't modelled (bake it into the mask).
- **Every effect stays off at 16.8's flip.** Unreal turns a vignette (0.4) on by default: a recorded difference (the refinement's).
- **Godot (by design, for 16.7c):** Godot has no built-in vignette, chromatic aberration, grain or lens dirt (only through custom shaders), so there is nothing to map from `Environment`; a project's post shaders report `NeedsAgent`.
- **Reused, not duplicated:** the `tonemap_post` family and its pipeline cache, bloom's composite (split, not copied, on both sides), `grade.slang`'s sRGB transfer functions, `HdrImage`, `grading::display` and `luma`, bloom's test texture upload, the texture asset path (`AssetSource::texture`, `GpuAssets::textures`).

**Mutant follow-up:** 42 of 52 killed in the first sweep. Of the 10 survivors, 9 now have killing tests (each confirmed by applying the mutant and running its filter) and 1 is argued equivalent.
- `concordia-render-types --test lens`:
  - `vignette_follows_cos4_between_centre_and_corner` kills `types/vignette-radius-not-squared` (the old check was at r = 1, where r = r²).
  - `bad_lens_settings_are_errors_naming_the_field` gained grain size `MAX_GRAIN_SIZE + 1` and CA intensity 5.01: kills `types/grain-size-range-off-by-one` and `types/ca-intensity-range-widened`.
  - `lens_dirt_adds_the_glow_bloom_adds` (bloom 0.05, exact per pixel) kills `types/dirt-glow-unscaled-by-bloom-intensity`.
  - `dirt_mask_reads_texel_centres` kills `types/dirt-mask-uv-no-half-pixel`.
  - `full_start_offset_and_zero_dirt_are_off` guards `is_on` at start offset 1 and `applied_texture` at dirt intensity 0 on the CPU.
- `concordia-render`:
  - `post::lens::tests::lens_all_off_uses_plain_entry` (CA intensity 2 at start offset 1 and a mask at dirt intensity 0 set no bit) kills `types/ca-is-on-at-full-start` and `types/dirt-zero-intensity-applies`.
  - `post::lens::tests::lens_constants_carry_the_settings` (no CA intensity pushed at start offset 1) kills `render/lens-ca-intensity-ignores-is-on`.
  - `--test lens` `lens_dirt_frame_matches_cpu_reference` (bloom 0.3, flat frame, one 8-bit step) kills `shader/tonemap-dirt-glow-unscaled`; `chromatic_aberration_at_full_start_offset_is_bitwise_unchanged` checks the frame.
- **Argued equivalent, `render/renderer-dirt-ignores-bloom-gate`** (`.filter(|_| bloom)` → `.filter(|_| true)` in `Renderer::lens_constants`). Without bloom, the mutant pushes the mask's index and the dirt intensity, but nothing reads them:
  - `tonemap.slang` reads dirt only inside `#if TONEMAP_BLOOM`, and that define is set exactly when `bloom.is_some()`, the same value passed as `bloom`.
  - With bloom off and dirt alone, `lens_of` returns `None` (`Lens::is_on(false)` ignores dirt), so `lens_constants` never runs.
  - The lookup cannot fail either way: `assets::resolve` loads every camera's applied dirt texture whatever bloom is, so `GpuAssets::textures` holds it.
  - So only unused push words differ. The gate stays, so the push never claims dirt that isn't drawn.


#### 16.7a
Post view modes and the `render.stats` `post` block (PR #387, `m16/16.7a-post-views`). Started on 16.1 and 16.3a; 16.2 auto-exposure, 16.4 DoF, 16.3b grading, 16.5 motion blur and 16.6 lens effects merged while it was open, so the lead had their views and stats fields added in the same PR. Velocity is the existing `motion` view.

- `concordia-render::view_mode`: `ViewMode::{bloom, exposure_histogram, coc}` (appended, so no shader index moves), `PostView { Bloom, ExposureHistogram, Coc }`, `ViewMode::{post_view, scene_mode, resolves}`. `Renderer::frame` resolves a post view once into `FrameTarget { view_mode: scene_mode(), shown }`: the scene passes see `lit`; `shown` decides the tonemap (`tonemapped()`), the temporal resolve and metering (`resolves()`), bloom's output, DoF's work and whether motion blur runs (`motion_blur_job` takes it: the lit image's views blur, `coc` doesn't).
- `bloom`: `bloom::BloomOutput { Composite, Alone }`; the alone output is one more bit of 16.3b's tonemap family, `TonemapFeatures::BLOOM_VIEW` (`tonemap_post` with `TONEMAP_BLOOM_VIEW`, reading 16.6's `bloom_glow` in place of the frame; 16.7a's own `bloom_result` was the same function and was dropped at the merge); `shows_picture` keeps the grade and the lens effects (`grading_of`, `lens_of`) off the view.
- `exposure_histogram`: `post::histogram_view` (`HistogramMarks`, `panel`, `ev_x`, `triangles`) draws the panel as editor-overlay triangles (`overlay::rect` added); `ViewExposure::last` keeps the histogram the readback ring last delivered; `Histogram::percentile_ev100` (`concordia-render-types`) places the percentile marks.
- `coc`: `post::dof::DofWork { Bokeh, CocView }`, the `post.dof_coc` pass (`dof.slang`'s `dof_coc_view`), `Pipelines::dof_coc`.
- `concordia-render::post_stats`: `PostStats { passes, tonemap_ms, gpu_ms, line_ms, bloom, exposure: { mode, adapted_ev100, target_ev100 }, depth_of_field: { on, focus_distance, aperture } }`, `PASS_PREFIX`, `LINE_MS` (0.8); `FrameStats::post`; `Renderer::post_settings`.
- `concordia-assets`: `FileKind::lut` for `.cube` (any case). The editor's View menu lists the three views; the FileSystem dock has a `lut` icon; the editor's API types are regenerated.

Tests (red first, twice: `efb79538` for bloom and the stats block, `4bbab76f` for the coc and histogram views and their stats; each failed by assertion against stubs or for a missing golden):
- `cargo nextest run -p concordia-render --lib -E 'test(/^view_mode::|^post_stats::|^post::histogram_view::|^bloom::tests::bloom_output/)'`: `post_view_modes_are_tonemapped_correctly`, `other_views_are_not_post_views`, `only_lit_views_resolve`, the four `post_stats::tests`, `exposure_and_depth_of_field_report_their_live_settings`, `histogram_panel_sits_along_the_bottom_inside_the_image`, `ev_maps_onto_the_panel_left_to_right`, `histogram_view_draws_a_bar_per_weighed_bin_and_a_line_per_mark`, `bars_scale_to_the_heaviest_bin`, `bloom_output_follows_the_view_and_the_setting`.
- `cargo nextest run -p concordia-render-types --test exposure -E 'test(percentile_ev100)'`.
- `-p concordia-render --test view_modes`: `view_modes_render_goldens` (goldens `render/view_mode_{bloom,exposure_histogram,coc}`, not blessed; a fresh renderer per mode so auto-exposure primes the same way); `every_view_mode_differs_from_lit` and `view_mode_order_is_stable` extended.
- `--test bloom -E 'test(/^bloom_view_/)'` (3); `--test dof -E 'test(/^coc_view_/)'` (`coc_view_shows_near_and_far_in_two_colours`, `coc_view_is_not_resolved`); `--test auto_exposure -E 'test(exposure_histogram_view_draws_over_the_lit_frame)'`; `--test capture -E 'test(render_stats_reports_post_passes)'` (with motion blur on it lists `post.motion_blur_*` too); `--test motion_blur -E 'test(post_views_blur_the_lit_image_but_not_the_coc)'` (red against 16.5's gating, which ran the blur under `coc`); `--lib -E 'test(/tonemap_features_name_entries_and_defines|tonemap_variants_share_one_family/)'` (16.3b's family tests, extended with the view's bit: `BLOOM_VIEW` is 16 after 16.6's `LENS` took 8, so 17 feature sets and 34 pipelines).
- `cargo nextest run -p concordia-assets --test files -E 'test(project_files_list_lut_kind)'`; vitest `tests/unit/viewport-tools.test.ts`.

**Decisions:**
- **A post view draws the scene lit and changes only what the post stack shows.** It is resolved once in `Renderer::frame` (`scene_mode`, `shown`), so no caller grows a switch arm. Later post views add a `PostView` variant.
- **`bloom` shows the chain's result before the composite** (the levels' upsampled mean). It is **tonemapped**, because it is HDR light (M10's rule). It **ignores the intensity and runs even with bloom off**, using threshold, knee and radius, so those can be tuned before turning bloom on. Under 8 px a side no chain runs and the view shows the lit frame. It is ungraded (it shows the chain, not the picture). Motion blur runs before it, so the view shows the chain over the blurred `post_input`, as bloom composites it.
- **`exposure_histogram` is drawn on the CPU as overlay triangles from the histogram the readback ring last delivered.** There is no second histogram pass and no new shader. The marks reuse the metering's own percentile arithmetic, so they show where it clipped. It is tonemapped (the lit frame) and resolves and meters like `lit`, so switching to it doesn't disturb adaptation. The bars are one frame behind the image, which is the ring's latency. Under Manual there is no metering: the panel shows only the camera's EV.
- **`coc` runs only a `post.dof_coc` pass in place of the bokeh** (near orange, far blue, by share of the ±2 · `max_coc` limit, black in focus). It works with DoF off, using the camera's lens settings, so the focus can be chosen first. It is **not tonemapped** (data) and **not resolved** (`resolves()` is false; TAA would smear the raw circle). It doesn't meter, so it can't pull the adapted EV. An orthographic camera has no lens, so the view shows the scene untonemapped.
- **`post.gpu_ms` is the `post.*` passes plus the tonemap pass**, against the 0.8 ms line (reported, never asserted). The composite (and later grading, LUT and lens) runs in the tonemap pass, and 16.1's perf report sums the same. `passes` lists only `post.*`, so with everything off it is empty. Times arrive only in perf mode.
- **Live settings come from the frame's camera and the renderer's exposure state** (`adapted_ev100`; `target_ev100` from the view's metering), held on the `Renderer` because `RenderStats` is `Eq` and can't hold floats. Both EVs are null under Manual.
- **`.cube` gets its own `FileKind::lut`**, matched case-insensitively.
- **No ADR** (the plan says none).

**Mutant follow-up** (45 of 52 killed by the first sweep; each of the 7 survivors now has a test that kills it, and none needed an equivalence argument):
- `shader/bloom-result-drops-inv-levels`: `bloom_view_level_matches_the_cpu_reference_glow` (`--test bloom`). A flat field with no threshold; the view's centre is the lit frame times the CPU reference `composite`'s glow.
- `render/bloom-view-graded`: `bloom_view_is_not_graded` (`--test bloom`). A gain grade changes the lit frame but leaves the view byte for byte. After 16.6 merged, the check moved into `shows_picture`, which also keeps the lens effects off the view (`bloom_view_has_no_lens_effects`), so the mutant now drops the bloom-view term there.
- `render/histogram-low-percentile-is-high`: `post::histogram_view::tests::histogram_marks_take_each_percentile_and_the_target_under_auto`. The marks moved from `Renderer::histogram_overlay` into `HistogramMarks::new` (same line), so the mutant's `file` and `args` now point there.
- `render/histogram-view-bars-not-full-height`: `bars_scale_to_the_heaviest_bin` now also checks that the heaviest bar fills the panel's inner height.
- `render/histogram-view-target-colour`: `histogram_view_lines_sit_at_their_evs_in_their_colours` checks each line's x and colour.
- `shader/coc-view-share-limit`: `coc_view_colour_is_the_share_of_the_largest_circle` (`--test dof`). The near and far channels are the CPU reference's diameter over 2 · `max_radius`.
- `render-types/percentile-unclamped`: `percentile_ev100_clamps_the_percent_to_0_100` (`--test exposure`). 150 % is the top of the weight, not `None`.

#### 16.7b
The tech artist tunes post over MCP (branch `m16/16.7b-tune-post-skill`). A new default skill, `concordia-tune-post` (`crates/concordia-studio/roster/skills/`, registered in `defaults.rs`, copied into the M3 fixture): find and read the camera (`query_run`, `component_get`, `schema_get`), patch `bloom`, `exposure`, `grading`, `depth_of_field`, `motion_blur` or `lens` inside `txn_begin`/`txn_commit`, check with a screenshot, the `bloom`, `coc` and `exposure_histogram` views and `render_stats` `frame.post` (`passes`, `tonemap_ms`, `gpu_ms` against `line_ms` 0.8; perf mode for times), undo with `txn_undo`; one recipe per effect with Unreal-matching values. The tech artist's description, "You own" and "How you verify" name post-processing and the skill; its scope gains `component_get` and `txn_undo` (existing tools; no new MCP tool, ADR-0073). Lens (16.6) merged while this was open; main was merged in and the skill gained a lens recipe (its patch validated by `Lens::validate`).

Tests (red first: `target/m16-16.7b-red*.log` in the worktree; each failed by assertion: no skill, no `component_get`/`txn_undo` in scope), then green:
- `cargo nextest run -p concordia-studio --test skills -E 'test(tune_post) | test(the_default_roster_ships_the_planned_skills) | test(init_writes_the_skills)'`: `tune_post_skill_examples_are_real_params_and_valid_camera_patches` (every core call validated against the method's reflected params, every `Camera` patch merged into a default camera, deserialized and validated per effect; every effect, auto-exposure, the transaction and undo shown; the view modes, the post block names and the Unreal guidance named).
- `cargo nextest run -p concordia-studio --test roster -E 'test(tunes_post)'`: `tech_artist_tunes_post_with_its_tools_and_skill`.
- `cargo nextest run -p concordia-mcp --test integration -E 'test(tech_artist_can_tune_post_over_mcp) | test(tech_artist_gets_post_tuning_tools_under_budget)'`: the scripted session (copies the m9-photon dark room and its materials, opens it as the tech artist, reads the camera, has `bloom.intensity` 2 refused naming the field, turns bloom on and sets auto-exposure 80/95 with compensation in one transaction, captures and reads `frame.post`, undoes and finds the camera as before) and the budget.
- Snapshots updated deliberately: `sync_snapshots__agent_tech-artist`, `sync_snapshots__sync_generates_expected_claude_md_block`, and the M3/M3s gate outlines and `CLAUDE.md` blocks.

Decisions:
- **`component_get` and `txn_undo` join the tech artist's scope.** Why: the brief's read and undo steps need them, both exist (the animator already has `txn_undo`, four roles `component_get`), and a role's skill may only use tools in its scope. The role is now 47 tools, about 47.2k tokens of its 50k (`role_tool_budget`), so about 2.8k remain.
- **Post's view modes and `frame.post` are phrased to hold before and after 16.7a.** The view modes are prose (`"view_mode": "bloom"`), not runnable examples, since `CaptureScreenshotParams` in main doesn't know them yet; the skill says an engine without one refuses the name. Without `frame.post` it says to sum the `post.*` entries of `frame.passes` and `tonemap`. The scripted test checks `frame.post` (bloom on, `line_ms` 0.8; off after the undo) only when the block is there; once #387 merges the guard should become a requirement (a follow-up for the lead).
- **Values from Unreal's public docs:** bloom threshold 0 = Unreal's −1 (every pixel); Unreal Intensity `i` ≈ `i / (1 + i)` here (16.1's mapping); auto-exposure low/high percent 80/95 (Unreal's ranges 70–80 and 80–95), compensation in stops (Manual too), min = max fixes it; white balance names the scene light's temperature; aperture never changes exposure; motion blur's Amount, Max, Target FPS one to one; vignette and chromatic aberration ranges as Unreal's (its vignette default 0.4 is noted; ours stays off), and dirt shows only with bloom.
- **Core-call examples are checked against the reflected method params** (`concordia_api::methods()` + `concordia_reflect::validate_json`), since the core params types aren't public; this caught `txn_commit` needing `txn`, so the scripted test (written against `{}`) was corrected to pass the id from `txn_begin`.
- **The scripted test opens a copy of `examples/m9-photon/scenes/dark_room.scene.ron`** (our own fixture) in a Studio temp project, so it exercises a real committed scene without touching the example.

#### 16.7c
Importer mappings for post-processing (PR: `m16/16.7c-import-post`; no ADR). **Interchange 1.6** (`concordia-interchange`): `model/post.rs` adds `IxPost` (optional bloom, exposure with an `IxPhysicalCamera`, tonemap, depth of field, motion blur, grading, lens, and a `weight`; `IxPost::overlay`), `IxEnvironment.post` + `post_priority` and `IxCamera.post`; `normalize` converts the focus distance; `lower/world/post.rs` lays the scene's highest-priority environment post under every camera's own (`scene_post`, on flattened nodes, so a camera instanced from a prefab gets it too) and lowers it onto `Camera` (`apply`, clamping to the engine's ranges; EV100 through `ev100_from_camera`). **Godot** (`concordia-import-godot` `map/world/post.rs`, called from `environment.rs`): glow, tonemapping, adjustments and `camera_attributes` (Practical and Physical) → `IxEnvironment.post`; SSAO/SSIL/SSR/SDFGI re-pointed to M9. **Unreal bundle 1.3** (`tools/unreal-exporter`: `tables.POST_SETTINGS`, `editor.read_post_settings`/`read_post_volume`, `build_sample` and the stub; only overridden fields are written) and **importer** (`concordia-import-unreal` `post.rs`): the unbound volume → `IxEnvironment.post` with its priority, bounded → `NeedsAgent`, the camera's own settings and weight → `IxCamera.post`, a cine camera's lens over them. The synthetic bundle (`just unreal-bundle`) gains `PostProcessVolume_1` (unbound, priority 1) and `PostProcessVolume_2` (bounded, priority 2), and the cine camera overrides one setting (exposure bias 0). The level's volume sets only bloom (0.675, threshold −1) and histogram auto exposure, so the M5 gate's image still shows the import; the tests add every other setting to edited copies.

Tests (red first: the Godot ones failed on "the environment carries post settings" and the still-`NeedsAgent` `camera_attributes`; the Unreal ones on "the unbound volume", "the bounded volume is reported" and EV100 15 vs 7.94): `cargo nextest run -p concordia-import-godot --test godot_world -E 'test(/^post::/)'` (`world_environment_glow_maps_to_bloom`, `screen_glow_maps_approximated`, `softlight_glow_needs_an_agent`, `adjustments_map_to_grading_approximated`, `camera_attributes_practical_maps_auto_exposure_and_dof`, `camera_attributes_physical_maps_exposure_and_dof`, `ssao_ssil_ssr_sdfgi_point_to_m9`) and `cargo nextest run -p concordia-import-unreal --test unreal_import -E 'test(/^post::/)'` (`unreal_unbound_volume_maps_to_camera`, `bounded_volume_needs_an_agent`, `unreal_physical_camera_exposure_maps_ev100`); exporter pytest `test_only_overridden_post_settings_are_written`, `test_cameras_list_their_post_settings`, `test_post_process_volumes_record_their_settings_and_bounds_flags`. `world_environment_glow_maps_to_bloom` replaces M5's `NeedsAgent`-naming-M16 loop in `godot_world::environment` (renamed `world_environment_fog_and_sky_map`, which keeps its fog and sky checks): the behaviour it asserted is gone by design, and the new tests assert the stronger mapped result.

**Godot mapping** (`WorldEnvironment`; Godot's stable-docs defaults when a property is absent):

| Property | Setting | Status | Reason |
|---|---|---|---|
| `glow_enabled` off | `bloom.intensity` 0 | mapped | Godot glows nothing |
| Additive (`glow_blend_mode` 0) | bloom | Approximated | Godot adds; ours is an energy-conserving mix |
| Screen (1, the default) | bloom | Approximated | screen `a + g − a·g` is softer than an add: by design |
| Softlight, Replace, Mix (2–4) | — | NeedsAgent | they reshape the image; no bloom equivalent (16.0's answer) |
| `glow_intensity`·`glow_strength` = i | `bloom.intensity` i/(1+i) | Approximated | ADR-0340's add → mix mapping |
| `glow_hdr_threshold`, `glow_hdr_scale` | `threshold`, `knee` = scale/(2·threshold) | Approximated | Godot fades over threshold..threshold+scale; our knee spans ±knee·threshold |
| `glow_bloom` > 0 | `threshold` 0 | Approximated | everything glows |
| `glow_levels/*`, `glow_hdr_luminance_cap`, `glow_normalized` | — | in the blend-mode entry | ours weighs every level equally; no cap |
| `tonemap_mode` Linear / AgX | `tonemap` Linear / AgX | mapped | same curves |
| `tonemap_mode` ACES / Reinhard / Filmic | AcesFitted / KhronosPbrNeutral / AgX | Approximated | nearest operator |
| `tonemap_exposure` | `exposure.compensation` += log2 | mapped | a scale before the tonemapper |
| `tonemap_white` | — | Approximated | our operators' white is fixed |
| `adjustment_brightness`, `_contrast`, `_saturation` | `grading.global` gain, contrast, saturation (luminance channel) | Approximated | Godot adjusts after the tonemap; we grade before it (by design) |
| `adjustment_color_correction` `.cube` | `grading.lut` | mapped | the engine's LUT format |
| `adjustment_color_correction` image / Texture3D / gradient | — | NeedsAgent | no strip importer yet |
| `adjustment_*` while disabled | — | Dropped | Godot ignores them |
| `ssao_*`, `ssil_*`, `ssr_*`, `sdfgi_*` `_enabled` | — | Approximated | M9's Photon provides occlusion, indirect light, reflections and GI |
| their tuning keys | — | Dropped | Photon has no such tuning (M9) |
| `camera_attributes.exposure_multiplier` | compensation += log2 | mapped | a scale |
| Practical `exposure_sensitivity` | compensation += log2(ISO/100) | mapped | Godot: doubling it is a stop |
| `auto_exposure_enabled` | `exposure.mode` Auto | Approximated | one speed → `speed_up` = `speed_down`; `auto_exposure_scale` → log2(scale/0.18) stops |
| Practical `auto_exposure_min/max_sensitivity` | `max_ev100`/`min_ev100` = log2(100/ISO) | Approximated | EV100 on the unit camera (f/1, 1 s); 0 → 30 |
| Practical `dof_blur_far/near_*`, `dof_blur_amount` | DoF on, focus at the ramp edge (mid-way for both), f/2.8, `max_coc` = 0.025·amount/0.1 | Approximated | Godot's ramps vs a thin lens; no TAA step in Godot (by design) |
| Physical `exposure_aperture`, `_shutter_speed`, `exposure_sensitivity` | `exposure_ev100` = `ev100_from_camera`(N, 1/speed, ISO), Manual | mapped | Lagarde and de Rousiers |
| Physical `auto_exposure_min/max_exposure_value` | `min_ev100`/`max_ev100` | mapped | already EV100 |
| Physical `frustum_focus_distance`, aperture | DoF on, `focus_distance`, `aperture` | mapped | |
| Physical `frustum_focal_length`, `frustum_near/far` | — | Approximated | the camera keeps its `fov_y`; the focal length is derived from it |

**Unreal mapping** (bundle 1.3; only overridden `FPostProcessSettings` fields):

| Property | Setting | Status | Reason |
|---|---|---|---|
| Unbound volume (enabled) | the level cameras' post, under their own | mapped | Q3's answer; the highest `Priority` wins, others `Approximated` `post_shadowed` |
| Bounded volume | — (provenance) | NeedsAgent | waits for the backlog's "post-process volumes" |
| Disabled volume | — (provenance) | Dropped | Unreal ignores it |
| `Blend Weight` / camera `PostProcessBlendWeight` < 1 | applied in full | Approximated | blending waits for the backlog item |
| `BloomIntensity` i | `bloom.intensity` i/(1+i) | Approximated | ADR-0340; Unreal's image is log2(1+i) stops brighter, exposure left as set |
| `BloomThreshold` | `threshold` (−1 → 0) | mapped | |
| `BloomDirtMask`, `…Intensity` | `lens.dirt` texture, intensity | mapped | |
| `AutoExposureMethod` Histogram / Basic / Manual | Auto / Auto / Manual | mapped / Approximated / mapped | Basic is metered with the histogram |
| `AutoExposureBias` | `compensation` | mapped | |
| `Min/MaxBrightness` | `min_ev100`/`max_ev100` | Info | read as EV100 (extended luminance range, UE5's default) |
| speeds, low/high percent | same | mapped | 16.2 matched Unreal |
| Manual + Apply Physical Camera Exposure (default on) | `exposure_ev100` = `ev100_from_camera`(fstop, 1/shutter, ISO) | mapped | defaults f/4, 60, ISO 100 |
| Manual without it | `exposure_ev100` −log2 1.2 | mapped | an exposure scale of 1 |
| `DepthOfFieldFocalDistance` (> 0), `Fstop`, `SensorWidth` | DoF on, `focus_distance`, `aperture`, `sensor.width` | mapped | 16.4 built Unreal's thin lens |
| Cine camera `CurrentAperture`, manual focus, filmback | over the camera's post | mapped | the cine camera writes its lens into its settings |
| `MotionBlurAmount`, `Max` (percent), `TargetFPS` | `amount`, `max`/100, `target_fps` (0 → none) | mapped | 16.5 |
| `WhiteTemp`, `WhiteTint` | white balance | mapped | Color Temperature type mirrored about 6500 K in mireds |
| `Color{Saturation,Contrast,Gamma,Gain,Offset}{,Shadows,Midtones,Highlights}`, `ShadowsMax`, `HighlightsMin` | the four correction sets and bounds | mapped | 16.3b matched Unreal |
| `ColorGradingLUT` | — | NeedsAgent | a 256×16 strip; no strip importer yet |
| `ColorGradingIntensity` | `lut_intensity` | mapped | |
| `VignetteIntensity`, `SceneFringeIntensity`, `ChromaticAberrationStartOffset`, `FilmGrainIntensity`, `FilmGrainTexelSize` | lens | mapped | 16.6 (texel size rounded to whole pixels) |
| `FilmGrainIntensity{Shadows,Midtones,Highlights}` | `grain.response` = 1 − highlights / max(shadows, midtones) | Approximated | one luminance response |
| anything else overridden | — | Dropped | no engine equivalent |

**Decisions:**
- **Post settings travel through interchange, not straight onto engine types.** `IxPost` is format-neutral with every field optional (Unreal's override flags, Godot's partial resources) and a camera's own settings overlay the world's; lowering owns clamping and `ev100_from_camera`, so both importers share one conversion. Why: the importers don't depend on `concordia-render-types`, and the merge rule is the same for both.
- **The world's post goes on every camera of its scene at lowering** (flattened nodes, so instanced cameras too); a scene without a camera gets `NeedsAgent` `post_without_camera`. Why: settings live on `Camera` (Q3), and Godot's `WorldEnvironment` and Unreal's unbound volume are scene-wide.
- **Highest priority wins; weights apply in full** (`Approximated`). Why: Q3 keeps blending for the backlog's post-process volumes.
- **A Godot environment writes its look explicitly:** glow off → bloom intensity 0, tonemap Linear when unset (Godot's default), and with camera attributes the exposure mode (Manual unless auto). Why: after 16.8's flip the engine defaults differ from Godot's, and an import must keep its source's look.
- **Glow intensity is `intensity`·`strength`** as one added amount i → i/(1+i), knee scale/(2·threshold). Why: ADR-0340's mapping; strength scales Godot's glow as intensity does.
- **Practical sensitivities as EV100 of the unit camera (f/1, 1 s), log2(100/ISO); `auto_exposure_scale` as log2(scale/0.18) stops.** Why: Practical has no aperture or shutter; our meter centres on middle grey (16.2's Godot note).
- **Practical DoF: focus at the ramp edge, f/2.8, `max_coc` scaled from Godot's 0.1 = our 0.025.** Why: a ramp has no lens; this keeps the in-focus distance and the strength ratio.
- **Unreal manual exposure without the physical camera is EV100 −log2 1.2** (a scale of 1) and Apply Physical Camera Exposure defaults on. Why: Epic's docs; the camera's own fstop is the exposure's.
- **A cine camera's lens wins over its post settings** but doesn't switch DoF on by itself. Why: Unreal's cine camera writes its lens into its settings; the bundle has no focus method.
- **No strip-LUT importer:** an image LUT (Godot strip/Texture3D/gradient, Unreal's 256×16 strip) is `NeedsAgent`; a `.cube` maps. Why: 16.3a left the strip importer to this step, but converting images needs a new asset importer kind with settings (which file is a LUT) — larger than a mapping step; recorded for the lead (backlog or M7).
- **The synthetic bundle grows deliberately and modestly** (bundle 1.3): two volumes and the camera's setting (a first version with grain, DoF, white balance and vignette washed out the M5 courtyard golden, so those moved into the tests' edited copies), written by `make_bundle.py` from `sample.py` like the rest, so the exporter's tables, `build_sample` and the importer can't drift. The real-editor run of the new export joins the pre-release list's `just export-fixtures unreal` item.
- **Imported looks change the M5 goldens on purpose:** the Godot sample's environment has glow on, so its camera now blooms (`m5_godot_playable` goldens), and the Unreal courtyard gets its volume's bloom and auto exposure (`m5_unreal_import` golden); the M5 import report snapshots change with the new entries. The lead reviewed and re-blessed them. **The fog check measures fog alone:** the volume's threshold-0 bloom spreads the lit courtyard into the black sky (clear fraction 0.0000, so the known gap looked passed though no fog reached the sky), so `m5_unreal_import_sky_is_covered_by_fog` turns the imported camera's bloom off and its exposure to Manual at its own EV100 before capturing; the gap is still judged at its recorded value (0.1003).
- **Godot differences recorded by design:** Screen vs add glow; adjustments after the tonemap; one auto-exposure speed; distance-ramp DoF without TAA; no motion blur, vignette, aberration, grain or dirt in Godot's `Environment` (nothing to map).
- **Mutant follow-up:** 42 of the 65 mutants were killed on the first run. The other 23 were mapping branches nothing pinned, so each one now has a killing test; there are no equivalence arguments. Godot mutants (`--test godot_world -E 'test(/^post::/)'`):
  - `default_environment_writes_its_look_explicitly`: glow off gives bloom 0; tonemap defaults to Linear.
  - `glow_defaults_and_read_properties_are_not_reported_unread`: the default threshold is 1.0, and the mapping's reads are merged so read properties aren't reported as unread.
  - `practical_exposure_sums_multiplier_sensitivity_and_auto_scale`: the ISO and auto-scale directions.
  - `practical_near_and_far_blur_focus_between_them`: focus sits midway between the near and far ramps.
  - `physical_sensitivity_is_the_camera_not_compensation`: physical ISO goes into the camera, not compensation.
  - `physical_zero_shutter_sets_no_camera`: a shutter of 0 sets no physical camera.
  - `physical_auto_exposure_range_maps_min_and_max`: the auto exposure min and max.
  Unreal mutants (`--test unreal_import -E 'test(/^post::/)'`):
  - `volume_blend_weight_defaults_to_one_and_a_lower_one_is_reported`
  - `manual_exposure_without_the_physical_camera_is_a_unit_scale`
  - `manual_exposure_uses_the_physical_camera_by_default`
  - `volume_settings_map_focus_grain_and_white_temperature`: a focal distance of 0 turns DoF off; the grain response; the white-temperature mirror.
  - `cine_lens_focus_wins_and_nonpositive_lens_values_are_ignored`
  Interchange mutants, in a new binary (`-p concordia-interchange --test post`; the mutants' `args` were updated to match):
  - `highest_priority_environment_wins_and_others_are_shadowed`
  - `equal_priorities_keep_the_first_environment`
  - `weight_is_reported_where_it_comes_from`
  - `physical_camera_lowers_through_ev100_from_camera`: EV100 gives the same value with shutter and ISO swapped (100·N²/(t·S)), so the argument order is pinned by which field a shutter of 0 is refused under.
  - `depth_of_field_enable_is_lowered_both_ways`

#### 16.8
The gate: reference scenes pinned post-off, `Camera`'s defaults flipped to bloom and auto-exposure (PR #392, `m16/16.8-gate`; ADR-0345 Accepted). Revised after the lead's review: the calibration moved from compensation into the meter, dark-by-intent test scenes are pinned, Sparx exposes by hand, and Godot imports keep Manual.

**Built:**
- **Defaults** (`concordia-render-types`):
  - `Bloom::default().intensity` is `bloom::DEFAULT_INTENSITY` (0.1).
  - `ExposureMode::default()` is `Auto(AutoExposure::default())`, with a hand-written `Default`.
  - `AutoExposure::calibration_ev` is new: the meter's calibration in stops (Unreal's old Exposure Calibration Constant). It defaults to `exposure::DEFAULT_CALIBRATION_EV` (+1.5), is validated (finite, within ±15) and reflected. The auto target is `(metered − calibration_ev)` clamped to min..max; it acts only in Auto.
  - `Exposure::compensation` still defaults to 0, so Manual is untouched: `exposure: (mode: Manual)` renders exactly as before the flip.
  - Every other effect stays off.
- **The pin:**
  - `Camera::post_off` (bloom intensity 0 with the other bloom settings kept; Manual with compensation 0).
  - `Camera::reference()` (the default, pinned).
  - `concordia_scene::format_with` (canonical formatting with an edit applied to every scene or prefab entity).
  - `concordia fmt --pin-post-off [--check]`, which is idempotent and, with `--check`, reports scenes not yet pinned.
  - `concordia_tests::post_pin` (`pin_cameras` over the Engine API and `post_off` for spawn JSON). `reference::Session::open_masked` pins every camera it opens, so the path-traced references compare pinned whichever scene they render.
- **Importers:**
  - Interchange 1.7 adds `IxExposure.calibration_ev`.
  - Godot environments always write exposure `Manual` (Godot has no auto-exposure unless `camera_attributes` enables it) and always write the compensation, even 0.
  - Godot auto-exposure writes `calibration_ev: 0`, because `auto_exposure_scale` is its whole target.
  - Unreal 5 has no calibration constant, so Unreal imports keep the default.
- **`concordia new`:** the main scene gains a "Camera" entity with `Camera::default()` when modules are on. `cli_assert`'s new-project assertions now count that one named entity: they expected an empty scene, and the camera is there by design.
- **Capture frame numbers:** a capture now reports the frame number `render.stats` records it under. A priming frame used to make the two disagree by one, so perf runs never found their readback time. Test: `a_priming_capture_reports_the_frame_render_stats_records`.
- **The Sparx golden loop** checks every scene before failing, so one run writes every changed image.
- **`just gate-tests M16`:** an `m16)` extra arm selects:
  - the effects' CPU-reference, off, energy and stability tests;
  - `post_defaults`;
  - 16.7c's `post::` importer tests;
  - `new_project_*`;
  - `tech_artist_can_tune_post_over_mcp`;
  - M9's quality, fallbacks and fog-hall gates.

**Tests (red first, `target/m16-16.8-red.log`: 9 failures on the defaults, the unknown `--pin-post-off` flag, the template without a camera, the showcase defaults and "the defaults would change the atrium"; then green):**
- The gate, `tests/gates/m16_post.rs`:
  - `m16_pinned_scenes_hold_post_off`;
  - `m16_showcase_scenes_take_the_defaults`;
  - `m16_sparx_scenes_bloom_and_expose_by_hand`;
  - `m16_a_pinned_scene_renders_bit_for_bit_as_before_the_flip`, which renders the atrium pinned and with the literal pre-flip bloom and exposure, bit for bit, and differently with the defaults.
- `concordia-render-types`:
  - `--test post_defaults` (8), including `manual_without_compensation_renders_as_before_the_flip` and `the_defaults_are_the_measured_values`;
  - `--test exposure` `calibration_brightens_the_auto_target`.
- `concordia-import-godot` `post::`:
  - `default_environment_writes_its_look_explicitly`, which now also checks Manual and compensation 0;
  - `attributes_without_auto_exposure_import_as_manual`;
  - `godot_auto_exposure_writes_no_meter_calibration`.
- `concordia-import-unreal` `post::unreal_unbound_volume_maps_to_camera` checks the default calibration.
- `concordia-cli`: `new_project_renders_with_bloom_and_auto_exposure` (`render.stats` `frame.post`: bloom on, mode `auto`, an adapted EV100), `fmt_pin_post_off_pins_every_camera_and_is_idempotent` and `fmt_pin_post_off_check_reports_unpinned_cameras`.
- `concordia-render --test capture`: `a_priming_capture_reports_the_frame_render_stats_records`.
- `tech_artist_can_tune_post_over_mcp` now requires the `frame.post` block, draws when a GPU is required, and captures the real views (`bloom`, `coc`, `exposure_histogram`).
- **Changed on purpose, because the behaviour they asserted is gone by design:**
  - `bloom_is_off_by_default_and_bypassed_while_off` became `bloom_is_on_by_default_and_bypassed_while_off`.
  - `cameras_without_exposure_load_as_manual` became `cameras_without_exposure_load_as_auto`.
  - `physical_sensitivity_is_the_camera_not_compensation` expects compensation `Some(0.0)`, since compensation is always written now.
  - 16.2's render `auto_exposure` tests meter with `calibration_ev` 0, because they check the meter against analytic EVs.
  - The M5 report and provenance snapshots name interchange 1.7.
  - The M1 state hash snapshot predates M16 16.1 and hashes `Camera`, whose new fields changed it. It now holds the pinned stack's hash. The pinned stack's `gates/m1_physics_stack` image golden passes unchanged.

**Pinned or showcase.** A scene or test that compares radiometry, or that shows a feature on a black background, is pinned; a scene that shows the engine's look is showcase.
- **Pinned scene files** (`concordia fmt --pin-post-off`, guarded by `m16_post::PINNED`):
  - `m1-physics-stack/stack`: the M1 scene golden and world state hash.
  - `m4-lighting/*` (all 8): M4's path-traced references and lighting, shadow and GI gates. `m4_gi/{cornell_spell,iso_arena}` are judged at exactly their recorded Vulkan gaps (0.0187/0.1761 and 0.0210/0.2588), so they are unchanged.
  - `m4-canyon/canyon`: the canyon TAAU goldens and culling scenes.
  - `m8-quarry/quarry`: M8's destruction gates. `quarry_aftermath` is judged at its recorded gap.
  - `m9-photon/atrium`, `door` and `gallery`: M9's quality, fallback and dynamics gates, plus the atrium perf scenes.
  - `m10-shadows/*` (all 4): M10's quality, SMRT and temporal-trail bars, and the M10 views.
  - `m12-rig/*` (all 5): M12's rig goldens.
- **Pinned in code:**
  - every `concordia-render` test camera (`Camera::reference()`, about 45 files), and the photon unit fixtures (`Boxes::reference_camera`, the capture fixture);
  - `capture.rs`'s JSON cameras;
  - `view_modes`: the goldens show debug views, and the histogram view's meter is uncalibrated as when it was blessed;
  - the path-traced reference harness (`post_pin::pin_cameras`), which keeps `m4_showcase/lamplight_{town,street}` unchanged;
  - the cloth golden;
  - M8's `spawn_camera`, which is shared by the destruction aftermath and the caped-mannequin garment golden;
  - the M11 comet-ribbon extent test (it measures against a bare frame);
  - `concordia-app`'s image-comparing fixtures: the `anim`, `nav` and `vfx_frames` cameras, and a reference camera in `anim`'s pose-source stage and in `rig_overlay`'s scene (the M12 rig control and debug goldens were white fields under auto-exposure).
- **Showcase, full defaults** (`m16_post::SHOWCASE`): the m9-photon `dark_room` and `fog_hall`.
- **Showcase, auto-exposure with an authored floor** (`m16_post::NIGHT`): Lamplight (`town`, `harbour_watch` and `tools/build_town.py`; the M2 title and mid-night goldens) keeps the default bloom and `Exposure::Auto`, with `min_ev100` set to the camera's manual `exposure_ev100` (0) and the rest default. The eye can darken for bright lamps but never lifts the night above its authored exposure. This is the pattern for dark-by-intent games: author the floor per scene, as an Unreal artist sets Min EV100.
- **Showcase, bloom with authored Manual exposure** (`m16_post::SPARX`): all seven M11 Sparx scenes write `exposure: (mode: Manual, compensation: 0.0)` at their own EV, as an Unreal artist sets Min = Max for a scene lit in the dark.
- **M5 imports:**
  - The Godot sample now imports Manual and matches main's `m5_godot_playable` goldens again.
  - The Unreal courtyard maps auto-exposure and bloom faithfully, which is by design: Unreal turns auto-exposure on. It now also takes the default meter calibration, so its golden changes.

**Measurements (ADR-0345):**
- **Bloom on the dark room** (Manual, 480×270): intensity 0.1 brightens the mean by +0.04 stops at FLIP mean 0.051. At 0.2 the room hazes (FLIP 0.080), and Unreal's 0.675 (0.40 here) gives FLIP 0.124.
- **Meter calibration:** with none, auto-exposure renders the dark room −0.85 stops and the atrium −1.59 stops from their tuned manual EV. Their errors are equal and opposite at +1.58, so +1.5 was chosen: dark room +0.30, atrium −0.41, fog hall +0.08. Unreal documents compensation's 0 as "no adjustment", and compensation keeps that default.
- **The Unreal courtyard:** its camera names every post field: histogram auto-exposure with EV100 −2 to 14 and percents 75 and 92, compensation 0 from the cine camera's override, and bloom 0.40 at threshold 0 (Unreal's 0.675 additive). That is +0.73 stops over its Manual EV 15 with a glow over the whole frame. The lead accepted this as faithful.

**Decisions:**
1. *Defaults at the type level.* A partial `bloom: (threshold: 1.0)` keeps bloom on, and a partial `exposure: (compensation: 1.0)` keeps auto-exposure on, as Unreal's overrides do.
2. *The calibration lives in the meter (`calibration_ev`), not in compensation.* Compensation applies in Manual too (16.2), so a default there would have moved every hand-exposed camera. The restore recipe is plain `bloom: (intensity: 0.0)`, `exposure: (mode: Manual)`.
3. *Free views copy the scene camera's post settings, or `Camera::default()` without one.* Camera-less radiometric fixtures spawn a reference camera rather than special-casing the editor camera.
4. *The capture frame label fix.* It belongs here because priming is the default now; the off-by-one made `m10_perf` and `m11_sparx_perf` time out on readback.
5. *Interchange 1.7, not 1.6.* The versioning policy makes every additive field a new minor.

**Goldens:** the showcase goldens were re-blessed from Vulkan by the lead (Metal on the pre-release list):
- `gates/m2_lamplight_title` and `gates/m2_lamplight_mid_night`;
- `m11_sparx/{campfire,spark_fountain,shard_burst,million_motes,brazier_hall,glass_and_fog}` (`comet_trail` is unchanged);
- `m5_unreal_import/courtyard`.

**Mutant follow-up:** 37 of 51 hand-written mutants were killed in the first sweep. All 14 survivors now have killing tests (none is argued equivalent):
- `concordia-render-types`:
  - `calibration_bounds_are_inclusive_and_non_finite_is_refused` (`--test exposure`) kills the exclusive ±15 limit and the dropped finite check (NaN and ±∞ must be `NotFinite`, not a range error).
  - `post_off_drops_a_tuned_compensation`, `reference_is_the_default_camera_pinned` and `compensation_brightens_the_camera_exposure` (`--test post_defaults`) kill the three camera mutants.
- `concordia-cli`: `fmt_pin_post_off_pins_a_prefabs_camera` (`--test cli_fmt`) and `new_project_camera_looks_at_the_scene` (`--test cli_new`).
- `concordia-import-godot`: `post::nonpositive_tonemap_exposure_imports_as_no_compensation`.
- `concordia-interchange` (`--test post`): `calibration_lowers_within_fifteen_stops_and_clamps_past_them` and `exposure_overlay_merges_calibration`.
- `concordia-tests` (`--lib`), which no `m16_` gate test covered: `post_pin::tests::pin_cameras_sets_each_camera_post_off`, `post_pin::tests::post_off_pins_a_spawned_camera` and `reference::tests::a_reference_session_opens_its_scene_pinned_post_off`.

**Known gaps:**
- A Godot scene with no `WorldEnvironment` still takes the engine's auto default: the camera mapper can't see the scene's environment, and a camera-level Manual would override an environment's auto-exposure.
- The editor e2e fixture `editor/ui/tests/fixtures/scenes/stack.scene.ron` is not pinned (it has no radiometric test).
- Discovery skipped tests named `*_perf*` and `*_live*`.

#### Close-out (lead, 2026-12-05)
- **Mutation testing:** every step's mutants ran before its merge, from its worktree; 562 of 569 killed (16.1 54, 16.2 67, 16.3a 30, 16.3b 63, 16.4 44, 16.5 63, 16.6 51, 16.7a 52, 16.7b 22, 16.7c 65, 16.8 51) and 7 argued equivalent in the steps' Mutant follow-ups (16.2 1, 16.4 2, 16.5 3, 16.6 1). The runner's worktrees lack the git-ignored example builds, so a mutant whose tests read the Lamplight project reports "fails unmutated" there (16.8's `tests/reference-open-skips-pin`, killed by hand); copying those builds into its worktrees is a small fix to `tools/mutants/run.py`.
- **Performance (reported, not asserted; RTX 3090, Vulkan, release):** 1920 × 1080, Msaa off, the median of 60 frames after 30 warm-up, validation off, on an otherwise idle machine (a scratch run of `common::median_pass_times` over a black room with six emissive cubes):

  | Stack | `post.*` | tonemap | Total |
  | --- | --- | --- | --- |
  | all off (`Camera::reference()`) | 0 | 0.024 | 0.024 ms |
  | **the new defaults** | 0.401 (bloom 0.372, exposure histogram 0.030) | 0.251 | **0.653 ms**, under the 0.8 ms line |
  | every effect on (adds DoF, motion blur, grading, vignette, grain, CA) | 0.830 (DoF 0.323, its gather 0.231; motion blur 0.098) | 0.298 | **1.127 ms**, over: an M7 7.0l gap |

  The tonemap's rise from 0.024 to 0.25 ms is the bloom composite moving into it. The M3 Pro run is on the pre-release list.
- **`just check full`** (once, without sccache: `RUSTC_WRAPPER=`): 2026-12-05, on the 16.8 head 5245280c (main less 16.8's mutant follow-up tests), 43 min of tests: build, deny, doc, fixtures, lint, the editor UI (148 of 148) and Tauri ok; **5,007 of 5,039** workspace tests. The 32 misses are all glTF and animation tests reading `target/gltf-sample-assets`, which a fresh worktree lacks (`just gltf-assets`); all 48 tests of those binaries pass with the assets present, so no M16 regression. The editor's Playwright e2e passed 3 of 30: the 27 misses are the known cold Vulkan shader compile against the client's 10 s timeout (M13's close-out, M7 7.0j).
- **`just gate-tests M16`** on main 0b26550f, Linux/Vulkan strict: **289 of 289**.
- **Lesson: the M1 state hash went stale on main during M16.** `m1_gate_state_hash_cross_platform` hashes the scene's `Camera`, so the first step that added camera fields changed it; PR CI runs no nextest and the end-of-wave suites didn't include the M1 gate, so main failed it until 16.8 updated the snapshot (verified on a clean main: it produced 16.8's value). Future milestones' end-of-wave suites should include the `m1_` gates.
- **Vulkan synchronization validation is off** in the strict profile; 16.2's histogram clear barrier was argued correct by reading, not by the validator. Recorded for M7 7.0l.

## References (clean room)
- Jorge Jimenez, *Next Generation Post Processing in Call of Duty: Advanced Warfare* (SIGGRAPH 2014): bloom's downsample and upsample filters and the Karis average.
- Michael Potmesil and Indranil Chakravarty, *A Lens and Aperture Camera Model for Synthetic Image Generation* (SIGGRAPH 1981): the thin-lens circle of confusion (16.4); Jimenez 2014 (above) also for depth of field's scatter-as-gather, near/far fields and tile dilation.
- Sébastien Lagarde and Charles de Rousiers, *Moving Frostbite to Physically Based Rendering* (SIGGRAPH 2014): physical camera exposure (already used for EV100), and `ev100_from_camera` (EV100 from aperture, shutter and ISO).
- Brian Karis, *High-Quality Temporal Supersampling* (SIGGRAPH 2014): luminance weighting against fireflies.
- Morgan McGuire et al., *A Reconstruction Filter for Plausible Motion Blur* (I3D 2012).
- Epic's public Unreal documentation, for which settings users expect and how they behave: the pages on Bloom, Auto Exposure, Color Grading and the Filmic Tonemapper, Cinematic Depth of Field, and Post Process Effects. No Unreal source is read (`docs/clean-room.md`).
- Godot's public class reference: `Environment` and `CameraAttributes` (with `CameraAttributesPractical` and `CameraAttributesPhysical`), for the importer's mappings.
