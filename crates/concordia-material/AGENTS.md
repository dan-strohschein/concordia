# concordia-material: agent guide

## Purpose
Evaluates Substrate-style materials (ADR-0068): compiles a `concordia_assets::Material` into a closure program, fits it to a closure budget, and is the CPU reference BSDF the renderer's shaders must match. The model and `.material.ron` format live in `concordia-assets`.

## Public entry points
- `eval_slab(&Slab, n, v, l)` (BSDF × N·L) and `slab_transmittance(&Slab, cos)`; `thin_film_reflectance(f0, cos, &ThinFilm)`; `SSS_SCALE`, `WAVELENGTHS_NM`.
- `MaterialProgram::compile(&Material)` → `closures()`, `slabs()`, `ops()` (`Op`; `Horizontal` carries its `mix_texture` for the GPU), `blends()`, `eval(n, v, l)` → `Shaded { color, emissive, alpha }`, and `unlit()` (each slab's albedo and emission combined at normal incidence: unlit materials and the albedo view).
- `uv` (M5 5.0): `UvPoint` (both UV sets, world and object position and normal), `uv_matrix`/`transform_uv` (`KHR_texture_transform`), `triplanar_weights`, `triplanar_coords`, `sample_slot` (a slot's texel through its set and transform or projection) and `triplanar_normal` (whiteout or RNM); `MaterialProgram::textured_with(&dyn Fn(&TextureSlot) -> Option<texel>)` hands each texture its slot's settings (`textured` ignores them). `material.slang` mirrors them (`UvPoint`, `SlotUv`, `slot_uv`, `Projection`, `read_slot<T: ITexels>`, `triplanar_normal`).
- `ClosureBudget::new(1..=8)`, `fit_budget(&Material, budget)` → `(Material, ClosureReport { budget, before, after, merges: [ClosureMerge { node, kind, slabs, dropped }] })`.
- `rows` (M4 4.1b3, moved from `concordia-render`): `material_rows(material, program, texture)` encodes a program as `uint4` rows (header, ops, ten rows per closure (row 8 the base, metallic-roughness, normal and occlusion slots' UV entries, row 9 the emissive entry and the triplanar words; M5 5.0), then two rows per distinct UV transform; `NO_UV`, `TRIPLANAR_*`; `NO_TEXTURE`, `FLAG_*`, `OP_*`, `FEATURE_*`, `CLOSURE_ROWS`, `MAX_OPS`, `features`, `material_textures`), read by the renderer and the GPU path tracer. Shader graphs (ADR-0386): the shader section after the closures (`shader_section(program)` → `ShaderSection { emission, textures, slots, end }`), and `drive_uses(program)` → `DriveUse { drive, at, field }` (closure, or op for `mix`/`coverage`; field codes `DRIVE_FIELDS`), shared by the renderer's drive table and the GPU path tracer's.
- `shader_dir()` → `shaders/material.slang` (M4 4.1b1): the GPU mirror of this crate. It holds `Closure`, the slab BSDF (`eval_slab`, `eval_plain`, `fresnel`, `thin_film`, `specular_energy`, `transmittance`, sheen, wrap) and the program combinators (`Entry`, `nothing`, `layer`, `mix_entries`, `cover`); since 4.1b3 also `closure_factors(rows, features)` (a slab's factors from its rows) and `finish_closure(c, tables, n, v, layered)` (F0, alphas, the energy split, sheen, transmittance), which the renderer calls around its texture samples; since M18 18.27c `DRIVE_*` (the codes of `rows::DRIVE_FIELDS`), `drive_unit`, `drive_positive` and `drive_factor` (a driven slab factor, as `MaterialProgram::driven` sets it), used by `forward.slang` and `pathtrace.slang`. Albedo tables come in through `interface IAlbedoTables` (`direct_albedo`, `sheen_albedo`), which each caller implements. `forward.slang` imports it, and so will the GPU path tracer.
- `blended_transmittance(color, alpha)` (M10 10.3, ADR-0221): what a blended surface lets a shadow ray through, its hue (colour over its brightest channel; white when black) × (1 − alpha), shared by the path tracer and the renderer's transmittance layers; `material.slang` mirrors it.
- `dfg`: `integrate_brdf` / `brdf_lut(_cached)` (split-sum IBL table, moved from `concordia-render`), `direct_albedo` / `integrate_direct` (the direct lobe's albedo), `sheen_albedo` / `integrate_sheen` / `sheen_lut(_cached)`, `specular_albedo`. `sampling`: `hammersley`, `importance_ggx`.
- `MaterialProgram::textured(texel)` applies sampled texels to the factors exactly as the renderer's `load_closure` and Slang `apply_texels` do (base × rgb, alpha × a, emission × rgb, metallic × b, roughness × g, mix × r); `sampled_textures()` and `samples_textures()` list what it applies (M4 4.1b4).

- `uv::UvPoint` carries the mesh's vertex colour (`color`, white without one; M21 21.13 follow-up), as `material.slang`'s `UvPoint` does; `flat_point` gives white.
- World Position Offset (M21 21.13): `MaterialProgram::displacement()` (the bound when the graph drives the offset) and `world_position_offset(&ShaderIn)` (clamped; the CPU oracle of the renderer's vertex stage and what the path tracer bakes). `driven` ignores vertex-stage drives. `rows::shader_rows` adds the bound as the row after the literal slots (`SHADER_WPO_BOUND`; `ShaderSection::end` includes it).
- Scene reads (M21 21.15): `MaterialProgram::driven_in(input, sample, scene)` is `driven` with a `SceneSource` (the path tracer's view behind a camera hit); `driven` reads `NoScene`.

## Invariants
- **Energy:** under uniform white light no slab or stack reflects more than it receives (furnace tests, ±2% integration error). Diffuse is scaled by 1 − E_spec(N·V) from the direct-lobe table (not M1's 1 − F(V·H), which gained up to 11% at grazing views); sheen is divided by max(1, E_sheen) and scales what is under it by 1 − max(color)·E_sheen; a layer passes (1 − E_spec(μ)) × transmittance^(1/μ) × (1 − sheen) of the light.
- **Programs:** postfix over a stack; one closure per slab *use* (a node used twice counts twice). Slab alpha is coverage only for `Blend` materials; otherwise it only feeds the mask test. Results are premultiplied when blending.
- **Budget:** merges are parameter blends, deterministic: the first mergeable horizontal mix in post-order, else the first vertical layer. A layer merge tints the bottom by the top's transmittance squared, blends toward the top by its opaque share, and keeps the top's highlight as haze. Dropped textures and features are reported as `node.field`; merged-away nodes are removed. A kept texture keeps its slot's UV settings; the heavier slab's triplanar projection wins and a dropped one is reported as `<node>.triplanar` (M5 5.0).
- **Drives (M18 18.27a, ADR-0386):** `MaterialProgram::driven(&ShaderIn, sample)` runs the material's shader graph after `textured_with` and replaces each driven factor wherever its node is used (colours and masks clamped to 0..1, emission to ≥ 0, non-finite to 0); a driven normal or occlusion comes back per slab in `DrivenPoint` for the caller. `fit_budget` never merges a driven node or one under it.
- Functions take any vector lengths and return zero (never panic or NaN) for zero or non-finite directions; table lookups clamp their inputs.
- The CPU reference uses factor values only; textures multiply them on the GPU exactly as in M1 (a mix texture's R multiplies `mix`).
- `shaders/material.slang` mirrors `eval_slab`, `slab_transmittance`, `thin_film_reflectance` and the program combinators line for line, and `concordia-render`'s `forward.slang` mirrors `unlit` and the interpreter (it binds textures, rows and the environment); change the Rust and the Slang together. `material.slang` never names renderer types (`tests/shader_module.rs` compiles it on its own for Metal and SPIR-V). Its `shader_matches_cpu_reference_per_feature` compares them to within 1.2 sRGB steps.
- **Decal layers** (M21 21.18, `decal.rs`, `shaders/decal.slang`): `DecalLayer::of` reads a Decal-domain material's single slab (textured at the decal's UV); `MaterialProgram::decaled` lays it over a surface (base colour by coverage × albedo_mix; roughness and metallic only with a metallic-roughness texture; emission added); `normal_over` / `occlusion_over` only with those textures. `decal.slang` mirrors it line for line for the renderer and the GPU tracer.
- **Custom lighting** (M21 21.16, ADR-0441 6; `light.rs`, `material.slang`'s `custom_light`): a slab with `light: Some(LightModel)` answers each scene light with `diffuse × base × (1 − metallic) + specular + rim`, from presets (Lambert, Wrap, Toon bands, Ramp texture; GGX or Toon highlight; Rim) or its light function (`LightInputs::function`, the graph's `light.diffuse` / `light.specular`). `MaterialProgram::eval_light` is the oracle: plain slabs give `eval × colour × attenuation`, unchanged. Attenuation is distance × cone × shadow, never clamped to 1 (the inverse square passes it). Ambient, GI, the environment and bounces use the slab's BSDF by design. Rows 4, 5 and 6.xyz hold the 11 light words (`rows::light_words`, `FEATURE_LIGHT`), so a custom-lit slab can't have haze, fuzz, subsurface or thin film; custom-lit slabs never merge (`budget.rs`). The CPU and `material.slang` match term for term (`toon_bands`, `toon_highlight`, `ls_smooth`).

## How to test
`cargo nextest run -p concordia-material`. Reference values in `tests/bsdf.rs` and `tests/dfg.rs` come from an independent Python implementation of ADR-0068's formulas (converged midpoint grids), not from this crate.

## Common tasks
- **Add a slab feature:** add it to `Slab` in `concordia-assets` (reflected, ranged, validated in `check_ranges`), evaluate it in `bsdf.rs`, include it in `specular_energy` / `slab_transmittance` if it reflects light, blend it in `budget::blend`, then add a reference-value test, an extremes case in `tests/energy.rs` and a mutation check.
- **Add an operator:** a `MaterialNode` variant, its `children`, an `Op`, an `Entry` combinator, and a merge rule in `budget.rs`.

## Don'ts
- Don't depend on `concordia-render`: M4's path tracer uses this crate as its BSDF, on the CPU (Rust) and the GPU (`material.slang`).
- Don't compute expected test values with this crate's own functions.
- Don't use the split-sum IBL table for energy splits: its Smith term differs from the direct lobe's.

## References
- Epic Games, public Substrate documentation (Unreal Engine 5 "Substrate Materials" overview) and Hillaire & de Rousiers, "Authoring Materials That Matter: Substrate in Unreal Engine 5" (SIGGRAPH 2023 course): slabs, operators, closure budget, parameter-blend fallback. No Unreal source consulted.
- glTF 2.0 specification, Appendix B; Google Filament material documentation (Apache-2.0): GGX, height-correlated Smith, Schlick, sheen albedo scaling.
- Karis, "Real Shading in Unreal Engine 4" (SIGGRAPH 2013 course notes): split sum.
- Estevez & Kulla, "Production Friendly Microfacet Sheen BRDF" (SIGGRAPH 2017): Charlie sheen and the Λ visibility fit.
- Kulla & Conty, "Revisiting Physically Based Shading at Imageworks" (SIGGRAPH 2017 course): albedo scaling.
- Green, "Real-Time Approximations to Subsurface Scattering" (GPU Gems, ch. 16): wrapped diffuse.
- Born & Wolf, "Principles of Optics" (Airy thin-film summation); Belcour & Barla, "A Practical Extension to Microfacet Theory for the Modeling of Varying Iridescence" (SIGGRAPH 2017).
- Khronos glTF 2.0 specification and `KHR_texture_transform` (uv' = T · R · S · uv, `texCoord` override) for slot UV sets and transforms (M5 5.0).
- Ben Golus, "Normal Mapping for a Triplanar Shader" (2017): triplanar projection axes, blend weights and the whiteout and reoriented (RNM) normal blends (M5 5.0).
- SceneColor and SceneDepth (M21 21.15): Epic's public material expression references for SceneColor, SceneDepth, PixelDepth, DepthFade, ScreenPosition and PixelPosition (https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-material-expressions-reference: behaviour only: the opaque scene behind a translucent surface, its depth, read with an offset; readable by translucent materials only); Godot's public spatial shader reference and "Screen-reading shaders" tutorial (https://docs.godotengine.org/en/stable/tutorials/shaders/screen-reading_shaders.html: `hint_screen_texture`, `hint_depth_texture`, `SCREEN_UV`, `FRAGCOORD`, the NDC to linear depth idiom through `INV_PROJECTION_MATRIX`) and the Godot 4.3 reverse-Z blog post. No engine code read.
- Decals (M21 21.18): Epic's public "Deferred Decals" and "Decal Materials" documentation (the Decal material domain, sort order, fade by angle) and Godot's `Decal` class reference (size, the four textures, albedo_mix, modulate, normal/upper/lower and distance fades, cull_mask), concepts only; clustered forward decals after id Software's public SIGGRAPH 2016 talk "The devil is in the details: idTech 666" (Doom 2016). No engine code read.
- Custom lighting (M21 21.16): Godot's public shading-language docs for the spatial `light()` function (DIFFUSE_LIGHT, SPECULAR_LIGHT, LIGHT, LIGHT_COLOR, ATTENUATION, LIGHT_IS_DIRECTIONAL, ALBEDO, BACKLIGHT; https://docs.godotengine.org/en/stable/tutorials/shaders/shader_reference/spatial_shader.html), wrap lighting after Simon Green's public GPU Gems 1 chapter 16 ("Real-Time Approximations to Subsurface Scattering"), cel bands, ramps and rim light as the public toon-shading concepts (Gooch et al. 1998; the Guilty Gear Xrd GDC 2015 talk), Epic's public Substrate overview for the slab model. No engine code read.

## Status
M2 phase 2.3a: model evaluation, budget and CPU reference. Phase 2.3b: `unlit`, mix textures in programs; the renderer evaluates the same programs on the GPU. M5 5.0: slot UV sets and transforms, triplanar projection (`uv`, `material.slang`) and ten rows per closure.

## Engineering rules
These apply to every change, by humans and agents alike.
1. **TDD on every phase.** Write the tests first, see them fail, implement, then refactor.
2. **SOLID.** Depend on abstractions at crate boundaries; extend through traits rather than by editing callers.
3. **No duplicate functionality.** Before writing any implementation, search for existing functionality (grep, `cargo doc`, crate `AGENTS.md` files). Extend or refactor what exists; never write a parallel version.
4. **Single responsibility at every level:** function, type, module and crate.
5. **Small functions** that do one thing.
6. **Validate parameters.** Every function checks its inputs:
   - Rust: encode invariants in types (newtypes, enums, `NonZero*`); validate at boundaries and return `Result` with a descriptive error; use `debug_assert!` for internal invariants. Public APIs never panic on bad input.
   - TypeScript: strict types, plus runtime validation at API and IPC boundaries.
7. **Short comments.** One-line doc comments on public items; no essays, and no comments that restate the code.
8. **Idiomatic code.**
   - Rust: follow the Rust API Guidelines and keep it clippy-clean; `thiserror` in libraries, `anyhow` only in binaries and tests.
   - Editor UI: idiomatic React and TypeScript, with function components, hooks, strict mode, ESLint and Prettier.
