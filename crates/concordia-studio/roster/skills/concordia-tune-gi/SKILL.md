---
name: concordia-tune-gi
description: "Tunes lighting: render_set_gi picks GI (probes or Photon) and Photon's tier for the session, the surface_cache, cards, distance_fields, radiance_cache, screen_gather and gi_only view modes show what GI sees, and render_stats reports the tier that ran, the surface cache's missing and stale cards and each GI pass's GPU time. Its shadows section reads render_stats' shadow counters, the shadow_mask, shadow_transmittance and vsm_cache views, and says when to mark meshes Movable."
when_to_use: "Use when bounce light looks wrong (too dark, leaking, blotchy or slow to follow a change), when far-off areas are too dark, when choosing a GI tier for a platform, or when GI costs too much of the frame. Also when shadows are missing, wrongly coloured (glass, foliage) or cost too much."
user-invocable: false
---
# Tuning GI and shadows

GI (bounced light) has two techniques: **probes** (a grid of probes round the camera; cheap, soft) and **Photon** (distance fields, a surface cache of lit cards, and a gather from the screen; sharper contact light and traced reflections). Photon runs at a **tier**:

| tier | runs |
|---|---|
| `low` | probes (Photon's floor) |
| `medium` | Photon traced through the distance field; reflections from the environment |
| `high` | Photon traced with hardware ray queries where the GPU accelerates them, with traced reflections |
| `epic` | not built yet: runs as `high` (hit shading comes later) |

A tier the device can't run falls back (`high` without hardware ray tracing runs `medium`) and `render_stats` says why. The project's default is `[render] gi` and `[render] gi_tier` in `concordia.toml` (unset: `high` with hardware ray tracing, else `medium`); you change it only for the session.

## Choose GI and a tier
- `mcp__concordia__render_set_gi {"technique": "photon", "tier": "medium"}` for the rest of the session; omit `tier` to keep the current one. The result echoes what you asked.
- `mcp__concordia__render_set_gi {"technique": "photon", "tier": "high"}` to compare the hardware path.
- `mcp__concordia__render_set_gi {"technique": "probes"}` or `{"technique": "off"}` to compare against probes or direct light only.
- A bad tier or technique is refused, naming the field (`/tier`).

## Look at what GI sees
Take each from the scene camera, the same size each time:
- `mcp__concordia__capture_screenshot {"width": 640, "height": 360, "view_mode": "gi_only"}`: indirect light only (GI's diffuse and reflections). Leaks show as light where none should reach.
- `mcp__concordia__capture_screenshot {"width": 640, "height": 360, "view_mode": "screen_gather"}`: the irradiance each pixel gathers, as a white surface would show it. Blotches here are noise in the gather.
- `mcp__concordia__capture_screenshot {"width": 640, "height": 360, "view_mode": "surface_cache"}`: the lit cards under each pixel. A **magenta** surface has no card covering it: GI rays that hit it read black.
- `mcp__concordia__capture_screenshot {"width": 640, "height": 360, "view_mode": "cards"}`: a colour per card; dark grey where none covers the surface.
- `mcp__concordia__capture_screenshot {"width": 640, "height": 360, "view_mode": "distance_fields"}`: the scene as Photon's rays see it, coloured by normal. A mesh missing here (black where it should be) is invisible to GI; thin walls that vanish leak light.
- `mcp__concordia__capture_screenshot {"width": 640, "height": 360, "view_mode": "radiance_cache"}`: the light the radiance cache holds at each surface (the probes that finish GI's long rays), as a white surface would show it. The hue is the cascade: **warm** the fine one near the camera, **cool** the coarse one further out, a gradient where they blend; **magenta** where no cascade covers the surface. Use it when far-off areas are too dark: dark here means the cache itself holds too little light there; magenta means the area is beyond the cache's reach.
- The surface cache, cards, distance field and radiance cache views are Photon's: under probes they are black, and so is the radiance cache view when Photon runs without the cache.
- Against the truth: `mcp__concordia__capture_reference {"width": 384, "height": 216, "spp": 64}` path-traces the same view.

## Read the report
`mcp__concordia__render_stats {}` after a capture; its `frame.gi`:
- `technique`, `tier` (what ran), `requested_tier` (what you asked; absent for the device default) and `tier_reason` (why they differ).
- `ray_queries`: whether it traced in hardware.
- `photon`: the surface cache: `cards`, `captured`, `lit` (last frame), `atlas_used` of `atlas_texels`, `update_lag` (frames since the longest-waiting card was lit; over 8 means light lags changes), `missing` (entities whose cards found no atlas space: they read black to GI) and `stale` (entities with a card unlit for over 8 frames).
- `passes`: GI's passes this frame (`gi.sdf`, `gi.capture` when cards are captured, `gi.card_light`, `gi.card_radiosity`, `gi.gather`, `gi.reflect` from `high`, `gi.view` in a GI view mode).

## Measure the cost
GPU time per pass needs perf mode (`[render] perf_mode = true` in `concordia.toml`; ask for it on the task if it's off). Then `render_stats` `pass_timing` is `measured` and `passes` lists each pass's `gpu_ms`: add up the `gi.*` passes for GI's cost and compare tiers on the same view. Report the tier, its GI milliseconds and the frame's, before and after.

## What to change
- Missing cards or a large `update_lag`: fewer, larger meshes, or a lower tier on that platform.
- Leaks through walls: walls thinner than about 20 cm vanish from the distance field; ask the level designer to thicken them.
- Too slow: `medium` drops traced reflections and hardware tracing; `low` is probes.
- Changing GI's settings is session-only: put the decision in the task comment for whoever owns `concordia.toml`.

## Shadows
The sun's shadows run as cascades (CSM) or virtual shadow maps (VSM); spot and point lights cast shadows only under VSM. Glass and other blended (`Blend`) materials cast coloured, partial shadows; masked ones shadow only where they are solid.
- `mcp__concordia__render_set_shadows {"technique": "vsm"}` for the session (the project's default is `[render] shadows`); `mcp__concordia__render_set_shadows {"technique": "csm"}` to compare.
- `mcp__concordia__capture_screenshot {"width": 640, "height": 360, "view_mode": "shadow_mask"}`: the sun's visibility, white lit, black shadowed.
- `mcp__concordia__capture_screenshot {"width": 640, "height": 360, "view_mode": "shadow_transmittance"}`: the lit image in grey, tinted by what blended casters let through from the sun and the shadowed spot and point lights. Grey means nothing blended stands before a light. Glass that casts a black shadow in the lit image but no tint here is not `Blend` (or its alpha is 1).
- `mcp__concordia__capture_screenshot {"width": 640, "height": 360, "view_mode": "vsm_cache"}`: each page's cache state: green kept, yellow new, **red redrawn because a caster under it changed**, blue a dynamic page.

Read `render_stats` `frame.shadows`:
- `shadows.technique` (what ran), `shadows.requested` and `shadows.reason` (why `vsm` fell back). Under the CSM fallback spot and point lights are unshadowed; `shadows.local_lights_unshadowed_by_fallback` counts the shadowed ones it left without shadows (the log names them once): tell the director if the scene depends on them.
- Cost under VSM: `shadows.pages_new` and `shadows.pages_invalidated` are drawn this frame, `shadows.pages_cached` are free; `shadows.pages_dynamic` and `shadows.casters_dynamic` are redrawn every frame; `shadows.pages_starved` > 0 means the pool is full (blurry shadows far off).
- `shadows.local_lights_shadowed`, and `shadows.local_lights_dropped`: shadowed lights past `[render.vsm] max_local_lights`, drawn unshadowed.
- `shadows.transmittance_layers`: lights with a blended caster in their range. Each draws a layer, and under VSM any layer doubles the pool's memory.
- `shadows.view_tables`: views keeping their own page cache (the editor's viewports, captures).
- Under CSM: `shadows.cascades` and `shadows.cascade_resolution`.
- With perf mode, `passes` times them: `vsm.mark`, `vsm.render` and the other `vsm.*` passes; under CSM `shadow 0`… and `shadow layer 0`… per cascade.

What to change:
- A mesh that keeps moving (door, platform, projectile) and shows red in `vsm_cache` frame after frame, or keeps `shadows.pages_invalidated` up in a still shot: mark it `Movable`, `mcp__concordia__component_patch {"entity": "<id>", "component": "MeshRenderer", "patch": {"mobility": "Movable"}}`. `shadows.static_hint_moved` > 0 means a `Static` mesh moves: make it `Auto` or `Movable`. The hint never changes the picture, only the cost.
- Glass whose shadow nobody sees: `cast_shadows: false` on its `MeshRenderer` drops its layer.
- Large lights (a big `source_radius`) whose shadows look too hard against `capture_reference`: SMRT (shadow-map ray tracing), if available on this engine version, softens them; otherwise they are PCSS soft shadows.
