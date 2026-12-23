# ADR-0538: The rim curve fitted to Godot's measured rim
- Status: Proposed (M21 21.103, 2026-12-22)
- Date: 2026-12-22
- Builds on: ADR-0441 (custom lighting), ADR-0535 (rim over the surface's own diffuse)

## Context
ADR-0535 left the rim's falloff Approximated: Godot documents rim's properties (strength, `rim_tint` 0 the light's colour and 1 the albedo, no light means no rim, wider when rougher) but not its curve. The engine's rim term was `strength × (1 − N·V)^power × N·L / π`, the power `10 × (1 − roughness)` (at least 1) and the strength Godot's `rim`.

Godot 4.6.3 was then measured: a white sphere (Burley, specular 0.5, rim 1, `rim_tint` 0.5) under a white directional light of energy 1, lit along the view and turned 45° aside, at roughness 0.2 and 0.8, with the rim on and off, sampled at 27 known N·V (linear output). The difference (on − off) isolates the rim term. Three findings:
- It doesn't follow N·L. Lit head-on (N·L = N·V) and 45° aside (N·L up to 0.84 at the silhouette sample), the rim is the same within 0.1%.
- It is far brighter than the old mapping: 1.74 (roughness 0.2) and 2.71 (0.8) at N·V 0.21, against a Lambert diffuse of N·L.
- Rougher means wider and dimmer at the peak's base: a power law in (1 − N·V) fits each roughness with exponent 11.2 (0.2) and 3.0 (0.8).

Unreal has no rim setting (the nearest is the material graph's Fresnel node), so the Godot behaviour is the one to match.

## Decision
1. **The rim term is `strength × (1 − N·V)^power × attenuation / π` on the lit side (N·L > 0), no longer scaled by N·L** (`LightModel.rim`, `custom_light` in `light.rs` and `material.slang`). An unlit side still gets no rim.
2. **`Rim.strength` reaches 64** (was 16), in the asset's validation and range and in interchange's lowering clamp.
3. **The Godot importer maps rim by a fitted curve** (`rim_curve`): power p = 14 × (1 − roughness), strength = `rim` × 1.71 × p^1.1 (relative to a Lambert diffuse of N·L, the engine's light colour × N·L / π). It fits all four measured on/off pairs within 1.56%, 1.29%, 1.49% and 1.23% of their peaks (head-on 0.2, 0.8; aside 0.2, 0.8). A `rim` without a texture is Info; `rim_texture` stays Approximated (its green channel, the tint, isn't kept).
4. Interchange 1.72: `IxRim`'s meaning changes (no N·L, strength 0..64). Old documents load; their rims lose the N·L factor.

## Consequences
- Rims in the reference port leave Approximated.
- The fit is measured at roughness 0.2 and 0.8 only; at roughness 1 it gives no rim (p = 0, strength 0), which wasn't measured.
- Whether Godot's rim lights the unlit side wasn't measured (every sample had N·L > 0); the engine keeps "no light means no rim" there.
- The rim-off base differs from Godot's beyond 2%: the engine's energy-sharing Lambert is 4% (0.2) and 2% (0.8) darker at the centre and 22% (0.2) and 61% (0.8) darker at the last sample, where Burley's grazing retro-reflection brightens a rough surface. Not changed here.
