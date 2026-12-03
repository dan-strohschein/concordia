# ADR-0282: Animation semantics follow Unreal
- Status: Proposed (the author's ruling, 2026-12-03; carried out by M13 steps 13.1, 13.1b, 13.2 and 13.3b)
- Date: 2026-12-03
- Builds on and amends: ADR-0017 (M13), ADR-0074 (animation runtime), ADR-0281 (`.animgraph.ron` version 2)

## Context
M13's Godot oracle (13.0) found three places where the evaluator M2 built differs from Godot 4.7:
- the tick on which a switched-in input starts;
- rotations blended as offsets from the rest pose;
- Blend2 amounts extrapolated outside 0..1.

On being asked which engine to follow, the author ruled: **on every decision where engines differ, match Unreal.** We learn Unreal's behavior only from its public documentation, talks and forum answers, never from its source (`docs/clean-room.md`).

## Decision
1. **Rotation and pose blending (documented by Unreal):** an N-way blend is a weighted sum of local-space transforms. Quaternions are sign-aligned to the running sum (shortest path) and normalized once at the end (nlerp, not slerp). Weights are not renormalized. This applies to graph blending: Blend2, BlendN, the one-shot mix, and the cross-fades of transition nodes and state machines. `concordia-anim::pose::blend_transform` stays slerp for rig units, so M12's rig results don't change.
2. **Blend amounts:** clamped to 0..1, as now (Unreal's default use of scale 1, bias 0, then clamp).
3. **Switch timing:** Unreal's public docs don't settle whether a newly relevant player advances by dt on its first update. They strongly imply initialize, then become-relevant, then update, all in one tick. **We keep the current behavior:** the new input starts at its start position and advances by dt on the switch tick. Godot's "start at exactly 0" is a by-design difference that the oracle harness aligns for.
4. **Blend curves (documented):** fades and cross-fades offer Unreal's `EAlphaBlendOption` shapes (Linear, Cubic, HermiteCubic, Sinusoidal, Quadratic/Cubic/Quartic/Quintic in-out, Circular in/out/in-out, Exp in/out/in-out) plus a custom curve. A custom curve is evaluated on a normalized 0..1 domain with its output clamped to 0..1. `Smooth` stays, as HermiteCubic.
   The closed forms (13.1b), for progress x in 0..1; every shape gives exactly 0 at 0 and 1 at 1, and progress outside 0..1 is held at the ends. They are the standard easing functions (Robert Penner's easing equations, BSD licence, as listed at easings.net); Unreal's docs name the shapes but give no formulas.
   - Linear: x. HermiteCubic and `Smooth`: x²(3 − 2x).
   - Cubic (cubic in): x³. Sinusoidal: (1 − cos πx) / 2.
   - Quadratic, Cubic, Quartic and Quintic in-out, power p = 2..5: 2^(p−1)·x^p for x < ½, else 1 − (2 − 2x)^p / 2.
   - CircularIn: 1 − √(1 − x²). CircularOut: √(1 − (x − 1)²). CircularInOut: (1 − √(1 − 4x²)) / 2 for x < ½, else (1 + √(1 − (2 − 2x)²)) / 2.
   - ExpIn: 2^(10x − 10) (0 at 0). ExpOut: 1 − 2^(−10x) (1 at 1). ExpInOut: 2^(20x − 10) / 2 for x < ½, else 1 − 2^(10 − 20x) / 2. These are the plain forms, without the ±0.001 offsets Godot's tweens add.
5. **Loop ends:** Unreal measures time remaining within the current cycle and has no loop-count notion. `break_loop_at_end` therefore **defaults to `true`** in version 2, and `false` remains for Godot imports.
6. **Automatic transitions near a state's end (documented):** an `AtEnd` transition fires when the time remaining in the current cycle is ≤ its trigger time. The trigger time is an optional `trigger_time`; absent or negative, it is the transition's cross-fade duration. So the cross-fade completes as the state ends, as Unreal's "automatic rule based on sequence player" does.
7. **Additive (documented):**
   - The default base is the skeleton's reference (rest) pose.
   - Translation is base + w·(shot − ref).
   - Rotation applies the shortest-path delta from identity, scaled by w, then normalized.
   - Scale is **multiplicative**: base · (1 + w·(shot/ref − 1)).
   - The order of composing the rotation delta isn't documented, so we keep base · (ref⁻¹ · shot), as 13.3a recorded.
8. **One-shot stop (documented by montages):** a fade-out request blends out from the current weight over `fade_out`. A second request during a blend-out is ignored, and an abort stops at once.
9. **Version 1 files** keep their features and their loop-end behavior (point 5). Their poses change only by points 1, 4 and 6. The 2.4.3 baseline is re-recorded on purpose by 13.1b, with the differences reviewed. This amends ADR-0017's "version 1 files keep their behavior" to "keep their meaning".

## Consequences
- The oracle checks each M13 feature's meaning against Godot. Points 1, 3, 5, 6 and 7 are listed as by-design differences, with the harness aligning ticks where it can.
- M5's Godot importer writes Godot's settings explicitly (`break_loop_at_end: false`, linear or custom curves, `trigger_time`) wherever an imported tree depends on Godot's convention.
- Unity and Unreal imports (M5) map onto native semantics directly.

## Alternatives considered
- **Follow Godot (the outline's assumption):** this would move the engine away from Unreal, which the author ruled against.
- **Per-graph compatibility switches for each convention:** these mean two evaluator paths for every convention, and only one importer needs them.
