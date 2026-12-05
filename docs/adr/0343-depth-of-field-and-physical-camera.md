# ADR-0343: Depth of field and the physical camera
- Status: Proposed (M16 16.0, approved by the author 2026-12-04; written by step 16.4, 2026-12-04)
- Date: 2026-12-04
- Builds on and amends: ADR-0018 (M16's stack order)

## Context
DoF needs a physical camera for its circle of confusion. `Camera` already has `fov_y` and an EV100 exposure. Unreal keeps aperture out of exposure (ISO and shutter count only in Manual with "Apply Physical Camera Exposure") and places DoF before temporal AA.

## Decision
1. **Settings:** `DepthOfField { enabled, aperture, focus_distance, sensor, max_coc }` on `Camera` (`concordia-render-types::dof`), reflected with ranges, `#[serde(default)]`, off by default until M16's gate. The sensor defaults to 36 × 24 mm. `max_coc` is the largest CoC *radius* as a fraction of the image width, 0.025 by default (Unreal's documented default for its maximum). `validate` and the reflected schema refuse bad values naming the field (`depth_of_field.aperture`, `depth_of_field.sensor.height`, …).
2. **Focal length from `fov_y`:** `f = sensor.height / (2 tan(fov_y / 2))`, so there is never a second FoV. The sensor width is kept for importers (Unreal's filmback) and never changes the lens.
3. **Thin-lens CoC (Potmesil & Chakravarty 1981):** a signed diameter, negative in front of the focus, `c(z) = K (1 − s / z)` with `K = f² / (N (s − f))`, in internal pixels by `rows / sensor.height`, clamped to twice the largest radius. `ThinLens::coc_mm` and `CocTerms::diameter` are the CPU reference `dof.slang` evaluates. A focus inside the focal length, a non-perspective FoV or an empty image are errors.
4. **Gather at half size, before the resolve:** five compute passes named `post.dof_*` (`prepare`, `tiles`, `dilate`, `gather`, `composite`), scatter-as-gather after Jimenez 2014: `prepare` halves colour and CoC (each texel takes its nearest CoC, its colour weighted toward it, so a texel straddling an edge belongs to its nearer surface); `tiles` and `dilate` find each 16-pixel tile's largest near radius within the tiles it can cross; `gather` sums a fixed 81-tap ring disc per field, each tap weighted by its area over its own circle's area (a uniform field sums to 1, so coverage is physical), far taps behind the centre spreading no further than the centre's own circle and near taps counted by how defocused they are; `composite` blends the far field by the pixel's own full-resolution CoC (so an in-focus pixel never takes a neighbour's blur) and the near field over it by coverage, keeping alpha (the reactive mask). It writes a new internal HDR the temporal resolve reads, so TAA smooths the gather.
5. **Fixed pattern:** the disc does not rotate per frame. TAA's jitter already varies the sampling; a per-frame pattern would add flicker the resolve must remove.
6. **Depth availability:** with DoF on, the forward depth is sampleable and stored even without temporal; with MSAA (no temporal) every pass that ends the depth resolves it with `Min` into the single-sample target the split already used for the HZB. Off, no pass and no texture usage changes: the frame is bit for bit.
7. **Where it runs:** the lit view of a perspective camera. Debug views show raw data and an orthographic camera has no thin lens; both skip it. Enabled settings are validated every frame (`RenderError::InvalidCamera`).
8. **Exposure stays EV100.** Aperture never changes the image's brightness. `ev100_from_camera(aperture, shutter, iso) = log2(N² / t · 100 / S)` (Lagarde & de Rousiers 2014) serves importers (Godot's `CameraAttributesPhysical`, Unreal's physical camera exposure). There is no third exposure mode.

## Consequences
- ADR-0018's stack order is amended: DoF moves before the temporal resolve; motion blur and bloom (16.5, 16.1) read its result through the resolve.
- DoF keeps the M4 and M7 TAA tests green; with it off nothing changes.
- **By design:** particles and other blended draws write no depth, so they take the CoC of the surface behind them. TAA reprojects a blurred near edge with the background's depth, so a fast-moving near blur may ghost slightly; the resolve's clipping bounds it.
- **Godot (for 16.7c):** `CameraAttributesPractical` (far/near blur distance and transition, amount) is an artist's ramp, not a lens: it maps as Approximated by fitting a focus distance and aperture to the far distance and transition. `CameraAttributesPhysical` (focal length, f-stop, focus distance; exposure from ISO and shutter) maps to `fov_y` through the sensor height, `aperture`, `focus_distance`, and `ev100_from_camera`. Godot blurs at half or quarter resolution after the opaque pass with no TAA step; ours runs before the resolve.
- **Unreal (for 16.7c):** Cinematic DoF's f-stop, focus distance and filmback map directly; its procedural bokeh shape (blade count, curvature) and the diaphragm's minimum f-stop are not modelled (a circular aperture).

## Alternatives considered
- **DoF after the resolve:** the gather's noise would not be smoothed, and it differs from Unreal.
- **A physical camera that also drives exposure:** couples DoF and exposure, which Unreal keeps apart.
- **A separate focal length field:** two sources of truth for the FoV.
- **Scattered sprites (one quad per bokeh texel):** truer bokeh shapes, but variable cost and overdraw at large CoCs; the gather's cost is fixed per texel.
- **A per-frame rotated disc:** fewer banding artefacts at large radii, more flicker under TAA (decision 5).
