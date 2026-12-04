# M16: Post-processing
Status: Planned (ADR-0018) · Depends on: M4 (the temporal resolve, `FrameExposure` and pre-exposure, the tonemap pass, per-pass timing, goldens), M9 (emission in nits, Photon, the translucent pass, the flicker metric), M11 (Sparx particles, drawn in the translucent pass) · Detail level: **Phase 16.1 (bloom) ready to execute; the other phases are an outline, refined as each starts** · Estimated effort: ~7 weeks (range 5–10), author plus agents

> Added on 2026-12-01 by the author's decision: Concordia had no bloom and almost no post-processing, and an Unreal-class image needs the whole post stack. Bloom comes first, and it is physically based: energy-conserving, with no threshold by default, plus an optional soft threshold for an artist's look and for Godot glow parity at the port.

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

M16 builds the post stack in the order a camera sees it (ADR-0018):

> pre-exposed HDR (forward, translucency and particles, the temporal resolve) → **bloom**, depth of field, motion blur → tonemap → colour grading → lens effects → UI and overlays

**Auto-exposure** changes the exposure that pre-exposure uses, not the image after the fact.

## Scope / Non-goals
**In scope:**
- **Bloom:** energy-conserving, with an optional soft threshold.
- **Auto-exposure:** a luminance histogram, eye adaptation, metering modes and exposure compensation, keeping pre-exposure.
- **Colour grading:** white balance, lift, gamma and gain, saturation and contrast, and 3D LUTs as derived data.
- **Depth of field:** circle of confusion from a physical camera, and a gather-based bokeh.
- **Motion blur:** from the existing motion vectors.
- **Lens effects:** vignette, chromatic aberration, film grain, and lens dirt on the bloom.
- **Agent tooling:** settings an agent can set and read, view modes, `render.stats` per pass, a skill and the tech artist's scope.
- **The default flips** at the gate.

**Not in scope:**
- **Post-process volumes** with blending between them. Settings live on the camera, as exposure and tonemapping do, until a scene needs per-region looks; see open question 3.
- **Lens flares with ghosts and halos, and screen-space god rays.** M9's froxel fog already gives volumetric shafts.
- **Film-emulation and stylised (non-photoreal) effects.**
- **A node-graph post editor,** for the same reason M11 dropped Niagara's editor: agents edit text.

