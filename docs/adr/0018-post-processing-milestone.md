# ADR-0018: Post-processing milestone (M16)
- Status: Proposed (author's direction, 2026-12-01)
- Date: 2026-12-01
- Builds on: ADR-0102 (emission in physical units), ADR-0013 (M9, Photon); relates to ADR-0015 (M11, Sparx) and M4's temporal resolve and pre-exposure

## Context
The frame ends in one tonemap pass that reads the pre-exposed HDR image (the temporal resolve's history when TAA is on) and draws the UI over the result. Exposure is a fixed EV100 on the `Camera`, folded into lights and emission on the CPU. Nothing else happens after shading:
- no bloom, though M1 planned it as "the first post effect to add in M2" and M4's budget counts it in a 0.8 ms `post` line;
- no auto-exposure, colour grading, depth of field, motion blur, or vignette and lens effects.

Emission in nits (ADR-0102), Photon's emissive-lit rooms (M9) and Sparx's sparks (M11) read flat without bloom. The reference port (M5) needs somewhere for Godot's `WorldEnvironment` glow, auto-exposure and adjustments to land. An Unreal-class image needs the whole post stack, not one effect.

## Decision
1. **A new milestone, M16 "Post-processing"** (`plans/M16-post-processing.md`), is added to `docs/design.md`'s milestone list. Bloom is its first phase (16.1), written ready to execute.
2. **The stack's order** follows a camera:
   - pre-exposed HDR (forward, translucency and particles, the temporal resolve);
   - bloom, depth of field and motion blur;
   - the tonemap;
   - colour grading;
   - lens effects;
   - the UI and editor overlays.

   Auto-exposure changes the next frame's pre-exposure (`FrameExposure`), not the image after the fact, so TAA history and Photon's caches rescale as they do today.
3. **Bloom is physically based:** an energy-conserving mix of a downsample and upsample mip chain (Jimenez, SIGGRAPH 2014) with a Karis-averaged first level, and no threshold by default. An optional soft threshold gives an artist's look and Godot glow parity.
4. **Settings live on the `Camera` component,** beside `exposure_ev100` and `tonemap`. They are reflected and validated, so the inspector and `component.set` cover them with no new API methods. Post-process volumes wait until a scene needs them.
5. **Every effect ships off and is bit for bit transparent when off.** The defaults (bloom and auto-exposure on) flip at M16's gate, with the goldens re-blessed once with the author, as M9 flipped TAA and VSM.
6. **Each effect has a CPU reference** in `concordia-render-types`, matched by GPU tests, as the tonemappers do. Its cost is measured per pass and reported, not asserted. Misses become M7 known gaps.
7. **Clean room:** methods come from public papers and talks (Jimenez 2014, Karis 2014, Lagarde and de Rousiers 2014, McGuire et al. 2012). Epic's public documentation says which settings users expect. No Unreal source is read.
8. **ADR block:** M16 draws ADR numbers from 0340–0359.

## Consequences
- **New code:**
  - `concordia-render` gains `post.*` passes (`post.bloom` first);
  - the tonemap pass gains composite inputs;
  - `concordia-render-types` gains the CPU references;
  - `Camera` gains reflected post settings, so the editor schemas change.
- **Agent tooling:** the tech artist's scope gains the post settings, and a `concordia-tune-post` skill is added (16.7).
- **Port:** M5's Godot import maps glow, auto-exposure and adjustments onto these settings instead of reporting them as unsupported.
- **Plans:** M1's old "bloom in M2" note now points here.
- **Amended 2026-12-04 (16.0, approved by the author):**
  - colour grading and white balance move **before** the tonemap, in scene-referred space; the 3D LUT stays after it (ADR-0342);
  - depth of field moves **before** the temporal resolve (ADR-0343);
  - motion blur sits between the resolve and bloom (ADR-0344);
  - so the order is: pre-exposed HDR → depth of field → temporal resolve → motion blur → bloom → tonemap pass (bloom composite, grading, operator, LUT, lens effects) → UI and overlays;
  - settings are one reflected struct per effect on `Camera` (`bloom`, `exposure`, `grading`, `depth_of_field`, `motion_blur`, `lens`);
  - at the gate, radiometric scenes are pinned post-off, then the defaults flip (ADR-0345).

## Alternatives considered
- **Bloom alone, as a phase in M7 or M5.** Quicker, but it leaves the rest of the post stack unplanned. Auto-exposure in particular must be designed with pre-exposure, not bolted on later.
- **Thresholded-only bloom.** Simpler to art-direct, but it depends on exposure and doesn't conserve energy. The physical bloom keeps an optional threshold for the same look.
- **Post-process volumes from the start (Unreal-style blending).** More capable, and more state to blend and test. Camera settings first; volumes when a scene needs them (the plan's open question 3).
