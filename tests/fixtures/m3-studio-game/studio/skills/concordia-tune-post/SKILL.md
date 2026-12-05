---
name: concordia-tune-post
description: "Tunes post-processing on the scene camera: bloom, exposure (manual or auto), colour grading and its LUT, depth of field, motion blur and lens effects (vignette, chromatic aberration, grain, dirt) are fields of the Camera component. Read them with component_get, change them with component_patch in a transaction, check with a screenshot, the bloom, coc and exposure_histogram view modes and render_stats' post block against the 0.8 ms post line, and undo with txn_undo."
when_to_use: "Use when the image is too dark or bright, flickers in brightness between shots, needs glow on lights and emissive surfaces, a colour look or a LUT, a focus effect or motion smear, or when post costs too much of the frame."
user-invocable: false
---
# Tuning post-processing

Post runs on the camera's HDR image in this order: depth of field → anti-aliasing → motion blur → bloom → tonemap pass (bloom composite, white balance and grading, the tonemapper, then the LUT, then lens effects). Every setting is a field of the scene camera's `Camera` component; each effect is off until you turn it on. Values follow Unreal's meaning, so its docs' advice applies.

## Read
- Find the camera: `mcp__concordia__query_run {"with": ["Camera", "Name"]}`.
- `mcp__concordia__component_get {"entity": "<camera id>", "component": "Camera"}`: `bloom`, `exposure` and `exposure_ev100`, `grading`, `depth_of_field`, `motion_blur`, `lens`, `tonemap`.
- `mcp__concordia__schema_get {"name": "Camera"}` for every field, its range and its default.

## Change, and undo
Group a look in one transaction so one undo takes it back:
`mcp__concordia__txn_begin {"label": "post: warm bloom"}`, one or more `component_patch` calls (below), then `mcp__concordia__txn_commit {"txn": "<id from txn_begin>"}`. A patch merges: name only the fields you change. A value out of range is refused naming the field (`/bloom/intensity`); fix it and retry. Not happy: `mcp__concordia__txn_undo {}` takes your last transaction back. Save with `scene_save` only once the look is approved.

## Check
- Look: `mcp__concordia__capture_screenshot {"width": 640, "height": 360}` from the scene camera, before and after, the same size each time.
- Post's view modes (add `"view_mode"` to the same call; an engine without one refuses the name): `"view_mode": "bloom"` shows bloom's glow alone (it runs even with `intensity` 0, so tune the threshold first); `"view_mode": "coc"` shows depth of field's blur size per pixel (in focus is dark); `"view_mode": "exposure_histogram"` shows what the auto-exposure meter weighs.
- Report: `mcp__concordia__render_stats {}` after a capture. `frame.post` holds `passes` (each `post.*` pass: `post.bloom`, `post.exposure_histogram`, `post.dof_*`, `post.motion_blur_*`), `tonemap_ms`, `gpu_ms` (those plus the tonemap) and `line_ms`, the 0.8 ms post line, plus the camera's live settings. Times need perf mode (`[render] perf_mode = true` in `concordia.toml`; ask for it on the task if it's off). On an engine without `frame.post`, add up the `post.*` entries of `frame.passes` and the `tonemap` pass. Report post's ms against 0.8 ms, before and after; going over is a finding for the task, not a failure.

## Recipes
`<camera id>` is the camera's entity id. Each line is one patch inside your transaction.

