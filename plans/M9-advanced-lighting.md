# M9: Advanced lighting (Photon global illumination)
Status: **In progress (2026-11-28: P1–P12 approved); done: 9.0, **Phase 9.0b** (9.0b1–9.0b6), 9.0c, 9.0c2, 9.1a–b, 9.2a–b, 9.3a–b, 9.4a–c, 9.5a–c, 9.6a–c, 9.7a–c, 9.8a1, 9.8a2, 9.9a–c; in progress (2026-11-29, in parallel): 9.7d (the path-traced reflection comparisons), 9.8b1 (GI in the fog and translucent volume), 9.8b2 (sky occlusion and far field); next: 9.10** (ADR-0013) · Depends on: M4 (ray queries and proxy BLAS, HZB, VSM, temporal AA/upscaling, the reference path tracer, the probe volume, the perf harness), M2 phase 2.3 (Substrate-style material programs); M7 7.0b (perf measurement, for the budgets) · Detail level: **Refined after M4 and M8; 9.0b ready to execute, later phases refined as each starts** · Estimated effort: ~31 weeks (range 25–40), author plus agents

## M9 refinement (2026-11-28, against the code after M4 and M8)
**Approved by the author on 2026-11-28** ("go ahead": P1–P12 as recommended, P5's first option). Where it disagrees with the phase text below, this section wins.

> **Implementing agent, start here.** Read `plans/README.md`, this section, then *Phase 9.0b plan* below. Work one step at a time: one branch `m9/9.0b<n>-…` from `main`, one PR, test-first, with an *As built* entry and the Status line updated in the same PR (`plans/README.md` conventions; base every PR on `main`). Rules carried from M4: Vulkan device code is written first and tested after, on lavapipe and the `vulkan-gpu` runner; everything else is test-first. Perf is measured and recorded, never a failing test (P4).

### What is built
**Nothing of Photon itself.** No phase from 9.0 on has started: there is no `concordia-sdf`, no `concordia-photon`, no `examples/m9-photon`, no `tests/gates/m9_*.rs`, and no ADR-0200–0202. What M4 (and M8) left to build on, checked in code:
- **RHI:** `RhiCaps` with `masked()`, per-pass timing; `AccelerationStructure` (`AccelDesc::{Triangles, Instances}`), `build_acceleration_structure`, a 256-slot `g_accels` table (Metal buffer 4, Vulkan set 3), and Slang inline ray queries **on Metal only**. Textures are **2D only** (`TextureDesc` has no depth, layers or dimension). `CopyTexture` copies one 2D rectangle.
- **Vulkan:** runs on lavapipe (CI) and on an RTX 3090 (M8 8.12, the on-demand `vulkan-gpu` runner), but reports `ray_tracing: false` (`concordia-rhi-vulkan/src/record.rs:299`); GI uses the software BVH there. The 4.1v(c) spike proved Slang's ray-query SPIR-V runs on lavapipe.
- **Tracing:** `concordia-bvh` (CPU build and refit, a Slang traversal used by the path tracer and GI); `gi::proxy` (meshes simplified with `meshopt_simplify`, the BLAS input on both paths); `GiScene` (proxies, mean material looks without textures, instance refit when only transforms change).
- **Probe GI (ADR-0104):** `concordia_render::gi`: a camera-centred, toroidally scrolling 32 × 8 × 32 volume, octahedral irradiance and distance atlases (bindless buffers, bilinear by hand), Chebyshev visibility, relocation, adaptive hysteresis, light events, warm-up, the `gi.trace`/`gi.blend`/`gi.finish` passes, `[render] gi = "off" | "probes"`, `[render.probes]`, `render.set_gi`. Quality met (`cornell_spell` 0.081, `iso_arena` 0.042); its **2.0 ms budget is not** (15.6 ms on the canyon; deferred to M7's perf work).
- **No `gi::Technique` trait and no `ScreenProbes` skeleton:** 4.8d moved them to `later-backlog.md` (D34). `GiTechnique` is a two-value enum matched in the renderer.
- **Screen inputs:** a depth-only camera prepass (`forward.prepass`) and the two-pass HZB, but only when VSM is on; motion vectors; TAA/TAAU and MetalFX with history and `FrameExposure`. **There is no normal or roughness target**: forward+ shades in one pass.
- **Shadows:** VSM (directional clipmap, caching, local lights, PCSS soft shadows; no SMRT).
- **Materials:** the Substrate-style slabs and closures (coat over base, haze, fuzz, subsurface, thin film) in a Slang module shared by the forward pass and the path tracer; emissive in nits (ADR-0102). M5 5.0 (UV sets, triplanar) is planned and will flow into card capture through the same program.
- **Translucency and fog: none.** There is no translucent pass and no fog or participating media anywhere in the renderer; 9.8 assumed both.
- **Oracles:** `concordia-pathtrace` (GPU and CPU, cross-checked), `capture.reference`, `just bless-reference`, FLIP goldens with `tolerances.ron`, `concordia perf run` and budget files; references for `cornell_spell` and `iso_arena` in `examples/m4-lighting`.
- **Scenes:** `m4-lighting` (cornell_spell, iso_arena, the courtyard), `m4-canyon` (22 M triangles), `m8-quarry` (breakables, for the dynamic stress test).
- **Reusable code to extend, not duplicate:** `concordia-gen/src/mesh/sdf.rs` (analytic SDF shapes meshed by surface nets: the opposite direction to 9.1, but its distance functions are 9.1's test oracles); `concordia-bvh` (ray queries only; 9.1 needs closest-point queries).

**Still open from M4 and the backlog, landing in M9:** Vulkan acceleration structures (D31); the `gi::Technique` seam (D34); the default flips (TAA, VSM, GI on by default); probe GI's finer cascade, relocation after geometry moves, and the CPU/GPU origin-cell rounding bug (found in M8 8.12b), all of which matter once the probes become Photon's radiance cache.

### What is left to build
All of Photon (9.1–9.10), plus a groundwork phase (9.0b) for what M4 deferred or never had: Vulkan ray queries, the technique seam, 3D textures, a normal/roughness target, and the probe fixes. 9.8 grows, because translucency and fog must be built before Photon can light them.

### Decisions (P1–P12; approved 2026-11-28)
- **P1: a groundwork phase, 9.0b, before the SDFs.** In order:
  1. **Vulkan acceleration structures and ray queries** (`VK_KHR_acceleration_structure`, `VK_KHR_ray_query`), so `ray_tracing: true` on the RTX 3090 and lavapipe; GI's `gi_software_bvh_fallback_matches_ray_query_path` passes on Vulkan. Device code written first and tested after (the M4 Vulkan rule), on lavapipe and the `vulkan-gpu` runner.
  2. **`gi::Technique`**: a trait for a GI technique's passes, stats and settings. Probes become its first implementation, and the renderer stops matching on `GiTechnique`. Photon is the second; probes stay the low tier.
  3. **3D textures** in the RHI on both backends (a `TextureDimension`, a depth, 3D copies and sampling), for SDF bricks and the global clipmap (hardware trilinear matters for sphere tracing). Array textures only if 9.3's atlas needs them.
  4. **A thin normal and roughness target from the prepass**: the existing depth prepass gains a second attachment (octahedral normal, roughness) and runs whenever Photon is on, not only with VSM. Its cost is timed as `forward.prepass`.
  5. **Probe fixes:** the origin cell computed once on the CPU; relocation after geometry moves.
- **P2: the radiance cache is M4's probe volume** (open question 2): one system, two consumers. Photon's long rays read it, and the finer cascade near the camera (backlog) is built in 9.6, where Photon needs it.
- **P3: the software path is required on the reference machine** with hardware ray tracing masked off, at looser tolerances set in 9.5 (open question 1). Elsewhere it is a tier, and probes are the floor. Three tracing configurations are tested: Metal hardware (M3 Pro), Vulkan hardware (RTX 3090), and software on both.
- **P4: perf is measured and reported, not asserted,** as M4's gate did under the author's rule to defer perf work. Budgets are written in 9.9 with M7 7.0b's measurement (CPU, GPU and wall clock, runs with their spread) on both reference machines. The plan's 4.0 ms for the high tier stays the target; with probe GI at 15.6 ms on the canyon today, it is not a gate item.
- **P5: translucency and fog become their own phases.** 9.8a builds a **sorted translucent forward pass** (the material program with opacity, lit by the clustered lights and VSM) and a **froxel volume** for fog, both in `concordia-render` and useful without Photon. 9.8b feeds them from Photon's radiance cache and adds sky occlusion and far field. (The alternative, a separate milestone for translucency and fog, was not taken.)
- **P6: skinned and deforming meshes stay out of the scene representation** (open question 3). They receive GI and are not traced. Capsule proxies are a backlog item to revisit after M8's garments land in play.
- **P7: settings live in the manifest, no `.photon.ron`** (open question 4): `[render] gi = "off" | "probes" | "photon"`, a `[render.photon]` table (as `[render.probes]` set the precedent), the tier in `[render] gi_tier`, and `render.set_gi` extended. Per-volume overrides wait until a scene needs them.
- **P8: the default flips.** TAA and VSM default on in 9.0b (they don't depend on Photon; the goldens are re-blessed once). GI's default (`photon` where the caps allow, `probes` otherwise) flips in 9.10, if the quality gate passes.
- **P9: `concordia-sdf` owns distance functions.** The analytic shapes move from `concordia-gen` into it (gen depends on it), so the meshing and the tests use one set. `concordia-bvh` gains a closest-triangle query for the build; sign comes from generalized winding numbers, so open meshes are reported, not guessed.
- **P10: cards capture through the existing material program**, so M5 5.0's UV sets and triplanar reach them for free. The backlog's "texture means in GI's material looks" stays a probes-tier item.
- **P11: the gate scenes.** `examples/m9-photon` holds atrium, dark room, door, gallery and fog hall as planned. Gate item 1 also runs on `cornell_spell` and `iso_arena` (the isometric camera is the reference port's), so `FLIP(Photon) ≤ 0.7 × FLIP(probes)` is measured on the camera that matters most. The quarry is the optional dynamic stress test (a wall breaks; GI follows).
- **P12: ADR numbers.** ADR-0200 (architecture), 0201 (SDF format), 0202 (surface cache) are free and stay; 9.0b's RHI work amends ADR-0088 (Vulkan) and ADR-0040 (bindings), and the technique seam amends ADR-0104.

### Phases, revised
| Phase | Status | Change |
|---|---|---|
| 9.0 Refinement | **done** (2026-11-28) | gate files and scene stubs move to 9.0b6 |
| **9.0b Groundwork** (new) | planned | P1, P8's TAA and VSM flip |
| 9.1 Mesh SDFs | planned | P9; bricks in 3D textures |
| 9.2 Global SDF clipmap | planned | unchanged |
| 9.3 Cards and capture | planned | P10 |
| 9.4 Card lighting and radiosity | planned | lights through VSM; no SMRT |
| 9.5 Tracing pipeline | planned | `HardwareTracer` on Metal and Vulkan (P1.1); `ScreenTracer` reads 9.0b's target |
| 9.6 Final gather | planned | P2: the probes as the radiance cache, with the finer cascade |
| 9.7 Reflections | planned | the coat lobe is the existing slab stack |
| **9.8a Translucency and fog** (new split) | planned | P5 |
| 9.8b Sky, far field, Photon in the volume | planned | was 9.8 |
| 9.9 Scalability, tooling, Studio | planned | P4, P7; budgets after M7 7.0b |
| 9.10 Gate | planned | P8's GI flip; P11 |

### Phase 9.0b plan (2026-11-28; P1, P8; approved with P1–P12)
Six steps, each its own branch and PR from `main`, in this order. 9.0b2 and 9.0b3 don't depend on 9.0b1 and may run in parallel with it; 9.0b4 needs 9.0b2; 9.0b6 goes last. Every step ends with `cargo fmt`, `cargo clippy -D warnings`, the touched crates' suites, and its *As built* entry.

**9.0b1: Vulkan acceleration structures and ray queries** (`m9/9.0b1-vulkan-ray-queries`; closes M4's D31; amends ADR-0088 and ADR-0040).
- **Scope:** `concordia-rhi-vulkan` only, plus its probe records. Out: any renderer change (GI already picks ray queries from `caps().ray_tracing`).
- **Work:**
  - enable `VK_KHR_acceleration_structure`, `VK_KHR_ray_query` and their prerequisites (`VK_KHR_deferred_host_operations`, buffer device address) when the device has them;
  - `build_acceleration_structure` (synchronous, as on Metal: sizes, structure and scratch buffers, one build command, waited on), `accel_index` (set 3's 256-slot table, `g_accels`, as `raytracing.slang` already declares), `destroy_acceleration_structure`; instance custom index = `AccelInstance::id`, so shaders see the same ids as on Metal;
  - `BufferUsage::ACCEL_INPUT` mapped to the build-input and device-address usages;
  - the probe sets `ray_tracing` where both extensions and their features are present, and `hw_ray_tracing` only on a non-CPU device (lavapipe: `ray_tracing` true, `hw_ray_tracing` false); re-record the lavapipe probe fixture (adding `depth_resolve_modes`, M4's open item) and add an RTX 3090 one.
- **Tests (written after the device code, per the M4 Vulkan rule; the probe-record test first):**
  - `vulkan_probe_reports_ray_queries_from_extensions` (pure, on recorded probe fixtures: lavapipe → `ray_tracing`, not `hw_ray_tracing`; 3090 → both; a device without the extension → neither);
  - the existing conformance cases `ray_queries_hit_a_built_scene` and `acceleration_structure_misuse_is_reported` now run on Vulkan (they report `Unsupported` today);
  - `gi_software_bvh_fallback_matches_ray_query_path` passes on Vulkan (FLIP ≤ 0.02);
  - the `m4_gi` goldens and `m4_fallbacks`' no-ray-query case on lavapipe and the `vulkan-gpu` runner, under validation with no errors.
- **Done when:** both workflows (`vulkan`, `vulkan-gpu`) are green with Vulkan reporting ray queries, and the backlog's D31 line is removed.

**9.0b2: the `gi::Technique` seam** (`m9/9.0b2-gi-technique`; amends ADR-0104; closes M4's D34 minus the `ScreenProbes` skeleton, which Photon replaces).
- **Work:**
  - `crates/concordia-render/src/gi/technique.rs`: `pub(crate) trait Technique` with what `GiState` calls today: `holds_mesh`, `add_mesh`, `add_material`, `prepare` (adds its passes to the frame graph and returns the parameter block's binding, or `None`), `ray_queries`, `stats`, and `needs() -> ScreenInputs` (depth, normals, HZB; used by 9.0b4);
  - `ProbeTechnique` implements it by moving `GiState`'s probe code, not copying it; `GiState` holds `Option<Box<dyn Technique>>` built from `GiTechnique` by one factory function, and no other code matches on `GiTechnique`;
  - `GiTechnique` keeps exactly `off` and `probes` (`photon` is added in 9.6, when it works).
- **Tests first:**
  - `gi_technique_factory_maps_each_setting` (off → none, probes → probes);
  - `a_technique_plugs_in_without_renderer_changes` (a test technique adds one named pass; the frame graph and `render.stats` show it);
  - **unchanged:** the `m4_gi` goldens, `gi_render`, `gi_probes`, `gi_reference` and `m4_lighting_quality` pass with their tolerances untouched (the refactor's real test).
- **Done when:** the probe code lives behind the trait, `rg 'GiTechnique::' crates/concordia-render/src` hits only the factory and settings, and every GI suite is unchanged.

**9.0b3: 3D textures** (`m9/9.0b3-texture-3d`; Metal and Vulkan; `later-backlog.md` "Texture copies beyond one 2D region" is partly closed).
- **Work:**
  - `TextureDesc` gains `dimension: TextureDimension { D2, D3 }` and `depth: NonZeroU32` (1 for 2D), through a `TextureDesc::d2(..)` constructor so the 31 existing call sites change mechanically; `RhiCaps` gains `max_texture_3d`;
  - validation: 3D textures are single-sample, one or more mips, `SAMPLED` and/or `STORAGE` only (no render target, no depth formats), each side ≤ `max_texture_3d`;
  - uploads, readback and `CopyTexture` carry a z offset and depth (one box region; arrays and several regions stay in the backlog);
  - bindless 3D sampled and storage textures in both backends' tables, and `Texture3D`/`RWTexture3D` in the Slang bindings.
- **Tests first** (validation on the test backend; the rest in the conformance suite on Metal, then on Vulkan after its device code):
  - `texture_3d_descriptors_are_validated` (MSAA, render-target usage, depth formats, zero or oversized depth all refused with a descriptive error);
  - `texture_3d_round_trips_through_upload_and_readback`;
  - `texture_3d_samples_trilinearly` (a 2³ texture sampled at its centre returns the mean);
  - `texture_3d_storage_writes_are_visible_to_a_later_dispatch`;
  - `texture_3d_box_copy_moves_only_its_region`.
- **Done when:** the five tests pass on Metal, lavapipe and the 3090, and no 2D test or golden changes.

**9.0b4: normals and roughness from the prepass** (`m9/9.0b4-prepass-normals`).
- **Work:**
  - the camera prepass (`forward_pass::add_prepass`) gains an optional `prepass_normals` attachment, `Rgba16Float`: octahedral normal in xy (the shading normal, after normal maps, from the shared material module), roughness in z, w reserved (0);
  - the prepass runs when VSM is on **or** the GI technique's `needs()` asks for depth or normals, and writes normals only when asked; the HZB is built from it in both cases;
  - both draw paths write it: the M1 opaque draws and the meshlet buckets (mesh-shader and compute-indirect);
  - a `ViewMode::prepass_normals` debug view.
- **Tests first:**
  - `prepass_normals_match_forward_shading_normals` (decoded target against the `normals` view: angle ≤ 1° on 99% of covered pixels, on `iso_arena` and the courtyard);
  - `prepass_roughness_matches_the_material` (the `roughness_metallic` view's green channel within 1/255);
  - `prepass_runs_without_vsm_when_the_technique_asks` and `no_prepass_when_nothing_asks` (frame-graph pass lists);
  - `prepass_normals_agree_across_draw_paths` (mesh-shader vs masked compute path: identical bytes);
  - unchanged: every existing golden.
- **Done when:** the tests pass on Metal and Vulkan; `forward.prepass`'s time with normals is recorded for the courtyard and the canyon (median of three `concordia perf run`s; recorded, not asserted).

**9.0b5: probe fixes for the radiance cache** (`m9/9.0b5-probe-fixes`; from `later-backlog.md`).
- **Work:**
  - the lattice's origin cell is computed once on the CPU (`GiProbes`) and passed as integers in the parameter block; the shader stops rounding (`gi_origin_cell` goes);
  - relocation after geometry moves: when `GiScene::update` sees instances added, removed or moved, the probes whose cells overlap the old or new bounds (grown by one spacing) are re-relocated over the next updates; others are untouched.
- **Tests first:**
  - `origin_cell_agrees_between_cpu_and_gpu_on_half_cells` (an origin exactly on a half cell: `probe_at` and the GPU's slot agree);
  - `probes_relocate_after_a_wall_moves_into_them` (a wall slides onto a lattice row: those probes end outside it);
  - `relocation_after_a_move_is_local` (probes away from the moved bounds keep their offsets bit for bit);
  - unchanged: the leak, stability and furnace tests.
- **Done when:** the three tests pass on Metal and Vulkan, and both backlog lines are removed.

**9.0b6: defaults, the gate scenes and baselines** (`m9/9.0b6-defaults-gate-scaffold`; P8, P11).
- **Defaults (P8):** `[render] temporal` defaults to `own` and `shadows` to `vsm` (CSM where the caps can't run VSM); `concordia new`'s template and the docs say so. Every test or harness that needs a single-frame, non-temporal image sets `temporal = "off"` explicitly, as the reference harness already does for GI. Goldens that change are re-blessed only after the author approves them on a review page.
- **Scenes (P11):** `examples/m9-photon` with `atrium`, `dark_room`, `door`, `gallery` and `fog_hall`: original procedural content from `concordia-gen` (fixed seeds, CC0), materials in nits, one isometric and one eye-level camera each; `fog_hall` has its geometry and lights now, its fog and translucent screen in 9.8a. Path-traced references (indirect-only and full, `just bless-reference`) blessed after the author approves them on a review page.
- **Gate scaffold:** `tests/gates/m9_quality.rs`, `m9_dynamics.rs`, `m9_fallbacks.rs`, `m9_perf.rs`, declared in `tests/integration/main.rs`. This step adds only what passes now: `m9_scenes_load_headless` and `m9_references_are_blessed`. Each later phase adds its gate assertions to these files when it makes them pass, so `main` is never red.
- **Baselines:** probe GI's mean FLIP on every gate scene and on `cornell_spell` and `iso_arena`, on Metal hardware, Vulkan hardware and software, recorded in *As built*: the denominators for gate item 1's `0.7 ×`.
- **Tests first:** `default_render_settings_are_taa_and_vsm` (`concordia-app` manifest), `new_project_template_names_the_defaults`, the two gate tests above, `every_m9_scene_has_a_tolerance_entry`.
- **Done when:** `just gate-tests M9` runs and passes its two tests; the baselines are recorded; **Phase 9.0b is done**, and 9.1 is refined against the code before it starts.

### As built
(Each step adds its entry here, newest first.)

**9.7d: the path-traced reflection comparisons** (2026-11-29).
- **What is compared:** 9.0b6's gallery references (full light, eye and iso), with Photon after 64 frames at the device's default tier (high with hardware RT; medium with ray tracing masked), scored by mean FLIP over each reflective object's pixels only: the full image's FLIP map pooled over a mask (`concordia_testkit::golden::flip_score_masked`). The masks come from the renderer's `roughness_metallic` view of the same frame, matched to each object's first closure (mirror 0.02 metal; glossy ball 0.15; the coated block's coat 0.1) and eroded 2 pixels so the silhouette, where the path tracer's antialiasing mixes in what lies behind, is left out (`concordia_tests::object_mask`; at least 400 pixels an object). `mirror_reflection_matches_path_traced` judges the mirror against 0.05, `glossy_reflection_matches_path_traced` the ball and the block against 0.08, each view on its tracing path, through the known-gap file's new `mirror` and `glossy` bars (`<view>:<object>` names). `m9_reflection_references_are_quiet_enough` traces the blessing's second seed and requires the reference's own noise over each object to be at most half its bar.
- **References re-blessed (on Vulkan, RTX 3090; re-bless on the M3 Pro at review):** `m9_gallery_eye` and `m9_gallery_iso` at **16,384 samples** (were 4,096): at 4,096 the mirror's own noise was 0.0258, over half its bar. Now: whole-frame noise 0.0131 / 0.0134; over the mirror 0.0169 / 0.0159, the ball 0.0110 / 0.0120, the block 0.0137 / 0.0124; traced in 19.8 s / 13.9 s with the firefly cap at 10; the probes' baseline 0.1147 / 0.0862 (was 0.1153 / 0.0869).
- **Reflection fixes** (each measured on the mirror with hardware RT, eye / iso, from 0.239 / 0.245):
  - **Grain:** a mirror's rays meet one card texel each, so the cards' radiosity noise (4 rays a texel) showed as speckle the diffuse gather averages away. Reflection hits now average their card's texels within 2 that hold a surface at the hit's depth (`card_light_around`; `GatherSettings::hit_texels`, push word 13 of `TracePush`). The speckle is gone; 0.235 / 0.243.
  - **Hit lighting from the radiance cache:** the cards' radiosity falls far short where bounce light dominates (the floor in the red block's shadow: 21 of 255 in the `surface_cache` view against the reference's 63). Where the cache covers a hit, its indirect irradiance is the larger of the card's radiosity and the cache's irradiance facing the hit's normal (`TracePush::hit_cache`, the cache's `albedo` and radiosity's `indirect` textures in `TraceScene`). Taking the cache's alone lost light at contact (the block's side went black: 0.252 / 0.127); the larger of the two gives 0.226 / 0.120. Diffuse gathers are unchanged.
  - **Upsampling:** the forward pass read the half-resolution reflections nearest-texel, in 2 × 2 blocks; it now blends the four texels round each pixel, weighted by how near their view distance is (`screen_reflection`); 0.225 / 0.117.
  - **The medium tier indoors:** with no traced reflections and no environment, a mirror's specular was black (FLIP 0.79 / 0.74 masked). The specular now reads the screen gather's irradiance / π (the mean light round the surface) where there is no environment; 0.278 / 0.309. Probe GI and scenes with an environment are unchanged.
- **Measurements** (mean FLIP over the object; bar: mirror 0.05, glossy 0.08):

  | View : object | hardware RT | ray tracing masked |
  |---|---|---|
  | gallery eye : mirror | 0.2254 (gap) | 0.2778 (gap) |
  | gallery iso : mirror | 0.1167 (gap) | 0.3092 (gap) |
  | gallery eye : glossy ball | 0.0370 | 0.0799 |
  | gallery iso : glossy ball | 0.0300 | 0.0566 |
  | gallery eye : coated block | 0.0608 | 0.0653 |
  | gallery iso : coated block | 0.0467 | 0.0483 |

  Before the fixes, glossy with hardware RT measured 0.042 / 0.041 (ball) and 0.066 / 0.058 (block) after the grain fix, and masked 0.127 / 0.104 (ball) and 0.131 / 0.168 (block), all over the bar. The masked eye ball passes by 0.0001.
- **Known gaps (M7 7.0d):** the mirror in both views on both paths. With hardware RT the reflected south wall (behind the eye camera) is about 25% too dark: there the radiance cache doesn't cover the hits, so they keep the cards' radiosity, which is short (the wall reads 81 of 255 in the `surface_cache` view against the path tracer's 93 and the lit image's 96). Reflected objects show no specular highlights (hits are lit from the cards, diffuse only; hit shading is the epic tier's, not built). Masked, the medium tier traces no reflections (9.9b), so the mirror shows a blur of the gathered light, not an image.
- **9.6c's gate after these changes** (they reach `gi_only` through the specular): indirect with hardware RT atrium 0.1436 / 0.1385, dark room 0.1397 / 0.1469, door 0.0400 / 0.0346, gallery 0.0780 / 0.0806; masked atrium 0.5464 / 0.4562, dark room 0.1432 / 0.1566, door 0.0389 / 0.0333, gallery 0.1008 / 0.1282 (the gallery eye up from 0.094: the medium tier's new specular); contact, dark room 0.0199 and gallery −0.0216 with hardware RT, 0.0042 and 0.0087 masked. Every gap is within its record; no record changed.
- **Tests (first):** `masked_flip_scores_only_the_masked_pixels` and `masked_flip_refuses_an_empty_or_misfit_mask` (`concordia-testkit`; failed against a stub that scored the whole image); `a_material_is_found_by_its_roughness_and_metallic`, `erosion_drops_the_border_and_the_image_edge`, `masks_unite_and_draw` (`concordia-tests`; a mask ignoring metallic and an erosion that kept the border each failed one); `mirror_reflection_matches_path_traced` and `glossy_reflection_matches_path_traced` (failed as above before the fixes); `m9_reflection_references_are_quiet_enough` (failed on the 4,096-sample references, 0.0258 against 0.025); `m9_quality_gaps_name_gate_views` now checks each bar's views.
- **Test log (Vulkan, RTX 3090, 2026-11-29):** `concordia-render` in full before the rebase on 9.8a2 and 9.9c: 541 run, 540 passed, 3 skipped; `pass_timer_overhead_under_2_percent` failed under the shared GPU (perf mode +6.9–11%; see below for the re-run). M9's quality gate (all but the two measurement tests) with hardware RT and masked: 10 run, 9 passed each, the mirror test failing before its gaps were recorded. After the rebase on 9.8a2 and 9.9c: the renderer's `reflect|photon|gather|coat|haze` tests 45/45; `pass_timer_overhead_under_2_percent` passed alone (flaky on its first try); `concordia-testkit` in full with `concordia-tests`' object-mask, known-gap, gaps-file, reflection and `repo_hygiene` tests 97/97 (hardware RT); the two comparisons masked 2/2, every value identical to the run before. `cargo fmt --check` and clippy `-D warnings` (`concordia-render`, `concordia-testkit`, `concordia-tests`, all targets) clean. Not run: `m9_probe_gi_baselines` and `m9_photon_and_probe_measurements_on_m4_scenes` (Linux's `urn.glb` hash, M7 N4).
- **Differs from the plan:** the comparisons score objects in the gallery's full-light references rather than reflection-only references; the gallery's references were re-blessed at 16,384 samples for it.
- **Follow-up (fast tests for the fixes, `concordia-render`):** `medium_tier_metal_without_environment_reflects_the_gathered_light` (a metal floor on the medium tier with no environment shows exposure × gathered irradiance / π × the split-sum reflectance within 5%; with the medium-tier fix reverted it showed 0), `probe_gi_metal_without_environment_stays_unlit_by_reflections` and `medium_tier_metal_with_an_environment_reflects_the_environment` (doubling the gathered light leaves the floor within one level): both passed with the fix reverted, so they pin what it leaves alone. `reflection_furnace_test_no_energy_gain` (in the furnace room the floor's first lobe reflects Le / (1 − ρ) = 2 within 10% and never over 5% above; with the hits' cache term scaled by 1.5 it read 2.49 and failed). The furnace, energy and leak tests (`gi_furnace_test_no_energy_gain` for Photon and the probes, `card_lighting_furnace_has_no_energy_gain`, `no_light_leaks_through_20cm_walls`, `gi_light_leak_test_thin_wall`) pass with the larger-of hit lighting.

**9.9c: the radiance cache view mode** (2026-11-29).
- **View mode** `radiance_cache` (`ViewMode`, `forward.slang` mode 30; the editor's View menu as "GI Radiance Cache"): what 9.6c's radiance cache holds. At each pixel's prepass surface, the irradiance the cache's probes hold facing its normal (`radiance_cache.slang`'s new `cache_irradiance`, the cascade blend `cache_radiance` now reads through: finest first, blended across each cascade's outer cell), / π and exposed, as `screen_gather` shows a white surface. The hue says which cascade the light comes from: each cascade's share of the blend tints it (luminance-1 tints, so brightness stays the cache's light: warm the fine cascade, cool the coarse one), so the blend between them shows as a gradient; magenta where neither covers the surface, black where nothing was drawn. It is a fourth `GiView` (`gi_view.slang` mode 3, push word 10 = the cache's table + 1), drawn by 9.9b's `gi.view` pass at half resolution and shown through the frame block's `gi_view` row.
- **Without Photon or without the cache:** black, as 9.9b's Photon views are under other GI: probe GI and GI off draw no view, and Photon with `PhotonSettings::radiance` `None` adds no `gi.view` for this mode.
- **Tests (first):** `radiance_cache_view_shows_the_light_it_holds_and_each_cascade` (a 200 m floor under a glowing ceiling, seen along it from 1.5 m: the floor 3 m away is lit and warm, 16 m away about as bright and cool, 32 m away magenta) and `view_modes_render_goldens` gaining the mode (the room's floor lit and not magenta, plus its golden) failed against the variant with no view behind it (black); `radiance_cache_view_is_black_without_the_cache` (Photon without the cache, and probes: black at the floor's three points, no `gi.view`) guards the fallback and passed from the start, as a black stub does. The `capture_screenshot` schema snapshot gains the mode; the editor's view-mode test counts 31 (failed at 30 before the menu listed it, and `tsc`'s `VIEW_MODES_MATCH_THE_ENGINE` failed until `just editor-schemas` regenerated the types).
- **Golden blessed (on Vulkan, RTX 3090, as 9.9b's):** `tests/golden/m9_views/radiance_cache.png`, copied from the missing-golden output after checking it by eye (the room lies inside the fine cascade, so it is warm throughout; the box's top, facing an empty sky, is dark). The tolerance stays the suite's 0.02; the other five `m9_views` goldens pass unchanged. Re-bless all six on Metal (the M3 Pro) at review.
- **Left for later:** the tech artist's `concordia-tune-gi` skill and prompt don't name the new view yet (they would change the studio sync snapshots); a follow-up can add it.
- **Test log** (Vulkan, RTX 3090, strict validation, through `cgate`, on main at 22237284): `concordia-render` full suite 552/552 passed, 3 skipped (`#[ignore]` timing runs); `concordia-tests` `studio_sync` 6/6 (the three `m3s_studio_sync` tests passed alone, 1–2 s, after timing out at nextest's 2-minute default in a run that was building the workspace binaries; `.config/nextest.toml`'s longer limit names `m3_…` modules, not `m3s_…`); `repo_hygiene` 40/40; editor `pnpm lint` clean and `pnpm test` 142/142 after `just editor-schemas`; `cargo fmt --check` and clippy `-D warnings` clean.

**9.8a2: the froxel fog volume** (2026-11-29; P5's fog half, P7).
- **The medium is a component, the volume a setting:** `concordia_render_types::Fog` (reflected, `Lighting`; the world's first one, no `Transform` needed): `density` (extinction per metre at `base_height`), `albedo`, `anisotropy` (Henyey–Greenstein), `height_falloff` (0: homogeneous); `validate`, `extinction_at`, closed-form `optical_depth` and its inverse `distance_for_depth`, `transmittance`, `phase`. `concordia-shaders`' `fog_medium.slang` is its shader twin, shared by both renderers as `material.slang` is. `[render.fog]` (`FogSettings`: `enabled`, `grid` 160 × 90 × 64, `max_distance` 100 m) says how it is rendered; `render.set_fog {enabled?, grid?, max_distance?}` changes it for the session (`Renderer::set_fog`, `RenderModule::with_fog`).
- **The renderer** (`concordia_render::fog`): two persistent `Rgba16Float` 3D textures the size of the grid; froxels split the view evenly across and down and by the square of view depth (`depth_at`, `depth_coord`). `fog.inject` (`fog.slang`, `import forward`): per froxel centre, the sun through VSM or the cascades (as the forward pass chooses) and the clustered lights through their local virtual shadow maps, × the phase toward the camera. `fog.integrate`: per column, front to back, each slice's scattering in closed form along its centre ray (albedo × light × (1 − e^−τ), τ the medium's optical depth over the slice: exact for height fog where the light is constant over the slice; Hillaire 2015's energy-conserving form) and the transmittance so far, stored at each slice's far side. Both run after the VSM and GI passes, before the forward pass, which samples the integrated volume (`fog_volume.slang`: `fog_at`, `fog_apply`, `fog_apply_far`; the frame block's new `fog` row holds the parameter block + 1). Drawn surfaces take their **transmittance in closed form along their own pixel's ray** (`fog_transmittance_to`) and the scattered light from the volume; the sky takes the volume's last slice. Lit view only; lit, unlit and blended (premultiplied: the fog's light × coverage) surfaces. Cards capture unfogged. The light clusters' barrier now also covers compute.
- **The path tracer** (the oracle): `Scene::fog` (`SceneBuilder::fog`, `scene_from_world` reads the first `Fog`). On camera segments (bounce 0, cut-outs included) the path is attenuated by the closed-form transmittance and gains single scattering from one point drawn by optical depth over the segment, lit by the sun and the punctual lights through geometry; CPU (`through_fog`) and GPU (`pathtrace.slang`, the header's rows 14–15) step for step. `arriving` and `toward_size` are now shared shader functions (direct light uses them too). An indirect render (9.6c's `LightPaths::Indirect`) leaves the lights' single scattering out on the camera's segment as it leaves out the first surface's direct light (its random numbers still drawn), and keeps the transmittance.
- **The GPU path tracer on Vulkan:** this step first made the kernel build on Vulkan (bindless indices behind Slang properties in `Ctx`, the tests on `CONCORDIA_BACKEND`'s device); 9.8a1 merged the same fix first, so on rebase main's version was kept and the fog fields were added to it. Fog's scattering point now takes its shadow from 9.8a1's `transmittance` (generalized as `transmittance_from(origin, p, …)` on both backends), so a blended surface between the fog and a light lets 1 − alpha through, as it does for surfaces.
- **The model (both renderers):** the fog sits between the camera and what it sees. Lights reach it unattenuated by it (geometry shadows them), surfaces are lit unattenuated, indirect paths, the sky and emissive surfaces don't meet it and don't light it (9.8b adds the sky and Photon). The camera's clear color isn't fogged; beyond `max_distance` the scattered light stops (transmittance keeps falling for surfaces).
- **Decisions:** (1) the medium is a scene component (like `Environment`), so scenes carry their fog and `capture.reference` traces it with no extra parameters; P7's manifest holds only how it renders. (2) No jitter or temporal reprojection of the volume: a still camera gives identical frames, and the stability test passes without it (deferred until a scene shows aliasing; Wronski's jitter + history is the next step). (3) Per-pixel closed-form transmittance rather than the volume's: interpolating e^−τ between froxel columns was 10% off at τ ≈ 5 in steep height fog (first run of the Beer–Lambert test).
- **Translucent surfaces (9.8a1's seam):** blended fragments leave `shade_pixel` through `finish(blend, …)`; the lit and unlit paths hand them through `fogged` first with coverage = alpha (`fog_apply`: premultiplied color × the closed-form transmittance + the volume's scattered light × coverage, at `i.world`), so 9.8a1's sorted pass is fogged with no further wiring. Blending that over the fogged frame behind is exact for single scattering (S(0..wall) = S(0..panel) + T(panel) S(panel..wall)), which `fog_applies_to_translucent_surfaces` checks. Debug views stay unfogged.
- **Tests (first, failing for the stated reason):** render-types `tests/fog.rs` (7: validation naming the field, extinction with height, optical depth against quadrature, depth to infinity, Beer–Lambert, the inverse, the phase function normalized; against stubs returning zeros they failed; the quadrature test was itself wrong at first, summing 200 000 f32 terms, and now sums in f64). Pathtrace `tests/fog.rs` (failing to build before `SceneBuilder::fog` existed): `traced_fog_attenuates_by_beer_lambert` (within 0.5%), `traced_single_scatter_from_the_sun_is_the_closed_form` (1%), `traced_single_scatter_is_shadowed_by_geometry` (2%), `traced_single_scatter_from_a_point_light_matches_the_integral` (3%), `fog_is_validated_and_absent_fog_changes_nothing`, `gpu_and_cpu_trace_fog_alike` (its first form compared means at 2% on a noisy 256-sample image, where two CPU seeds already differ by 2.2%; it now uses one indirect bounce and allows three times the seeds' difference + 0.5%); `world.rs` `the_worlds_fog_becomes_the_scenes`. Renderer `tests/fog.rs` (device code first, tested after, the M4 rule): `fog_transmittance_matches_beer_lambert` (perspective and orthographic, homogeneous and height fog; 1.5% plus one 8-bit step), `fog_inscatter_matches_path_traced_single_scatter` (sun shadowed by a plate, through CSM and VSM, and a point light, against the CPU tracer at 512 samples: image mean within 6%, each 8 × 8 block within 12%), `fog_inscatter_is_shadowed`, `fog_is_stable_under_camera_motion` (2 cm a frame over 10 frames: second difference per pixel ≤ 0.03, mean step ≤ 1%), `fog_applies_to_translucent_surfaces` (added after 9.8a1 merged; device code first, tested after: an α 0.4 panel equals 0.4 × the opaque panel + 0.6 × no panel over its inside, within 2% plus two 8-bit steps), `no_fog_leaves_frames_unchanged` (no `Fog`, zero density, `[render.fog]` off: identical bytes, no fog pass), `fog_settings_are_validated`; froxel unit tests (depth coordinates, froxel points on the pixel rays); `concordia-app` `fog_setting_parses_and_rejects_bad_values`. The first runs failed the Beer–Lambert test (decision 3; its tolerance first ignored 8-bit quantization at dark pixels, fixed deliberately) and a block of the scattering test where the point light sat inside the view (froxels can't hold its 1/d² peak between centres; the light now sits just outside the view, as recorded).
- **Measured (RTX 3090, Vulkan, strict validation):** Beer–Lambert worst relative error 1.23% where the wall shows above 0.05; scattering against the path tracer: means 1.2% low (CSM and VSM), FLIP mean 0.039 / p99 0.087 (CSM), 0.027 / 0.055 (VSM); stability: worst second difference 0.0056 (CSM) / 0.0049 (VSM), worst mean step 0.15% / 0.14%. Pass timings not recorded (perf waits for M7 7.0b, P4).
- **Not done here:** translucent surfaces shadowing the fog in the renderer (shadow maps hold opaque casters only, as 9.8a1 records; the tracer lets 1 − alpha through, so a scene with a blended caster lit through fog differs there); the fog hall's `Fog` and its re-blessed reference (the scene and references are 9.0b6's, blessed after the author's review; adding fog to it changes them); froxel jitter and history; the sky and Photon lighting the fog (9.8b); fogged clear color; Metal runs of the new shaders (written for both; run on Vulkan only here).
- **Known gaps:** none; every case meets its bar, so nothing uses `known_gap.rs`. No fog cost bar exists in the plan; pass timings are not asserted (now readable through 9.9b's per-pass stats as `fog.inject` / `fog.integrate`).
- **Test log (2026-11-29, Vulkan, RTX 3090, strict validation, on main at #227):** `concordia-render` full suite 550 run, 550 passed, 3 skipped (the `#[ignore]` timing runs `occluded_city_timings`, `fence_yard_temporal_timings`, `meshlet_path_timings`); its fog tests 8/8 (translucent: worst absolute error 0.0035). `concordia-render-types`, `concordia-pathtrace`, `concordia-app`: 158 run, 158 passed, 1 skipped (`traversal_speed`, ignored timing); `m2_scripting_example_spawns_and_runs_its_wanderers` needs `just wasm`'s output in the worktree. `concordia-tests` `repo_hygiene`: 40/40. `cargo fmt --check`, `cargo clippy -D warnings` on render-types, pathtrace, render, app and shaders: clean. `just editor-schemas`: `Fog` and `render.set_fog`'s params and result added.

**9.6c: the radiance cache and the path-traced indirect comparison** (2026-11-29).
- **Radiance cache (P2):** M4's probe volume, driven frame by frame, moved out of `ProbeTechnique` into `gi::probe_volume::ProbeVolume` (lattice from the camera, warm-up on reset, light events, relocation), so probe GI and Photon run the same code. `gi::photon::radiance_cache::RadianceCache` runs two cascades of it round the camera over its own proxy scene and mean looks: the finer one near the camera (0.5 m, 32 × 16 × 32 probes, 128 rays) inside the probes' usual coarse one, as passes `gi.cache0/1.{trace,blend,finish}` before the gather. The diffuse gather stops a ray at 1 m where the cache covers its end (`radiance_cache.slang`'s `cache_covers`) and reads the probes there in place of tracing on (`cache_radiance`: the irradiance facing the ray / π, finest cascade first, blended across each cascade's outer cell). Reflections still trace. It is on by default (`PhotonSettings::radiance`); probe GI is unchanged and stays the low tier.
- **Probe buffers in GPU memory:** the probes' states, rays and irradiance and distance atlases were CPU-visible (`Upload`) memory; with a second volume they spilled out of the device-local window and a frame with the cache took 0.77 s on the RTX 3090. They are now GPU memory (`Slot::gpu`, zeroed by a copy on reset): 9 ms (6 ms without the cache).
- **Indirect only:** `LightPaths::Indirect` in the path tracer (both backends; `capture.reference` `light: "indirect"`, reference files' `indirect: true`) leaves out the first surface's punctual and sun light and emission, and camera misses are black; the renderer's `gi_only` view (9.9b's; unlit surfaces and the background are now black in it, as in the path tracer's) is what it is compared with; 9.8a1's blended pixels keep skipping gathered light and reflections. Eight indirect references (atrium, dark room, door, gallery; eye and iso), blessed on the RTX 3090 with the firefly cap at 10: the gallery's at 16,384 samples (4,096 left noise 0.024 over its 0.02 limit), the others at their full views' counts; 6–20 s each.
- **Measurements** (mean FLIP against the path tracer; Vulkan, RTX 3090; Photon after 64 frames). Indirect only:

  | View | Photon, hardware RT | probes, hardware RT | Photon, RT masked | probes, RT masked |
  |---|---|---|---|---|
  | atrium eye / iso | 0.136 / 0.136 | 0.152 / 0.191 | 0.541 / 0.453 | 0.159 / 0.193 |
  | dark room eye / iso | 0.148 / 0.154 | 0.152 / 0.127 | 0.157 / 0.167 | 0.181 / 0.152 |
  | door eye / iso | **0.036 / 0.031** | 0.068 / 0.052 | **0.035 / 0.031** | 0.062 / 0.048 |
  | gallery eye / iso | **0.079** / 0.085 | 0.137 / 0.102 | 0.094 / 0.126 | 0.144 / 0.120 |

  Full frame: atrium 0.128 / 0.131 (probes 0.143 / 0.187), dark room 0.140 / 0.150 (0.145 / 0.123), door 0.036 / 0.032 (0.068 / 0.053), gallery 0.065 / 0.071 (0.116 / 0.086) with hardware RT; masked, atrium 0.529 / 0.443 (0.146 / 0.188), dark room 0.149 / 0.163 (0.175 / 0.149), door 0.035 / 0.031 (0.063 / 0.050), gallery 0.077 / 0.106 (0.122 / 0.101). The probes' Vulkan numbers agree with 9.0b6's Metal baselines within 0.01–0.03. Without the cache Photon scored 0.60 / 0.66 (atrium), 0.62 / 0.63 (dark room), 0.069 / 0.062 (door) and 0.197 (gallery eye) indirect with hardware RT, so long rays reaching the probes is most of Photon's agreement so far.
- **Tests (first):** `long_rays_end_in_the_radiance_cache_without_losing_light` (a 10 m dark hall lit by a glowing panel at its far end: the floor 7 m away gathers within 20% of a radiosity solution of the hall, 3.35 lux: 3.57 with the cache, 1.01 tracing on, about the panel's direct 1.05 alone), `the_radiance_cache_lowers_the_gathers_noise` (after 6 frames, neighbouring texels differ under 0.7 × as much); with the gather's cache word forced to 0 both fail (1.01 against 3.35; equal grain). `gi_only_view_leaves_out_the_lights_emission_and_background`; `indirect_light_leaves_out_the_lights_at_the_first_surface` and `indirect_light_keeps_the_sky_and_emitters_lighting_the_first_surface` (CPU and GPU); `capture_reference_may_trace_indirect_light_only`; `a_reference_file_may_hold_indirect_light_only`; `m9_indirect_references_are_blessed` (failed until the references were blessed), `photon_gi_matches_path_traced_indirect`, `photon_beats_ddgi_on_contact_gi`, `m9_photon_and_probe_measurements` and `…_on_m4_scenes`.
- **Every view is checked; the misses are known gaps owned by M7 7.0d** (the author's decision, 2026-11-29). `tests/golden/m4_reference/m9_quality_gaps.ron` holds each bar's limit (indirect ≤ 0.08; contact: Photon's FLIP minus the probes' ≤ 0) and, per tracing path, the views that miss it with their measured value and plan step; `concordia_tests::known_gap::judge` passes a view under the limit, holds a known gap to its record + 0.01, fails a gap that regressed, and fails a gap that now meets the limit ("known gap now passes: remove it"). Gaps: indirect with hardware RT, atrium eye / iso, dark room eye / iso and gallery iso; masked, those and gallery eye; contact, the dark room with hardware RT, both views masked. The recorded values are the measurements above, from the run before rebasing on 9.9b; the gate hasn't been re-run under the known-gap mechanism yet (the author chose to run it after the test shader cache lands, which makes GPU tests several times faster). Tests first: `a_view_without_a_gap_passes_under_the_limit`, `a_view_without_a_gap_over_the_limit_fails`, `a_known_gap_within_its_margin_passes_and_says_so`, `a_known_gap_that_regressed_fails`, `a_known_gap_that_now_meets_the_limit_fails`, `a_value_that_is_not_a_number_fails`, `a_gaps_file_parses_and_refuses_a_bad_margin` (the gap and over-limit cases failed against a stub that passed everything); each of four mutants of `judge` (no regression bound, no margin, an unexpected pass accepted, a no-gap miss accepted) fails at least one. `m9_quality_gaps_name_gate_views` keeps the file to real views. The measurement test's Photon sanity bound is 0.5 with hardware RT and 0.6 masked (the atrium).
- **Test log:** Vulkan (RTX 3090), 2026-11-29, under the shared build gate. Before rebasing on 9.9b: `concordia-render` 531 of 532 (the capture schema snapshot, since moot: the indirect view became 9.9b's `gi_only`), `concordia-pathtrace` and `concordia-testkit` 87/87, `concordia-tests`' m9, gi, photon, reference and `m1_mcp_screenshot` modules 64 of 66 with hardware RT. After: the known-gap tests, `repo_hygiene` and the gaps file 48/48; the renderer's photon, gather, capture, view-mode, tier and translucency tests 68 of 69, then 69 (below); the editor's lint, 142 unit tests and generated types (`just editor-schemas` adds `capture.reference`'s `light`); clippy clean on the four crates. `m9_probe_gi_baselines` and `m9_photon_and_probe_measurements_on_m4_scenes` fail on Linux because `cornell_spell`'s `gen.restore` rejects `assets/urn.glb` (its hash differs from the macOS recording; M7's N4 item, failing on main too).
- **9.9b's view goldens re-blessed (on Vulkan, RTX 3090, as 9.9b blessed them: copied from the missing-golden output):** `tests/golden/m9_views/{screen_gather,gi_only}.png`. The cache is the whole change: against 9.9b's images (FLIP 0.131 and 0.087) the floor gathers 3.3× as much (`gi_only` mean 3.0 → 12.8 of 255, `screen_gather` 7.5 → 24.9), the walls and box about 15% more, still smooth (neighbouring texels differ as before), with the same black pixels and the same brightest one; the bounce light Photon's own tracing lost, as in the dark hall. The tolerance stays the suite's 0.02. All five `m9_views` goldens still want re-blessing on Metal (the M3 Pro) at review.
- **Differs from the refinement:** the cache's first test compared it with Photon tracing every ray on; that baseline loses the hall's bounce light (the cards' radiosity doesn't carry it 7 m in 60 frames), so the test compares with the hall's radiosity instead. The nextest limit for `m9_quality` is 40 minutes (Photon settles 64 frames a view).
**9.9b: GI tiers, GI's view modes, per-pass stats and the tech artist's GI tools** (2026-11-29).
- **Tiers:** `gi::GiTier` (`low`, `medium`, `high`, `epic`) in `[render] gi_tier` and `render.set_gi` `tier` (omitted: kept; unset: the device's default, `high` with hardware ray tracing, `medium` where Photon runs (bindless, 3D textures), else `low`). `gi::tier::resolve` turns technique, tier and caps into what runs: `low` is probe GI; `medium` is Photon on the distance-field tracer with no traced reflections (none of 9.7c's per-lobe gathers; the environment's prefiltered light, `PhotonSettings::for_tier`, `Tracing::Software`); `high` is Photon with hardware ray queries where accelerated and traced reflections; `epic` runs as `high`, because hit shading isn't built. A tier the device can't run falls back. `render.stats` `gi` reports `tier`, `requested_tier` and `tier_reason`. `probes` with a tier other than low runs probes and says so. `GiState::set` takes the device's caps and rebuilds the technique only when the resolved technique or tier changes.
- **View modes** (`ViewMode`): `surface_cache` (the cards' lit radiance under each pixel, exposed; magenta where no card covers the surface), `cards` (one colour per card; dark grey for none), `distance_fields` (the global field traced from the camera, coloured by normal), `screen_gather` (the diffuse irradiance each pixel gathers, from Photon or the probes, as a white surface shows it) and `gi_only` (indirect light only). For the first three, Photon adds `gi.view` (`gi::photon::view::ViewPass`, `gi_view.slang`, half resolution, after the gathers), and the forward pass shows its texture through a new last frame-block row (`gi_view`). The other two are branches in `fs`. **No `radiance_cache` mode:** the radiance cache is 9.6c's and doesn't exist yet. There are no screen probes either: 9.6b built a per-pixel gather, so the mode is `screen_gather`.
- **Shared, not copied:** the prepass-surface helpers (with 9.7c's `lobes_at` and `lobe_of`, after the rebase onto it) moved from `gather.slang` into a `gi_screen.slang` module; the frame block keeps 9.7c's `lobes` row and adds `gi_view` after it. `card_cache.slang`'s lookup is now `card_find` (card and texel), which `card_lookup` wraps. `gather::screen_rows` builds the parameter rows both passes read.
- **Per-pass stats:** `capture::add_capture` returns the passes it adds, so `gi.passes` names every Photon pass (`gi.sdf`, `gi.capture`, `gi.card_light`, `gi.card_radiosity`, `gi.gather`, `gi.reflect` and 9.7c's `gi.reflect_second` and `gi.reflect_haze`, `gi.view`), not just `gi.sdf`. Under perf mode each one is timed on its own in `render.stats` `passes`, so the timings are not duplicated.
- **Studio:** the tech artist gains `render_set_gi` (now 45 tools) and preloads the new `concordia-tune-gi` skill (tiers, the five views, the GI report, timing passes). Its prompt names the tool and the views. The M3 fixture's copies are updated, as are the studio and gate sync snapshots.
- **Tests (first, where the code allowed):**
  - `gi_tier_default_follows_the_caps`, `a_tier_the_device_cannot_run_falls_back_and_says_why`, `each_setting_resolves_to_a_technique_and_tier` and `tier_names_parse_and_bad_ones_are_refused` failed against a stub that returned the asked tier.
  - `gi_tier_parses_and_rejects_bad_names` (`concordia-app`) failed to compile with no field. `render_set_gi_selects_a_tier_and_validates` (bad tier refused at `/tier`) failed with "unknown field tier".
  - `view_modes_render_goldens` (a lit room of boxes at tier medium, plus structural checks: distinct cards, the field's up normal on the floor, a lit unmagenta cache, gathered light, `gi_only` darker than lit). It first failed because everything was black at the default camera's sunny exposure, so the scene now has a sun; then it failed on the missing goldens.
  - `photon_passes_are_each_reported_and_timed`: dropping `note_passes` fails it with only `gi.sdf` reported.
  - `render_stats_report_the_tier_asked_for_and_the_one_that_ran`.
  - `tech_artist_can_tune_gi_over_mcp` (`concordia-mcp`, scripted calls in the tech artist's scope). It first failed on the test's own order: it read `gi.passes` after a `gi_only` capture, which runs no `gi.view`, so a Photon view is now captured last.
  - The skill tests: `tune_gi_skill_examples_are_real_params_and_show_every_tier_and_view` and `tech_artist_tunes_gi_with_its_tool_and_skill`.
  - `tech_artist_gets_render_set_gi_under_budget` (`concordia-mcp` `role_tool_budget`, ADR-0073), written after the roster change, so it passed on first run.
  - **Test log (2026-11-29, Vulkan, RTX 3090, after the rebase onto 9.7c):** `concordia-render` full suite 533 run, 532 passed, 3 skipped; the one failure was the `capture_screenshot` schema snapshot (the five new view modes), reviewed and accepted, after which `--test capture` passed 22/22. `concordia-app`, `concordia-studio`, `concordia-mcp`, `concordia-cli`: 406 run, 404 passed; `perf_run_writes_a_report_and_exits_by_its_verdict` passed when re-run alone (load), and `m2_scripting_example_spawns_and_runs_its_wanderers` passed once the worktree had `just wasm`'s output. `concordia-tests` `studio_sync` 6/6 (the `m3_fixture_agents_and_skills` and `m3s_agents_and_skills` snapshots gain `render_set_gi` and `concordia-tune-gi`; the first runs timed out while the tests built the workspace binaries, then passed). Clippy `-D warnings` is clean for `concordia-render`, `concordia-app`, `concordia-studio`, `concordia-mcp`, `concordia-cli` and `concordia-tests`. `just editor-schemas` regenerated the `capture.screenshot`, `viewport.overlays`, `render.set_gi` and `render.stats` types; the editor's View menu lists the five new modes (`VIEW_MODES_MATCH_THE_ENGINE`), and `pnpm lint` and `pnpm test` (142) pass. **After the rebase onto 9.8a1:** `concordia-render` full suite 537 run, 536 passed, 3 skipped; `warm_frames_reuse_their_gpu_memory_instead_of_allocating` failed under load and passed alone, with 9.8a1's `translucent_*` tests, `taa_reactive_mask_prevents_translucent_smearing` and the 9.9b render tests (15/15). Blended pixels still skip the screen gather and traced reflections (9.8a1's `g_screen_gi`), and the medium tier, with no reflections gathers, leaves `gi.w` at 0.
- **Goldens blessed (on Vulkan, RTX 3090):** `tests/golden/m9_views/{surface_cache,cards,distance_fields,screen_gather,gi_only}.png` (default tolerance mean 0.02, p99 0.3). `just bless` runs only on Metal, so they were copied from the missing-golden output (`CONCORDIA_GOLDEN_KEEP=1`); re-bless them on Metal at review.
- **Per-tier timings (P4: measured, not asserted):** the test room at 1280 × 720, release build, RTX 3090, mean GPU ms of 20 settled frames. The GPU was shared with three other builds, so these are indicative. Low (probes, default volume): about 96 ms (`gi.blend` 58, `gi.trace` 23, `gi.finish` 15). Medium and high were re-measured after the rebase onto 9.7c and 9.8a1 (`photon_passes_are_each_reported_and_timed` with its size raised to 1280 × 720 and 40 frames for the run, the last 20 averaged; GPU shared with other agents' runs). Medium: about 11.0 ms (`gi.card_radiosity` 4.1, `gi.gather` 6.8, `gi.card_light` 0.07). High: about 175.6 ms, of which the three reflections gathers take 171 ms on hardware ray queries (`gi.reflect` 98.1, `gi.reflect_second` 35.5, `gi.reflect_haze` 37.4) against `gi.gather`'s 0.4 ms; before 9.7c, with one reflections gather, high was about 110 ms (`gi.reflect` 105). The room has no second or hazy closures, so `gi.reflect_second` and `gi.reflect_haze` spend about 36 ms each on pixels that skip their rays: a cost 9.7c's gathers pay even where no surface has the lobe. That and the first lobe's cost are worth investigating before the budgets are written (M7 7.0b). `each_tier_stays_within_its_budget_on_reference` waits for those budgets.
- **Decisions:** medium's reflections are the environment's prefiltered light (probe reflections, no traced `gi.reflect`), so medium runs without ray queries; epic selects the high path until hit shading exists; `gi.view` renders at half resolution (a debug view, not a shipping pass); the radiance cache view is left out until 9.6c; the goldens are blessed on Vulkan only. The tech artist gets the existing `render_set_gi` rather than a new tool, keeping it at 45 tools, under the ADR-0073 budget (`tech_artist_gets_render_set_gi_under_budget`).
- **Differs from the refinement:** the tier lives in `[render] gi_tier` beside `gi`, as P7 says, rather than in `gi` itself. The gate scenes weren't used for the views; the tests use their own small scenes.

**9.8a1: the sorted translucent forward pass** (2026-11-29; the translucency half of 9.8a).
- **What was there:** the refinement's "translucency: none" was too strong. M1 already drew `AlphaMode::Blend` after the opaque draws, back to front by their bounds' view depth, with the material program premultiplied by its alpha, lit like everything else, before the temporal resolve with HDR alpha as the reactive mask (M4 4.6, `taa_reactive_mask_prevents_translucent_smearing`). This step tests that pass as 9.8a's, and fixes what was wrong around it.
- **The oracle (`concordia-pathtrace`):** a blended surface was met with probability alpha *and* shaded premultiplied, so it showed alpha² × itself; it now weighs 1 / alpha when met (`Meet`), on both backends. Shadow rays carry the product of what each surface between lets through (`transmittance`): 1 − alpha past a blended surface, all past a cut-out below its cutoff, none past anything else; an unoccluded ray is 1 without walking, so opaque scenes trace bit for bit as before. The GPU kernel didn't build on Vulkan (Vulkan's pointer rule: `Ctx` held 17 buffer pointers and was spilled); it now holds bindless indices read through Slang properties, and the crate's GPU tests run on `CONCORDIA_BACKEND`'s device (they were Metal-only), so the CPU/GPU cross-checks ran on the RTX 3090 for the first time.
- **VSM pages for translucent surfaces:** marking read only the opaque prepass, so a blended surface with nothing opaque behind it (glass against the sky) found no page and went unshadowed. `forward.prepass_translucent` draws the visible blended draws' depth into a target of their own, and `vsm.mark` marks from both.
- **Photon:** the gather (`gi.z`, `gi.w`) is made from the prepass's opaque surfaces, so a blended pixel read the light gathered for the surface behind it. Blended pixels now skip it (`g_screen_gi`, including 9.7c's per-closure lobes), keeping probe GI and the environment; 9.8b's lighting volume is the real source.
- **Seam for fog (9.8a2):** a blended fragment's premultiplied color leaves `shade_pixel` through `finish(blend, …)` in `forward.slang`; fog for translucent surfaces applies there (color × transmittance + in-scatter × alpha, at `i.world`).
- **Tests (first):** `concordia-pathtrace`'s `a_blended_surface_covers_by_its_alpha` (blended = 0.4 × opaque; the old tracer gave 0.16 ×: 0.423 against 1.057) and `shadow_rays_pass_through_blended_and_cut_out_surfaces` (0.7 under alpha 0.3, 0.35 under two, 1 under a cut-out, 0 under solid masks and opaque; the old tracer gave 0), on the CPU and the GPU's hardware and software traversals. The renderer's `translucent_surfaces_sort_back_to_front` (three panels in four spawn orders give identical bytes, the nearest dominates, and the order flips from the other side; CSM and VSM; passed first: it pins M1's pass), `translucent_pass_matches_path_traced_glass_panel` (alpha 0.35 glass over a dark wall, direct light, 512 spp traced at test time: mean FLIP 0.0109 with the panel against 0.0046 without it, the panel's mean within half a level per channel (88 of 255), under CSM and VSM; against the old tracer it failed at FLIP 0.100, the traced panel 20 levels darker), `translucent_surfaces_receive_vsm_shadows` (a panel before the sky, half under a roof out of view: VSM left it lit, 98 against CSM's 0; now 0 under both) and `translucent_surfaces_skip_the_gather_of_what_is_behind_them` (Photon, a blended panel over a floor lit by a glowing box: 231 against the same panel opaque's 135 before; 0 after).
- **Consumers (`concordia-tests`, Vulkan RTX 3090):** the `m9_`, `m4_`, `m8_`, `m2_lamplight`, `lamplight_`, `canyon`, `reference_blessing`, `m1_mcp_screenshot`, `cloth_golden` and `destruction_golden` modules: 85 of 86 pass, goldens unchanged. `lamplight_showcase` renders `lamplight_town` and `lamplight_street` and only reports their FLIP, so the stale references gate nothing; `m4_lighting_quality`'s and `reference_blessing`'s reference comparisons are Metal-only and return early here. The one failure, `m9_quality::m9_probe_gi_baselines`, fails the same way on main (`cornell_spell`: `gen.restore` makes `urn.glb` (a generated sphere) with a different output hash from the recorded one, on Linux), with identical baselines for the ten M9 views; it is not this step's and is left alone.
- **Not changed, deliberately:** shadow maps hold opaque casters only, so a blended caster still shadows fully where the oracle lets 1 − alpha through (the glass test keeps its panel's shadow out of view); translucent shadows are a later step. Sorting stays per draw by bounds centre (intersecting or nested translucent meshes can sort wrong; order-independent transparency isn't planned). No golden or reference was re-blessed: opaque scenes render and trace as before; `lamplight_street` and `lamplight_town`, whose wisps and snuffers blend, were traced with the old coverage and are stale against the new oracle by those few pixels.

**9.7c: per-closure reflections and the stability metric** (2026-11-29).
- **Lobes target:** when the technique asks (`ScreenInputs::lobes`; Photon does), the prepass also writes `prepass_lobes` (`Rgba16Float`, `prepass_lobes_fs`, every draw path through the same pipelines keyed by lobes): the second closure's octahedral normal and 1 + its roughness (0: one closure), and ±(1 + the haze roughness) of the first of the first two closures with haze (+ the first, − the second; 0: none). The normals target is unchanged.
- **One gather per lobe:** `ReflectionLobe::{First, Second, Haze}`; Photon runs `gi.reflect`, `gi.reflect_second` and `gi.reflect_haze`, the same `Gather` with `GatherSettings::lobe` (push word 7, the lobes target in parameter row 12). Pixels without the lobe skip their rays; 9.7b's filter widens by the lobe's own roughness, compares the lobe's own normals and leaves out neighbours without the lobe. `Prepared::screen_reflection` is per lobe; the frame block gains `lobes` (second, haze).
- **Forward pass:** `ambient` takes the closure's index: closure 0 reads the first lobe, closures 1 and up the second's (a lobe the technique doesn't trace reads the first's), and the haze lobe of the closure the prepass chose reads the haze reflection, each in place of the environment. So a clear coat over a glossy base reflects twice. One-slab materials are bitwise unchanged (the final image's hash over 12 frames of a Photon scene matched main's frame for frame).
- **Stability metric:** `concordia_testkit::flicker::temporal_flicker`: per world point tracked through the frames, the mean |x(t+1) − 2x(t) + x(t−1)| over the mean |x| (smooth, view-dependent change scores near 0, per-frame noise high). `reflections_are_stable_under_camera_motion`: the coated floor (mirror coat over 0.45-rough metal) under a 2 cm/frame strafe for 24 frames after settling, temporal AA off, 64², tracks reprojected onto y = 0 and sampled bilinearly: **0.024**, against **0.19** with the reflections' history off (`floor = 1`). Limit 0.04 (1.7× the measurement, for other backends' noise) and at most half the history-off value.
- **Tests (first):** `clear_coat_reflects_twice` (the coat lobe is the exact mirror image, the base's lobe is traced everywhere and rougher: its mean over the box at most 0.85 × the coat's; measured 3.88 against 5, and the haze lobe's 3.75 against the sharp lobe's 5, and the final image equals exposure × (coat lobe × (F0·A + B) + T² × base lobe × (A + B)) within 5% at every floor pixel away from the box's outline), `haze_lobe_is_traced_on_its_own` (likewise (1 − w) sharp + w haze), `one_slab_material_reads_only_its_first_lobe` (the other lobes are zero, the image is the first lobe's), `rough_base_lobe_is_still_filtered` (a mirror first closure over a 0.6-rough second: the second lobe's noise falls under 30% without leaking past where the lobe ends), `reflections_are_stable_under_camera_motion`, and the testkit's `temporal_flicker` tests. The render tests were written before the code; each was then checked against a mutation: the base reading the coat's lobe fails `clear_coat_reflects_twice` (16,28: 0.047 against 0.068), the base reading the environment and the haze reading its closure's lobe fail it and `haze_lobe_is_traced_on_its_own`, a gather ignoring its lobe fails `haze_lobe_is_traced_on_its_own`.
- **Test log:** Vulkan (RTX 3090), 2026-11-29. The 9.7c tests and their neighbours: 10/10 (`clear_coat_reflects_twice`, `haze_lobe_is_traced_on_its_own`, `one_slab_material_reads_only_its_first_lobe`, `rough_base_lobe_is_still_filtered`, `reflections_are_stable_under_camera_motion` at flicker 0.0242 against 0.189 with history off, `mirror_reflection_shows_the_scene_and_the_sky`, the four `temporal_flicker` tests). `concordia-render` and `concordia-testkit` in full: 560 run, 519 passed, 3 skipped, 41 failed or timed out on the first run; those 41 failed for missing `target/` fixtures (glTF sample assets, Slang) in a fresh worktree and timed out under a machine running five suites at once, and all passed when re-run alone with the fixtures in place (42 run with the filter's extra match, 42 passed). No goldens blessed or re-blessed.
- **Limits:** closures past the second share the second's reflection; a haze lobe on a closure past the second reads its closure's lobe. The path-traced comparisons (`mirror_reflection_matches_path_traced`, `glossy_reflection_matches_path_traced`) are 9.7d, on 9.0b6's gallery references.

**9.0b6: defaults, the gate scenes and baselines** (2026-11-29).
- **Defaults (P8):** `[render] temporal` defaults to `own` and `shadows` to `vsm`; 14 goldens the change moves were re-blessed (cloth, destruction, the M1 and M2 gates, `cornell_spell`, the Lamplight showcase, the canyon temporal set, the M8 quarry and mannequin). The author reviewed them with the references on one page.
- **Scenes (P11):** `examples/m9-photon` holds atrium, dark room, door, gallery and fog hall, built by one shared scene builder (`tests/src/scene_build.rs`); fog hall has geometry and lights only (its fog and screen are 9.8a). `CONCORDIA_CAPS_MASK` (comma-separated caps) masks device features for software-path runs.
- **References:** 640×360, eye and isometric per scene, with the firefly cap at 10 × the exposure's white (9.0c/9.0c2). Samples: gallery 4,096; dark room and door 16,384; atrium and fog hall 65,536. Each view traces in 45 s–12 min on the M3 Pro (the batch, 2 h, ran in the background). **Fog hall's tolerance is 0.125** (noise limit 0.025): at 0.1 it needed 131,072 samples and nearly an hour per view, still only at the limit; its real grading comes with its fog in 9.8a.
- **Baselines (probe GI's mean FLIP against each reference; gate item 1's denominators):**

  | Scene | Metal, hardware RT | Metal, ray tracing masked |
  |---|---|---|
  | atrium eye / iso | 0.143 / 0.178 | 0.146 / 0.188 |
  | dark room eye / iso | 0.145 / 0.123 | 0.175 / 0.149 |
  | door eye / iso | 0.063 / 0.050 | 0.063 / 0.049 |
  | gallery eye / iso | 0.116 / 0.086 | 0.122 / 0.101 |
  | fog hall eye / iso | 0.244 / 0.281 | 0.269 / 0.296 |
  | `cornell_spell` | 0.136 | 0.138 |
  | `iso_arena` | 0.047 | 0.042 |

  Vulkan hardware and software baselines wait for the RTX 3090 runner.
- **Tests:** `default_render_settings_are_taa_and_vsm`, `new_project_template_names_the_defaults`, `m9_scenes_load_headless`, `m9_references_are_blessed`, `every_m9_scene_has_a_tolerance_entry`, `m9_probe_gi_baselines`; all pass with and without masked ray tracing. Per the test tiers (2026-11-29), only these ran before the PR; full regression is M9's end.

**9.0c: the path tracer on ray-tracing hardware, and a firefly cap** (2026-11-29; added while blessing 9.0b6's references).
- **Why:** the gallery's unbiased reference needed 131,072 samples and over an hour, and still failed its noise limit: its noise is fireflies (light reaching the camera off the mirror and the coated block), which fall off slowly with samples. Tracing faster alone wouldn't fix that.
- **Hardware traversal:** the GPU path tracer finds hits with ray queries where the device accelerates them (`Traversal::Hardware`), else with its own BVH, through one `intersect` in the kernel. The acceleration-structure builder moved from the renderer's GI to `concordia_bvh::hardware` (feature `rhi`), shared by probe GI, Photon and the path tracer. On the M3 Pro it is about 5% faster on the gallery (44.1 s against 46.6 s at 4,096 samples).
- **Firefly cap (author's choice: 1,000 cd/m² on the gallery, from an unbiased, 1,000 and 200 comparison):** `Settings::firefly_cap` / `capture.reference` `firefly_cap` / reference files' `firefly_cap` limit each sample of light that came over two or more surfaces; direct light stays exact. At 4,096 samples the gallery's noise falls from 0.049 to 0.019 (under the 0.02 limit) in 45 s, 2.7% darker than unbiased.
- **9.0c2: the cap follows the exposure.** As first built the cap was absolute (cd/m²), and 1,000 erased most bounce light in the sunlit atrium (a sunlit floor is ~16,000 cd/m²): its reference scored FLIP 0.79 against the renderer, against 0.14 unbiased. The cap is now in exposed units (1: the exposure's white), turned into cd/m² per camera. The gallery's 1,000 cd/m² at its exposure (EV 6.5) is 9.2; the M9 references use **10**. Test first: `a_firefly_cap_follows_the_exposure` (every light eight times brighter and the exposure eight times lower gives the same image).
- **Tests (first):** `hardware_and_software_traversal_trace_the_same_image`, `the_tracer_traverses_in_hardware_where_it_is_accelerated`; `a_firefly_cap_leaves_direct_light_exact`, `a_firefly_cap_bounds_each_sample_of_indirect_light`, `gpu_and_cpu_cap_alike`, `a_firefly_cap_is_finite_and_positive`; `capture_reference_may_cap_fireflies`; `a_reference_file_may_cap_fireflies`. Capping light over one surface fails the first two cap tests on each backend; hardware reporting no hits fails the traversal test.

**9.9a: the GI report** (2026-11-29).
- `render.stats` `gi.photon` (`PhotonStats`, from `Technique::photon_stats`, filled by `SurfaceCache::report`): cards with atlas space, captured, lit last frame, atlas texels used and in all, update lag (frames since the longest-waiting captured card was lit), and the entities whose cards are missing (no atlas space in the last plan) or stale (unlit for over `STALE_FRAMES`, 8). Absent for other techniques, so other stats are unchanged. The agents guide and the editor's generated types list it.
- **Tests (first):** `gi_report_names_stale_and_missing_cards` (a room under the fast settings: 36 cards, all captured, none missing or stale, lag ≤ 1; with a 512² atlas and one card lit a frame: fewer cards, the slabs without room named as missing, a lag over 8 and the waiting slabs named as stale; every name parses as an entity id). Not recording missing cards fails it.

**9.7b: the gathers' spatial filter** (2026-11-29).
- `gather_filter` (`gather.slang`): after each gather's resolve (an in-pass barrier between), an edge-aware 5 × 5 blur into a third "display" texture the forward pass reads; the unfiltered pair stays the history, so filtering never feeds back. Weights: screen distance (for reflections out to their lobe's width, roughness / 0.5, so a mirror isn't blurred), the prepass normals' agreement (cos³²) and view distance (within 2% + 2 cm). The gather pass declares both its writes (`add_compute`).
- **Tests (first):** `spatial_filter_lowers_noise_and_keeps_edges` (the filter alone on a CPU-made prepass of a floor and a wall meeting at a column, under ±30% noise and a 10× brightness step: each side's mean within 3%, variance under 30% of the raw, and the pixels by the edge keep their own side's level). Removing the edge weights fails it; blurring reflections regardless of roughness fails `mirror_reflection_shows_the_scene_and_the_sky`. The renderer's unit tests, `gi_render` and SPIR-V pass (123).
- **Differs from the refinement:** per-closure reflections (a coat reflecting twice) aren't built yet; with the stability metric and the path-traced comparisons they wait for 9.0b6's references and the gate scenes.

**9.7a: traced reflections** (2026-11-29).
- `GatherKind::Specular` (`GatherSettings::specular`: 4 rays a pixel): `gather_rays` samples the GGX lobe (α = roughness², the prepass's roughness) about the mirror direction (`ggx_dir`), `gather_resolve` keeps the mean radiance (not × π); the same tracer, card lookup, sky, reprojection and change reset as the diffuse gather, so nothing is copied. `PhotonTechnique` runs both gathers (`gi.gather`, `gi.reflect`; the cache now takes a list), and `Prepared::screen_reflection` reaches the frame block as `gi.w`.
- The forward pass's `ambient`: with `gi.w`, the light along the reflection is the traced radiance (exposed), scaled by the split-sum terms as the environment's was; the haze lobe reads it too; with no environment the diffuse falls back to none, as before.
- **Tests (first):** `mirror_reflection_shows_the_scene_and_the_sky` (a mirror floor, a 5-nit box, a uniform sky: every half-resolution pixel whose exact mirror ray clearly meets the box reads its emission within 10%, every one clearly missing it the sky's radiance; over 20 and 50 pixels). Reflections drawn with the diffuse lobe fail it. The whole renderer suite passes.
- **Differs from the refinement:** one reflection per pixel, from the first closure's roughness (per-closure reflections are 9.7b); rough lobes are denoised only by the temporal blend until 9.7b's spatial filter.

**9.6b: following changes and the camera** (2026-11-29).
- **Fast response:** a change that relights every card (a light, the sun, the sky, or an instance moving, coming or going) also restarts radiosity's per-card blend (a new `since_change` count per card, row 10.z of the card table; `lit_frames` still decides whether a card has a gather to add) and the gather's (`SurfaceCache::take_changed` → `Gather::reset`).
- **Reprojection:** the gather writes into a pair of textures, keeping each pixel's view distance in `w`; `gather_resolve` blends with last frame's irradiance at the same surface (the pixel's world position through last frame's view, kept where the stored distance agrees within 5%), so a moving camera doesn't drag history across surfaces. `GiScreen::view_proj`; `gi.gather` reads the pair's other texture.
- **Tests (first):** `gi_responds_within_8_frames_after_a_door_opens` (a dark room with a door to a lit area: 8 frames after the door slides open the floor gathers at least 70% of what it settles at, from 29% before this step), `gather_history_follows_the_camera` (a floor with a 2.4× gradient: one frame after a 0.6 m camera move, every column band within 8% of a renderer settled at the new view; same-pixel history misses by 20%). The renderer's unit tests, the GI suites, `prepass` and SPIR-V pass (131).
- **Differs from the refinement:** the plan's screen probes (adaptive placement, octahedral radiance, importance sampling) and spatial filtering are not built: the half-resolution per-pixel gather with reprojection meets this step's tests, and whether probes are needed is for the path-traced comparison to show (9.6c, against 9.0b6's references); `photon_beats_ddgi_on_contact_gi` moves there too. A change restarts every card's blend (localized marking is the follow-up noted in 9.4c).

**9.6a: Photon as the GI technique** (2026-11-29; ADR-0104 amended).
- `gi::photon::technique::PhotonTechnique` (`GiTechnique::photon`): `PhotonScene`, `SurfaceCache`, `CardLighting`, the chain's world tracer (hardware where accelerated, else the distance field) and `gi::photon::gather::Gather`, made on the first frame (meshes that arrive first wait). `needs` the prepass's normals; the prepass target's `w` is now 1 + the view distance (0 where nothing was drawn), so the gather rebuilds positions without the depth buffer (`PrepassImage::covered` still reads `w > 0.5`).
- The gather (`gather.slang`): each half-resolution pixel sends 8 cosine-weighted rays from the prepass surface; the tracer resolves them into a ray batch; `gather_resolve` writes π × their mean radiance, blended with last frame's (weight max(1 / frames, 0.1)). It runs as `gi.gather` after the cards are lit (`gi.capture`, `gi.card_light`, `gi.card_radiosity`), declaring its reads of the prepass target and the radiance atlas. `GiFrame::screen` carries the prepass to techniques and `Prepared::screen_gi` the texture to the frame block (`gi.z`); the forward pass reads it per pixel for diffuse GI (`ambient` treats it as GI on).
- **Tests (first):** `gi_furnace_test_no_energy_gain` (a closed room emitting 1 nit at albedo 0.5, seen from inside: the floor's gather never above π Le / (1 − ρ) by 5% and within 10% of it after 80 frames), `emissive_surfaces_light_a_dark_room` (a 20-nit box in an unlit room: the floor gathers 3.0 lux across the view, 4.8 near the box), `no_light_leaks_through_20cm_walls` (two rooms on one 20 cm wall, a light in one: the dark room gathers 0.05 lux, 0.02% of the lit room's 280). Dropping π fails the furnace. The whole renderer suite and `concordia-app`'s tests pass.
- **Differs from the refinement:** the gather is per half-resolution pixel without reprojection (static views settle; a moving camera ghosts until 9.6b's reprojection); the screen tracer joins the chain with 9.6b, which reads the prepass depth on the GPU. `[render.probes]` doesn't apply to Photon; its settings are internal until 9.9's tiers.

**9.5c: the screen tracer** (2026-11-29).
- `ScreenTracer` (`trace_screen.slang`): each pending ray marched through the camera's depth in screen space (64 steps along its segment, clipped to in front of the camera; clip coordinates are linear along it), a hit where it passes behind the depth by no more than a thickness, bisected to the crossing and lit like any hit (`trace.slang`); rays that leave the screen, start behind the camera or pass behind nothing stay pending for the next tracer. `ScreenView` (world → clip, the depth texture, its size, the thickness) is uploaded per frame with `set_view`; the chain's screen stage is wired to the camera's prepass depth in 9.6, which consumes it.
- **Tests (first):** `screen_trace_hits_match_depth_buffer_geometry` (48 rays from visible ground points toward two blocks, against a 128² depth buffer of the same boxes computed on the CPU: every ray whose start and exact hit are in view hits within 10 cm), `rays_leaving_the_screen_stay_pending` (up out of the frame, back past the camera, sideways out of it). A flipped depth comparison fails both. 111 renderer tests and SPIR-V pass.
- **Differs from the refinement:** the plan named an HZB march; a linear march of the full-resolution depth with bisection is simpler and exact enough for GI's short screen rays, and the HZB (M4 4.4b) is a farthest-depth pyramid built for culling, the wrong bound for skipping empty space along a ray. A hierarchical march waits for a measured need (9.9's budgets).

**9.5b: the hardware tracer** (2026-11-29).
- `HardwareTracer` (`trace_hw.slang`, built with `TRACE_RAY_QUERY`): pending rays queried against GI's proxy scene's top level; hits and misses shaded by the new shared `trace.slang` (also `trace_sdf.slang`'s). `PhotonScene` keeps the proxies (`GiScene`) and their acceleration structures on devices with ray queries; `gi::hardware::HardwareScene` moved out of probe GI's `gpu.rs` to be shared, not copied. `TraceScene::tlas`.
- **Fixed on the way, in the clipmap:** a non-uniformly scaled instance (a floor slab: the unit cube at 8 × 0.2 × 8) was composed with the smallest axis scale, so its distance along the stretched axes came out 40× short, and rays past its edges "hit" it. `concordia_photon::clipmap::instance_distance` (the CPU reference) and `clipmap_compose` now divide the local distance by how much the placement stretches the field's gradient (|Rᵀ n|, clamped to the axis scales), and outside the field's bounds take the world distance to the mesh's own bounds (`mesh_bounds`). The sphere trace also moves its hit to where the last two samples' distances reach zero, so grazing rays land on surfaces rather than up to eps / sin θ short.
- **Tests (first):** `software_and_hardware_tracers_agree_on_hit_distance` (192 rays from three points: rays both tracers hit agree within 1.5 of the hit level's voxels; at most 5% disagree on hitting; on Metal's ray queries, and the 3090), `union_distance_follows_a_stretched_instance_along_each_axis` (past the slab's edge, above it, past a corner and past its end above it, each within 5% of the true distance and never over). The GPU clipmap tests gained the slab; the old composition fails four of them. 137 renderer tests and `concordia-photon`'s pass.
- **Differs from the refinement:** agreement is checked on a box scene rather than the gate scenes (the gate scenes need Photon as the technique, 9.6; the gate's own comparison comes with 9.10). Hit normals come from the distance field's gradient, not the proxy triangle, so both tracers light hits the same way.

**9.5a: the tracer seam and the distance-field tracer** (2026-11-29).
- `gi::photon::tracer`: `Ray` (two float4 rows), `RayBatch` (rays and hits by bindless index; a hit is radiance and distance, or `TRACE_PENDING` / `TRACE_MISS`), `TraceScene` (the clipmap, the card tables, the cache's normal and radiance, the sky; `CardLighting` records it on the cache each frame), the `Tracer` trait, `chain(caps)` (the screen, then hardware ray queries where accelerated, else the distance field) and `SdfTracer` (`trace_sdf.slang`: `clip_trace_all`, then `card_lookup` with two of the hit level's voxels of slack (`clip_voxel_at`); misses read the sky's SH9).
- Shared, not copied: `test_gpu::compiler()` and `test_gpu::caps()` (from the meshlet tests) replace per-file copies.
- **Tests (first):** `tracer_choice_follows_caps` (accelerated ray queries → hardware; software ray queries, masked ray tracing, or none → the field), `hit_lighting_reads_the_card_under_the_hit` (16 rays onto a lit ground within 8% of its CPU lighting; 5 into a glowing box's faces reading its emission), `missing_rays_fall_back_to_sky_and_far_field` (rays up, out, and short of a far box see a uniform sky's radiance; a ray to a box beyond the finest level hits it at 10 m and reads its cards). Hits ignoring their cards fail both GPU tests.
- **Differs from the refinement:** a hit with no card under it reads black for now (the plan's risk table names the mesh's mean material as the fallback; it needs a per-instance mean that 9.6's report will show the need for).

**9.4c: the update scheduler and recapture** (2026-11-29; ADR-0202 amended).
- Cards are lit within a texel budget a frame (`CardLightSettings::budget`, 256 Ki by default): dirty cards first, largest on screen first, then the rest round robin, longest unlit first (the first card even over the budget). A per-frame work list in the card tables tells both kernels which cards to process. A card is dirty when newly captured or recaptured, and every card turns dirty when the sun, a light or the sky changes (`CardLighting` compares their bits frame to frame) or an instance moves, changes material, comes or goes.
- An instance that moved or changed material has its cards captured again (`SurfaceCache::plan`), and their lighting starts over.
- **Tests (first):** `moving_light_updates_card_lighting_within_n_frames` (under a budget of one large card a frame: the light moves just after the ground's top card was lit, so round robin alone would relight it last; it matches the CPU's new lighting within 2 frames, and every card is relit within one round of the budget), `moving_an_instance_recaptures_its_cards` (a moved box's six cards are captured where it is now in the next frame, their lighting reset). Mutations (no dirty priority; no recapture) fail them. The renderer's unit tests, the GI suites and SPIR-V pass (116).
- **Differs from the refinement:** temporal accumulation is radiosity's per-card blend from 9.4b (direct light is exact each time a card is lit, so it needs none). Card LOD by screen size waits for a need: resizing a card means a new atlas square and a recapture, and the budgets already bound the cost. A change marks every card dirty rather than only those it reaches (finer marking is a perf follow-up).

**9.4b: radiosity** (2026-11-29; ADR-0202 amended).
- `card_radiosity.slang` (`card_gather`): each lit card texel traces 4 cosine-weighted rays a frame through the clipmap (`clip_trace_all`, finest level first); hits read card radiance through the new hit-to-card lookup (`card_cache.slang`'s `card_lookup`: of the instances whose bounds hold the hit, the card facing most like the field's normal there whose captured surface lies within two voxels), misses the sky's SH9. The irradiance estimate blends into the card's indirect texel with weight max(1 / frames lit, floor). Direct light adds it next frame.
- Order and textures: `gi.card_light` runs before `gi.card_radiosity` (light reads last frame's gather; radiosity reads this frame's radiance), and the indirect irradiance is a pair of textures swapped each frame (the graph orders a reader added before a texture's writers after them, so reading last frame's value from a texture written this frame would be a cycle). `gi::photon::card_tables` uploads the cards and instances once a frame for lighting, radiosity and lookups; a card's frames lit weight its accumulation.
- Shared, not copied: SH9 evaluation moved to `sh.slang` (the forward pass and probe GI's sky now call it); the photon tests' technique and scene building moved to `gi::photon::test_support`.
- **Tests (first):** `card_lighting_furnace_has_no_energy_gain` (a closed room of six slabs all emitting 1 nit with albedo 0.5: card radiance never above Le / (1 − ρ) = 2 by more than 5%, and within 10% of it after 100 frames), `radiosity_converges_to_path_traced_irradiance_in_a_box_room` (the same room lit by a point light: the floor's gathered irradiance at five 9 × 9-texel patches within 15% of a CPU path tracer of the analytic box; measured 3–11% high). Dropping π from the estimate fails both. 165 renderer tests pass (unit, GI suites, `materials`, `environment`, `ibl`, `prepass`, SPIR-V).
- **Differs from the refinement:** radiosity's rays start one finest voxel off the surface (two biased the floor's gather 15% high; shadow rays keep two). Lookups loop over every instance's bounds; a per-brick instance list is the follow-up when scenes grow (9.5's perf pass). Recapture and the scheduler stay in 9.4c.

**9.4a: direct light into the cards** (2026-11-29; ADR-0202 amended).
- `gi::photon::card_light::CardLighting` (`card_light.slang`): one thread per texel of each captured card; world position from the card's clip → world (stored at capture) and depth; the sun and punctual lights through `light.slang`'s new `punctual_sample` (probe GI's `direct` now uses it too, so the light loop exists once); shadows by `clip_visible` (sphere tracing the clipmap's levels finest first, starting two finest voxels off the surface); writes the cache's new radiance atlas (albedo / π · irradiance + emission). It runs as the `gi.card_light` graph pass after `gi.capture` (both now after GI's own passes, so lighting sees this frame's clipmap), declaring its reads and its storage write so the graph places the barriers.
- `gi::photon::scene::PhotonScene`: each mesh's field built when the mesh arrives (`SdfSettings::default`), the field atlas repacked then, the clipmap following the camera, and drawn instances tracked so arrivals, moves and departures mark only their bricks. The clipmap's parameter block now carries each level's bounds (three rows per level). `GiLight::from_punctual` and `GiSun::of` moved out of the probe technique to be shared.
- **Fixed in 9.1b on the way:** outside a field's bounds the GPU now returns the distance to them plus the band, as the CPU does (it returned the band, which made thin scaled instances block every shadow ray near them); its GPU test samples outside the bounds too.
- **Tests (first):** `card_direct_lighting_matches_forward_shading` (the ground slab's top card, lit by the sun and a shadowed point light past a box: every texel whose CPU shadow ray isn't within three voxels of the box's edge within 5% of the CPU's albedo / π · irradiance from the same units and falloff; over 500 lit and 20 shadowed texels). Ignoring the shadow rays fails it. The renderer's unit tests, the GI suites, `materials`, `prepass` and the SPIR-V check pass (151).
- **Differs from the refinement:** the plan named "clustered lights, VSM shadows, sky": clusters and shadow maps are built for the camera's frustum, and cards are mostly outside it, so direct light loops over the lights (as probe GI does) and shadows come from the distance field; the sky's light reaches cards through radiosity's missed rays (9.4b). Fields aren't cached in the DDC yet (the renderer has no DDC handle; `MeshSdf::build_cached` is ready for 9.6).

**9.3b: card capture** (2026-11-29; ADR-0202 amended).
- `concordia-render`'s `gi::photon::surface_cache::SurfaceCache` (cards per mesh, an atlas square per instance's card, three atlas textures: albedo and opacity, normal with card depth and coverage, emission; `plan` frees departed instances' squares and schedules uncaptured cards within the budget) and `gi::photon::capture` (the `gi.capture` pass). A GI technique opts in with the new `Technique::surface_cache` hook (default none, so probes are unchanged). The renderer collects each instance's M1 draw during the draw loop and draws it with `card_capture_fs` (in `forward.slang`, beside the forward shader, specialized per program shape) under the card's own frame block (`FrameParams` is now `Copy`, so it is the camera's with the view swapped). Reused, not copied: `concordia_sdf::triangles` (now public) for card placement, `gi::octa`, `motion::half_to_f32`, `sky_vs` for the square clears; `Pipelines::compile_fragment` now serves both shaped caches.
- **Tests (first):** `card_capture_matches_material_eval` (12 cards of two boxes, one rotated and stretched, a one-slab glowing paint and a coat over it: albedo within 0.02 and emission within 1% of `MaterialProgram::unlit`, opaque, normals within 8° of the face's), `capture_spreads_over_frames_within_the_budget_and_then_stops` (one card a frame under a one-texel budget, all 12 in 12 frames, then none). Mutations (a constant albedo, a flipped normal) fail the first. The renderer's unit tests, `materials`, `prepass`, the GI suites and the SPIR-V check pass unchanged.
- **Differs from the refinement:** capture draws the M1 geometry of every instance, including meshlet-path ones (their M1 streams exist); meshlet-only geometry, if it comes, needs a bucket route. Cards are captured once per instance and kept; recapture when a material or the instance changes, and card LOD by screen size, come with 9.4's lighting. The atlas textures live as long as the device, as probe GI's buffers do; freeing them with the technique is a follow-up for when Photon's technique owns them (9.6).

**9.2b: the global distance field on the GPU** (2026-11-29).
- `concordia-render`'s `gi::photon::clipmap_gpu::GpuClipmap`: 9.2a's model with one 3D `R32Float` texture per level, addressed toroidally so scrolling rewrites only the bricks that entered; `clipmap_compose` rebuilds each dirty brick (one thread per voxel) as the minimum over the instances whose bounds reach it, sampling 9.1b's atlas in instance space (scaled by the instance's smallest scale, clamped to the level's truncation); `clip_distance` and `clip_trace` in `shaders/clipmap.slang` read a level. `Clipmap::dirty` peeks at a level's dirty bricks; `SdfAtlas::first_record` finds a field's records.
- **Tests (first):** `global_sdf_matches_union_of_mesh_sdfs` (every voxel of both levels against `union_distance`, a ball and a scaled, rotated box), `moving_one_instance_updates_only_its_bricks` (voxels outside the dirty bricks keep their bits), `clipmap_scrolls_without_full_rebuild` (one slab of 64 bricks after a one-brick move, still matching), `global_sdf_trace_agrees_with_mesh_sdf_trace_near_the_camera` (64 rays within 1.5 voxels of the mesh fields' traces), on Metal; Vulkan through the runs. A mutation (dropping the instance scale) fails the three composition tests.
- **Differs from the refinement:** beyond the fields' bands both the clipmap and the CPU union are lower bounds, so the comparison there checks the sign only. The per-mesh field build as an import artifact moves again, to the step that first wires Photon into frames (9.4), its first consumer. The far-field level is the coarsest clipmap level (levels double); a separate far-field form waits for a need.

**9.1b: distance fields on the GPU** (2026-11-29; ADR-0201 amended).
- `concordia-render`'s `gi::photon::sdf_atlas`: `pack` quantizes every field level's bricks to 8 bits over ± its band into one 3D `R8Unorm` atlas (9.0b3's textures) of `side`³ 8³-texel slots, with per-level records and brick tables; `SdfAtlas` uploads them (a whole-mip copy). `shaders/sdf.slang` (`sdf_field`, `sdf_distance`) samples a level with hardware trilinear filtering inside one brick. `gi::Slot` is shared with probe GI rather than copied.
- **Tests (first):** `packing_places_every_stored_brick_and_quantizes_by_the_band`, `packing_past_the_atlas_is_an_error`, `gpu_sdf_samples_match_the_cpu_field` (512 points, two thirds of them outside the field's bounds, where both sides give the distance to the bounds plus the band; both levels of a two-level field, within one 8-bit step plus Vulkan's minimum filtering precision, on Metal; lavapipe and the 3090 through the Vulkan runs). The SPIR-V check covers both new shaders.
- **Differs from the refinement:** the per-mesh build as a derived artifact of mesh import moves to 9.2b, where the scene's meshes first need fields (`MeshSdf::build_cached` already caches them in the DDC).

**9.2a: the clipmap's CPU model** (2026-11-29).
- `concordia-photon::clipmap`: `Clipmap::new(ClipmapSettings { levels, bricks, brick_voxels, voxel })`, `follow(camera)` (levels placed by whole bricks; only bricks that entered are dirty; a jump by a level's width refills it), `mark_changed(min, max)` (bricks within the change's bounds grown by 4 voxels of each level), `take_dirty(level, max)` (nearest the camera first, deterministic), `slot` (toroidal), `level_bounds`; `union_distance` (the minimum over instances' fields in their own space, scaled conservatively), the reference 9.2b's GPU composition is checked against.
- **Tests (first):** `clipmap_scrolls_without_full_rebuild` (a move within a brick rebuilds nothing; one brick along x rebuilds one 64-brick slab), `moving_one_instance_updates_only_its_bricks` (exactly the bricks the grown bounds touch, per level; nothing for a change outside), `rebuilds_are_spread_by_a_budget_nearest_first`, `levels_double_and_the_last_reaches_far`, `union_distance_is_the_nearest_instance`, `bad_settings_are_refused`.

**9.3a: cards, the atlas and the capture budget** (2026-11-29; ADR-0200, ADR-0202).
- `concordia-photon` (new; CPU only; ADR-0200 puts Photon's passes in `concordia-render` and its renderer-free parts here): `cards::place_cards` (dominant-axis groups split into depth layers, the nearest merged down to `max_cards`), `Card::{resolution, lod_for}`, `cards::coverage`; `atlas::Atlas` (a deterministic power-of-two quadtree whose freed squares merge back) and `atlas::schedule` (the per-frame capture budget).
- **Tests (first):** `cards_cover_every_visible_surface_of_test_meshes` (a box, a sphere, a torus, a room without a ceiling with walls both sides, a plane: ≥ 99% each), `depth_layers_are_what_covers_a_hole` (one card per facing covers under 90% of the torus), `card_count_is_capped_and_placement_is_deterministic`, `card_resolution_follows_its_size_and_lod`, `bad_meshes_and_settings_are_refused`, `atlas_allocation_is_deterministic_and_reuses_freed_space`, `a_full_atlas_refuses_and_bad_sizes_are_errors`, `capture_respects_the_per_frame_budget_and_prioritizes_by_screen_size`.
- **Done ahead of 9.2** (it needs no GPU), so the order of the plan's phases is kept for everything that does.

**9.1a: the CPU mesh distance field** (2026-11-29; ADR-0201).
- `concordia-sdf` (new; CPU only): `MeshSdf::build(positions, indices, &SdfSettings { resolution, band, mips })` makes levels of 7-cell (8-sample) bricks over the mesh bounds grown by the coarsest band; bricks beyond the band store nothing (`EMPTY_INSIDE` / `EMPTY_OUTSIDE`). Distances are exact to the nearest triangle, through the new `concordia_bvh::Bvh::closest` (`Tree::nearest`, `Triangle::closest_point`); signs come from fast generalized winding numbers (dipoles for far nodes); open meshes (welded edges not shared by two triangles) are reported by `open()`. A ray hits within half a voxel of the surface, so 10 cm walls stop rays in 25 cm voxels. Parallel per brick, collected in order; `encode`/`decode` (versioned, little-endian) and `build_cached` through the DDC, keyed by the version, settings and mesh bytes.
- **P9:** `concordia-gen`'s `Sdf` shapes and the rock's blend call `concordia_sdf::analytic::{sphere, cuboid, smooth_min}` (the request enum stays in `concordia-gen`, so `gen.run`'s schema is unchanged; its 55 tests and output hashes are too). `analytic::torus` is new.
- **Tests (first):** `sdf_of_analytic_shapes_matches_exact_distance` (sphere, box, torus within half a voxel plus the chord error), `sdf_sign_is_correct_for_closed_and_reports_open_meshes`, `sdf_build_is_deterministic_and_cached`, `sphere_trace_hits_match_triangle_raycast` (within a voxel; a graze, where a ray passes within half a voxel of the torus before hitting it, is allowed if it really is that close, and must stay under 5%), `thin_walls_keep_a_minimum_thickness`, `coarser_mips_halve_the_voxels`, `settings_and_meshes_are_validated`, `analytic_shapes_are_exact_distances`; `concordia-bvh`'s `closest_triangle_matches_brute_force` (property test) and the closest-point regions.

**9.0b5: probe fixes for the radiance cache** (2026-11-29; ADR-0104 amended; both backlog lines removed).
- Origin cell: rounded once on the CPU, parameter row 24 (`GiVolume::origin_cell`); `gi_origin_cell` is gone from the shaders. Pinned by `the_parameter_block_carries_the_origin_cell` and `origin_cell_agrees_between_cpu_and_gpu_on_half_cells` (a check kernel, `gi_check.slang`, writes every slot's world cell; `probe_at` maps each back).
- Relocation after moves: `UpdateReport::changed` (world bounds of moved, added and removed placements, by exact transform, counting repeats); `GiInputs::moved` (row 25 and a bounds buffer); probes whose grid points lie within the bounds grown by a spacing are **traced every update** (the round-robin and inactive-probe skips would otherwise leave relocation reading stale rays; found by the test) and relocated; `ProbeTechnique` keeps each bound for 8 updates and drops them on a lattice reset. `GiProbes::probe_states` reads offsets back.
- **Tests:** first: `updates_report_the_bounds_of_what_changed`, `probes_relocate_after_a_wall_moves_into_them`, `relocation_after_a_move_is_local` (bit for bit), and the two origin tests. Unchanged: `gi_probes` (furnace, scroll, sunlit floor, hysteresis), `gi_render` (leak, stability, the BVH/ray-query match), `gi_model`, the renderer's 485 tests and the M4 gates.

**9.0b4: normals and roughness from the prepass** (2026-11-29).
- `gi::Technique::needs() -> ScreenInputs` (deferred from 9.0b2 to here, its first consumer); the prepass runs when VSM is on or the technique needs depth, normals or the HZB, and draws the normals target when it needs normals, the new `ViewMode::prepass_normals` is shown, or `Renderer::set_prepass_readback` is on.
- The target (`Rgba16Float`): octahedral normal in xy (`gi_octa_encode`, the GI module's mapping), roughness in z, and **w = 1 where a surface was drawn** (the plan reserved w as 0; coverage is what consumers and tests need). It is a per-frame texture imported into the graph, its bindless index in the frame block's `gi.y`, so the view (and later Photon) read it by index.
- `prepass_normals_fs` evaluates the first closure exactly as the `normals` and `roughness_metallic` views do (normal maps applied, facing the viewer). One pipeline per vertex source (`Pipelines::prepass_normals`: M1 draws, `meshlet_vs`, the mesh stages); the M1 opaque draws and the forward buckets of both culling passes are redrawn on it with their forward push constants (`BucketDraw::on`). With normals the depth-only draws aren't built. `Geometry::of(route)` replaced two copies of the route mapping; `forward_pass::draw_m1` is shared by the forward and prepass recordings; `add_readback` reads any format's size.
- **Tests:** `prepass_runs_without_vsm_when_the_technique_asks`, `no_prepass_when_nothing_asks` (in-crate, through the frame graph's passes), `prepass_normals_match_forward_shading_normals` (FlightHelmet, normal-mapped: all 25 216 covered pixels within 1°, single-sample on both sides; under 4× MSAA the view's resolve averages the dense triangles, so only 78% were), `prepass_normals_match_forward_shading_normals_on_simple_shapes`, `prepass_roughness_matches_the_material` (within 1/255 on 99%), `prepass_normals_agree_across_draw_paths` (mesh-shader vs compute-indirect: identical bytes), `the_prepass_normals_view_shows_the_target`. Unchanged: the renderer's suite (487), the M4 gates (`m4_graph_enemy` needs the WASM fixtures, not rebuilt in this checkout). Contract consumers updated deliberately: the `capture.screenshot` schema snapshots (render and `m1_mcp_screenshot`), the editor's generated types and its view-mode list (25 modes).
- **Differs from the plan:** the plan named `iso_arena` and the courtyard; the tests use the FlightHelmet (normal maps) and a shape scene in the render crate instead, where the target can be read back directly. The `forward.prepass` timings with normals on the courtyard and the canyon are **not recorded yet**: perf runs wait for M7 7.0b's measurement (P4, and the author's rule to defer perf work).

**9.0b3: 3D textures** (2026-11-28; ADR-0040 amended).
- RHI: `TextureDimension { D2, D3 }`, `TextureDesc::{dimension, depth}` and `TextureDesc::default()` (the 20 struct literals in the workspace gained `..Default::default()`; the plan's `d2(..)` constructor wasn't needed), `mip_extent`, `MAX_TEXTURE_3D_DIM` (2048), `BINDLESS_3D_CAPACITY` (1024), `RhiCaps::max_texture_3d`, `check::texture_supported`; `TextureOrigin::z` and a three-sided `CopyTexture` extent; copies refuse mixed dimensions.
- Shaders: `g_textures.tex3d` (`Texture3D`) and `g_storage.tex3d` (`RWTexture3D`), a separate 1024-slot index space; on Metal after the static samplers in the one texture table (the storage struct skips their four entries; `msl_3d_tables_share_one_offset`), on SPIR-V set 1 binding 2 and set 2 binding 1 (`spirv_3d_tables_follow_the_2d_ones`).
- Metal: `Type3D`, `Table::region` for the 3D slots, copies with depth; `max_texture_3d` 2048. Vulkan (written first, tested after): 3D images and views, the two bindings with a fallback volume, `bufferImageHeight`, box copies; `max_image_dimension_3d` in the probe record (hand-added to both fixtures until re-recorded). The 2D table's capacity is now what the descriptor limits leave after the 3D table (`few_bindless_slots_withhold_bindless` expects 4096 − 1024, deliberately).
- **Differs from the plan:** a separate 3D index space (1024 slots) rather than sharing the 2D table's, so the 2D layout and every golden stay unchanged; validation is on `TextureDesc::validate` and `check::texture_supported` (there is no test backend).
- **Tests:** first: `texture_3d_descriptors_are_validated`, `texture_3d_box_copies_are_checked`, `textures_beyond_the_device_3d_limit_are_refused`, the caps tests on both backends, the layout tests; conformance (Metal locally; Vulkan on lavapipe and the 3090): `texture_3d_round_trips_through_upload_and_readback`, `texture_3d_samples_trilinearly`, `texture_3d_storage_writes_are_visible_to_a_later_dispatch`, `texture_3d_box_copy_moves_only_its_region`. Unchanged: the renderer's 478 tests.

**9.0b1: Vulkan acceleration structures and ray queries** (2026-11-28; closes M4's D31; ADR-0088 and ADR-0040 amended).
- Probe: `RayRecord` (`accelerationStructure`, `rayQuery`, `descriptorBindingAccelerationStructureUpdateAfterBind`, `minAccelerationStructureScratchOffsetAlignment`) when `record::RAY_EXTENSIONS` are present; `ray_tracing` needs all of them on a usable device, `hw_ray_tracing` also a non-CPU one (lavapipe: true/false; the 3090: both). The lavapipe fixture was re-recorded by run 46226928207 (it also gained `depth_resolve_modes`, M4's open item); the 3090's `ray` section was added by hand.
- Device (`src/accel.rs`): extensions, features and set 3 (256 slots, update-after-bind, partially bound) only when the masked caps have ray tracing; synchronous builds on the progress timeline between two global barriers; instance custom index = `AccelInstance::id`, `FORCE_OPAQUE`, row-major transforms; `ACCEL_INPUT` is a build input with a device address only when ray queries are enabled.
- **Found on the 3090:** only top levels may be bound (`VUID-VkWriteDescriptorSetAccelerationStructureKHR-03579`), so bottom levels get no slot and `accel_index` on one is `Invalid`; the RHI's doc now says shaders trace top levels. lavapipe hit the same validation error.
- **Shared, not duplicated:** `TriangleGeometry::vertex_bytes_end`/`index_bytes_end` (Metal uses them too).
- **Tests:** first: `vulkan_probe_reports_ray_queries_from_extensions`, `accel_inputs_are_build_inputs_only_with_ray_queries`, `triangle_geometry_names_the_bytes_it_reads`, the module's instance-row, input and alignment tests, `spirv_accel_table_is_set_3_binding_0`; after the device code, on lavapipe (run 46226928207) and the RTX 3090 (run 46224856433), under strict validation: `ray_queries_hit_a_built_scene`, `acceleration_structure_misuse_is_reported`, `gi_software_bvh_fallback_matches_ray_query_path`, the GI suites and `m4_fallbacks`.

**9.0b2: the `gi::Technique` seam** (2026-11-28; ADR-0104 amended).
- `gi::technique`: the crate's `Technique` trait (`name`, `configure`, `holds_mesh`, `add_mesh`, `add_material`, `prepare` → `Prepared { passes, params: Option<u32> }`, `ray_queries`), `GiFrame` (what `prepare` gets) and `technique_for`, the only match on `GiTechnique`'s variants (`grep 'GiTechnique::' crates/concordia-render/src` hits it and the tests). `ProbeTechnique` (`gi/probe_technique.rs`) is the probe code moved from `GiState`; `GiState` holds `Option<Box<dyn Technique>>`, rebuilds it when the technique changes and `configure`s it otherwise.
- **Stats:** `GiStats` (technique, `ray_queries`, passes) in `RenderStats::gi` and `render.stats`' `frame.gi`; `RenderStats::passes` holds the compiled frame graph's passes (9.0b4's pass-list tests use it). The editor's generated types were regenerated.
- **Differs from the plan:** `stats` is kept by `GiState` from the trait's `name`, `ray_queries` and the passes `prepare` returned, not a trait method; `needs() -> ScreenInputs` waits for its first consumer, 9.0b4 (no dead code now); `configure` is new (settings changed on a running technique, as `set_gi` did before).
- **Tests:** `gi_technique_factory_maps_each_setting`, `a_technique_plugs_in_without_renderer_changes` (a one-pass test technique; on Metal); unchanged and passing: `gi_render`, `gi_probes`, `gi_scene`, `gi_model`, `m4_lighting_quality`, `m4_fallbacks`, `m4_meshlet_geometry`, `m1_mcp_screenshot`.

### Effort, re-estimated
9.0b adds 3 weeks (Vulkan ray queries 1, the seam and 3D textures 1, the prepass target and probe fixes 1); 9.8 grows from 2 to 4 (a translucent pass and a froxel volume that didn't exist). 9.0 shrinks to this section. **~31 weeks (range 25–40).**

> The phase text below is the original outline. Refine each phase again when it starts, against the code as it then stands.

## Goal & context
**Photon** is Concordia's fully dynamic global illumination and reflections system, in the class of Unreal Engine 5's Lumen. Indirect light, bounce light, emissive lighting, sky occlusion and reflections all respond within a few frames to any change: a light moves, a door opens, a wall breaks (M8), the time of day changes. Nothing is baked.

**Clean room.** Lumen is part of Unreal Engine, which is source-available, not open source. Photon is a reimplementation of the *techniques* Epic has described in public (SIGGRAPH Advances talks, public documentation) plus the open research they build on, never a copy of code. No Unreal source may be read, ported or paraphrased, and no contributor who has studied Unreal's Lumen source may write Photon modules (`docs/clean-room.md`). Every module's `AGENTS.md` lists the references in the appendix that it used.

**What M4 leaves us:**
- `RhiCaps::{ray_query, hw_ray_tracing}`, ray queries over a **proxy BLAS per asset**, and the shared compute `bvh` fallback;
- meshlet scene buffers and the two-pass HZB;
- virtual shadow maps, the clustered lights, and TAA/TAAU with MetalFX;
- `concordia-pathtrace`, the reference oracle;
- DDGI-style probes (stage A) behind `gi::Technique`, with a `ScreenProbes` skeleton for stage B;
- the perf harness and budget files.

M4's open question 4 ("stage B: M4.5 or backlog?") is answered by this milestone: **stage B is Photon**.

**What Photon adds, in the shape of the public Lumen design:**
1. **A scene representation for tracing that is independent of the triangles:**
   - per-mesh signed distance fields;
   - a global distance-field clipmap around the camera;
   - a **surface cache**: each mesh is covered by a few oriented "cards" that capture its material (albedo, normal, emissive, opacity) into an atlas.
2. **Surface cache lighting:** direct light (clustered lights plus VSM) and multi-bounce radiosity are computed in the cards, amortized over frames. A ray hit only has to read the cache, never shade the full material.
3. **A tracing pipeline from cheap to expensive:** screen-space traces against the HZB first, then distance fields (mesh SDFs near, global SDF far), or hardware ray queries where the device has them. Hits are lit from the surface cache.
4. **Final gather:**
   - adaptive **screen probes** traced with importance sampling;
   - a world-space **radiance cache** for long rays (reusing M4's probe infrastructure);
   - spatial and temporal filtering, and integration to full resolution with short-range ambient occlusion.
5. **Reflections:** rough reflections reuse the screen probes; glossy and mirror reflections trace dedicated rays, denoised. Integrated with the Substrate-style closures (haze, layered slabs) from M2 2.3.
6. **Translucency and fog:** a froxel lighting volume for translucent surfaces and volumetric fog; sky lighting and far-field tracing.
7. **Tooling:** debug view modes, `render.stats` breakdowns, scalability tiers, and a Studio skill for the tech artist.

## Scope / Non-goals
**Scope**
- Fully dynamic diffuse GI, specular reflections, emissive lighting, sky occlusion and translucency lighting, on both tracing paths:
  - **hardware** ray queries (the reference M3 Pro has hardware ray tracing);
  - **software** distance fields (devices without hardware ray tracing).
- Static and rigid moving meshes, including meshlet geometry.
- Scalability tiers (low / medium / high / epic), with budgets in the perf harness.
- Agent-facing tools: view modes, stats, an MCP-readable GI report, and a skill.

**Non-goals (deferred; see `later-backlog.md`)**
- Skinned and deforming meshes *in the scene representation*. They receive GI but are traced as capsules or proxies at most; revisit after M8 garments.
- Baked lightmaps (Photon replaces them; a bake path, if ever needed, is its own ADR).
- Path-traced final output (the path tracer stays the oracle).
- D3D12 and consoles.
- Caustics and spectral transport.

## Dependencies (what must already exist, from which milestone)
| Needed | From |
|---|---|
| `RhiCaps` (`ray_query`, `hw_ray_tracing`), ray queries, proxy BLAS per asset, shared `bvh` fallback | M4 4.1, 4.8 |
| Meshlet scene buffers, per-instance data on the GPU, two-pass HZB | M4 4.3, 4.4 |
| Virtual shadow maps (shading surface-cache hits) | M4 4.7 |
| TAA/TAAU, motion vectors, history buffers, pre-exposure | M4 4.6 |
| `gi::Technique` trait, DDGI probes (radiance cache base), `ScreenProbes` skeleton | M4 4.8 |
| `concordia-pathtrace` reference oracle, quality methodology, perf harness and budget files | M4 4.1 |
| Substrate-style material programs (card capture, closures for reflections) | M2 2.3 |
| DDC (`.concordia/ddc`) for derived SDFs and card layouts | M1 1.4 |
| Destruction (dynamic scene changes in the gate's stress test; optional) | M8 |

## Crates, modules & directories (created / touched)
**Created**
- `crates/concordia-sdf/` *(proposed)*: mesh distance fields, computed offline (sparse bricks, deterministic, stored in the DDC), plus CPU reference queries (distance, sphere tracing). It doesn't depend on the renderer, so the path tracer, VFX and physics can use it.
- `crates/concordia-photon/` *(proposed)*: the GI system as render-graph passes: global SDF clipmap, surface cache (cards, atlas, capture, lighting), tracers, screen probes, radiance cache, reflections and the translucency volume. It implements M4's `gi::Technique`.
- `examples/m9-photon/`: original gate scenes (below).

**Touched**
- `concordia-render`: Photon passes in the frame graph, a thin normal/roughness buffer if the forward+ path lacks one (decided in 9.0), view modes, and `render.stats`.
- `concordia-assets`: an SDF and card-layout build step per mesh asset (an importer-side derived artifact).
- `concordia-studio`: the tech artist's scope and a `concordia-tune-gi` skill.

## Phases
### Phase 9.0: Refinement against M4 as built
**Done (2026-11-28):** the refinement section at the top. The gate files and scenes moved to 9.0b6; budgets wait for M7 7.0b (P4). The original text follows.
- **Objective:** reconcile with M4 and set the gate scenes and budgets.
- **Deliverables:** an updated plan. Decisions on:
  - the normal/roughness buffer (forward+ has none for screen probes);
  - whether the radiance cache reuses M4's DDGI probes directly;
  - the software tracing path: required everywhere, or a fallback tier only (open question 1);
  - budgets on the reference machine.
  - ADR-0200 (Photon architecture).
- **Tests first:** the gate test files exist and fail (`tests/gates/m9_*.rs`), and the gate scenes load headless.

### Phase 9.0b: Groundwork (added 2026-11-28)
See *Phase 9.0b plan* in the refinement section: Vulkan ray queries, the `gi::Technique` seam, 3D textures, prepass normals and roughness, probe fixes, the TAA and VSM defaults, and the gate scenes.

### Phase 9.1: Mesh distance fields (`concordia-sdf`)
**Refined (2026-11-29), in two steps:** **9.1a** (`m9/9.1a-mesh-sdf`): the CPU field, its build, cache, queries and sphere tracing, the analytic distances moved from `concordia-gen`, and `Bvh::closest`, with every test below; ADR-0201. **9.1b**: the GPU form, bricks quantized into a 3D atlas texture (9.0b3) with a Slang sampling module, tested against the CPU field on Metal, lavapipe and the 3090, and the per-mesh build as a derived artifact of mesh import. The field is built on proxies (GI's simplified meshes), so the clipmap (9.2) and the tracers (9.5) read the same surfaces probes do.
- **Deliverables:**
  - sparse-brick SDFs per mesh: resolution from bounds and a quality setting, a narrow band, mips;
  - a deterministic build stored in the DDC;
  - CPU sphere tracing;
  - a GPU upload format (bricks in a 3D atlas texture, 9.0b3);
  - the analytic distance functions moved here from `concordia-gen` (P9), and a closest-triangle query in `concordia-bvh`.
- **Tests first:**
  - `sdf_of_analytic_shapes_matches_exact_distance` (sphere, box, torus, within half a voxel);
  - `sdf_sign_is_correct_for_closed_and_reports_open_meshes`;
  - `sdf_build_is_deterministic_and_cached`;
  - `sphere_trace_hits_match_triangle_raycast` (against the `bvh` library, within one voxel);
  - `thin_walls_keep_a_minimum_thickness` (no tracing through 10 cm walls).

### Phase 9.2: Global distance field clipmap
**Refined (2026-11-29), in two steps:** **9.2a** (`m9/9.2a-clipmap`): the clipmap's CPU model in `concordia-photon` (levels doubling to a far field, placement by whole bricks round the camera, toroidal scrolling, the bricks that entered or that a change touches, rebuilds nearest first under a budget) and `union_distance`, the CPU reference, with `moving_one_instance_updates_only_its_bricks` and `clipmap_scrolls_without_full_rebuild`. **9.2b**: composition on the GPU in `concordia-render` (each level a 3D texture, 9.0b3; a compute pass per dirty brick taking the minimum over the instances whose fields reach it, read from 9.1b's brick atlas), with `global_sdf_matches_union_of_mesh_sdfs` and `global_sdf_trace_agrees_with_mesh_sdf_trace_near_the_camera`.
- **Deliverables:**
  - camera-centered clipmap levels composed from the instances' mesh SDFs on the GPU;
  - incremental updates for moved or changed instances only;
  - a coarse far-field level.
- **Tests first:**
  - `global_sdf_matches_union_of_mesh_sdfs` (GPU readback vs CPU);
  - `moving_one_instance_updates_only_its_bricks`;
  - `clipmap_scrolls_without_full_rebuild`;
  - `global_sdf_trace_agrees_with_mesh_sdf_trace_near_the_camera`.

### Phase 9.3: Surface cache: cards and capture
**Refined (2026-11-29), in two steps:** **9.3a** (`m9/9.3a-cards`; ADR-0200, ADR-0202): the new `concordia-photon` crate with card placement, coverage, the atlas and the capture budget, CPU only, with `cards_cover_every_visible_surface_of_test_meshes`, `atlas_allocation_is_deterministic_and_reuses_freed_space` and `capture_respects_the_per_frame_budget_and_prioritizes_by_screen_size`. **9.3b**: the capture pass in `concordia-render` (`gi::photon`): the material program rasterized per card into the atlas's albedo, normal, emission and opacity, with `card_capture_matches_material_eval`. Done in this order because 9.3a needs no GPU (the M9 references were being blessed) and 9.3b needs 9.2's scene representation only for hits, not for capture.
- **Deliverables:**
  - automatic card placement per mesh (oriented boxes from surface clustering, a capped count) and card LODs by screen size;
  - a capture pass that rasterizes the material (via the 2.3 material program) into an atlas of albedo, normal, emissive and opacity;
  - an atlas allocator with a per-frame capture budget.
- **Tests first:**
  - `cards_cover_every_visible_surface_of_test_meshes` (coverage ≥ 99% of the area);
  - `card_capture_matches_material_eval` (albedo and emissive against `concordia-material`);
  - `atlas_allocation_is_deterministic_and_reuses_freed_space`;
  - `capture_respects_the_per_frame_budget_and_prioritizes_by_screen_size`.

### Phase 9.4: Surface cache lighting
**Refined (2026-11-29), in three steps:** **9.4a** (`m9/9.4a-card-light`): direct light into the cards: a compute pass over every captured card's texels (world position rebuilt from the card's view and captured depth), the sun and the punctual lights through `light.slang` (the loop shared with probe GI), shadowed by sphere tracing the global distance field (cards are mostly off screen, so the camera's shadow maps don't cover them), into a radiance atlas; Photon's scene (each mesh's field built when it arrives, the field atlas, the clipmap following the camera with instances tracked) as `gi::photon::scene`; with `card_direct_lighting_matches_forward_shading`. **9.4b**: radiosity: the hit-to-card lookup (moved here from 9.5, since radiosity needs it), card texels tracing rays through the distance field to read last frame's card radiance (misses read the sky), with `radiosity_converges_to_path_traced_irradiance_in_a_box_room` and `card_lighting_furnace_has_no_energy_gain`. **9.4c**: temporal accumulation and the update scheduler (dirty cards first, then round robin), recapture when an instance or material changes, card LOD by screen size, with `moving_light_updates_card_lighting_within_n_frames`.
- **Deliverables:**
  - direct light into the cards (clustered lights, VSM shadows, sky);
  - radiosity: cards trace a few rays per texel against the scene representation for multi-bounce;
  - temporal accumulation, and an update scheduler (dirty cards first, then round robin).
- **Tests first:**
  - `card_direct_lighting_matches_forward_shading` (same point, same lights);
  - `radiosity_converges_to_path_traced_irradiance_in_a_box_room`;
  - `card_lighting_furnace_has_no_energy_gain`;
  - `moving_light_updates_card_lighting_within_n_frames`.

### Phase 9.5: Tracing pipeline
**Refined (2026-11-29), in three steps:** **9.5a** (`m9/9.5a-sdf-tracer`): the `Tracer` seam (rays and hits in one format, each tracer resolving what it can and leaving the rest pending), the chain from `RhiCaps`, and `SdfTracer` (the global distance field, finest level first, the coarser levels the far field; hits lit from the surface cache through 9.4b's lookup; misses the sky), with `tracer_choice_follows_caps`, `hit_lighting_reads_the_card_under_the_hit` and `missing_rays_fall_back_to_sky_and_far_field`. **9.5b**: `HardwareTracer` (ray queries over the proxy acceleration structures of 9.0b1), with `software_and_hardware_tracers_agree_on_hit_distance`. **9.5c**: `ScreenTracer` (an HZB march over the camera's depth), with `screen_trace_hits_match_depth_buffer_geometry`. Tracing near the camera with each mesh's own field (finer than the clipmap) waits for 9.6's contact-GI test, which will show whether the clipmap's 12.5 cm voxels are enough.
- **Deliverables:**
  - a `Tracer` trait with `ScreenTracer` (HZB), `SdfTracer` (mesh SDFs near, global SDF far) and `HardwareTracer` (ray queries over the proxy BLAS);
  - a hit-lighting lookup in the surface cache;
  - a fallback chain chosen from `RhiCaps`.
- **Tests first:**
  - `screen_trace_hits_match_depth_buffer_geometry`;
  - `software_and_hardware_tracers_agree_on_hit_distance` (within tolerance on the gate scenes);
  - `hit_lighting_reads_the_card_under_the_hit`;
  - `missing_rays_fall_back_to_sky_and_far_field`;
  - `tracer_choice_follows_caps` (masked caps in tests).

### Phase 9.6: Final gather: screen probes and radiance cache
**Refined (2026-11-29), in steps:** **9.6a** (`m9/9.6a-photon-technique`): Photon as the `gi::Technique` (`[render] gi = "photon"`) end to end: its scene, surface cache and lighting, the world tracer from the caps, and a final gather at half resolution from the camera prepass (normals, and positions from the view distance the prepass now keeps) into a screen-space irradiance texture the forward pass reads in place of the probes' volume, blended over frames; with `gi_furnace_test_no_energy_gain`, `emissive_surfaces_light_a_dark_room` and `no_light_leaks_through_20cm_walls`. **9.6b**: screen probes (adaptive placement, octahedral radiance, importance sampling), reprojection and spatial filtering, with `gi_responds_within_8_frames_after_a_door_opens` and `photon_beats_ddgi_on_contact_gi`. **9.6c**: the world-space radiance cache for long rays and `photon_gi_matches_path_traced_indirect` on the gate scenes (once 9.0b6's references are in).
- **Deliverables:**
  - adaptive screen-probe placement (with extra probes at depth and normal discontinuities);
  - octahedral probe radiance with importance sampling (BRDF × the previous frame's lighting);
  - a world-space radiance cache for long rays (clipmapped probes, building on M4's DDGI probes);
  - spatial and temporal filtering, and full-resolution integration with short-range AO and bent normals;
  - `Photon` as the `gi::Technique` (DDGI stays the low tier).
- **Tests first:**
  - `photon_gi_matches_path_traced_indirect` (mean FLIP ≤ 0.08 on the gate scenes; indirect only);
  - `photon_beats_ddgi_on_contact_gi` (FLIP improvement on the contact-shadow scene);
  - `no_light_leaks_through_20cm_walls` (irradiance behind a lit wall ≤ ε);
  - `emissive_surfaces_light_a_dark_room`;
  - `gi_responds_within_8_frames_after_a_door_opens`;
  - `gi_furnace_test_no_energy_gain`.

### Phase 9.7: Reflections
**Refined (2026-11-29), in steps:** **9.7a** (`m9/9.7a-reflections`): traced reflections: the gather generalized to a second kind (rays sampling each pixel's GGX lobe about the mirror direction through the same tracer chain, hits lit from the surface cache, misses the sky, reprojected and blended like the diffuse gather), read by the forward pass for specular in place of the environment's prefiltered light, with `mirror_reflection_shows_the_scene_and_the_sky`. **9.7b**: per-closure reflections (the coat's lobe and the base's, so a clear coat reflects twice), a spatial denoiser for rough lobes, and the stability metric; the path-traced comparisons (`mirror_reflection_matches_path_traced`, `glossy_reflection_matches_path_traced`) once their references are blessed.
- **Deliverables:**
  - rough reflections from the screen probes;
  - dedicated reflection rays above a roughness threshold, through the tracer chain, with hit lighting from the surface cache (or full hit shading at the epic tier);
  - a spatio-temporal denoiser;
  - per-closure reflections for the Substrate-style slabs (haze lobe, clear coat over base).
- **Tests first:**
  - `mirror_reflection_matches_path_traced` (mean FLIP ≤ 0.05);
  - `glossy_reflection_matches_path_traced` (≤ 0.08);
  - `clear_coat_reflects_twice` (coat and base lobes both present);
  - `reflections_are_stable_under_camera_motion` (temporal flicker metric).

### Phase 9.8a: Translucency and fog (added by P5)
- **Deliverables:** a sorted translucent forward pass (the material program with opacity, lit by the clustered lights and VSM, composited before the temporal resolve with its reactive mask); a froxel volume for height and volumetric fog (density, albedo, phase), lit by the sun and the clustered lights with shadows, integrated front to back and applied to opaque and translucent surfaces. Useful without Photon.
- **Tests first:** `translucent_surfaces_sort_back_to_front`, `translucent_pass_matches_path_traced_glass_panel` (direct light only), `fog_transmittance_matches_beer_lambert`, `fog_inscatter_matches_path_traced_single_scatter`, `fog_is_stable_under_camera_motion`.

### Phase 9.8b: Sky, far field and Photon in the volume (was 9.8)
- **Deliverables:**
  - a froxel lighting volume, fed from the radiance cache, for translucent surfaces and volumetric fog;
  - sky occlusion and sky lighting;
  - far-field tracing beyond the clipmap.
- **Tests first:**
  - `translucent_surface_receives_gi_from_the_volume`;
  - `fog_is_lit_by_bounce_light`;
  - `sky_occlusion_darkens_interiors` (path-traced comparison);
  - `far_field_hits_are_lit_from_the_coarse_level`.

### Phase 9.9: Scalability, tooling and Studio
**Refined (2026-11-29), in steps:** **9.9a** (`m9/9.9a-gi-report`): the MCP-readable GI report (`render.stats` `gi.photon`), with `gi_report_names_stale_and_missing_cards`; tiers, view modes, per-pass stats, the tech artist's scope and skill follow once the gate scenes are in (9.0b6) and 9.10's budgets can be measured.
- **Deliverables:**
  - tiers (low = DDGI; medium = Photon with software tracing and probe reflections; high = hardware tracing; epic = hit shading), selected in `concordia.toml` `[render] gi` with a per-platform default;
  - view modes: surface cache, cards, distance fields, screen probes, radiance cache and GI only;
  - `render.stats` per pass;
  - an MCP-readable GI report (card counts, atlas use, update lag);
  - the tech artist's scope and a `concordia-tune-gi` skill, with Studio sync snapshots.
- **Tests first:**
  - `each_tier_stays_within_its_budget_on_reference` (perf);
  - `view_modes_render_goldens`;
  - `gi_report_names_stale_and_missing_cards`;
  - `tech_artist_can_tune_gi_over_mcp` (deterministic agent-gate step);
  - the skill tests.

### Phase 9.10: Gate

## Milestone gate
`just gate M9` runs M9's tests on the original scenes in `examples/m9-photon/` (our own content):
- **atrium:** sun through an opening, bounce light;
- **dark room:** lit only by emissive panels;
- **door:** a door opens on a lit room;
- **gallery:** mirror, glossy and clear-coated objects;
- **fog hall:** volumetric fog with a translucent screen.

It asserts:
1. **Quality against the path tracer:** indirect-only mean FLIP ≤ 0.08 and full-frame mean FLIP ≤ 0.10 (atrium, dark room, gallery); `FLIP(Photon) ≤ 0.7 × FLIP(probes)` on the atrium, `cornell_spell` and `iso_arena` (P11; the probes' baselines recorded in 9.0b6).
2. **Dynamics:** after the door opens, indirect light in the room reaches 90% of its converged value within 8 frames, and is stable to ±1% when nothing changes.
3. **No leaking:** irradiance behind 20 cm walls stays under ε on the door scene.
4. **Both tracing paths:** Metal hardware (M3 Pro), Vulkan hardware (RTX 3090) and the software path (caps masked) each pass 1–3, the software path with looser tolerances set in 9.5 (P3).
5. **Performance on reference (reported, P4):** the high tier's Photon passes against the 4.0 ms target and every tier against its budget file (written in 9.9 after M7 7.0b), on both reference machines. The gate's report lists every budget not met; it doesn't fail on them.
6. **Energy:** furnace tests pass for card lighting and the final gather.
7. **Defaults:** a new project renders with TAA, VSM and Photon (probes where the caps can't run it) (P8).

An optional live gate has the Studio tech artist tune GI on the atrium scene over MCP to meet a stated FLIP target.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| **Clean-room contamination** (Lumen is well known, and its source is readable by anyone with an Unreal license) | Only the public talks and documentation in the appendix are used; agents are never given Unreal source. Each module's `AGENTS.md` cites its references, reviewers check the references cover each algorithm, and contributors who have read Lumen's source don't write Photon. |
| The scope is very large (Lumen took a team years) | Tiers ship incrementally: DDGI (M4) keeps working at every step, and each phase is useful on its own (SDFs → software AO and shadows; surface cache → cheaper hit lighting). The gate fixes quality metrics, not feature parity. |
| The forward+ renderer has no G-buffer for screen probes | 9.0 decides on a thin normal/roughness prepass. Its cost is measured against the budget. |
| Leaking and noise artifacts | Dedicated leak and flicker tests; SDF minimum thickness; probe placement at discontinuities; path-traced comparisons on every phase. |
| Software tracing too slow on non-RT devices | It is the medium tier with lower ray counts; a device without hardware ray tracing may stay on DDGI if the budget can't be met (open question 1). |
| Card coverage fails on complex or thin meshes | A coverage test per asset at import, reported in the GI report; a fallback to SDF-only hit lighting with the albedo from the mesh's average material. |

## Open questions
1. *Answered (P3):* required on the reference machine with hardware ray tracing masked; a tier elsewhere. Must the software distance-field path meet the gate on every platform, or is it a fallback tier (with DDGI as the floor)? Proposed: required on the reference machine, with hardware ray tracing disabled through `CapsMask`; a fallback elsewhere.
2. *Answered (P2): reuse.* Should the radiance cache *be* M4's DDGI probe volume (one system, two consumers), or a separate clipmap? Proposed: reuse, decided in 9.0.
3. *Answered (P6): nothing; they receive GI only.* Skinned meshes in the scene representation: capsules, a per-frame low-res SDF, or nothing until M8 garments?
4. *Answered (P7): the manifest only.* Should Photon ship a `.photon.ron` per-scene settings document, or live entirely in `concordia.toml` and per-volume components?

## ADRs to write
- **ADR-0013** (design block, written): the Advanced lighting milestone (M9, Photon).
- **ADR-0200:** Photon architecture: the scene representation (SDFs plus surface cache), the tracer chain, the final gather and the tiers.
- **ADR-0201:** the mesh distance field format and build (sparse bricks in the DDC).
- **ADR-0202:** the surface cache: card placement, the atlas, and its update scheduling.
- **Amendments (9.0b):** ADR-0088 (Vulkan ray queries), ADR-0040 (set 3 on Vulkan, 3D textures in the bindless tables), ADR-0104 (the technique seam; the probes as Photon's radiance cache), ADR-0091 and ADR-0103 (VSM and TAA by default).

## Effort estimate
| Phase | Weeks |
|---|---|
| 9.0 Refinement | done in the 2026-11-28 section |
| 9.0b Groundwork | 3 |
| 9.1 Mesh SDFs | 3 |
| 9.2 Global SDF | 2 |
| 9.3 Cards and capture | 3 |
| 9.4 Card lighting and radiosity | 3 |
| 9.5 Tracing pipeline | 3 |
| 9.6 Final gather | 5 |
| 9.7 Reflections | 3 |
| 9.8a Translucency and fog | 2 |
| 9.8b Sky, far field, Photon in the volume | 2 |
| 9.9 Scalability, tooling, Studio | 2 |
| 9.10 Gate | 1 |
| **Total** | **~31 weeks** (range 25–40) |

## References (appendix)
Public talks and documentation only; no Unreal source.
- Daniel Wright, Krzysztof Narkowicz, Patrick Kelly, "Lumen: Real-time Global Illumination in Unreal Engine 5" (SIGGRAPH 2022, Advances in Real-Time Rendering).
- Daniel Wright, "Radiance Caching for Real-Time Global Illumination" (SIGGRAPH 2021, Advances in Real-Time Rendering).
- Epic Games, public Lumen documentation ("Lumen Global Illumination and Reflections", "Lumen Technical Details"): feature expectations and tiers only.
- Daniel Wright, "Dynamic Occlusion with Signed Distance Fields" (SIGGRAPH 2015, Advances in Real-Time Rendering).
- John C. Hart, "Sphere Tracing: A Geometric Method for the Antialiased Ray Tracing of Implicit Surfaces" (The Visual Computer, 1996).
- Sebastian Aaltonen, "GPU-based clay simulation and ray-tracing tech in Claybook" (GDC 2018): SDF tracing at scale.
- Morgan McGuire, Michael Mara, "Efficient GPU Screen-Space Ray Tracing" (JCGT 2014).
- Majercik et al., "Dynamic Diffuse Global Illumination with Ray-Traced Irradiance Fields" (JCGT 2019) and "Scaling Probe-Based Real-Time Dynamic Global Illumination for Production" (JCGT 2021): the radiance cache's probe base (shared with M4).
- Schied et al., "Spatiotemporal Variance-Guided Filtering" (HPG 2017): denoising.
- Ouyang et al., "ReSTIR GI: Path Resampling for Real-Time Path Tracing" (HPG 2021): optional resampling in the final gather.
- Tomasz Stachowiak, "kajiya" renderer (Embark Studios, MIT/Apache-2.0): permissively licensed reference for a hybrid GI pipeline.
- Cigolle et al., "A Survey of Efficient Representations for Independent Unit Vectors" (JCGT 2014): octahedral probes.
- Apple, "Discover Metal ray tracing" (WWDC talks); Khronos `VK_KHR_ray_query`.
