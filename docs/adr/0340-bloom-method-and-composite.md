# ADR-0340: Bloom's method and composite
- Status: Accepted (M16 gate, 2026-12-05; written in step 16.1, approved by the author 2026-12-04)
- Date: 2026-12-04
- Builds on: ADR-0018 (M16), M4's pre-exposure and tonemap pass, ADR-0102 (emission in nits)

## Context
Concordia had no bloom: emissive surfaces in nits, Photon's emissive-lit rooms and Sparx sparks read flat. ADR-0018 asked for physically based bloom first: energy-conserving, no threshold by default, an optional soft threshold for an artist's look and for Godot glow at the port. The frame ends in one tonemap pass that reads the pre-exposed HDR image (the temporal resolve's output-size history with TAA, else the HDR target) and then draws the UI and overlays.

## Decision
1. **Where:** a `post.bloom` compute chain (`concordia-render::bloom`, `shaders/bloom.slang`) reads the same pre-exposed HDR the tonemap pass reads, at output size, so translucency and particles bloom and the UI doesn't. It runs only for tonemapped view modes. The renderer names that input once (`post_input`), so later post passes (motion blur, 16.5) can sit between the resolve and bloom.
2. **Method (Jimenez, SIGGRAPH 2014):** a half-resolution chain of at most six levels, each half the one before, stopping before a side drops under 4 texels, built with the 13-tap downsample (inner box 0.5, four corner boxes 0.125 each). The first level is **Karis-weighted per texel** (each texel of each 2 × 2 tap by `1 / (1 + luma)`, Karis 2014), so a single-pixel firefly doesn't bloom. The upsample is a 3 × 3 tent at `radius` texels of the smaller level, each level added into the next larger. Every read is an integer texel read or a written-out bilinear, so the CPU reference (`concordia-render-types::bloom`) matches the GPU without sampler differences.
3. **Soft-knee threshold:** an optional prefilter on the first level keeps only the light above `threshold`, with a quadratic knee `threshold × knee` wide. At threshold 0 it is the identity.
4. **Composite, in the tonemap pass:** `hdr + intensity · (bloom − prefilter(hdr))`, where `bloom` is the chain's sum divided by its level count. With threshold 0 it is exactly `lerp(hdr, bloom, intensity)`, an energy-conserving mix. With a threshold only the light above it is redistributed, so total energy is still conserved and dim pixels are never darkened. A separate pipeline variant (`tonemap_bloom`) composites; the plain `tonemap` entry point is unchanged.
5. **Settings on `Camera`:** `bloom: Bloom { intensity, threshold, knee, radius }` beside `exposure_ev100` and `tonemap`, reflected with ranges, `#[serde(default)]` so older scenes load unchanged, validated each frame with errors naming the field.
6. **Off by default:** `intensity` 0. While it is 0 no pass runs, no buffer is allocated, and the tonemap pass is today's pipeline and push constants, so the frame is bit for bit today's. The default flips at M16's gate (16.8, ADR-0345).
7. **Exposure:** the input is pre-exposed, so bloom follows exposure with no special handling.

## Consequences
- Bloom is one buffer of float4 (f32) levels per frame, down and up levels together (about 22 MB at 1080p), recycled through the frame's buffer pool, and at most eleven small dispatches. Half-float levels would halve it; left for when the budget asks.
- Physically small bright emitters (a pixel or two) bloom far less than their energy suggests: the price of firefly suppression. Without TAA, the per-texel Karis weights follow aliased edges, so the halo flickers about 2.6 × a linear chain's; recorded as a known gap (`tests/golden/m4_reference/m16_bloom_gaps.ron`), the fix in M7.
- Unreal adds bloom (`scene + bloom × intensity`); Concordia mixes. Importers convert an Unreal intensity (16.7c).
- The pass is timed as `post.bloom` in `render.stats` and reported against M4's 0.8 ms `post` line, not asserted.

## Alternatives considered
- **An additive composite (Unreal, Godot's Additive):** brightens the frame as bloom rises and breaks energy conservation, against ADR-0018.
- **`lerp(hdr, bloom, intensity)` with the threshold inside the chain only:** with a threshold it darkens every pixel below it by `intensity`; the composite above keeps them.
- **Jimenez's partial Karis average (weights per box of four taps):** smoother under motion, but a firefly that falls in all five boxes is not suppressed (it kept 25% of a patch's bloom in the CPU reference, against the test's 1%).
- **Karis weights per 2 × 2 tap:** suppresses fireflies, but on a smooth HDR image lost 2.5% of the energy (per texel: under 1%).
- **Hardware bilinear sampling with a mip chain texture:** fewer instructions, but sampler precision and filtering differ across backends, so the CPU reference couldn't hold the GPU to it.