## Dependencies (what must already exist, from which milestone)
- **M4:** the temporal resolve and its history, `FrameExposure` and pre-exposure, the tonemap pass and its CPU references, motion vectors, per-pass GPU timing (`render.stats`), FLIP goldens with `tolerances.ron`, and the perf harness.
- **M9:** emission in nits on every surface, the translucent pass (composited before the resolve, with its reactive mask), `concordia_testkit::flicker::temporal_flicker` (9.7c), the gate scenes in `examples/m9-photon` (the dark room's emissive panels suit a bloom golden), and the view-mode mechanism.
- **M11:** Sparx particles, drawn in the translucent pass, so they bloom.
- **M7 7.0b:** perf measurement (CPU, GPU and wall clock, with runs' spread), for the budgets.

## Crates, modules & directories (created / touched)
- **`concordia-render-types`:** `bloom` (the CPU reference beside `tonemap`), and later CPU references for exposure metering and grading curves.
- **`concordia-render`:**
  - `src/bloom.rs` and `shaders/bloom.slang` (16.1);
  - later `src/post/` modules for exposure, grading, depth of field, motion blur and lens effects, each with its Slang shader;
  - the tonemap pass gains each composite's inputs.
- **`concordia-render-types::components::Camera`:** the settings, reflected.
- **`concordia-studio` roster:** a `concordia-tune-post` skill and the tech artist's scope (16.7).
- **Tests:** in-crate tests, plus `tests/gates/m16_*.rs` for the gate.

## Phases
### Phase 16.0: Refinement against the code
Refine 16.2–16.8 against the code as it then stands. 16.1 is refined below and may start first. Questions to settle:
- auto-exposure's interaction with M9's pre-exposure: the order of metering, adaptation and the next frame's exposure;
- whether grading runs before the tonemap (in scene-referred space) or after it (on display values);
- where depth of field and motion blur sit relative to the temporal resolve.

### Phase 16.1: Bloom (ready to execute)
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

### Phase 16.2: Auto-exposure (outline)
- **Metering:** a GPU luminance histogram of the pre-exposed image with average, centre-weighted and spot modes, and percentile clipping so a few bright pixels don't drive exposure.
- **Adaptation:** separate speeds up and down; exposure compensation in EV; minimum and maximum EV limits.
- **Pre-exposure:** the adapted exposure becomes the next frame's pre-exposure (`FrameExposure`), so TAA history and Photon's caches rescale as they do today.
- **Camera settings:** `exposure: Manual(EV100) | Auto { .. }`, with Manual the default until the gate.
- **Tests:** a step from a dark room into sunlight converges within a stated number of frames with no overshoot; manual exposure is bit for bit unchanged; Photon and TAA stay stable through an exposure change (the flicker metric).

### Phase 16.3: Colour grading (outline)
- White balance (temperature and tint), lift, gamma and gain, saturation, contrast, and per-channel curves.
- 3D LUTs (`.cube` import) as derived data in the DDC, sampled in the tonemap pass after tonemapping; the identity LUT is bit for bit transparent.
- **Tests:** CPU references for each operator; the identity grade unchanged; a known LUT reproduces its reference image.

### Phase 16.4: Depth of field (outline)
- A physical camera (focal length, aperture, focus distance) on `Camera`, giving a circle of confusion per pixel from depth.
- Gather-based bokeh at reduced resolution for the near and far fields, composited by coverage; the temporal resolve then smooths it.
- **Tests:** an in-focus plane stays sharp; blur grows with the analytic circle of confusion; no halos at depth edges (golden).

### Phase 16.5: Motion blur (outline)
- Per-pixel blur along the existing motion vectors, with tile max-velocity dilation and a shutter angle; the camera's and objects' motion both count.
- **Tests:** a still frame is unchanged; blur length matches velocity × shutter; no blur leaks across a static foreground edge.

### Phase 16.6: Lens effects (outline)
- Vignette, chromatic aberration, film grain (deterministic noise from the frame index, so goldens hold), and a lens-dirt texture weighted by the bloom.
- **Tests:** each off is bit for bit unchanged; each on matches its CPU reference within tolerance.

### Phase 16.7: Tooling and Studio (outline)
- **View modes:** bloom only, the luminance histogram and metering, the circle of confusion, and velocity.
- **`render.stats`:** each post pass's GPU time and settings.
- **The tech artist:** given the post settings in its scope (the tool-budget rule, ADR-0073), and a `concordia-tune-post` skill.
- **M5 mapping:** a note in M5's plan mapping Godot's `WorldEnvironment` glow, auto-exposure and adjustments onto these settings. *(M5 refinement, 2026-12-03, D6: until M16 lands, M5's importer reports them as `NeedsAgent` naming M16; 16.7 adds the mapping to `concordia-import-godot`.)*
- **Tests:** `view_modes_render_goldens` for the new modes; `tech_artist_can_tune_post_over_mcp` (scripted); the skill tests.

### Phase 16.8: Gate
Run `just gate M16`, then flip the defaults: bloom on, auto-exposure on with sensible limits. The goldens are re-blessed once, with the author's review.

## Milestone gate
`just gate M16` on its own scenes and on the m9-photon gate scenes:
1. **Each effect matches its CPU reference** within tolerance on Vulkan (both tracing paths, where GI is involved); Metal re-blessing goes on the pre-release list.
2. **Every effect turned off is bit for bit today's image.**
3. **Energy:** bloom conserves total luminance; grading's identity is transparent.
4. **Stability:** bloom, auto-exposure and motion blur stay under the flicker bound while the camera strafes.
5. **Auto-exposure:** a dark-to-bright step converges within the stated frames, without overshoot.
6. **Defaults:** a new project renders with bloom and auto-exposure on.
7. **Performance (reported, not asserted):** the post stack against the 0.8 ms `post` line plus each new pass's budget, on the RTX 3090 and the M3 Pro. Misses become M7 known gaps.

An optional live gate has the Studio tech artist tune bloom and exposure on the dark room over MCP to meet a stated look target.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Bloom at low resolution shimmers under TAA jitter | Karis average on the first level; the flicker metric is a test |
| Auto-exposure fights pre-exposure (history and Photon caches pumping) | Exposure changes only between frames, through `FrameExposure`; 16.2 tests stability through a step |
| Post passes add up past the 0.8 ms `post` line | Measured per pass from 16.1 on; the half- and quarter-resolution chains are tunable; misses go to M7 |
| Golden churn when defaults flip | Every effect ships off until the gate, which re-blesses once with the author |
| Grading before vs after tonemapping changes every look | Settled in 16.0; the grade's position is recorded in ADR-0018's consequences |

## Open questions
1. **Grading space:** grade in scene-referred HDR (before the tonemap, ACES-style) or on display values (after it)? 16.0 recommends.
2. **Physical camera:** should depth of field's physical camera also derive the exposure (aperture, shutter, ISO), or stay separate from EV100?
3. **Post-process volumes:** are per-region looks (a cave darker than the valley) needed before the port? If so, which settings blend?
4. **Godot parity:** do the reference port's environments use glow's additive or screen blend modes? M5's mapping decides whether the soft threshold is enough.

## ADRs to write
- **ADR-0018:** the post-processing milestone: the stack's order, settings on the camera, defaults off until the gate (written with this plan).
- **ADR-0340:** bloom's method and its composite (16.1).
- Further ADRs from the M16 block (0340–0359): auto-exposure and pre-exposure (16.2), the grading space (16.3).

## Effort estimate
| Phase | Weeks |
|---|---|
| 16.0 Refinement | 0.5 |
| 16.1 Bloom | 0.5–1 |
| 16.2 Auto-exposure | 1–1.5 |
| 16.3 Colour grading | 1 |
| 16.4 Depth of field | 1.5–2 |
| 16.5 Motion blur | 1 |
| 16.6 Lens effects | 0.5 |
| 16.7 Tooling and Studio | 0.5–1 |
| 16.8 Gate | 0.5 |

## References (clean room)
- Jorge Jimenez, *Next Generation Post Processing in Call of Duty: Advanced Warfare* (SIGGRAPH 2014): bloom's downsample and upsample filters and the Karis average.
- Sébastien Lagarde and Charles de Rousiers, *Moving Frostbite to Physically Based Rendering* (SIGGRAPH 2014): physical camera exposure (already used for EV100).
- Brian Karis, *High-Quality Temporal Supersampling* (SIGGRAPH 2014): luminance weighting against fireflies.
- Morgan McGuire et al., *A Reconstruction Filter for Plausible Motion Blur* (I3D 2012).
- Epic's public Unreal documentation, for which settings users expect (bloom, auto-exposure, grading, depth of field). No Unreal source is read (`docs/clean-room.md`).
