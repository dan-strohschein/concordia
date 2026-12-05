# ADR-0343: Depth of field and the physical camera
- Status: Proposed (M16 16.0, approved by the author 2026-12-04; completed by step 16.4)
- Date: 2026-12-04
- Builds on and amends: ADR-0018 (M16's stack order)

## Context
DoF needs a physical camera for its circle of confusion. `Camera` already has `fov_y` and an EV100 exposure. Unreal keeps aperture out of exposure (ISO and shutter count only in Manual with "Apply Physical Camera Exposure") and places DoF before temporal AA.

## Decision
1. `DepthOfField { aperture, focus_distance, sensor, max_coc }` on `Camera`; the sensor defaults to 36 × 24 mm. The focal length is **derived from `fov_y`**, so there is never a second FoV.
2. The circle of confusion comes from depth by the thin-lens model. Near and far gather bokeh run at half internal size and composite by coverage **before the temporal resolve**, so TAA smooths the jittered gather.
3. Exposure stays EV100. A pure helper `ev100_from_camera(aperture, shutter, iso)` (Lagarde and de Rousiers) serves importers (Godot's `CameraAttributesPhysical`, Unreal's physical camera exposure). There is no third exposure mode.
4. Depth stays sampleable when DoF is on.

## Consequences
- ADR-0018's stack order is amended: DoF moves before the temporal resolve.
- DoF must keep the M4 and M7 TAA tests green.

## Alternatives considered
- **DoF after the resolve:** the gather's noise would not be smoothed, and it differs from Unreal.
- **A physical camera that also drives exposure:** couples DoF and exposure, which Unreal keeps apart.
- **A separate focal length field:** two sources of truth for the FoV.
