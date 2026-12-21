# ADR-0529: Particle emission fidelity (jittered rates, torus and scaled shapes, steering turbulence, followed forces, additive shadows)
- Status: Proposed (M21 21.94, 2026-12-21)
- Date: 2026-12-21
- Builds on: ADR-0221 (translucent and coloured shadows), ADR-0240 (Sparx modules), ADR-0241 (shared simulation rules)

## Context
Review D kept 24 Approximated particle and noise entries of the reference port: steady spawn rates without Godot's emission `randomness`, turbulence without its influence range, a torus spawned through a ring band, `emission_shape_scale` by its mean, additive sprites casting no shadow, flipbook passes at a fixed rate over the longest lifetime, and world particles under placed forces simulated in the emitter's space. The author's order of 2026-12-20: check each against Godot's public documentation, then close the gap, the Unreal way where Niagara has the feature.

## Decision
1. **Spawn-time jitter.** `SpawnRule::Rate` gains `jitter` (0..=1, default 0): particle k spawns at `(k + jitter × u_k) / rate`, `u_k` a draw from the instance seed, the rule and k (`sim::spawn_count`, shared by the GPU and the reference). The times never go backwards, so counts only grow and the rate is kept. Godot's `randomness` ("1 makes the interval completely random"; no effect at explosiveness 1) maps to it. Niagara has no per-particle spawn-time jitter; this is Godot's behaviour.
2. **Shapes.** A built-in `spawn_torus` (Niagara's torus Shape Location: ring radius and tube radius, an arc; uniform in angle round the ring, uniform over the tube's cross-section). `spawn_sphere`, `spawn_ring` and `spawn_torus` take a per-axis `scale` about their centre (Niagara's shape scale; Godot's `emission_shape_scale`). Interchange: `IxEmission::Torus`, `IxParticles.emission_scale`.
3. **Steering turbulence.** `curl_noise_force` takes `by_speed` (the push scales with the particle's own speed, so it starts no motion: Godot's documented turbulence) and `life_scale` (a curve over life). The per-particle influence range is a `Random` strength. Interchange: `IxTurbulence.influence`, `.influence_curve`, `.steer`. Godot documents no noise function or octave count; the swirl pattern stays Sparx's curl noise.
4. **Followed forces.** `vortex_force`, `point_attractor` and `collide_plane` take `follow`: their placement goes through the emitter's transform. A World emitter with forces placed relative to its node now simulates in the world (Niagara's Local Space off), its forces following the node.
5. **Flipbook passes.** `flipbook_frame` takes `passes`: with `rate` 0 it plays that many times over each particle's own life (Niagara's SubUV by normalized age), holding the last frame up to one pass and looping beyond.
6. **Additive shadows.** An additive sprite may cast (`cast_shadows`); it casts its whole quad, letting nothing through, as Godot casts an additive material with transparency off. The Godot importer turns casting off for `TRANSPARENCY_ALPHA` materials, which Godot documents as "disables shadow casting". This amends ADR-0221's "never additive".

## Consequences
- Every new argument defaults to the old behaviour, so existing effects are unchanged; the interchange version moves to 1.63.
- A looping explosive emitter's bursts are not jittered (reported Approximated when the source asks for randomness).
- Seamless `NoiseTexture2D`/`3D` follows Godot's documented default method (sampled longer by the skirt, halves swapped, the extra strip blended over the middle seams); Godot documents no blend weights, so it stays Approximated.
