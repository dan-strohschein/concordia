# ADR-0534: Environment fidelity: ground fog, sky-lit fog, the volume's reach, glow, SSAO, display adjustments and the eased spot cone
- Status: Proposed (M21 21.99, 2026-12-22)
- Date: 2026-12-22
- Builds on: ADR-0459 (height fog), ADR-0340 (bloom), ADR-0342 (grading), M21 21.78 (light falloff)

## Context
Review D left nine Approximated entries on the reference port's `WorldEnvironment` and one spot light. Each was checked against Godot's class reference first (the documented behaviour as a number for a concrete case), then against what the engine computed:
- `fog_height_density` thickens fog below `fog_height` (1 − e^((y − h)·ρ) at a point y up); the importer turned it into exponential thinning above `base_height`, and with the port's depth fog (density 0) the ground layer vanished: 0 at every height where Godot gives 0.095 at y 0 and 0.049 at y 1.
- `fog_aerial_perspective` blends the fog's colour toward the sky's radiance; the engine had one inscattering colour.
- `volumetric_fog_length` (96 m in the port) set nothing: the froxel volume always reached the project's `[render.fog] max_distance` (100 m).
- `volumetric_fog_sky_affect` (0.5) set nothing: the volume always covered the sky fully.
- Glow: Godot blends screen (`a + g − a·g`), additive, soft light, replace or mix, weights its blur levels (`glow_levels`, default 0, 0.8, 0.4, 0.1, 0, 0, 0), caps what glows (`glow_hdr_luminance_cap`, 12) and adds `glow_bloom` of the whole image; the engine mixed 0.231 of an even-weighted chain.
- `ssao_enabled`: the engine had no screen-space AO, only Photon's.
- `adjustment_*` act after the tonemapper on display values; the engine applied them as a scene-referred grade before it.
- `sky_energy`: the 31831 nits per unit had not been checked.
- A spot's `spot_angle_attenuation` eases the whole cone (no inner cone); the engine used a smooth cone from 0 to the outer angle: at 0.5 and 0.9 of a 15° cone Godot gives 0.749 and 0.189, the engine 0.561 and 0.036.

## Decision
Unreal's way where Unreal has the feature; Godot's only where it has none. Every new field defaults to today's output, so no golden moves; the Godot importer opts in.
1. **Height fog** (`HeightFog`): a ground layer (`ground_height`, `ground_density`; Godot-only) whose opacity at the point seen is 1 − e^min((y − h)·ρ, 0), the fog taking the larger of it and the distance fog (not on the sky); `sky_color_blend`, the share of the inscattered colour taken from the sky's light along the view (Unreal's sky-lit inscattering; the forward pass reads the prefiltered environment, blurrier nearer, as Godot's radiance-cubemap read is); `volumetric_distance`, the froxel volume's reach (Unreal's Volumetric Fog View Distance; `FogSettings::for_world`); `volumetric_sky_affect`, how much of the volume the sky takes. `height_fog.slang` gains a sixth row.
2. **Bloom** (`Bloom`): `blend` (`BloomBlend`: Mix, today's energy-conserving mix and the default; Additive and Replace on the HDR; Screen and Soft light on the display values after the tonemapper, the glow tonemapped by the same operator), `level_weights` per chain level (Unreal's per-size bloom tints), `luminance_cap` and `whole_image` (Godot's `glow_bloom`). With another blend `intensity` is the glow's multiplier, up to 8. The importer weights the levels ×6 (the composite averages six levels; Godot sums them) and maps level 1–6 to the chain's six; level 7 is reported.
3. **Screen-space AO** (`Camera.ambient_occlusion`, Unreal's post-process Ambient Occlusion): an obscurance estimator after McGuire et al. 2011, 12 taps on a screen-space spiral within `radius`, each occluding by its height above the tangent plane less `horizon`, faded by distance, `(1 − intensity · mean)^power`, evaluated per opaque pixel in the forward pass from the camera prepass's depth (which it switches on) and scaling the ambient (sky and GI) light. Photon's AO stays.
4. **Display adjustment** (`Grading.display`, Godot-only): brightness, contrast around 0.5 and saturation on the sRGB-encoded display values after the tonemapper and the LUT (`grade_display`, `TONEMAP_ADJUST`). The scene-referred grade stays.
5. **Eased spot cone** (`SpotLight.angle_attenuation`, Godot-only): 1 − t^e over the whole cone, t = (1 − cos θ)/(1 − cos outer); packed as a negative cone scale so the light rows keep their layout (forward, fog, GI, path tracer).
6. **Sky energy** is right and becomes Info: a unit sky (31831 nits) is exactly as bright as a white Lambert surface under a unit sun (100000 lux / π), as in Godot, where both read 1.0.
7. Interchange 1.69 carries all of it.

## Consequences
- The ten entries leave Approximated (sky energy as Info); a set `glow_map` or a non-zero `glow_levels/7` is reported.
- At the engine's default EV100 15 a Godot unit reads 0.81 rather than Godot's 1.0 (−0.3 EV) for the sky and lights alike; matching it means writing EV100 14.695 for imported Godot cameras, which would move the Godot sample's goldens, so it is left to the author.
- SSAO needs the camera prepass's depth: a scene with it on runs the prepass. It has no blur pass (the temporal filter smooths its per-pixel spiral turn); Godot's detail, sharpness, light-affect and AO-channel settings are not modelled.
- Screen and soft light follow the formulas Godot's docs name; Godot's exact soft-light curve is not documented, so the Pegtop form is used.
