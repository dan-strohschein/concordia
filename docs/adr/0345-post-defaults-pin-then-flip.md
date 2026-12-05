# ADR-0345: Post defaults: pin, then flip
- Status: Accepted (M16 16.8, 2026-12-05; proposed in 16.0 and approved by the author 2026-12-04)
- Date: 2026-12-05
- Builds on: ADR-0018 (defaults flip at the gate), ADR-0340 (bloom), ADR-0341 (auto-exposure)

## Context
Every M16 effect shipped off until the gate. Flipping `Camera::default()` changes every scene and fixture that doesn't name the post settings. That includes the path-traced references, M4's lighting gates, M9's quality and fallback gates, M10's shadow gates and the atrium perf scenes, whose bars must not move.

## Decision
1. **The pin/showcase rule.** If a scene's or fixture's tests compare radiometry (references, energy, tonemap, shadow and GI bars, state hashes, perf scenes), it is *pinned*: its cameras say `bloom.intensity: 0` and `exposure: (mode: Manual, compensation: 0)` explicitly, and it renders bit for bit as before the flip. If a scene is there to show the engine's look (Lamplight, the m9-photon dark room and fog hall), it is *showcase*: it takes the defaults, and its goldens are re-blessed once by the author. Sparx's scenes are showcase for bloom with authored Manual exposure (point 6).
   - Committed scenes are pinned with `concordia fmt --pin-post-off`, which writes `Camera::post_off` through the canonical writer and is idempotent. `--check` reports scenes that aren't pinned.
   - Code-built fixtures pin through one helper: `Camera::reference()` (the default, `post_off`) in Rust, and `concordia_tests::post_pin` for Engine API sessions (the reference harness pins every camera it opens).
   - The gate's `m16_pinned_scenes_hold_post_off` guards the list.
2. **The flip.** `Camera::default()` blooms and auto-exposes, matching Unreal. So do `concordia new` (its main scene now has a camera) and every scene that leaves the fields out. Partial settings keep the rest: `bloom: (threshold: 1.0)` still blooms.
   - Bloom: threshold 0, knee 0.5, radius 1, intensity **0.1**.
   - Auto-exposure: EV100 −4 to 16, speed up 3 and down 1 f-stops per second, low and high percent 80 and 95, average metering, and a meter calibration `AutoExposure::calibration_ev` of **+1.5** stops. Compensation stays 0.
3. **Bloom intensity 0.1, measured on the dark room.** The dark room was rendered at 480×270, Manual, bloom 0 to 0.4. Each intensity was compared with bloom off; intensity 0.1 was picked.

   | Intensity | Mean luminance | FLIP mean | FLIP p99 |
   |---|---|---|---|
   | 0.02 | +0.009 stops | 0.018 | 0.085 |
   | 0.05 | +0.021 stops | 0.032 | 0.161 |
   | **0.1** | **+0.040 stops** | **0.051** | **0.252** |
   | 0.2 | +0.078 stops | 0.080 | 0.375 |
   | 0.4 | +0.142 stops | 0.124 | 0.517 |

   At 0.1 the windows and the door visibly glow and the room keeps its tone. At 0.2 the whole room hazes. Unreal's default (0.675, about 0.40 in our mix) is the 0.4 row.
4. **Meter calibration +1.5, measured on the dark room and the atrium.** With compensation 0, auto-exposure meters the 80th–95th percentile and lands below the scenes' tuned manual EV: −0.85 stops in the dark room and −1.59 in the atrium (mean luminance). Each stop of calibration (measured as compensation, which acts the same inside the EV range) moves both scenes by about 0.72 stops. Their errors are equal and opposite near +1.58, which rounds to the half stop.

   | Scene | +1 stop | +1.5 stops | +2 stops |
   |---|---|---|---|
   | Dark room | −0.06 | +0.30 | +0.62 |
   | Atrium | −0.77 | −0.41 | −0.07 |
   | Fog hall | −0.30 | +0.08 | +0.42 |

   **Where it lives:** in `AutoExposure` as `calibration_ev`, the meter's offset from middle grey (the idea of Unreal's old Exposure Calibration Constant). The auto target is the metered EV100 less `calibration_ev`, then clamped to min..max. It acts only in Auto. **Compensation keeps Unreal's documented default of 0** ("no adjustment"), so Manual is untouched: a camera written `exposure: (mode: Manual)` renders exactly as before the flip (`manual_without_compensation_renders_as_before_the_flip`).

   **Importers:** Unreal 5 has no calibration constant, so an imported Unreal camera keeps the default. Godot's auto-exposure aims at `auto_exposure_scale`, carried as compensation, so the Godot importer writes `calibration_ev: 0`. Godot has no auto-exposure by default, so its environments import as Manual, written explicitly.
5. **Restoring the old look.** On any camera, set `bloom: (intensity: 0.0)` and `exposure: (mode: Manual)`. Over MCP that is one `component_patch`; on files it is `concordia fmt --pin-post-off <files>`.
6. **Dark-by-intent scenes.** Auto-exposure lifts a mostly black frame to the minimum EV, which turns a feature drawn on black into a white field. Test scenes that aren't post showcases (rig and debug-view goldens, cloth, destruction, shadow views, anything shown on a black background) are pinned like the references. Sparx's scenes keep the default bloom but author `exposure: (mode: Manual)` at their own EV, as an Unreal artist sets Min = Max for a scene lit in the dark; that is a per-scene authored setting. Lamplight shows the other half of the pattern: it keeps auto-exposure but authors `min_ev100` at its manual night EV, so the eye can darken for bright lamps but never adapts the night into day. A dark-by-intent game authors that floor per scene.
7. **Other effects stay off.** Vignette, grain, chromatic aberration, lens dirt, depth of field, motion blur and grading stay off: the author's order flips only bloom and auto-exposure.
   - **Recorded difference:** Unreal's vignette is on by default (intensity 0.4). Ours stays off.

## Consequences
- Pinned scenes render bit for bit as before the flip (gate item 2, `m16_a_pinned_scene_renders_bit_for_bit_as_before_the_flip`), and the M9 gates pass unchanged (gate item 8).
- Free views (`capture.screenshot` with a `view`, the editor's viewport) copy the scene camera's post settings, or `Camera::default()` without one. Camera-less radiometric fixtures therefore spawn a reference camera.
- Imported cameras start from the defaults, and the importers overwrite what the source sets (16.7c).
- The showcase goldens change once. Their Metal re-bless goes on the pre-release list.

## Alternatives considered
- **Flip without pinning:** every radiometric bar would move at once.
- **Leave the defaults off:** a new project would not look like Unreal's out of the box, against ADR-0018.
- **No calibration (the meter centred on middle grey):** the dark room and the atrium would render about one to one and a half stops darker than they were tuned.
- **A default compensation of +1.5:** compensation applies in Manual too (16.2), so every camera written `mode: Manual` without a compensation would have moved 1.5 stops; the calibration lives in the meter instead.
