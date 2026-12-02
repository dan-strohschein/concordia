# ADR-0220: Advanced shadows (M10) after M4: the shadow gaps, not a tiled atlas
- Status: Accepted (the author: S1 on 2026-11-29; S2–S11 on 2026-12-01; recorded in M10 10.0)
- Date: 2026-12-01
- Supersedes: ADR-0014 (M10's tiled shadow atlas)
- Amends: ADR-0091 item 6 (the atlas as VSM's fallback tier for local lights)
- Builds on: ADR-0091 (virtual shadow maps), ADR-0090 (quality methodology), ADR-0103 (temporal upscaling), ADR-0200 (Photon)

## Context
ADR-0014 planned M10 as a tiled shadow atlas for spot and point lights, ahead of M4's virtual shadow maps. M4 arrived first: VSM now shadows the sun, spot lights and point lights' cube faces, with caching, a static/dynamic split and PCSS soft shadows (ADR-0091, 4.7a–d). Most of the atlas milestone exists in another form: the light selection (`shadow_select`), the caster ledger and `MeshRenderer.mobility`, `concordia-bvh`, the RHI's viewport, scissor, region copy and indirect draws, and the `render.stats.shadows` counters. ADR-0091 item 6 kept the atlas as a fallback tier for devices without VSM.

What M4–M9 left open are five shadow gaps: translucent casters shadow fully and don't shadow the fog; large local lights under-soften under PCSS; TAA leaves a trail behind moving shadows; VSM caches one view only; and Photon's card shadows stop at the clipmap. Concordia targets modern GPUs, and every current desktop GPU and Apple silicon has what VSM needs (bindless resources, fragment-shader atomics, 16,384-pixel attachment-less passes).

## Decision
1. **M10 is "Advanced shadows" around the five gaps** (the author's option A), as `plans/M10-advanced-shadows.md`'s refinement sets out: translucent and coloured shadows (10.3), particle shadows (10.3b), SMRT for sized lights (10.4), the TAA trail fixed in the temporal resolve (10.5), VSM caching per view (10.6) and Photon's card shadows past the clipmap (10.7).
2. **The tiled atlas is dropped** (S1). VSM is the shadow technique for every light; CSM stays the sun's fallback. Its outline phases 10.1–10.7 are not built; their tests that describe VSM behaviour already exist in M4.
3. **The fallback is never silent** (S2). Where the device can't run VSM, local lights render unshadowed: `render.stats.shadows` counts them (`local_lights_unshadowed_by_fallback`) and the renderer logs once the reason and the lights. Shadowed lights beyond `[render.vsm] max_local_lights` are counted (`local_lights_dropped`, 4.7c) and logged once too.
4. **Perf is measured and reported, never asserted** (S9); budgets are written with M7 7.0b's measurement and live in M7.
5. **ADR block:** ADR-0221 translucent and coloured shadows (transmittance layers, S5); ADR-0222 SMRT for sized lights (S6; was "indirect shadow draws", dropped with the atlas).
6. **ADR-0091 item 6 is amended:** VSM covers spot and point lights wherever the device runs it, with no atlas tier behind it; without VSM, local lights are unshadowed and reported (item 3).

## Consequences
- The milestone's gate (`just gate M10`) runs on `examples/m10-shadows/`: the lantern hall, the spell arena (through VSM), the glass hall and M4's rubble case, against path-traced references (ADR-0090), with misses asserted as known gaps for M7.
- Devices without VSM (none targeted) lose local shadows; the stats and the log say so. CPU-only games (M14) are a separate milestone and unaffected.
- No atlas code, settings or counters (`[render.shadow_atlas]`, `ShadowAtlasStats`) are added; `concordia-bvh` gains no frustum query from M10.
- `docs/design.md`'s M10 entry is rewritten to the five gaps.

## Alternatives considered
- **Build the atlas as VSM's fallback tier** (ADR-0091 item 6 as written): ten weeks for devices Concordia doesn't target, and a second local-light shadow path to keep in step with VSM.
- **Fold the five gaps into M7 and drop M10:** they are shadow work with their own references and tests, and M7 is the performance milestone.