A new camera blooms (intensity 0.1, threshold 0) and auto-exposes (the settings below, meter calibration +1.5); everything else is off. For the look before M16 (no bloom, the camera's `exposure_ev100` as is): `{"bloom": {"intensity": 0.0}, "exposure": {"mode": "Manual"}}`. A scene lit in the dark (fire, sparks on black) should expose by hand: auto-exposure lifts a mostly black frame to `min_ev100`. A night that should stay dark but react to bright lights keeps auto and sets `min_ev100` to its manual `exposure_ev100`.

**Bloom** (`intensity` 0 is off, 1 is all glow; an energy-conserving mix, so it never adds light):
`mcp__concordia__component_patch {"entity": "<camera id>", "component": "Camera", "patch": {"bloom": {"intensity": 0.1, "threshold": 0.0}}}`
- `threshold` 0 means every pixel blooms (physically right; Unreal's −1). Raise it (in pre-exposed brightness, 1 is a white surface) to keep glow to lights and emission; `knee` softens the cut.
- `radius` widens the glow. Start subtle (0.05–0.15); an Unreal Intensity `i` is about `i / (1 + i)` here.

**Auto-exposure** (Unreal's histogram method; speeds in f-stops per second):
`mcp__concordia__component_patch {"entity": "<camera id>", "component": "Camera", "patch": {"exposure": {"mode": {"Auto": {"min_ev100": 2.0, "max_ev100": 14.0, "low_percent": 80.0, "high_percent": 95.0}}, "compensation": 0.0}}}`
- `low_percent` 80 and `high_percent` 95 ignore the darkest 80 % and the brightest 5 % of pixels (Unreal's guidance: 70–80 and 80–95).
- `compensation` is in stops: +1 doubles the brightness, −1 halves it; it applies in Manual too (default 0).
- `calibration_ev` (Auto only, default +1.5) is how much brighter than metered middle grey the meter aims, so a scene lands near a hand-tuned exposure; Godot imports write 0.
- `min_ev100` = `max_ev100` fixes the exposure; narrow the range to stop a dark room going grey. `speed_up` 3 and `speed_down` 1 are the defaults; `metering` is `Average`, `CenterWeighted` or `Spot`.
- Back to manual: `{"exposure": {"mode": "Manual"}}`, then set `exposure_ev100` (sunlight about 15, indoors 5–8).

**Grading** (white balance and corrections act on linear HDR before the tonemapper; the LUT after it, on display values):
`mcp__concordia__component_patch {"entity": "<camera id>", "component": "Camera", "patch": {"grading": {"white_balance": {"temperature": 5500.0}, "global": {"saturation": [1.0, 1.0, 1.0, 1.1]}}}}`
- `temperature` names the scene light's kelvin: below 6500 cools the image, above warms it (Unreal's White Balance type). `tint` −1..1 is green to magenta.
- Each correction (`saturation`, `contrast`, `gamma`, `gain`, `offset`) is `[r, g, b, all]`, 1 neutral (offset 0), in `global`, `shadows`, `midtones` and `highlights` (`shadows_max`, `highlights_min` bound them).
- A LUT: `{"grading": {"lut": "asset:<id>", "lut_intensity": 0.8}}`, an imported `.cube` (`asset_list` shows it); `lut_intensity` 0..1 blends it (0 skips it).

**Depth of field** (a thin lens; the focal length comes from the camera's `fov_y` and the sensor):
`mcp__concordia__component_patch {"entity": "<camera id>", "component": "Camera", "patch": {"depth_of_field": {"enabled": true, "aperture": 2.8, "focus_distance": 4.0}}}`
- `aperture` is the f-stop: lower blurs more. It never changes the exposure (as in Unreal), so brightness stays put.
- `focus_distance` in metres along the view; check it in the `coc` view. `max_coc` caps the blur (fraction of the width, default 0.025).

**Motion blur** (Unreal's Amount, Max and Target FPS):
`mcp__concordia__component_patch {"entity": "<camera id>", "component": "Camera", "patch": {"motion_blur": {"amount": 0.5, "max": 0.05}}}`
- `amount` 0.5 is a 180° shutter; `max` is the longest smear as a fraction of the width (5 %). Particles don't blur. A still screenshot shows nothing: step the simulation with the camera or objects moving.

**Lens** (vignette and grain act on display values after the LUT; chromatic aberration on the HDR input):
`mcp__concordia__component_patch {"entity": "<camera id>", "component": "Camera", "patch": {"lens": {"vignette": {"intensity": 0.4}, "grain": {"intensity": 0.05, "response": 0.5}}}}`
- `vignette.intensity` 0..1 (Unreal's default is 0.4; ours starts off). `chromatic_aberration` `intensity` 0..5 and `start_offset` 0..1 (Unreal's ranges). `grain` `response` 1 keeps white clean; `size` is the cell in pixels.
- `dirt` (`texture`: an imported mask, `intensity` 0..16) shows only where bloom glows: with bloom off it shows nothing.

## Hand in
Name each field you changed with before and after values, the screenshots, and post's ms against 0.8 ms in the task comment.
