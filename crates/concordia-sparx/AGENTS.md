# concordia-sparx: agent guide

## Purpose
Everything about Sparx particle effects that needs no GPU. Today: the `.vfx.ron` effect model (`format`) and its structural validation (`validate`), attribute layouts (`layout`), the module contract and built-in library (`module`, `contract`, `modules/`), project module import (`module_import`), the CPU reference's module mirrors (`reference`), template code generation (`codegen`), data interfaces (`interface`) and the `vfx` engine module (`engine`: the `VfxEffect` component, `VfxBurst`, `VfxRuntime`, the particle clock, seeds, durations and extraction records). Also the shared simulation rules (`sim`: instance parameters, spawn counts) and the CPU reference simulator (`reference::simulate`). The library never depends on `concordia-rhi`, `concordia-shaders` or `concordia-render` (check with `cargo tree -p concordia-sparx -e normal`): kernels compile through the injected `codegen::KernelCompiler`, whose engine implementation is `concordia_render::sparx::SparxKernelCompiler`. Tests reach slangc and a device through dev-dependencies.

## Public entry points
- `format::Effect`, `Emitter`, `SpawnRule`, `ModuleUse`, `ParamValue`, `Value`, `RendererDesc`: the reflected effect model. A renderer (M11 11.8) names `Blend` (`Additive`, `PremultipliedAlpha`, `AlphaClip`), `Lighting` (`Unlit` or `Lit`, required: no default), `Facing`, `SortMode`, `Flipbook` and `Orient`; its attributes are read when the layout has them, never added to it (`validate` checks their names and types).
- `read_effect(text)`: `.vfx.ron` text to a valid `Effect`, or every `VfxDiagnostic` found.
- `validate(&Effect)`: structural checks on a model built in code (modules not looked at).
- `validate_with(&Effect, &dyn ModuleResolver)` and `read_effect_with(text, resolver)`: also each module use against its descriptor (reference, argument names, types, ranges) and `contract::check_stacks` per emitter. Built-ins resolve through `builtin_module`; `asset:` modules through the `ModuleResolver` (any `Fn(&str) -> Result<Option<ModuleDescriptor>, String>`; `NoAssetModules` resolves none).
- `validate::is_reserved_attribute`: `layout::Builtin::ALL` plus `INTERNAL_ATTRIBUTES` (`alive`); the one list of reserved names.
- `effect_import::EffectImporter`: `concordia-assets` importer `vfx` for `*.vfx.ron`, a `VfxEffect` artifact of the validated `Effect` (registered by the `vfx` engine module in 11.5).
- `write_effect(&Effect)`: canonical text through `concordia_scene::write_document` (ADR-0009).
- `layout::AttributeLayout::new(capacity, attributes, uses)`: the pruned structure-of-arrays layout, its byte counts and `slang_declarations()`; `AttributeUse` is the per-user read/write/default input.
- `module::ModuleDescriptor`, `read_module`, `write_module`, `BUILTIN_MODULES`, `builtin_module`: `.vfxmod.ron` descriptors and the built-ins in `modules/`.
- `contract::check_stacks`, `lint_module_source`: the module contract, as `Contract` diagnostics. `Stacks::interfaces` is the set of data interfaces the emitter has (11.10's registry fills it); `contract::ALIVE` is the per-tick kill flag.
- `module_import::VfxModuleImporter`, `read_project_module`: project modules (`<name>.vfxmod.ron` beside `<name>.slang`, under `assets/vfx/modules/`), every problem as `file:line: message`.
- `codegen`: `assemble(&EmitterSource, &AttributeLayout, &KernelInputs) -> GeneratedKernels` fills the versioned template (`TEMPLATE_VERSION`) by string substitution: one Spawn and one Update kernel. `layout_for`/`attribute_uses` build the layout from the module descriptors (`alive` stays kernel-local). `compile_kernels(&kernels, KernelTarget, &KernelStore, &dyn KernelCompiler<Module = M>)` writes the sources to `<ddc>/sparx-kernels/<key>.slang` and compiles them through the injected compiler (`KernelRequest` in, `Module` or `Vec<KernelError { file, line, col, message }>` out); errors are `Compile` diagnostics with a `CompileSite { module, emitter, stage, file, line, col }`. `prelude()` is the one Slang `SparxCtx` and `sparx_random`; `module_structs` the generated `<Name>Reads/Writes/Params`. `KernelInputs` holds module code (`ModuleCode::builtin`, `::project`), data interface APIs (`InterfaceCode`; `builtins()` has the registry's) and defines. `GeneratedKernel::interfaces` lists the kernel's interfaces in slot order.
- `interface`: the `DataInterface` trait (`name`, `version`, `slang_api`, `params`, `requirements`, `fallback`, `bind(&FrameInputs)`, `cpu_mirror`) and `InterfaceRegistry::builtins()` (`transform`, `scene_depth`, `scene_sdf`, `curve`, `texture`, `game_params`); `pack_table`/`resolve_table` lay out a dispatch's interface buffer; `EmitterResources` gives `Curve`/`Texture` argument slots; `parse_curve`, `bake_curve`, `curve_lut_cached`; `check_bind_path`, `read_bound_json`; `TransformHistory`. Mirrors are test oracles (`MirrorSet`, read by module mirrors through `MirrorCtx::interfaces`).
- `validate_for(effect, modules, &InterfaceEnv)`: `validate_with` against what one engine provides (an interface whose requirement is unmet is a `Contract` diagnostic naming it and the fallback); `validate_with` assumes every built-in interface.
- `engine::check_effect_params`, `resolve_params`, `instance_inputs`: `VfxEffect.params` overrides (`Bind("Component/field")`, `Entity(id)`) checked through reflection and resolved per instance; `EffectInstance::bound`/`entities` are read at extraction.
- `engine::VfxModule` (`[vfx]`, `VfxSettings { max_catch_up_ticks }`), `engine::register_types`, `engine::importers` (`EffectImporter`, `VfxModuleImporter`; `concordia-app` adds them to `[assets]` when `[vfx]` is on) and `engine::play_setup(settings, session_seed, world)`: `VfxRuntime` registered presentation-only, the exclusive Presentation system `vfx.triggers`, and the session's `VfxPlay` clock (`Engine::play_state::<VfxPlay>()`; `take_frame()` gives a frame's at most `max_catch_up_ticks` `ParticleStep`s).
- `check::check_effect(path, text, &dyn ProjectModules, &InterfaceEnv, Option<&Compile>)` (M11 11.11): an effect's text checked all the way down (shape, `validate_for`, then each sound emitter's layout, generated kernels and, with a compiler, compiled kernels), every diagnostic located (`validate::locate` sets `VfxDiagnostic::location`: file, line, column). `vfx.validate` and reloads run it. `module_import::ModuleSources` reads `asset:` modules from their files now (through the asset database's index), so an edit counts before it is imported; `codegen::CheckOnly` adapts any `KernelCompiler` to `Module = ()`.
- `engine::VfxValidate` (`vfx.validate`, read-only, no GPU; `{ path } | { effect }`), `engine::VfxModule::with_compiler(VfxCompiler)` (injected by `concordia-app` through `concordia_render::sparx::vfx_compiler`; without one, kernels are generated but not compiled and the result says so) and `with_requirements` (the interfaces this engine provides; `concordia-app` gives `SdfClipmap` only with Photon's GI). `engine::VfxState` (engine state: compiler, interfaces, `reloads()`), `engine::sync_effects` (run from `after_sim`, also after `sim.step`): effects in play whose files changed (`AssetDb::source_key`, gated by `AssetDb::revision`) are checked again; a good build bumps the kernel generation (`KernelGenerations`, which `vfx.triggers` turns into a `VfxRuntime::generation` bump on the next tick) and lists emitters whose layout changed (`EffectStatus::pool_reset`); a bad one keeps the last good kernels and its diagnostics. Logs under `concordia::vfx`.
- `engine::VfxStats` (`vfx.stats`, read-only): each play-world instance's emitter counts from the injected `engine::VfxTelemetry` (`VfxModule::with_telemetry`; `concordia-render::sparx::SparxTelemetry` implements it, read two frames late) with its kernel generation and last reload. A reload changes nothing in the world: the renderer swaps kernels under running instances (`VfxRuntime::generation` moves only on restarts).
- `effect_import::effect_assets` and `EffectImporter::dependencies`: the imported assets an effect names (`asset:` modules, textures, curves), so editing a module (or its `.slang`) re-imports the effects using it.
- `engine::VfxEffect` (hashed component), `EffectCull`, `VfxBurst` (signal), `VfxRuntime` (presentation-only: `local_time`, `bursts` tagged with the `PendingBurst::step` they spawn on, `generation`, `session_seed`).
- `engine::effect_duration(&format::Effect, overrides)`: `Finite(seconds)` or `Endless`, from the emitters (see the module doc for the rule); `engine::instance_seed(session_seed, entity, emitter, seed)`; `engine::EffectInstance::extract(world, entity, matrix)` (`emitter_seed`, `random_key` into `reference::random::RandomKey`), which `concordia-render`'s extraction carries.
- `sim::instance_params(&Effect, overrides)` and `sim::spawn_count(&Emitter, &SpawnInputs)`: an instance's parameter values and the particles a step requests (`Rate`, `Burst`, `PerDistance`), shared by the GPU runtime and the reference so their spawn counts never differ.
- `reference::simulate(&Effect, &ReferenceRun) -> ParticleSet` and `ReferenceSim` (stepped): the CPU reference simulator, with the GPU passes' spawn, update and compaction rules (slots, dead stack, alive-list order, the five counters); built-in modules only. A test oracle only.
- `reference::random::sparx_random`, `sparx_argument_random`, `sparx_argument_between` and `reference::modules` (`MODULE_MIRRORS`, `run_builtin`, `run_module`): the CPU reference's RNG and one Rust mirror per built-in. A test oracle only, never a runtime path.

## Invariants
- Every built-in module has exactly one CPU mirror (`every_builtin_module_has_a_cpu_mirror`), computing the same math in `f32` with the same random streams.
- A module's writes are inout: they start as the attribute's current value, so a module may write conditionally (the kill modules only ever clear `alive`). The template loads them before each call.
- Generated kernels are byte-identical for the same inputs; a kernel's key covers the template version, stage, source (the glue's file name aside), interface versions and defines, so emitters with identical stacks and layouts share kernels. Change the template's text only with a `TEMPLATE_VERSION` bump.
- Template v2's entry points use `sparx_sim.slang`'s ABI (`import sparx_sim;`, `uniform SparxSimPush push`); `concordia-render::sparx::sim` runs them. Parameters are read as 4 words each (`codegen::param_words`). Change the ABI, the passes and `SparxSimPush` together, with a template bump.
- Modules are emitter-relative (ADR-0240 item 8): a spawn module never adds the emitter's origin. A `World` emitter's Spawn glue places new particles by the `transform` interface (position by the world matrix, velocity by its linear part), and the reference does the same (`place`); `Local` particles are placed by the renderer at draw time. A spawn module needing a world quantity converts it into the emitter's space (`sparx_transform_local_vector`).
- Kernels reach the pool one way: the prelude's `sparx_get_<type>`/`sparx_set_<type>` on a bindless `uint*` at the layout's `sparx_<name>_address`.
- A `Random` argument is drawn once per particle (tick left out of its key; ADR-0240 item 7); module code's `sparx_random` keeps the tick.
- Slang's `SparxCtx` and `sparx_random` exist once, in `src/codegen/prelude.slang`, and match `reference::random` bit for bit (`gpu_and_cpu_random_agree`).
- `write_effect` output is canonical: `read_effect` then `write_effect` gives the same bytes.
- Validation collects every error, never just the first; each has a JSON Pointer `path` into the effect.
- Names (params, emitters, attributes, arguments) follow ADR-0068: `[A-Za-z0-9_-]+`.
- Emitter capacity is 1..=4,194,304; rates are finite and at least 0; bounds are non-empty.
- No GPU dependency.
- Effects never change the world hash: only `VfxEffect` and pending `VfxBurst`s are simulation state; `VfxRuntime` is presentation-only and written only by `vfx.triggers`, which writes nothing else (`vfx_effects_world_hash_is_identical_with_and_without_the_vfx_module_running`, `vfx_effects_replay_checkpoints_are_unchanged_by_effects` in `tests/`).
- One particle step per unfrozen play tick, by the scaled `dt`; none while `time_scale` is 0; the edit world has no `VfxRuntime` and never simulates.
- Reserved attribute names come from `layout::Builtin::ALL`; never keep a second list.
- `reference::simulate` steps exactly as the generated glue: Spawn with every attribute zero; Update ages before the stack and moves after it, and runs on a particle's spawn step too. Change both together.
- Spawn counts come only from `sim::spawn_count`; the GPU clamps them to free slots, counting the excess in `dropped`.
- Interfaces extend the trait, never the codegen: an API names its slot through `SPARX_INTERFACE_SLOT` and reads its record through `sparx_interface(ctx, slot)`; every interface has one CPU mirror (`each_interface_matches_its_cpu_mirror`). `scene_sdf` samples through `clipmap.slang` (`concordia-render/shaders`), never a copy.
- A reload never touches simulation state: it moves the presentation-only `VfxRuntime::generation` and nothing else (ADR-0242 item 7); a failed reload keeps the last good kernels.
- `Bind` and `Entity` belong only in `VfxEffect.params`; bindings read simulation state into presentation, never the reverse.

## How to test
`cargo nextest run -p concordia-sparx` (needs `SLANG_DIR`; the codegen, module and interface tests run `slangc`, and the GPU tests (`gpu_and_cpu_random_agree`, `tests/interface.rs`) skip without a device unless `CONCORDIA_REQUIRE_GPU`/`CONCORDIA_REQUIRE_VULKAN` is set). `compile_times_are_reported` prints cold and cached compile times (V10: reported, not asserted). The engine-level tests: `cargo nextest run -p concordia-tests --test integration -E 'test(/^vfx_effects::/)'`.

## Common tasks
Add a built-in module: `modules/<name>.vfxmod.ron` (canonical) and `modules/<name>.slang` with the generated signature, add the name to `BUILTIN_MODULES`, write its mirror in `reference::modules` (added to `MODULE_MIRRORS`) with a hand-computed test in `tests/reference.rs`, accept its snapshot. A module naming a data interface compiles against the real API (`tests/module.rs`'s harness includes the registry's), and its mirror reads the interface's mirror through `MirrorCtx::interface`. Its kernel compiles in `every_builtin_module_compiles_in_a_generated_kernel`.

Add a data interface: implement `DataInterface` (a `slang/<name>.slang` API reading `sparx_interface(ctx, SPARX_INTERFACE_SLOT)`, a binding in that record's layout, a mirror type with `mirror_any!`), add it to `InterfaceRegistry::builtins`, and a probe in `each_interface_matches_its_cpu_mirror`. No codegen change.

Change the kernel template: edit `src/codegen/template.rs` or `prelude.slang`, bump `TEMPLATE_VERSION`, review and accept the `codegen__kernel_*` snapshots, and keep `reference::random` in step with the prelude.

Add a field to the format: add it with a one-line doc, `#[serde(default)]` if optional, a `#[reflect(range(..))]` if bounded; add its checks to `validate`; accept the `schema_snapshot_of_vfx_types` and round-trip snapshots after reviewing them.

## Don'ts
- Don't stop validation at the first error.
- Don't hand-format RON; use the scene document writer.
- Don't add GPU types here; they go in `concordia-render::sparx`.
- Don't declare `SparxCtx` or `sparx_random` anywhere but `prelude.slang`.
- Don't add `concordia-shaders` (or anything reaching `concordia-rhi`) as a library dependency; extend `KernelCompiler` instead.
- Don't let simulation read particles: nothing outside `vfx.triggers` writes `VfxRuntime`, and gameplay ends one-shots by `effect_duration` and a `Timer`, never by asking the GPU.

## References
- Epic Games, public Niagara documentation (Unreal Engine 5 "Overview of Niagara", "Niagara Key Concepts"): vocabulary only (emitters, module stacks, spawn and update stages, renderers, data interfaces). No Unreal source consulted (docs/clean-room.md).
- RFC 6901 (JSON Pointer) for diagnostic paths.
- Robert Bridson, Jim Hourihan, Marcus Nordenstam, "Curl-Noise for Procedural Fluid Flow" (SIGGRAPH 2007): `curl_noise_force`, a divergence-free flow as the curl of a vector potential (here two plane waves per component).
- Tom Duff et al., "Building an Orthonormal Basis, Revisited" (JCGT 2017): the basis in `init_velocity_cone`.
- Lutz Latta, "Building a Million Particle System" (GDC 2004) and Gareth Thomas, "Compute-Based GPU Particle Systems" (GDC 2014): dead lists and alive lists, as the reference simulator keeps them.
- Mark Jarzynski, Marc Olano, "Hash Functions for GPU Rendering" (JCGT 2020): the PCG hash behind `sparx_random`.
- Gareth Thomas, "Compute-Based GPU Particle Systems" (GDC 2014): screen-space depth collision (`collide_depth`). John C. Hart, "Sphere Tracing" (1996): signed distance fields (`collide_sdf`).
- BLAKE3 specification (O'Connor, Aumasson, Neves, Wilcox-O'Hearn, 2020): instance seeds. Glenn Fiedler, "Fix Your Timestep!" (2004): the fixed particle step and bounded catch-up.

## Status
M11 11.1a: effect format, canonical text and structural validation. 11.3a: module descriptors, contract checks, the source lint and five built-ins. 11.1b: module-argument checks, contract checks in `validate_with`, `EffectImporter`, reserved names from `layout::Builtin`. 11.3b: nineteen built-ins, their CPU mirrors and `sparx_random`, `VfxModuleImporter`, the interface availability check. 11.4: template codegen (`SparxCtx`, `sparx_random`, `#line`, kernels cached in the DDC). 11.5: the `vfx` engine module (`VfxEffect`, `VfxBurst`, `VfxRuntime`, `vfx.triggers`, the particle clock, instance seeds, effect durations, `EffectInstance`). 11.6a: `sim` (instance parameters, spawn counts) and the CPU reference simulator `reference::simulate`. 11.6b: template v2 (the simulation's entry points and bindings; the GPU passes are `concordia-render::sparx`). 11.10a: data interfaces (the trait, six built-ins and their mirrors, `Curve`/`Texture` arguments, `Bind`/`Entity` overrides, `collide_depth`, `collide_sdf`, template v3). 11.10b: `reference::simulate` mirrors data interfaces (`ReferenceRun::instance`, `::frame`) and spawns `PerDistance` over the instance's movement. 11.8 (world-space spawning): template v4, `World` Spawn kernels place spawns through `transform` v2 (`sparx_transform_vector`, `_local_vector`), `ReferenceSim::set_instance`. 11.9: the `Ribbon` renderer format (`RibbonUv`, `RibbonFacing`, `max_segments`, `max_gap`) and its checks; ribbon emitters' layouts gain `ribbon_id` and `spawn_index` (the Spawn glue sets `spawn_index` to `Id`); `sim::spawn_placement` places a step's spawns along the instance's movement (template v5, record words 8–11), shared by the GPU recorder and the reference. 11.3 (2026-12-01): `init_rotation`, the 22nd built-in (the only writer of `rotation`, so `rotate` is usable; a random spin is `rotate`'s `rate` as a `Random` argument).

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
