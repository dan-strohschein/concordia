# ADR-0102: Emission in physical units (nits)
- Status: Accepted (M4 4.1b4, 2026-11-24; author decisions on nits and the importers' reference exposure). Amended 2026-12-01 (M11 post-close): Sparx particles are scene-referred.
- Date: 2026-11-24
- Builds on: ADR-0068 (materials), ADR-0090

## Context
Emission was display-referred: `emissive × emissive_strength` reached the screen unchanged whatever the camera's exposure. That is harmless while emission only colors its own surface, but a light source must not depend on the camera. Under that rule, darkening a night camera 8× would make a lantern light the street 8× more. GI (M4 4.8) and the path tracer light the world with emission.

## Decision
1. `emissive × emissive_strength` is luminance in nits (cd/m²). Exposure scales it like any light, in the renderer and the path tracer, and it lights the world wherever the renderer computes indirect light.
2. Unlit materials stay screen-referred (flat UI-like colors; they light nothing).
3. Existing materials were converted once at their scene camera's EV100 (× 1.2 · 2^EV): M1's `emissive_glow` (EV 15) and Lamplight's `lamp_glass` and `wisp` (EV 0). Images are unchanged.
4. Imported emission (glTF, FBX) is screen brightness at a reference exposure, `emissive_reference_ev100` in the model's `.import.ron`, defaulting to the project's main scene camera EV100 (0, with a warning, when there is none); the importer converts with × 1.2 · 2^EV, so imports look as they did, and an author can change one number later.

## Consequences
- Emissive values span a wide range (a few nits at night, tens of thousands in daylight); authors pick them like light intensities.
- References and goldens involving emission were re-checked; none changed.

## Amendment (M11 post-close, 2026-12-01): Sparx particles are scene-referred
Decision 2 no longer covers particles. By the author's decision on 2026-12-01, every Sparx particle material (sprites, ribbons and mesh particles; unlit or lit, emissive or not) is **scene-referred**: the camera's exposure scales an unlit particle's output (its albedo plus emission, both read as luminance) exactly as it scales a lit one's light and emission. Fire, sparks and glows then keep their brightness relative to the scene as exposure changes, which matches Unreal and what artists expect. Before, unlit particles drew screen-referred like unlit surfaces, so a camera change from EV 4 to EV 16 left them byte for byte the same while the scene around them darkened 4096×.
- Forward's unlit surfaces keep decision 2 (flat, UI-like colours): the particle fragment (`sparx_sprite_fs`) is its own code path, and only it changed.
- Unlit particle colours are now authored like emission, at the scene camera's exposure (× 1.2 · 2^EV100 for a given screen brightness). The M11 sample's particle materials were re-tuned once for their scenes' cameras.
- The particle goldens move where their camera's exposure isn't 1 (pre-release testing: re-bless after the scene-referred change).
