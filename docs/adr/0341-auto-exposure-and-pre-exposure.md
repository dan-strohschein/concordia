# ADR-0341: Auto-exposure and pre-exposure
- Status: Proposed (M16 16.0, approved by the author 2026-12-04; completed by step 16.2)
- Date: 2026-12-04
- Builds on: ADR-0018 (M16), M4's `FrameExposure` and pre-exposure

## Context
Exposure is a fixed EV100 on `Camera`, folded into lights on the CPU once per frame. GI caches store unexposed values, and `FrameExposure` already rescales TAA history when the EV changes. Nothing measures luminance. Unreal turns auto-exposure on by default, with a 64-bin histogram as its default method.

## Decision
1. Auto-exposure only picks the **next frame's EV** and writes it into the existing `FrameExposure`. No new rescale path; Photon is unchanged.
2. A `post.exposure_histogram` compute pass builds 64 bins of log2 luminance over the pre-exposed HDR, converted back to absolute luminance through the frame's exposure.
3. The histogram is read back through a **shared readback ring generalised from Sparx telemetry**; there is no second ring.
4. Adaptation is pure CPU code in `concordia-render-types::exposure`: percentile clip, metering modes (average, centre-weighted, spot), compensation, min and max EV100, speeds up and down in f-stops per second, linear in EV so it can't overshoot.
5. **Priming:** a fresh view or a camera cut meters synchronously once, so first frames are converged and deterministic. Headless captures adapt with a fixed 1/60 s step.
6. Settings: `exposure: Exposure { mode: Manual | Auto { min_ev100, max_ev100, speed_up, speed_down, low_percent, high_percent, metering }, compensation }`. Manual keeps `exposure_ev100` and is bit for bit unchanged.
7. Defaults when on (from 16.8): EV100 −4 to 16, speed up 3 and down 1 f-stops per second, low and high percent 80 and 95, compensation 0, average metering.

## Consequences
- Readback latency means the EV lags the image by the ring's depth; priming covers first frames and cuts.
- Sparx telemetry moves onto the shared ring.
- Exposure steps are tested against the flicker bound with TAA and Photon on.

## Alternatives considered
- **A GPU-only loop (adapt on the GPU, no readback):** no latency, but pre-exposure is applied on the CPU, so the CPU needs the EV anyway.
- **Rescaling GI caches on each change:** unneeded, since the caches are unexposed.
- **A mean-log-luminance metering without a histogram:** cheaper, but no percentile clip, so a few bright pixels drive exposure.
