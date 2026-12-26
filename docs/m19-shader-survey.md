# M19 19.0: the shader-variant survey
Status: built 2026-12-26 against `main` at M21 21.134 (1f44cf9f); awaiting the author's approval with ADR-0400.

M19 ships no `slangc` (D3), so the cook must compile every shader variant the player can ask for. This survey lists where variants come from, what selects them, how many there are and how a cook can enumerate them from the project alone. It ends with the discovery rule 19.2 and 19.3 implement and the variants that are known only at run time.

## What a variant is
- **A variant is one `CompileRequest`** (`concordia-shaders/src/request.rs`): the file, the entry, the stage, the target (`Msl` or `SpirV`), the defines and the include dirs.
- **Pipelines are not variants.** Blend mode, cull mode, sample count, target formats and depth state are pipeline state. The RHI builds them at run time from compiled modules, with no compiler. So the 21.57 render-target formats, the 21.93 UI blends and MSAA counts add pipelines, not compiles.
- **Metal ships MSL source.** `ShaderCode::Msl` is text that `concordia-rhi-metal` compiles with `newLibraryWithSource` when it creates a pipeline. Vulkan ships SPIR-V words. A pack holds one target's code. Packing Metal libraries (`.metallib`) would save start-up time; it is a later optimisation, not M19's.
- **Today's cache key can't be the pack key.** `concordia_shaders::cache_key` hashes the request's dependency files, read from disk. The player has no sources. The pack must be keyed by a **logical request key**: the file named relative to its shader root (`render:forward.slang`), the entry, the stage, the target, the defines and, for a material, the generated module's hash. Absolute include dirs (the repository's `shaders` folders and the DDC's `material-shaders/<hash>`) stay out of the key.

## Where variants come from
"Cook" says how a cook can list a source's variants ahead of time. **Fixed** means the list is the engine's own and doesn't depend on the project. **Reachable** means it follows from the materials and effects the cook reaches.

