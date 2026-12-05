# ADR-0345: Post defaults: pin, then flip
- Status: Proposed (M16 16.0, approved by the author 2026-12-04; completed by step 16.8)
- Date: 2026-12-04
- Builds on: ADR-0018 (defaults flip at the gate), ADR-0341

## Context
Every M16 effect ships off until the gate. Flipping `Camera::default()` would change every scene that doesn't set the post settings, including the path-traced references, M9's quality and fallback gates and M7's atrium perf scenes, whose bars must not move.

## Decision
1. **Pin:** a tool pass writes explicit `bloom.intensity: 0` and `exposure: Manual` into every committed scene and code-built fixture whose tests compare radiometry (path-traced references, `m4_reference`, the M9 quality and fallback gates, the atrium perf scenes, tonemap and energy tests).
2. **Flip:** `Camera::default()`, and so `concordia new` and every unpinned scene, turns bloom and auto-exposure on, matching Unreal.
3. Defaults when on: bloom threshold 0, with the intensity measured on the dark room so its look holds; auto-exposure as in ADR-0341.
4. Vignette, grain and chromatic aberration stay off. Unreal's default vignette is a recorded difference.
5. Showcase scenes (Lamplight, the m9-photon dark room and fog hall, the Sparx goldens) take the new defaults; their goldens are re-blessed once with the author.

## Consequences
- Pinned scenes render bit for bit as before the flip (gate item 2); the M9 gates pass unchanged (gate item 8).
- Metal re-blessing of the showcase goldens goes on the pre-release list.

## Alternatives considered
- **Flip without pinning:** every radiometric bar would move at once.
- **Leave the defaults off:** a new project would not look like Unreal's out of the box, against ADR-0018.
