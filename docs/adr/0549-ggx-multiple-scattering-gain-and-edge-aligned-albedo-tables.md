# ADR-0549: GGX lobes keep their multiple-scattering energy; albedo tables put their edges on 0 and 1
- Status: Proposed (M21 21.130, 2026-12-26)
- Date: 2026-12-26
- Amends: ADR-0068 decisions 3 and 9 (the energy split and "tables read at texel centers")

## Context
The slab's GGX lobes counted only light that leaves the microfacets after one bounce. A white metal at roughness 1 seen head-on kept 31% of a white sky; Godot 4.6.3 keeps 99.9% at every roughness. On the M21 level a red metallic triangle (roughness 1) read sRGB 138 red against Godot's 191 (Mac round 4C).

The fix needs each lobe's white single-scatter albedo A + B at roughness 1, but the 32×32 albedo tables sat at texel centers and clamped beyond the outermost ones (N·V and roughness 0.984): at roughness 1 they read A + B = 0.326 where the integral is 0.307, so the gain would have left a white metal at 0.96.

## Decision
1. **Every GGX lobe takes the gain 1 + F0 (1 / (A + B) − 1)** per channel, where (A, B) is that lobe's single-scatter albedo at the view's N·V and the lobe's own roughness (Turquin 2019; Kulla & Conty 2017; the Filament documentation). Direct light uses the direct-lobe table, image-based and traced reflections the split-sum table. The haze lobe gets its own gain from its own roughness. A thin film's F0 is its reflectance at N·V. One function per language: `dfg::multiscatter_gain` (Rust) and `multiscatter_gain` in `material.slang`.
2. **E_spec includes the gain.** Diffuse is scaled by 1 − E_spec·gain, and a slab's transmittance uses the same term, so the lower layers and the diffuse get only what the interface doesn't reflect. For 0 ≤ F0 ≤ 1 the product (F0 A + B)(1 + F0 (1/(A+B) − 1)) never exceeds 1.
3. **The albedo tables are edge-aligned.** Entry (i, j) of each table holds N·V = i / 31 and roughness = j / 31 (`dfg::table_point`). The CPU bilinear read, `forward.slang`'s `albedo_tables` and the path tracer's `table` all map a value v to v × 31 texels, so 0 and 1 read the outer entries exactly instead of a clamped extrapolation.
4. The CPU reference (`bsdf.rs`), the forward shader, both path tracers (which evaluate `material.slang` or `concordia-material`) and the GI reflections (whose gathered light the split sum scales) change together.

## Alternatives
- **The gain without the table change:** white metals reach only 0.96 at roughness 1, which is glTF's default roughness.
- **A separate white-albedo table for the gain:** a second source for the same integral, and a new texture channel; aligning the tables fixes every reader of them at once.
- **Kulla–Conty's full multiple-scattering lobe:** a further table of the average albedo and a second lobe; the gain is what Godot and Filament ship and matches Godot's measured values within 1%.

## Consequences
- White metals reflect 0.9995–1.0015 of a white furnace at roughness 0.2, 0.6 and 1 (`concordia-material` `multiscatter`). Godot's measured rough-metal table (sky alone; ratios under the sun) matches within 1%.
- Dielectrics brighten slightly: at F0 0.04 and roughness 1 the specular gains about 9%, and the diffuse loses that share.
- Every image with a rough metal changes; the goldens and path-traced references need a re-bless and re-trace on the Mac (listed in M21 21.130).
