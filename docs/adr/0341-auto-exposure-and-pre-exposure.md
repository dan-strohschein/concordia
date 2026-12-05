# ADR-0341: Auto-exposure and pre-exposure
- Status: Proposed (M16 16.0, approved by the author 2026-12-04; completed by step 16.2 on 2026-12-04, accepted with M16's gate)
- Date: 2026-12-04
- Builds on: ADR-0018 (M16), M4's `FrameExposure` and pre-exposure

## Context
Exposure is a fixed EV100 on `Camera`, folded into lights on the CPU once per frame. GI caches store unexposed values, and `FrameExposure` already rescales TAA history when the EV changes. Nothing measures luminance. Unreal turns auto-exposure on by default, with a 64-bin histogram as its default method.

## Decision
1. Auto-exposure only picks the **next frame's EV** and writes it into the existing `FrameExposure`. No new rescale path; Photon is unchanged. The renderer renders an Auto camera as a copy whose `exposure_ev100` is the adapted EV, so every existing consumer of `Camera::exposure()` (lights, emission, IBL, fog, particles, GI reads, the TAA and MetalFX rescale) follows without change.
2. A `post.exposure_histogram` compute pass (`exposure.slang`) builds 64 bins of log2 luminance over −8..16 (cd/m², 0.375 stops a bin) over the pre-exposed HDR the post stack starts from (after the temporal resolve and depth of field, before motion blur (ADR-0344) and bloom), each pixel's luminance divided by the frame's exposure so the bins are absolute. Pixels add an integer metering weight (16 at most), so the atomics are deterministic and can't overflow at 8K. It runs only for an Auto camera in the `lit` view.
3. The histogram is read back through a **shared readback ring generalised from Sparx telemetry** (`crate::readback::ReadbackRing<T>`, three slots, never waiting); Sparx telemetry now uses it. Each view keeps its own ring (in `ViewHistory`), and the newest finished metering wins.
4. Adaptation is pure CPU code in `concordia-render-types::exposure`: the weighted mean of log2 luminance between the low and high percentiles, + 3 (EV100 = log2(L · S / K), S = 100, K = 12.5), clamped to min..max, then moved linearly in EV at the speed limit (up and down in f-stops per second), landing exactly on the target, so it can't overshoot. Min = max fixes the exposure. Compensation applies after the clamp, in `Camera::exposure()` = 1 / (1.2 · 2^(EV100 − compensation)), for Manual too; at 0 it is bit for bit the old value. Metering: average (16 everywhere), centre-weighted (1 + ⌊15 · (1 − d²)⌋, d in half image heights from the centre) and spot (16 within 0.2 half-heights).
5. **Priming:** a fresh view, a forgotten history (a cut) or another camera renders one synchronous metering frame at the start EV (midway between min and max; callbacks and particle steps set aside, temporal history reset after), and the view starts at that metering's target, so first frames and single-frame captures are converged and deterministic. Captures and offscreen frames adapt with a fixed 1/60 s step; presented frames use the time since the view's last present, at most 0.25 s.
6. Settings: `exposure: Exposure { mode: Manual | Auto(AutoExposure { min_ev100, max_ev100, speed_up, speed_down, low_percent, high_percent, metering }), compensation }`, validated (errors name the field). Manual keeps `exposure_ev100` and is bit for bit unchanged.
7. Defaults when on (from 16.8): EV100 −4 to 16, speed up 3 and down 1 f-stops per second, low and high percent 80 and 95, compensation 0, average metering. (ADR-0345 added the meter calibration `calibration_ev`, +1.5 by default, at the gate; compensation stays 0.)
8. `ev100_from_camera(aperture, shutter_s, iso)` = log2(N² / t · 100 / S) (Lagarde & de Rousiers 2014) is a pure helper for importers (Godot's `CameraAttributesPhysical`, Unreal's physical camera exposure); there is no third exposure mode.

## Consequences
- Readback latency means the EV lags the image by the ring's depth (one frame for captures, up to the frames in flight for presented ones); priming covers first frames and cuts.
- Sparx telemetry moves onto the shared ring.
- Exposure steps are tested against the flicker bound with TAA and Photon on (`exposure_step_stays_under_flicker_bound`: 0.0085 measured, bound 0.02).
- A priming frame is a whole extra frame (and one more Photon step) on a fresh view or a cut.
- Godot differences (for 16.7c's mapping, by design): Godot's auto-exposure is off by default, has one `auto_exposure_speed` (no separate up and down), scales the result with `auto_exposure_scale` (a middle-grey target, not stops of compensation) and gives its range as ISO-based min and max sensitivity, with no percentile clip or metering mode.

## Alternatives considered
- **A GPU-only loop (adapt on the GPU, no readback):** no latency, but pre-exposure is applied on the CPU, so the CPU needs the EV anyway.
- **Rescaling GI caches on each change:** unneeded, since the caches are unexposed.
- **A mean-log-luminance metering without a histogram:** cheaper, but no percentile clip, so a few bright pixels drive exposure.
- **Exponential (time-constant) adaptation:** what some engines use; it never quite arrives and the frames to converge depend on the step's size in a way the gate can't bound simply. Linear in EV gives an analytic N and no overshoot.
- **`Auto { .. }` as a struct variant:** `Auto(AutoExposure)` was chosen so `Auto(())` in RON takes every default and the settings are one type a future post-process volume can hold.
