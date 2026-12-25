# ADR-0538: The rim curve fitted to Godot's measured rim
- Status: Proposed (M21 21.103, 2026-12-22)
- Date: 2026-12-22
- Builds on: ADR-0441 (custom lighting), ADR-0535 (rim over the surface's own diffuse)
- Revised by 21.119 (2026-12-24): the curve is Godot's own form, π × (1 − N·V)^(16 × (1 − roughness)), from a re-measurement with a parallel view; decision 3 and the consequences are amended in place.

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
3. **The Godot importer maps rim by Godot's curve** (`rim_curve`, revised by 21.119): power p = 16 × (1 − roughness), strength = `rim` × π, so the term is `rim` × π × (1 − N·V)^p relative to a Lambert diffuse of N·L (the engine's light colour × N·L / π). At roughness 1 it is a flat π over the lit side (p = 0; a power of 0 is flat in `light.rs` and `material.slang`, and `Rim.power` / `IxRim.power` now range 0..64, interchange 1.76). Against Godot 4.6.3 seen as a parallel view (camera 1000 units away), rim on − off, roughness 0.05, 0.2, 0.35, 0.5, 0.65, 0.8, 1, head-on and 45° aside, the worst miss is 3.1/3.3% of the peak at 0.05 (0.003 absolute, Godot's half-float steps), 2.1% at 0.2, 1.6% at 0.35, 1.3% at 0.5, 0.9% at 0.65, 0.5% at 0.8 and 0.1% at 1. The head-on and 45° rows are equal, so the term is not scaled by N·L; with white albedo and light `rim_tint` can't change it, so the tint stays Godot's documented mix (0 the light's colour, 1 the albedo). A `rim` without a texture is Info; `rim_texture` stays Approximated (its green channel, the tint, isn't kept).
   - *21.103's fit* (power 14 × (1 − roughness), strength `rim` × 1.72 × p^1.1) was made to curves measured with an orthographic camera only 3 units away; Godot takes the view direction from the camera's position even for an orthographic camera, so those curves were skewed. Against the parallel-view curves it peaked at 1.70 for Godot's 0.153 (roughness 0.2) and 2.74 for 1.475 (0.8), up to 1336% of the peak off, and gave no rim at roughness 1.
4. Interchange 1.72: `IxRim`'s meaning changes (no N·L, strength 0..64). Old documents load; their rims lose the N·L factor.

## Consequences
- Rims in the reference port leave Approximated.
- The curve is measured at seven roughnesses from 0.05 to 1 (21.119), at `rim` 1 only; other `rim` values are taken as a linear scale.
- Whether Godot's rim lights the unlit side wasn't measured (every sample had N·L > 0); the engine keeps "no light means no rim" there.
- The rim-off base is Burley's diffuse since 21.110 (ADR-0545), within 0.35% of Godot's with the paper's F90 since 21.119.