### Engine-owned kernels and stages (fixed)
| Source | Where | What selects a variant | Count | Cook |
|---|---|---|---|---|
| Render passes | `concordia-render/shaders/*.slang`, compiled through `pipelines.rs` (`compile`, `compute_pipeline`) and each pass's own `new` (`cluster.rs`, `post/dof.rs`, `post/motion_blur.rs`, `fog/volume.rs`, `gi/gpu.rs`, `gi/photon/*`, `sparx/*`, `cloth.rs`) | The entry alone; no defines | 136 entries in 43 files (142, less the 6 `*_check.slang` test harnesses). `Pipelines::new` compiles about 30 at start; the rest compile on first use | Fixed: compile every entry |
| Mesh-shader route | `pipelines.rs` `mesh_stages` (`meshlet.slang`'s `meshlet_object`, `meshlet_mesh`, `meshlet_shadow_mesh`) | `meshlet::route(caps)`: a device capability | 3 | Fixed: compile both routes; the device picks at run time |
| Virtual shadow maps | `vsm_page.slang`, `pipelines.rs` `vsm_set` | `vsm::supported(caps)` and `[render] shadows` | 27 entries | Fixed |
| Tonemap family | `tonemap.slang`, `post/grade.rs` `TonemapFeatures` | `TONEMAP_BLOOM`, `_GRADE`, `_LUT`, `_LENS`, `_BLOOM_VIEW`, `_ADJUST` from the frame's post settings | 33 fragment shaders: the plain entry, 15 mixes of the first four, the `bloom` view, and `ADJUST` alone and with each of the 15 | Fixed: compile all 33 (post volumes and scripts change them at run time) |
| GI probes, hardware trace | `gi/gpu.rs` (`gi_update.slang` `gi_trace` with `GI_RAY_QUERY`) | `caps.ray_tracing` | +1 | Fixed: compile both forms |
| Photon hardware tracer | `gi/photon/tracer.rs` (`trace_hw.slang` with `TRACE_RAY_QUERY`) | `GiTier` `high` or `epic` on a device with hardware tracing | 1 (always with the define; part of the 136) | Fixed |
| Cloth | `concordia-cloth/src/gpu.rs` (`cloth.slang`), built by `play.rs` | The entry alone | 4 | Fixed |
| Sparx fixed passes | `sparx_draw.slang` (9), `sparx_passes.slang` (5), `sparx_sort.slang` (3), `sparx_ribbon.slang` (2) | The entry alone | 19 (part of the 136) | Fixed |
| Sky and fog domains | `sky.slang`, `fog.slang`, `fog_volumes.slang`, built-in `fog_medium.slang` and `height_fog.slang` (imported, not compiled alone) | The entry; materials add variants (below) | Part of the 136 | Fixed |
| Decals | `concordia-material/shaders/decal.slang`, applied in `forward.slang`'s light loop; binned by the light culler (`cluster.slang`) | Nothing: decals are rows (21.18), with no graph | 0 extra | Nothing to do |
| Billboards and 3D text | `sprites.rs` (21.19): ordinary mesh draws | Their materials (below) | 0 extra | Nothing to do |
| Editor-only views | `overlay.slang`, `grid_vs`/`grid_fs`, `hzb_view_fs`, `gi_view.slang`, the debug and `coc`/`bloom` views | `ViewMode` and the editor overlay | About 10 | Leave out of the pack; the player should refuse those view modes |
| Import-time checks | `concordia-render/src/slang_material.rs` (`shader_check.slang`, M21 21.14a) | Each imported Slang material, at import | 0 in the player | Leave out: the player never imports |
| Path tracer | `concordia-pathtrace/src/gpu.rs` `kernel_request` (`pathtrace.slang` `trace_pixels`) | `PT_RAY_QUERY`, `PT_DECALS`, `PT_CUSTOM_LIGHT`, `PT_SKY_MATERIAL`, `PT_GRAPHS` plus one generated module holding every graph in the scene | 2^5 forms per scene's graph set | Leave out: the path tracer is a tool `concordia-app` adds (D1), not part of the player |

**Fixed total:** about **175 compile requests per target** (136 render entries, the mesh-route stages, VSM and the Photon hardware tracer among them; 32 more tonemap forms; 1 GI ray-query form; 4 cloth kernels), less about 10 editor-only. A pack carries one target.

### Material variants (reachable)
A material's variants come from its **program shape** (`concordia-render/src/shape.rs` `ProgramShape`, ADR-0068 and ADR-0386). A shape is fixed by the material after `fit_budget` with the effective closure budget, which is the lower of the project's `[render] closure_budget` and the platform's (8 on Metal and Vulkan). Values (colours, textures, parameters) are rows, not defines, so materials of one shape share their code.

| Source | What selects a variant | Requests per material | Cook |
|---|---|---|---|
| One-slab material, no graph | Nothing: the base `fs` | 0 extra | Nothing to do |
| Layered or mixed program (`ProgramShape` without a graph) | `SHAPE_OPS`, `SHAPE_KINDS`, `SHAPE_SLABS`, `SHAPE_CLOSURES`, `SHAPE_FEATURES`, `SHAPE_LAYERED`; `SHAPE_LIGHT` for a custom-lit slab (21.16: Godot's light models, toon, rim and wrap are row values under `FEATURE_LIGHT`) | 2: forward `fs` and the surface cache's `card_capture_fs` | Reachable: fit, compile the program, take its shape |
| Shader graph (`concordia-material-graph` `emit_slang`), named by the code's blake3 | `SHAPE_SHADER` and the drive table (`SHAPE_DRIVE_USES`/`_SRC`/`_DST`/`_FIELD`); `SHAPE_WPO` (21.13), `SHAPE_PDO` (21.71), `SHAPE_FOG` (21.78, forward only), `SHAPE_LIGHT_FN` (21.16, custom-lit only); the generated module on the include path | Up to 13: `fs`, `card_capture_fs`, the mesh `vs` (with a World Position Offset), `prepass_normals_fs` and `prepass_lobes_fs`, and the four mask passes' fragment entries (`shadow_cutout_fs`, `shadow_optical_fs`, `vsm_page_cutout_fs`, `vsm_page_translucent_fs`) with their vertex entries per pass shape. Each pass takes only the drives it reads (`PassDrives`), so a pass that reads none keeps the base shader. A plain opaque graph needs about 4 | Reachable: the same functions the renderer calls (`ProgramShape::pass`, `ShaderShape::vertex`) list them |
| Translated Godot `.gdshader` (`concordia-import-godot/src/shader/translate`), VisualShader (`shader/visual`), and shader code held in a script constant (21.55, `map/world/script_shaders.rs`) | They become Slang materials at import, then the row above applies | As a shader graph | Reachable: an imported material is an asset like any other |
| Scene colour and depth (`SceneColor`, `SceneDepth`) | Inside the generated code: they change the hash, not the defines | As a shader graph | Reachable |
| Sky material (21.17) | `sky.slang` `sky_material_fs` with the graph | 1 | Reachable from the scenes' environments |
| Fog-volume material (21.17, 21.124) | `fog_volumes.slang` `fog_volume_media` with the graph, plus `FOG_DENSITY_DRIVE` when it drives density | 1 | Reachable from fog volumes |
| UI and post-process materials (21.40, 21.57, 21.61, 21.86) | `draw_target.slang` `draw_target_fs` with the graph. The format (RGBA8, the HDR colour, or the display format after tonemapping) and the blend are pipeline state | 1 | Reachable from widgets, post volumes and render-target draws the scenes hold |
| Particle materials (21.47) | `sparx_draw.slang` `sparx_sprite_fs` with the graph | 1 | Reachable from effects |
| Material instances (Unreal's dynamic instances; `create_material`, `set_parameter`) | Nothing: parameters are rows, so an instance shares its parent's shape. Unreal static switches resolve at import | 0 | Reachable if the parent is |
| Baked noise and gradient textures (Godot's `NoiseTexture2D`, `GradientTexture`) | Nothing: they are textures, baked at import or made by scripts on the CPU | 0 | They are assets for 19.3, not shaders |

### Sparx emitter kernels (reachable)
| Source | What selects a variant | Count | Cook |
|---|---|---|---|
| `concordia-sparx/src/codegen` (`GeneratedKernels`), written to the DDC's `sparx-kernels/<key>.slang` and compiled by `concordia-render/src/sparx/mod.rs` | The emitter's module stack (39 built-in modules embedded with `include_str!`, plus `asset:<id>` Slang modules), its data interfaces (6) and its defines (none today). The key is content-addressed, so emitters with equal stacks share kernels | 2 per distinct stack (`sparx_spawn`, `sparx_update`) | Reachable from the effects the scenes, prefabs and templates reference |

### Targets
| Target | Code | Notes |
|---|---|---|
| Metal (macOS) | MSL text | Compiled by the OS when a pipeline is created; a `.metallib` cache is later work |
| Vulkan (Linux, Windows) | SPIR-V | One SPIR-V serves every Vulkan device; ray-query and mesh-shader forms are compiled too and chosen by the device's capabilities |

`shaders.yml` (21.129, 21.132) already compiles representative variants for both targets on every shader PR, through the `*_compile_for_metal_and_vulkan` tests (`shape.rs`: shader-graph, pass and vertex-offset variants; `pathtrace/gpu.rs`). The cook's enumerator should become the source those tests draw from, so CI checks the same list the cook writes.

## Quality tiers
There is no global quality define. Quality reaches shaders in three ways, and each is covered by the fixed list or the material shape:
- **Render settings choose which fixed kernels run**, not how they compile: `GiTier` (`low` probes, `medium` Photon through the distance field, `high` hardware tracing), `[render] shadows` (cascades or virtual shadow maps), temporal, fog and post. Compiling the whole fixed list covers every tier.
- **Device capabilities** (ray queries, mesh shaders, VSM support) choose between forms. Compile all of them.
- **The closure budget** changes material shapes (`fit_budget`). It is fixed per project and backend today. If M19's player settings let a quality level lower it at run time, every reachable material's shapes must be cooked once per budget offered.
- `UserSettings`' quality levels (0–4, `MAX_QUALITY`) are stored but reach no shader yet (19.1b leaves "quality levels" for M19).

## How many
- **Lamplight (D13):** 6 materials, 3 of them layered and none with a graph, and no effects. About 175 fixed requests plus 6 material requests per target. That is too few to prove the material path, which is why the gate adds the local port check (D14).
- **A large imported game:** one shader graph per translated `.gdshader` or VisualShader, each needing 4–13 requests, plus 2 per layered material and 2 per distinct emitter stack. A few hundred materials give a few thousand requests. Each request is a `slangc` run (roughly a fraction of a second to a second; not yet measured), so the cook runs them in parallel through `CachedCompiler`, and a re-cook with a warm DDC compiles nothing.

## The discovery rule (19.2 and 19.3)
1. **Static first.** The cook lists every request from the project, with no playing:
   - the **fixed list**: every engine-owned request above, less the editor-only ones, for the pack's target.
   - for **each material the cook reaches** (19.3's reachability walk, including parents of instances and materials listed by name in the manifest): fit with the project's effective closure budget, compile the program, take its `ProgramShape`, and list the requests for its domain (surface stages and the pass shapes its graph needs; sky; fog volume; draw target; sprite).
   - for **each effect the cook reaches**: generate its kernels (`concordia-sparx` codegen) and list 2 requests per distinct key.
2. **One enumerator, beside the code that compiles.** Each module that compiles shaders exposes the requests it can make (for example a `requests(...)` function next to `Pipelines`, `GiProbes` and `GpuCloth`). The renderer's lazy compile sites and the cook call the same functions, so the two can't drift. The `*_compile_for_metal_and_vulkan` tests switch to this list.
3. **Replays check it.** The discovery pass (19.2) plays the cooked scenes and the game's replays at every quality tier through a recording `ShaderCompiler` decorator. Any request it records that the static list lacks fails the cook and names the request. That is a bug in the enumerator, never a reason to add it by hand.
4. **The pack holds the union,** keyed by logical request key, for one target. In the player, `PrecompiledCompiler` answers from the pack, and a miss is an error that names the file, entry, defines and material (D3).

## Risks: variants known only at run time
| Risk | Why it can't be listed ahead of time | Proposed handling |
|---|---|---|
| **Effects built by scripts** (`create_effect`, 21.50, from `.vfx.ron` text) | The stack is in a string the script builds while it runs, so its kernel key is unknown until then | Built-in modules only, so the stack space is finite but large. Proposal: the importer lowers constant descriptions to effect assets, as 21.55 does for shader constants. The replay check catches the rest, and an unknown key is a loud error. *Open question for the author.* |
| **Materials named by scripts** (instances' parents, render-target draws, `load` by path) | A script names the asset in a string | Assets the manifest lists for loading by name (19.3), plus a static scan of the string literals in the project's scripts that name material paths. The replay check catches the rest |
| **Closure budget lowered at run time** | If a quality setting changes the budget, shapes change | Cook every reachable material once per budget the game's settings offer; until then the budget is fixed |
| **Device-dependent forms** | Ray queries, mesh shaders and VSM depend on the GPU | Compile every form (fixed list) |
| **Cloth falls back to the CPU quietly** | `concordia-cloth/src/play.rs` turns a failed compile into the CPU solver | In the player a missing cloth kernel must be the D3 error, not a silent fallback |
| **The emitter's or library's version** | Generated module names come from the emitted code, so another engine build emits other hashes | The pack records the engine version (`package.ron`); the player refuses a pack from another build |
| **Generated modules on disk** | `Pipelines` writes `shader_graph.slang` under the DDC's `material-shaders/<hash>` and puts that folder on the include path | The player never writes them: `PrecompiledCompiler` matches on the hash in the logical key |
| **Hot reload** (`ShaderLibrary`) and file watching | Dev only | Off in the player (19.1b) |
