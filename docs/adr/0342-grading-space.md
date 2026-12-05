# ADR-0342: Grading space
- Status: Proposed (M16 16.0, approved by the author 2026-12-04; completed by step 16.3b)
- Date: 2026-12-04
- Builds on and amends: ADR-0018 (M16's stack order)

## Context
ADR-0018 placed colour grading after the tonemap. Unreal's public docs grade in scene-referred linear space before the tonemapper and apply the Color Grading LUT after it, in LDR. Godot runs its adjustments after the tonemap.

## Decision
1. White balance (temperature and tint) and Unreal's grading set (saturation, contrast, gamma, gain, offset; global plus shadows, midtones and highlights, with the shadows-max and highlights-min bounds) run in the tonemap pass, on pre-exposed linear HDR, **after the bloom composite and before the operator**.
2. The 3D LUT (`.cube`, imported in 16.3a) runs **after the operator**, on display values, with an intensity.
3. Grading is a separate pipeline variant, so the identity grade is bit for bit.
4. Per-channel curves are not in M16 (backlog); Unreal's basic grading has none.

## Consequences
- ADR-0018's stack order is amended: grading moves before the tonemap; the LUT stays after it.
- Godot's adjustments map as Approximated, with the order recorded as a by-design difference (16.7c).
- A grade can pull HDR values above 1 back into range before the operator.

## Alternatives considered
- **Grading after the tonemap (ADR-0018's first order, Godot's):** simpler, but it can't recover highlights and differs from Unreal.
- **Everything, the LUT included, before the tonemap:** LUTs are authored on display values, so they belong after the operator.
