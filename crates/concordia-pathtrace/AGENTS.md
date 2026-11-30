# concordia-pathtrace: agent guide

## Purpose
The reference path tracer (M4 4.1b, ADR-0101): a test oracle that renders a world "the slow, correct way", so the renderer's lighting can be measured against it. A backend-neutral core (scene, BVH, sampling, light definitions) with a CPU backend (4.1b2); the GPU backend (4.1b3) and CPU-only games (M14) build on the same core.

## Public entry points
- `scene_from_world(&World, &mut dyn AssetSource, &View)` → `Scene`: what the renderer would draw (world transforms, `MeshRenderer`s, point/spot/sun along each entity's −Z, the first `Environment`, the camera by `pick_camera`; `View::Look` keeps the chosen camera's exposure, tone mapping and clear color).
- `SceneBuilder` (`mesh`, `material`, `instance`, `point_light`, `spot_light`, `sun`, `environment` / `environment_with_background`, `camera`, `build`) for scenes made in code.
- `render(&Scene, &Settings, &Backend)` → `HdrImage` (exposed radiance, before tone mapping); `Backend::auto(Some((device, compiler)))` is the GPU when the tracer builds there, else `Backend::Cpu`; `render_cpu(&Scene, &Settings { width, height, spp, seed, max_bounces, threads, firefly_cap })`.
- `FireflyCap::new(exposed)` (M9 9.0c): each sample of light that reached the camera over two or more surfaces is scaled down to this luminance, in exposed units (1: the exposure's white; `nits(exposure)` converts per camera), so a sunlit scene is trimmed like a lamplit one; light over one surface, from light sampling or a bounce landing on a light, is exact. Removes fireflies for slight darkening; `None` is unbiased. `capture.reference` and reference files take it as `firefly_cap`.
- `GpuTracer::new(Arc<dyn Device>, &dyn ShaderCompiler)` (needs bindless buffers) and `GpuTracer::render`; `gpu::shader_dir()` holds `pathtrace.slang`. It finds hits with the device's ray queries where ray tracing is accelerated (`Traversal::Hardware`, M9 9.0c: `concordia_bvh::hardware` builds the structures per render, the kernel is compiled with `PT_RAY_QUERY`), else with its own BVH; `GpuTracer::with_traversal` chooses, `traversal()` says which.
- `PathTraceModule::new(Option<DeviceFactory>)`: the `capture.reference` Engine API method (registered by the app under `[render]`). It loads the world's assets first (`asset_refs` + `LoadedAssets`, so the world and the asset database aren't borrowed together), builds the GPU tracer on first use (auto falls back to the CPU), caps a call at `MAX_SAMPLES` (1280 × 720 × 64) and returns a PNG tone-mapped by `HdrImage::to_rgba8`. `trace(engine, params)` is the same without the cap (the reference-blessing harness in `concordia-tests` uses it).
- Textures (4.1b4): `SceneBuilder::texture(ref, &TextureData)`, `SceneTexture` (bilinear, repeat, texel centres, rows from the top: the renderer's linear-repeat sampler at mip 0), `Scene::uv` and `Scene::texel`. Shading applies `MaterialProgram::textured` per hit on the CPU and `apply_texels` (`material.slang`) on the GPU: base color with alpha, emission, metallic-roughness and mix textures. Normal and occlusion maps are not traced.
- Core pieces: `Triangle::intersect`, `Bvh` and the generic `bvh::Tree`, `Accel` / `Instance` (two levels; from `concordia-bvh` since M4 4.8a, re-exported; the oracle builds its own instance of the structure), `SampleStream`, `EnvMap`, `Light`, `PathTraceError`.

## Invariants
- **Never depends on `concordia-render`** (`repo_hygiene::gpu_free_crates_keep_their_dependencies`). Shared definitions come from `concordia-render-types` (components, light falloff `distance_window`, `SpotCone`, `candela`, equirect mapping, `pick_camera`), `concordia-material` (the BSDF: `MaterialProgram::eval` is BSDF × N·L) and `concordia-assets` (`AssetSource`, `TextureData::linear_rgb`).
- **Determinism:** every random number is a hash of (seed, pixel, sample, dimension) (`SampleStream`, PCG); pixels are independent and their samples are summed in order, so images are bit-identical at any thread count.
- **The engine's light model, not a physical one where they differ:** point and spot falloff is windowed to zero at `range`; spots are not concentrated by their cone; emission is luminance in nits (ADR-0102) and unlit surfaces are display-referred (radiance = value / exposure), as in the renderer; camera rays that miss show the skybox, or the camera's clear color when it is off.
- **Transport:** unidirectional; next-event estimation for every punctual light and the sun, one sky sample (luminance × solid angle) and one emitting triangle (by area), MIS by the power heuristic against BSDF sampling; BSDF directions from a mixture of cosine (half) and each slab's GGX lobe; Russian roulette from the third bounce; masked materials cut out below their cutoff, blended ones pass with probability 1 − alpha and, when met, weigh 1 / alpha (their shading is premultiplied, so a blended surface shows alpha × itself, as the renderer's blending draws it; M9 9.8a1). **Shadow rays** carry the product of what each surface between lets through (`transmittance`): 1 − alpha past a blended surface, all past a cut-out below its cutoff, none past anything else; a ray that meets nothing is 1 without walking, so opaque scenes trace bit for bit as before.
- Shadow rays start off the surface and are aimed at the target point itself, with a margin before it (a ray measured from the surface stopped at the emitter's own plane: the disk-light test found it).
- Instancing: rays move into object space (same `t`). World- and object-space tests may disagree only within rounding of a triangle edge (Möller–Trumbore isn't watertight across spaces).
- **The GPU backend** (`shaders/pathtrace.slang`, 4.1b3) is the CPU algorithm step for step: the same PCG streams and dimension order, traversal, sampling, MIS, light definitions, alpha handling and emission. Its context (`Ctx`) holds every buffer by bindless index and reads it through a property (a struct passed by value must not hold pointers on Vulkan, ADR-0088), so the kernel builds on Vulkan too (M9 9.8a1; before, it was refused there and `Backend::auto` fell back to the CPU). It reads the scene from `float4`/`uint4` row buffers (`gpu.rs` `Packed`; the header's 12 rows are documented in `context`): both BVH levels (2 rows per node; the TLAS after the meshes' trees), 3 rows per triangle and per corner-normal set, 7 rows per instance, `concordia-material`'s rows plus a 6-row table per material (rows offset, lobes, alpha mode, unlit; cutoff and alpha; emission; unlit color; 8 lobe alphas), 4 rows per light, 3 per emitter, the sky and its cumulative weights, and the 32×32 albedo tables (bilinear like `dfg::bilinear`). Materials are walked like `MaterialProgram::eval` (a dynamic loop over the shared `closure_factors` / `finish_closure` / combinators). Samples run in batches of 16 per dispatch, each thread adding to its pixel's running sum; the CPU divides and exposes. Images are deterministic on one device; GPU and CPU agree statistically, not bit for bit (float operations differ).
- Both traversals go through `intersect` in `pathtrace.slang` and report the same instance, triangle (the software BVH's order) and barycentrics, so hardware and software trace the same image up to rounding (`hardware_and_software_traversal_trace_the_same_image`). On the M3 Pro hardware traversal was about 5% faster on the M9 gallery; shading, not finding hits, is the cost.
- The firefly cap is applied identically on both backends (`FireflyCap::limit` / `capped`, counting surfaces as a hit after `bounce` bounces = `bounce`, a light sample there = `bounce + 1`).
- `LightPaths::Indirect` (`Settings::light`, M9 9.6c; `capture.reference` `light: "indirect"`, reference files' `indirect: true`): at the first surface the punctual lights' and the sun's light and the emission seen there are left out, and camera rays that miss are black; the sky's and emitters' light onto that surface (light sampling and bounces) and everything after stays. It is what the renderer's `gi_only` view draws (GI and the environment). The lights' random numbers are still drawn, so the sample streams match a full render (`tests/indirect.rs`: full = indirect + one bounce, pixel for pixel, without sky or emitters).
- **Fog (M9 9.8a2):** `Scene::fog` (`SceneBuilder::fog`, the world's first `Fog`; `active_fog` when it has density) sits between the camera and what it sees: on the camera's segments (bounce 0, through cut-outs too) the path is attenuated by the closed-form transmittance and gains single scattering from one point drawn by optical depth over the segment (one random number, then the lights' as `direct` draws them), lit by the sun and the punctual lights through geometry, unattenuated by the fog (the renderer's model). Indirect segments, the sky and emitters don't meet the fog. `fog_medium.slang` (`concordia-shaders`) is the medium on the GPU; the CPU uses `concordia_render_types::Fog`.
- Known differences from the renderer, by design: every face is two-sided; meshes are drawn full (no representation LOD) and unskinned (bind pose); textures are not sampled (the CPU BSDF takes factors only, as `concordia-material`'s reference does).

## How to test
`cargo nextest run -p concordia-pathtrace`. The transport tests run on every backend (`tests/common` adds the GPU on `CONCORDIA_BACKEND`'s device when one exists; required with `CONCORDIA_REQUIRE_GPU=1`), plus `gpu_and_cpu_tracers_converge` (the GPU differs from the CPU no more than two CPU seeds do) and `gpu_and_cpu_agree_on_layered_materials` (noise-free, direct light only). Tests run optimized (`[profile.dev.package.concordia-pathtrace] opt-level = 3`). `tests/bvh.rs` and `tests/instances.rs` are proptests against brute force; `tests/transport.rs` has the furnace, the disk light, the punctual lights, convergence and determinism; `tests/world.rs` reads worlds; `tests/firefly.rs` the cap (direct light exact, each sample bounded, both backends alike); `tests/traversal.rs` hardware against software traversal (and an ignored timing, `traversal_speed`); `tests/translucency.rs` blended coverage and shadow rays through blended and cut-out surfaces, on the CPU and both GPU traversals.

## Common tasks
- **Add a light type:** define it in `concordia-render-types` (shared with the renderer), add a `Light` variant and its `arriving` case in `cpu.rs`, read it in `world.rs`, and test it exactly with `max_bounces: 1` like `punctual_lights_follow_the_engines_definitions`.
- **Change sampling or transport:** change `cpu.rs` and `pathtrace.slang` together (same steps, same random-number order); keep `sample_bsdf` and `bsdf_pdf` in agreement. The furnace, convergence and GPU-vs-CPU tests catch a mismatch.

## Don'ts
- Don't `%` a signed value that can be negative in `pathtrace.slang`; use the shared `wrap` (`concordia-shaders`, M8 8.12b).
- Don't share rendering code with `concordia-render` (the oracle must stay independent); share definitions through `concordia-render-types` instead.
- Don't let thread order reach a random number.

## References
- Pharr, Jakob & Humphreys, *Physically Based Rendering*, 4th ed. (2023): path tracing, NEE, light and environment sampling, Russian roulette.
- Veach, *Robust Monte Carlo Methods for Light Transport Simulation* (PhD thesis, 1997): MIS and the power heuristic.
- Möller & Trumbore, "Fast, Minimum Storage Ray-Triangle Intersection" (JGT 1997).
- Wald, "On fast Construction of SAH-based Bounding Volume Hierarchies" (IEEE RT 2007): binned SAH.
- Ize, "Robust BVH Ray Traversal" (JCGT 2013): the conservative slab test.
- Jarzynski & Olano, "Hash Functions for GPU Rendering" (JCGT 2020): PCG hashing for counter-based sampling.
- Pharr, Jakob & Humphreys, *PBRT* 4th ed., and common production practice: clamping indirect sample contributions to suppress fireflies (biased). Applied by luminance and only past the first surface.
- Enderton, Sintorn, Shirley & Luebke, "Stochastic Transparency" (I3D 2010): alpha as coverage, sampled per path; PBRT 4th ed. on transmittance along shadow rays.
- Fog: Pharr, Jakob & Humphreys, *PBRT* 4th ed. ch. 11 and 14 (transmittance, sampling distances by optical depth, single scattering); Henyey & Greenstein (ApJ 1941).
- Kulla & Conty, "Revisiting Physically Based Shading at Imageworks" (SIGGRAPH 2017 course): the energy terms the furnace test checks (through `concordia-material`).
No engine source consulted.

## Status
M4 phase 4.1b2: core and CPU backend. M4 phase 4.1b3: the GPU backend, `Backend`, `render`. M4 phase 4.1b4: `capture.reference`, textures, and the three blessed baselines (M1 gate, Lamplight town and street). M9 9.0c: hardware traversal and the firefly cap. M9 9.8a1: blended coverage and shadow transmittance; the GPU kernel on Vulkan. M9 9.6c: indirect-only renders (`LightPaths`). M9 9.8a2: fog (single scattering).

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
