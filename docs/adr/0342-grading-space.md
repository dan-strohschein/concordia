# ADR-0342: Grading space
- Status: Accepted (M16 gate, 2026-12-05; written in step 16.3b, approved by the author 2026-12-04)
- Date: 2026-12-04
- Builds on and amends: ADR-0018 (M16's stack order); builds on ADR-0340 (bloom's composite) and 16.3a's LUT assets

## Context
ADR-0018 placed colour grading after the tonemap. Unreal's public docs ("Color Grading and the Filmic Tonemapper") grade in scene-referred linear space before the tonemapper and apply the Color Grading LUT after it, in LDR on the display values. Godot runs its adjustments (brightness, contrast, saturation, the `color_correction` LUT) after the tonemap. The frame ends in one tonemap pass that, since 16.1, composites bloom through a second pipeline variant (`tonemap_bloom`); every later post effect would have added its own.

## Decision
1. **Order in the tonemap pass:** bloom's composite → white balance → the grading set (scene-referred, pre-exposed linear HDR) → the operator → the 3D LUT (display values) → (16.6's lens effects) → UI and overlays.
2. **Settings:** `Camera::grading: Grading { white_balance { temperature (K, 6500), tint }, global, shadows, midtones, highlights: ColorCorrection { saturation, contrast, gamma, gain, offset }, shadows_max (0.09), highlights_min (0.5), lut: Option<AssetRef>, lut_intensity (1) }`, reflected, `#[serde(default)]`, validated every frame with errors naming the field (`midtones.gamma[1]`). The default is the identity.
3. **Operators (Unreal's semantics, our own formulation; CPU reference `concordia-render-types::grading`):**
   - Each correction value is RGB plus a luminance channel `w` applied to all three, as Unreal's. Global and range combine as products (saturation, contrast, gamma, gain: `rgb · w` of each) and as a sum (offset).
   - Per range: saturation around the pixel's Rec. 709 luminance; contrast as a power around middle grey (`(x / 0.18)^c · 0.18`); `x^(1/gamma)`; `· gain`; `+ offset`; never below 0.
   - Ranges weighted by luminance: shadows `1 − smoothstep(0, shadows_max, Y)`, highlights `smoothstep(highlights_min, 1, Y)`, midtones the rest; `shadows_max ≤ highlights_min` is required, so the weights stay in 0..1 and sum to 1.
   - White balance: a von Kries adaptation in Bradford's cone space from the white of `temperature` (the Planckian locus, Kim et al. 2002's fit) moved `tint · 0.05` Duv across the locus, to the 6500 K white. It follows Unreal's default Temperature Type, White Balance: the temperature names the scene light, which the balance neutralises, so below 6500 K cools the image and above warms it. At 6500 K and no tint the matrix is exactly the identity.
4. **The LUT** (`.cube`, 16.3a) samples the operator's output **sRGB-encoded** (LUTs are authored on display code values), blends there by `lut_intensity`, and decodes back to linear for the sRGB target.
5. **One pipeline family:** `tonemap.slang`'s `tonemap_post` entry, specialised by `#define`s from a `TonemapFeatures` bitset (`BLOOM`, `GRADE`, `LUT`; 16.6 adds its bit), cached by features and output format. Its push is bloom's composite inputs plus the index of a per-frame grade buffer (white balance matrix, the three folded range sets, the bounds, the LUT's index, size and domain). With every feature off the plain `tonemap` entry and its 8-byte push run, so the frame is bit for bit; `tonemap_bloom` is gone (bloom alone is `tonemap_post` with `TONEMAP_BLOOM`).
6. **Only what changes the image runs:** the grade bit is set only when white balance or a correction differs from the identity, the LUT bit only with a LUT at an intensity above 0, and neither for debug views (`ViewMode::tonemapped`).
7. Per-channel curves are not in M16 (backlog); Unreal's basic grading has none.

## Consequences
- ADR-0018's stack order is amended: grading moves before the tonemap; the LUT stays after it.
- A grade can pull HDR values above 1 back into range before the operator (`grading_runs_before_tonemap`).
- The pass costs one 336-byte buffer per graded frame and, with a LUT, one trilinear 3D fetch per pixel; LUTs are uploaded once and held like textures (`forget` drops them).
- Godot's adjustments run after its tonemap: a by-design difference; the importer maps them as Approximated (16.7c). Its brightness, contrast and saturation are display-referred and need converting, not copying.
- Unreal's Temperature Type "Color Temperature" (the inverse) and the 5.x `HighlightsMax` are not modelled: an importer maps Color Temperature `T` by the balance that inverts it, and `HighlightsMax` other than 1 as Approximated.

## Alternatives considered
- **Grading after the tonemap (ADR-0018's first order, Godot's):** simpler, but it can't recover highlights and differs from Unreal.
- **Everything, the LUT included, before the tonemap:** LUTs are authored on display values, so they belong after the operator.
- **A LUT sampled on linear display values:** the identity holds either way, but a LUT exported from a grading tool expects code values; linear input bunches the darks into a few texels.
- **One more ad-hoc pipeline per combination (`tonemap_grade`, `tonemap_bloom_grade`, …):** grows as a product with every effect; the define-specialised family compiles each combination once, on first use.
- **Grade constants in push constants:** 56 floats exceed the 128-byte limit beside bloom's inputs; a per-frame buffer from the frame pool costs one small upload.
