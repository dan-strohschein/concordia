# ADR-0539: Seamless noise blends its strip along a smootherstep
- Status: Proposed (M21 21.104, 2026-12-22)
- Date: 2026-12-22
- Amends: ADR-0529 (21.94, seamless noise after `Noise`'s documented method)

## Context
21.94 made `FastNoiseLite::get_seamless_image` and `get_seamless_image_3d` follow `Noise`'s documented default. The noise is sampled `skirt` of the size longer on each axis, and its halves swap so the old edges meet in the middle. The extra strip is then blended over the texels after that seam. The class reference gives no blend weights, so 21.94 used a linear fade, and the importer reported seamless noise textures as Approximated.

Three of Godot's own 64 × 32 L8 `NoiseTexture2D` images were then measured (Perlin, frequency 0.03, 3 octaves, the rest default, normalize off): seamless off, and seamless at blend skirts 0.1 and 0.5. The off image equals the engine's `get_image` byte for byte. Each seamless image is the off image rolled by half a size, except over a band of `skirt × size` texels (truncated) that starts at the middle seam and runs right and down. In that band, each texel blends the rolled texel with the strip's texel (the noise continued past the old far edge), with weight 1 at the seam and 0 at the band's end. Fitting the weight curve over every texel of both images gave these results:

| Weight of the strip at t = j / strip | skirt 0.1: largest error, within 1 level | skirt 0.5: largest error, within 1 level |
|---|---|---|
| 1 − t (21.94) | 9, 90.9% | 12, 51.2% |
| 1 − smoothstep(t) | 4, 94.4% | 5, 75.7% |
| 1 − smootherstep(t) | 1, 100% | 2, 99.9% |

Other curve arguments, (j + ½)/strip and j/(strip − 1), were worse: their largest errors were 21 and 4. Blending in bytes with rounding matched more texels exactly (97.8% and 86.2%, against 96.4% and 80.2% in floats). It matched fewer within one level at skirt 0.5 (99.7%), so the blend stays in floats. Blending x then y gives the same result as y then x.

## Decision
1. The strip's weight at texel j after the seam is `1 − smootherstep(j / strip)`, where smootherstep(t) = 6t⁵ − 15t⁴ + 10t³ (the script guest's `noise::fold`). The rest of 21.94's method is unchanged: the oversized grid, the swapped halves, the strip of `skirt × size` texels truncated (at least 1, at most half), and the float blend.
2. A volume's depth axis uses the same blend, since `fold` is shared by every axis.
3. The Godot importer reports a seamless `NoiseTexture2D` or `NoiseTexture3D` as Info instead of Approximated.

## Consequences
- Seamless 2D noise matches Godot within one grey level on all but 2 of 4096 measured texels. The largest error is 2.
- The depth axis of a seamless volume is not measured. It follows the same per-axis blend as the measured axes.
- The reference port's two seamless `NoiseTexture3D` entries leave Approximated.
- There is no interchange or schema change. Baked noise textures change only inside the blend strip.
