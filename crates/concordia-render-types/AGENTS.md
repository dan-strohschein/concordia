# concordia-render-types: agent guide

## Purpose
The render vocabulary shared by the GPU renderer (`concordia-render`) and the reference path tracer (`concordia-pathtrace`, M4 4.1b): the reflected render components, their camera math, photometric units and the CPU tone-mapping, bloom and grading references. Both renderers read the same definitions, so a reference image and a rendered one describe the same scene (ADR-0101).

## Public entry points
- Components: `Camera` (`exposure()`; `bloom: Bloom`, M16 16.1; `grading: Grading`, 16.3b; `motion_blur: MotionBlur`, 16.5), `Projection` (`matrix(aspect)` → `ProjectionError`), `Msaa`, `Tonemap`, `DirectionalLight` (with `CascadeSettings`, `PcfKernel`; `CascadeSettings::validate`), `PointLight`, `SpotLight`, `Environment`, `Fog` (M9 9.8a2: `validate`, `extinction_at`, closed-form `optical_depth` and its inverse `distance_for_depth`, `transmittance`, the Henyey–Greenstein `phase`; `fog_medium.slang` in `concordia-shaders` is its shader twin).
- `view_matrix(world)`, `pick_camera(cameras, requested)` (highest priority, ties to the lowest id), `candela(lumens)`, `lumens(candela)` (M5 5.1, for imports), `distance_window(d², range)` (the falloff windowed to zero at `range`), `SpotCone` (`attenuation`), `equirect::{dir_to_uv, uv_to_dir}`.
- `tonemap::{apply, srgb_encode, srgb_decode}`: the CPU references `tonemap.slang` must match.
- `exposure` (M16 16.2, ADR-0341): `Exposure { mode: ExposureMode::{Manual, Auto(AutoExposure)}, compensation }` on `Camera` (`validate`, errors name the field; `Camera::exposure()` subtracts the compensation), `Metering::{Average, CenterWeighted, Spot}`, the metering reference `exposure.slang` must match (`Histogram::from_pixels`, `luminance_bin`, `bin_center_log2`, `metering_weight`, `Histogram::metered_ev100`), adaptation (`AutoExposure::{start_ev100, target_ev100, adapt}`) and `ev100_from_camera(aperture, shutter_s, iso)` for importers.
- `bloom` (M16 16.1, ADR-0340): `Bloom { intensity, threshold, knee, radius }` (`validate` → `BloomError` naming the field, `is_on`), `HdrImage`, and the CPU reference `bloom.slang` and the tonemap pass's bloom composite must match: `level_sizes`, `prefilter`, `chain` (the upsampled sum of every level), `composite`.
- `dof` (M16 16.4, ADR-0343): `DepthOfField { enabled, aperture, focus_distance, sensor: Sensor, max_coc }` (on `Camera`, off by default; `validate` → `DofError` naming the field), `lens(fov_y)` → `ThinLens` (focal length from `fov_y` and the sensor height, never a second FoV; `coc_mm(z)`), `terms(width, height)` → `CocTerms` (`diameter(z)`: the signed pixel CoC `dof.slang` must match). `ev100_from_camera(aperture, shutter, iso)` (units): physical exposure for importers; aperture never drives the renderer's exposure.
- `grading` (M16 16.3b, ADR-0342): `Grading { white_balance: WhiteBalance { temperature, tint }, global, shadows, midtones, highlights: ColorCorrection { saturation, contrast, gamma, gain, offset } (RGB + a luminance channel each), shadows_max, highlights_min, lut, lut_intensity }` (`validate` → `GradingError` naming the field path, e.g. `midtones.gamma[1]`; `grades`, `applied_lut`, `constants` → `GradeConstants`), and the CPU reference `grade.slang` and the tonemap pass must match: `white_balance` (Bradford adaptation from the locus white of the temperature and tint to 6500 K's; exactly the identity there), `white_rgb`, `correct`, `range_weights`, `GradeConstants::apply`, `apply_lut` (sampled on sRGB-encoded display values) and `display` (the order: grade, operator, LUT).
- `motion_blur` (M16 16.5, ADR-0344): `MotionBlur { amount, max, target_fps }` (`validate` → `MotionBlurError` naming the field, `is_on`, `shutter(frame_seconds)`, `terms(width, frame_seconds)` → `BlurTerms { half_shutter, max_radius }` with `reach()`), `VectorField`, and the CPU reference of `motion_blur.slang`'s tile passes: `TILE` (20), `tile_count`, `internal_pixel`, `velocity`, `clamp_length`, `tile_max` (unclamped, first on a tie), `neighbour_max` (within `reach` tiles, clamped); and of the gather, `reconstruct(GatherInputs, terms)` with its jitter `noise` (an integer hash, so the GPU computes the same bits).

## Invariants
- **No GPU dependencies:** never `concordia-render`, `concordia-rhi*` or `concordia-shaders` (`repo_hygiene::gpu_free_crates_keep_their_dependencies`). This is what lets the path tracer and the future CPU-only path (M14) use it.
- `concordia-render` re-exports everything here under its old paths (`concordia_render::Camera`, `concordia_render::tonemap::apply`, …); reflected type names are unchanged, so scenes, schemas and snapshots are too.
- Bloom is off while `intensity` is 0 (the default until M16's gate): `composite` returns the image unchanged, and the renderer runs nothing, so the frame is bit for bit today's.
- Grading is scene-referred: white balance and the corrections act on pre-exposed HDR before the operator; the LUT acts after it (ADR-0342). The default `Grading` is the identity and `grades()` is false for it, so the renderer adds nothing (bit for bit). Each correction step is clamped to `0..=MAX_GRADED`, so extreme settings never produce infinities (a zero range weight times infinity would be NaN); `grade.slang` clamps the same way.
- Motion blur is off while `amount` or `max` is 0 (`amount` 0 is the default until M16's gate); the renderer then adds no pass. `tile_max` and `neighbour_max` mirror `motion_blur.slang` order for order (row order, strict `>`), so ties resolve alike on the GPU; `reconstruct` mirrors the gather tap for tap. Change them only together with the shader.
- Errors here are plain values (`ProjectionError`, `ExposureError`, validation reasons as `String`); each renderer wraps them in its own error type.
- Exposure: Manual with compensation 0 is bit for bit 1 / (1.2 · 2^EV100). The histogram is 64 bins of log2 absolute luminance over −8..16 with integer weights (16 at most); metered EV100 = the percentile window's mean log2 luminance + 3; adaptation is linear in EV, lands exactly on the target and stays in min..max (min = max is fixed). Change these only together with `exposure.slang`.

## How to test
`cargo nextest run -p concordia-render-types` (`--test exposure` for auto-exposure's reference, whose GPU twin is `concordia-render`'s `histogram_gpu_matches_cpu_reference`; `--test dof`: the thin lens by hand, validation, `ev100_from_camera`; `--test motion_blur`: the settings, tile passes and `reconstruct`, whose GPU twins are `concordia-render`'s `motion_blur_gpu_matches_cpu_reference` and `motion_blur_gather_matches_cpu_reference`). Behavior is covered where it is used: `concordia-render`'s camera, shadow and tonemap tests (the tonemap shader is compared with `tonemap::apply`).

## Common tasks
- **Add a render component:** define it here (reflected, validated), re-export it from `concordia-render`, register it in `RenderModule`, and have each renderer read it.
- **Change a light's definition or a unit:** change it here, then both renderers' tests must agree with it.

## Don'ts
- Don't put GPU data layouts, shader indices or pipeline details here (`tonemap_shader_mode` stays in `concordia-render`).

## References
- Lagarde & de Rousiers, "Moving Frostbite to PBR" (SIGGRAPH 2014): EV100 exposure and photometric units.
- Grading (M16 16.3b): Epic's public "Color Grading and the Filmic Tonemapper" documentation (behaviour only: scene-referred grading before the tonemapper, the LUT after it in LDR, White Balance temperature semantics, the per-range sets and their bounds); Kim, Kim, Lee, Ko, Kang & Kim, "Design of Advanced Color Temperature Control System for HDTV Applications" (2002; the Planckian locus cubic fit); Lam (1985) / Bradford chromatic adaptation and the sRGB matrices (IEC 61966-2-1); CIE 1960 UCS for the tint's Duv. No engine code read.
- Khronos PBR Neutral Tone Mapper specification; AgX after Troy Sobotka (minimal analytic fit, Benjamin Wrensch 2023; Godot 4.4, MIT); ACES fitted after Krzysztof Narkowicz (2015).
- Auto-exposure (M16 16.2): Lagarde & de Rousiers 2014 (EV100 from aperture, shutter and ISO, eq. 9; the K = 12.5 reflected-light meter); Epic's public "Auto Exposure in Unreal Engine" documentation (histogram method, speeds in f-stops per second, low and high percent, compensation in stops, min = max fixes the exposure; docs only, no code).
- Bloom (M16 16.1): Jimenez, "Next Generation Post Processing in Call of Duty: Advanced Warfare" (SIGGRAPH 2014; the 13-tap downsample, the tent upsample, the mip chain); Karis, "High Quality Temporal Supersampling" (SIGGRAPH 2014; the `1 / (1 + luma)` weighted average). Talks only; no engine code consulted.
- Depth of field (M16 16.4): Potmesil & Chakravarty, "A Lens and Aperture Camera Model for Synthetic Image Generation" (SIGGRAPH 1981: the thin-lens circle of confusion); Epic's public Cinematic Depth of Field and physical camera documentation (f-stop, focus distance, filmback; aperture outside exposure).
- Motion blur (M16 16.5): McGuire, Hennessy, Bukowski & Osman, "A Reconstruction Filter for Plausible Motion Blur" (I3D 2012; tile max, neighbour max). Paper only; Epic's public Motion Blur docs for the settings (Amount, Max, Target FPS) only.
- Fog (M9 9.8a2): Henyey & Greenstein, "Diffuse radiation in the Galaxy" (ApJ 1941); Pharr, Jakob & Humphreys, *PBRT* 4th ed. ch. 11 (exponential media, transmittance).

## Status
M16 16.5: `motion_blur`, the settings and the CPU reference of the tile passes and the gather. M16 16.4: `DepthOfField` and the thin lens. M16 16.2: `exposure` (auto-exposure's settings, metering reference and adaptation; `ev100_from_camera`, the one copy, also used by 16.4's tests). M16 16.1: `bloom`, the settings and the CPU reference of bloom. M9 9.8a2: `Fog`, the medium both renderers read. M4 phase 4.1b2: the light falloff, the spot cone, the equirect mapping and the camera rule, shared with the path tracer. M4 phase 4.1b1: moved out of `concordia-render` (components, `CascadeSettings`, camera math, `candela`, the CPU tonemap).

## Engineering rules
These apply to every change, by humans and agents alike.
1. **TDD on every phase.** Write the tests first, see them fail, implement, then refactor.
2. **SOLID.** Depend on abstractions at crate boundaries; extend through traits rather than by editing callers.
3. **No duplicate functionality.** Before writing any implementation, search for existing functionality (grep, `cargo doc`, crate `AGENTS.md` files). Extend or refactor what exists; never write a parallel version.
4. **Single responsibility at every level:** function, type, module and crate.
5. **Small functions** that do one thing.
6. **Validate parameters.** Every function checks its inputs:
   - Rust: encode invariants in types (newtypes, enums, `NonZero*`); validate at boundaries and return `Result` with a descriptive error; use `debug_assert!` for internal invariants. Public APIs never panic on bad input.
   - TypeScript: strict types, plus runtime validation at API and IPC boundaries.
7. **Short comments.** One-line doc comments on public items; no essays, and no comments that restate the code.
8. **Idiomatic code.**
   - Rust: follow the Rust API Guidelines and keep it clippy-clean; `thiserror` in libraries, `anyhow` only in binaries and tests.
   - Editor UI: idiomatic React and TypeScript, with function components, hooks, strict mode, ESLint and Prettier.
