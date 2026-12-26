# ADR-0550: Godot light models take their full diffuse under ambient and GI
- Status: Proposed (M21 21.131, 2026-12-26)
- Date: 2026-12-26
- Refines: ADR-0441 decision 6 (ambient, GI and bounces use the slab's own BSDF "by design"), for Godot's Lambert and Burley slabs only
- Builds on: ADR-0545 (Burley diffuse; every Godot material is custom-lit)

## Context
A custom-lit slab answers scene lights through its light model. Everything else (sky light, GI, the environment, emitters and path-traced bounces) went through the slab's own BSDF. That BSDF gives the diffuse only the share the specular leaves, `1 − E_spec(N·V, roughness)`. Godot doesn't: in Godot 4.6.3 its default material (Lambert, linear albedo 0.6, roughness 0.8, metallic 0.2) under a white sky, seen head-on, is 0.571 = 0.480 diffuse (albedo × (1 − metallic), not reduced) + 0.091 specular. The engine drew 0.527: 0.439 diffuse + 0.088 specular. Imported Godot surfaces were 8% too dark in sky light, although their direct light already matched Godot (the Mac's round 4C).

## Decision
1. A slab whose light model's diffuse is `LightDiffuse::Lambert` or `LightDiffuse::Burley` takes its whole diffuse, `base × (1 − metallic) × (1 − transmittance) / π`, wherever its BSDF lights it: forward ambient (`ambient_unoccluded`, the sky's irradiance and GI's gathered light) and the path tracer's indirect light (environment, emitters, bounces). Burley's ambient diffuse is Lambert's, as Godot's ambient is.
2. One rule in three places that agree: `material.slang`'s `take_full_diffuse` (called by the forward's `load_closure` and the path tracer's `run_program` outside `RUN_LIT`) and `bsdf.rs`'s `standard_diffuse`, which the CPU path tracer and CPU references use.
3. Direct light is unchanged: it is `custom_light`'s, which doesn't read the closure's diffuse for these models. The specular, its split-sum and every other light model (Wrap, Toon, Ramp, Function, Standard) are unchanged. Slabs with no light model (engine materials and Unreal imports) keep subtracting, which is the engine's own energy-conserving rule.

## Consequences
- The Godot default material under a white sky draws 0.565 (diffuse 0.477, within 0.6% of 0.480); the rest of the gap is the specular, which GGX energy compensation (21.130) addresses.
- Every Godot-imported scene gets brighter in sky light and GI. Their goldens and any path-traced references of Godot-imported scenes need a Metal re-bless or re-trace. Unreal imports and engine materials don't move.
- A Lambert or Burley slab is no longer energy-conserving under ambient light (diffuse plus specular can pass 1 for bright albedos), as in Godot. It is a Godot-fidelity mode.
