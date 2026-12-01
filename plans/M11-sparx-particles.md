# M11: Advanced particles (Sparx)
Status: In progress (ADR-0015; 11.1a, 11.2 and 11.3a built 2026-11-29; 11.1b, 11.3b, 11.4, 11.5, 11.6a and 11.6b built 2026-11-30) · **Refined 2026-11-29 against the code after M2, M4, M8 and M9; V1 and V4 approved by the author (2026-11-29), V2–V3 and V5–V12 and Q16–Q17 approved (2026-11-30)** · Depends on: M1 (compute, render graph, `ShaderLibrary`, hot reload, `render.stats`); M2 (signals, materials, scripts, replay; gate passed 2026-11-23); M3 Studio (roster, `studio sync`); M4 (indirect draws 4.3a, deterministic prefix sums 4.4, per-pass timing 4.1, TAA reactive mask 4.6, the Vulkan backend 4.1v); M9 (the sorted translucent pass 9.8a1, fog 9.8a2, the lighting volume 9.8b1, the global distance field 9.2); M7 7.0b for budgets · Detail level: **Refined; 11.0 ready to execute, later phases refined as each starts** · Estimated effort: ~18.5 weeks (range 14–23), author plus agents

> *(Original outline; superseded where the refinement above disagrees.)* Outline plan with phase breakdowns and test lists. Refine in phase 11.0, once M2's material renderer (2.3b) and the port's first levels exist: measure compute and draw throughput on the reference machine, spike the three risky pieces (Slang `#line` attribution, atomics and indirect draws on Metal), fix the gate budgets, and settle the open questions.

## M11 refinement (2026-11-29, against the code after M2, M4, M8 and M9)
**V1 and V4 were approved by the author on 2026-11-29; V2–V3, V5–V12 and the new open questions Q16–Q17 were approved as recommended on 2026-11-30.** Where this section disagrees with the phase text further down, this section wins. Unlike M10, the outline's core still stands. When this refinement was written no particle code existed; since then `concordia-sparx` has the `.vfx.ron` format and its validation (11.1a, 11.1b), attribute layouts (11.2), the module contract, nineteen built-in modules with CPU mirrors and the module importer (11.3a, 11.3b), and template codegen to cached MSL and SPIR-V kernels (11.4). Nothing runs on the GPU yet: `concordia-render::sparx`, the `Effect` component and the `vfx.*` tools are still to come (11.5 onward). What the refinement changed is what Sparx can build on.

> **Implementing agent, start here.** Read `plans/README.md`, this section, then ADR-0015. Work one step at a time: one branch `m11/11.<n>-…` from `main`, one PR, test-first, with an *As built* entry and the Status line updated in the same PR. Perf is measured and reported, never a failing test; budgets go to M7 (V10). Cases that miss a quality bar are asserted as known gaps (`tests/src/known_gap.rs`), never left out. Test GPU code on both backends (Vulkan on the RTX 3090, Metal on the M3 Pro).

### As built
- **11.6b, GPU spawn and update (2026-11-30).** `concordia-render::sparx::{pool, sim}`, the fixed passes `shaders/sparx_passes.slang`, the shared ABI module `concordia-shaders/shaders/sparx_sim.slang`, **template v2** (`TEMPLATE_VERSION` 2) in `concordia-sparx`, and the recording test backend `concordia_testkit::recording::RecordingDevice`. `concordia-sparx` stays GPU-free (`cargo tree -p concordia-sparx -e normal`: no rhi, shaders or render).
  - **Pools** (`pool.rs`): one per emitter definition. `SliceAllocator` gives each live instance (by key) a slice, the lowest free one, and grows by doubling the slice count (whole slices); `PoolBuffers` holds, per slice, the attribute regions at `layout.instance_offset(s)`, a dead stack, alive lists A and B, survival flags, and `COUNTER_WORDS` (8) counters: `alive`, `dead`, `spawned` (the spawn counter, so the next `Id`), `killed` and `dropped`, plus this step's spawn and listed counts. The pool also holds the flags' exclusive sums, the spawn and listed counts and their sums, the dispatch arguments (spawn, update) and one `DrawIndirect` per slice. On growth, new buffers are made and the old slices are copied in at the same offsets (attributes, counters, lists, draws), so a live instance never moves. A pool past 4 GiB of 32-bit addresses is a `RenderError::Sparx` (new variant).
  - **Passes per step and definition** (`sim.rs`; `SparxSim::frame(&FrameInput { steps, instances, view_proj }) -> SimFrame { commands, keep, hidden }`): `sparx_setup` (one thread per slice: the uploaded request clamped to `dead`, the excess added to `dropped`; listed = alive + spawned); two scans (spawn counts, listed counts); `sparx_args` (one thread: indirect dispatch arguments, 64 threads a group, 2D past 65,535 groups); the generated `sparx_spawn` (indirect: thread `t` finds its slice by binary search over the sums, pops `dead[dead - 1 - j]`, `Id` = spawn counter + `j`, appends to the alive list); the generated `sparx_update` (indirect over every listed particle, new ones included; writes the flag, a paused slice's untouched); the flags' scan; `sparx_compact` (survivors to the other list at their rank, kills onto the dead stack at `dead - spawned + (i - rank)`, flags cleared); `sparx_finalize` (counters; draw arguments: 6 vertices, `alive` instances or 0 when hidden, first instance `s * capacity`). The CPU swaps the lists per step. `sparx_init` empties new slices: dead stack `[capacity-1 … 0]`, zeroed attributes and lists, and the spawn counter at `SimInstance::first_id`. Every prefix sum goes through `scan::Scan`; there are no atomics anywhere. Instances of one definition share every dispatch.
  - **Template v2** (the entry points, push constants and pool bindings; 11.4's provisional `SparxPush` is gone): both kernels `import sparx_sim;` and take `uniform SparxSimPush push` (20 words, mirrored by `concordia_render::sparx::SparxSimPush` and checked against the passes' reflection on MSL and SPIR-V by `sparx_pushes_match_the_passes`). Per step and slice, the CPU uploads an 8-word record: flags (active, paused, visible), request, tick, seed, `dt`, and the emitter age at the step's start (Spawn's `ctx.emitter_age`) and end (Update's). Effect parameters are read as words: `sparx_load_params(p, base)`, 4 words per parameter in name order (`codegen::param_words`, `param_stride`). `SparxCtx` is built field by field in `sparx_context(push, s, id, age_word)`, so new fields don't break it.
  - **The seam for 11.10 (interface bindings):** `SparxSimPush::interfaces` (a bindless index, 0 until 11.10), and `sparx_context`, where a kernel fills `SparxCtx`'s interface fields for slice `s`. Bindings are per pool, indexed by slice (per instance); `SimInstance` gains the per-instance interface inputs then.
  - **CPU side per frame:** instances missing from `FrameInput` are released; new ones get a slice (emptied in the same frame). The bounds of each instance (`Emitter::bounds`, transformed by its world matrix) are tested with `cull.rs`'s `Frustum` (no view: all visible). A hidden instance draws 0 particles; with `PauseWhenHidden` it also neither spawns nor updates, and its emitter time stops. Otherwise each step's request is `sim::spawn_count` (while `playing`) plus the bursts tagged with that step. Records and parameters go up through `Uploads` (staged copies). The frame is a command list plus buffers to free once it has run: nothing waits on the host. `add_simulate_pass(graph, commands)` adds it as the graph pass `sparx.simulate`.
  - **Measured** (V10; reported, not asserted):
    - **Accuracy against the CPU reference:** for the core modules over 240 ticks, max relative error **3.0e-7** (absolute 9.5e-7). For curl noise over 240 ticks, max relative error **5.0e-5** (absolute 7.2e-5), so its tolerance is set at **1e-4** (2× headroom). Error is `|gpu − cpu| / max(|cpu|, 1)` per component, so components under 1 are held to 1e-4 absolute; slots, ids, list order, dead stacks and counters are compared exactly.
    - **Throughput** (release build, Vulkan, RTX 3090): 1M particles cost **0.387 ms per step** (wall clock, all six passes, 4 steps a submit, including submit and wait; an upper bound). The flags' scan over the 1M-slot pool costs **0.119 ms**.
    - **GPU load during the run:** desktop applications only (13 % utilization when it started); another agent's tests may share the GPU.
    - **V4:** atomic appends weren't built, so their difference wasn't measured; it is at most the scan's 0.12 ms, since the compact pass stays either way. Whether `[vfx] ordering` is ever needed is left to 11.0's measurement on both machines.
  - **Tests** (`concordia-render` `src/sparx/tests.rs`, on the test device's backend; Vulkan here):
    - `gpu_matches_cpu_reference_for_core_modules` and `gpu_matches_cpu_reference_for_curl_noise`: compare every 20 ticks against `ReferenceSim`, with counters, slots, ids, list order and dead stacks exact;
    - `alive_plus_dead_always_equals_capacity` (a proptest over rate, lifetime and burst; checked against the reference every tick);
    - `spawns_beyond_capacity_are_dropped_and_counted_never_silent`;
    - `no_slot_is_alive_twice` (alive plus dead is a permutation every frame);
    - `two_runs_give_byte_identical_attribute_buffers` (two instances, 120 ticks, every attribute word);
    - `alive_list_order_is_identical_run_to_run`;
    - `compaction_uses_the_shared_scan` (a source check: no `groupshared`, wave prefix, `Interlocked` or group barrier in Sparx's shaders; one `Scan::prepare` call site; the flags go through `pool.scans[2]`);
    - `dead_particles_never_render` (a kill-everything `kill_in_box`: draw instance count 0);
    - `id_wraparound_keeps_rng_and_sort_valid` (from `u32::MAX - 50`, against the reference; list order stays spawn order across the wrap);
    - `frame_path_has_no_blocking_readbacks` (20 frames through `RecordingDevice`: 0 host waits, 20 submits);
    - `instances_of_one_definition_share_one_dispatch` (the same dispatch count for 1, 2 and 8 instances);
    - `paused_hidden_instances_resume_where_they_stopped` (paused: no bit changes while hidden, then four steps on from where it stopped; `Simulate` keeps going; both draw 0 while hidden);
    - 11.2's deferred `pool_slices_never_overlap` and `pool_growth_never_moves_live_instances` (proptests over churn), and `pool_grows_by_whole_slices_and_never_moves_live_instances` (on the GPU: a live slice byte for byte through growth to 4 slices);
    - the ignored `sparx_throughput_is_reported` (the measurement above);
    - `tests/layout.rs`: `sparx_pushes_match_the_passes`;
    - `concordia-sparx`: `random_arguments_are_fixed_for_a_particles_life` now dispatches the v2 Update kernel through `SparxSimPush`; the four `codegen__kernel_*` snapshots were re-accepted after review (v2 header, `import sparx_sim`, `sparx_load_params`, the new entries).
  - **How the tests were run first:** they were written before the passes first ran, but alongside the implementation, not against a stub. The first run failed 2 of 16. `pool_grows…` caught a real bug: growth didn't copy the draw arguments. `paused…` compared the per-step scratch counter words, so the test was narrowed to the five counters.
  - **Deviations:**
    - No atomics at all: every counter is written by its slice's own thread, which ADR-0241 now says.
    - The dead list is a per-slice stack.
    - Particles are updated on their spawn step.
    - Bursts due while an instance is paused are not spawned.
    - `PerDistance` gets 0 metres on the GPU path until the `transform` interface (11.10) gives the emitter's motion.
  - **Left:**
    - Wiring `SparxSim` into `Renderer::frame` (effects shipped as assets to the render thread, `VfxPlay::take_frame` carried in the scene update, the pass before the forward pass) is 11.8's, with the draws that consume it. `add_simulate_pass` and `SimFrame` are the hook.
    - The telemetry ring and `vfx.stats` are 11.11's.
    - Hot-swapping kernels is 11.11's.
    - Every 11.6 GPU test and the throughput measurement still need a run on the M3 Pro (Metal); they are on the Pre-release testing list.
- **11.6a, the CPU reference simulator and the shared spawn rules (2026-11-30).** In `concordia-sparx` only (no GPU; `cargo tree -p concordia-sparx -e normal` unchanged): the new `sim` and `reference::simulate`. 11.6b (the GPU pool, the five passes and every GPU test) follows on its own branch.
  - **`sim` (runtime and oracle share it, so spawn counts can't differ):** `instance_params(&Effect, overrides)` (the effect's defaults with the `VfxEffect` component's `Lit` overrides, type-checked; any other override is a `SimError`) and `spawn_count(&Emitter, &SpawnInputs { params, instance_seed, window: StepWindow { start, end }, travelled }) -> u32`, the count a step *requests* before the GPU clamps it to free slots. `Rate`: `floor(rate * t)` by emitter time `t` capped at the emitter's `duration`, so a step spawns the difference across its window (`f64`); `Burst { at, count }` fires on the step with `start <= at < end`, if `at` is inside the duration; `PerDistance` is `Rate` over metres travelled (the caller supplies them; the reference's emitter doesn't move). A `Random` rate is drawn once per instance (`sparx_argument_random` with `id` and `module` both `RATE_DRAW` = `u32::MAX`, stream = the rule's index); `Curve`/`Texture` rates are errors. Sums saturate.
  - **`reference::simulate(&Effect, &ReferenceRun) -> Result<ParticleSet, ReferenceError>`** (the plan's `simulate(effect, ticks)`; `ReferenceRun { ticks, dt, first_tick, seed, params, first_id }`, `ReferenceRun::new(ticks)` = 1/60 s from tick 1) and the stepper `ReferenceSim::{new, step(bursts), time, particles}`. Emitter `e`'s seed is the new `engine::fixed_seed(seed, e)` (11.5's fixed-seed branch of `instance_seed`, factored out unchanged). `ParticleSet { emitters: { name: EmitterParticles { particles: [Particle { slot, attributes }] in alive-list order, dead (the stack), counters: Counters { alive, dead, spawned, killed, dropped } } } }`. Only built-in modules run (their 11.3b mirrors); a project module or a `Curve`/`Texture` argument is `ReferenceError::Unsupported`, never guessed.
  - **The step, which 11.6b's passes must reproduce:** per emitter, requested = `spawn_count` plus due bursts; spawned = min(requested, free), the rest added to `dropped`. Spawn `j` takes the dead stack's `free - 1 - j`th entry (the dead list starts `[capacity-1, …, 0]`, so slots `0, 1, 2, …` go first), gets `Id` = the spawn counter `spawned + j` (`u32`, wrapping; `Counters::spawned` *is* the spawn counter, and `ReferenceRun::first_id` presets it), and runs the Spawn glue: every layout attribute zero, `id` set, the stack with `ctx.emitter_age` = the step's start, and is appended to the alive list. Then every listed particle (survivors in order, then the new ones, **so a particle is updated on its spawn step and has age `dt` after it**) runs the Update glue exactly as 11.4 generates it: `age += dt`, the stack (`ctx.emitter_age` = the step's end), `position += velocity * dt`. Survivors keep their order; kills are pushed on the dead stack in list order, so the next spawn takes the last one killed. Module index: Spawn `i`, Update `spawn_stack.len() + j`; arguments as the template fills `p` (default, literal, parameter times scale with integers through `float`, `Random` per component on stream `4k + c` with the tick left out, and the integer case through the new mirrors `sparx_argument_between`/`_i32`); `ctx.tick` = `first_tick` + step.
  - **11.5's duration rule holds:** `puff_dies_out_by_its_computed_duration` runs the puff fixture at dt 1/60, 1/30, 0.013 and 0.1: every particle is dead once the step reaching `effect_duration` (1.75 s) has run, all 48 spawned, and the last died after 1.2 s. Since particles age on their spawn step, a particle spawned in the step holding `at` dies by the end of the first step reaching `at + lifetime`; `effect_duration` is unchanged.
  - Tests (`tests/simulate.rs`, each seen failing against stubbed `simulate` and `spawn_count`; the stepper-only `bursts_join_the_rules_on_their_step`, `instance_params_take_literal_overrides_of_their_type` and the proptest, which an empty pool satisfies, passed against the stubs): `reference_steps_particles_like_the_generated_glue` (hand-stepped gravity), `spawned_particles_update_on_their_spawn_tick`, `spawns_beyond_capacity_are_dropped_and_counted`, `ids_count_spawns_and_wrap_keeping_their_random_draws` (ids `u32::MAX - 2 ..= 1`, each draw equal to the mirror's for its id), `random_arguments_are_drawn_once_per_particle`, `kills_return_slots_to_the_dead_list_and_are_counted`, `bursts_join_the_rules_on_their_step`, `param_arguments_follow_instance_overrides`, `two_reference_runs_are_identical_and_stepping_matches_simulate` (the codegen `campfire` fixture, 120 steps), `project_modules_are_refused_not_guessed`, `puff_dies_out_by_its_computed_duration`, `reference_alive_plus_dead_is_capacity_and_no_slot_is_listed_twice` (proptest over capacity, rate, lifetime, ticks: alive + dead = capacity, the slots a permutation, `spawned = alive + killed` every step), `rate_spawns_floor_of_rate_times_time_inside_the_duration`, `bursts_fire_once_on_the_step_holding_their_time`, `per_distance_spawns_by_metres_travelled`, `rates_from_parameters_and_random_draws`, `instance_params_take_literal_overrides_of_their_type`.
  - **Left for 11.6b:** the GPU pool, the five passes, `Id`s on the GPU, culling, the replaced `SparxPush` and the template bump, and every GPU test (`gpu_matches_cpu_reference_*` use this oracle). The `transform` interface's CPU mirror (the reference's emitter is still and has zero velocity) is 11.10's.
- **11.5, the `VfxEffect` component, `VfxBurst`, `VfxRuntime`, the clock and seeds (2026-11-30).** The new `concordia_sparx::engine` (the `vfx` engine module, `[vfx]`); one field each in `concordia-render`'s extraction and `concordia-app`'s manifest. No GPU.
  - **Types.** `VfxEffect { effect: AssetRef, playing (default true), params: BTreeMap<String, ParamValue>, seed: Option<u64>, cull: EffectCull::{Simulate, PauseWhenHidden} }`, hashed and saved in scene text; the signal `VfxBurst { emitter, count }`; the presentation-only `VfxRuntime { local_time: f64, bursts: Vec<PendingBurst { emitter, count, step }>, generation, session_seed }` (`#[reflect(presentation)]`, and `World::register_presentation` at play start).
  - **Signal receipt (the 11.0 check).** A `Presentation` processor *may* receive signals: `Schedule::check_presentation` (ADR-0063 rule 4) restricts only component and resource access, and `audio.collect` already receives `PlayCue`. But a declared Presentation processor gets no command buffer (`CommandsInPresentation`), so it can't give a newly spawned effect its `VfxRuntime`. **`vfx.triggers` is therefore an exclusive system in the `Presentation` phase** (as `cloth.step`), reading `VfxBurst` through `World::signals` and writing only `VfxRuntime`. The plan's tick-end fallback (`&World`, state in `Engine::play_state`) was not needed.
  - **Triggers.** Each tick, per entity with `VfxEffect` (id order): a missing runtime is created; a restart (`playing` false → true, or a changed `effect` or `seed`) bumps `generation` and resets time and bursts; stopping isn't a restart, and local time keeps running so live particles can finish. Delivered bursts on a playing effect join `bursts` tagged with the particle step they spawn on (the next step, so bursts during hit-stop wait for time to resume); bursts on a stopped effect are ignored. A burst stays only while a frame can still simulate its step (`step > steps − max_catch_up_ticks`), so the renderer spawns it exactly once. Removing `Effect` removes the runtime.
  - **Clock.** `VfxPlay` (play state, `Engine::play_state::<VfxPlay>()`): one `ParticleStep { step, tick, dt }` per tick with a scaled `dt > 0`, none while `time_scale` is 0; it keeps at most `[vfx] max_catch_up_ticks` (default 4) unsimulated steps, dropping the oldest and counting them, and `take_frame()` hands a frame its steps and the skipped count. **Decision:** excess steps are skipped, not deferred, so a long `sim.step` followed by a capture renders the latest `max_catch_up_ticks` updates (the image depends on the step and frame sequence, both reproducible); `local_time` still counts every step, so durations stay tick-exact. The edit world never gets a runtime, so it never simulates.
  - **Durations** (`effect_duration(&Effect, overrides) -> Result<EffectDuration::{Finite(s), Endless { emitter, reason }}, DurationError>`). Per emitter: its last spawn (a `Rate`/`PerDistance` rule's `duration`, or the latest `Burst` at or before `duration`) plus its longest lifetime; the effect takes the longest emitter, and an emitter that never spawns ends at 0. **The documented rule:** a particle dies of age only through `kill_by_age` (no such module: `Endless`, since the Update kernel only kills through `alive`); its lifetime comes from the last spawn-stack module that writes `lifetime`, which must be `init_lifetime` (the larger upper end of `shortest`/`longest`: a literal, a `Random`'s top, or a parameter, overridden by `VfxEffect.params` or the effect's, times `scale`); an `asset:` module after it, another built-in writing `lifetime`, or a `Curve`/`Texture` argument is a `DurationError` naming the emitter and module. **11.6 must keep this rule** (or change `effect_duration` with it) if its kernel ever kills by age itself.
  - **Seeds.** `instance_seed(session_seed, entity, emitter, seed)`: the first 8 bytes (LE) of BLAKE3 over `concordia.sparx.instance_seed.v1`, the session seed (LE), the entity's UUID bytes and the emitter name (LE length, UTF-8). **Decision:** with `VfxEffect.seed` set, the session and entity are replaced by it (domain `concordia.sparx.fixed_seed.v1`), not used as the seed directly, so the effect looks the same anywhere but its emitters still get different streams. `EffectInstance::emitter_seed` and `random_key(emitter, id, module, tick)` feed 11.3b's `reference::random::RandomKey` (no second type).
  - **Extraction.** `EffectInstance { entity, world, effect, playing, params, seed, cull, runtime }`, `EffectInstance::extract(world, entity, matrix)` (`None` without a `VfxEffect` or a runtime). `concordia-render`'s `EntityItems` gains `effect` and `RenderWorld` gains `effects`, so instances travel through `SceneCache` and are resent on the ticks their runtime changes; no GPU work.
  - **Module.** `VfxModule` registers `VfxEffect`, `VfxBurst`, `VfxRuntime`, the `.vfx.ron` document type `Effect` (with every type below it) and `ModuleDescriptor`; adds the play setup; **adds no methods**. `engine::importers()` gives `EffectImporter::default()` and `VfxModuleImporter`; since `EngineModule` has no importer hook, `concordia-app` adds them to `[assets]` when `[vfx]` is present.
  - **Names (decided by the author, 2026-11-30).** The component was first written as `Effect` (the ADR's name), but the `.vfx.ron` root type is also reflected as `Effect`, and two types can't share a name in one registry. The author chose to rename the gameplay types, `Effect` to `VfxEffect` and `EffectRuntime` to `VfxRuntime`, so the file format is unchanged; ADR-0242 follows. `VfxBurst` and `EffectCull` keep their names, and so does the renderer record `EffectInstance` (it is an instance of an effect, not a component, and nothing else is called that). `schema.get` now serves the document root `Effect` too (`vfx_section_adds_the_module_its_types_and_its_importers`).
  - Tests (crate, `tests/engine.rs`): `effect_runtime_is_presentation_only` (not in `state_digest`'s parts; a `PostPhysics` processor reading it is `ScheduleError::SimulationReadsPresentation`), `burst_signal_is_delivered_once_on_the_next_tick`, `bursts_on_a_stopped_effect_are_ignored`, `restarting_or_changing_an_effect_bumps_its_generation`, `hit_stop_freezes_particle_time` (and `time_scale` 0.5 halves the step), `particle_updates_catch_up_at_most_max_ticks_per_frame`, `effect_duration_matches_its_emitters`, `puff_fixture_lasts_its_bursts_plus_its_longest_lifetime` (new fixture `puff.vfx.ron`), `instance_seed_is_stable_across_runs_and_thread_counts` (the encoding recomputed independently; 1 and 8 threads), `extraction_reads_effect_and_runtime_and_skips_the_edit_world`, `effect_component_roundtrips_in_scene_text` (insta). `concordia-render`: `effect_instances_reach_the_renderer_through_the_scene_cache`. `concordia-app`: `vfx_section_adds_the_module_its_types_and_its_importers`. `tests/integration/vfx_effects.rs`: `vfx_effects_script_module_can_burst_and_set_params` (a gameplay module linked through `ScriptsModule::link`, mirroring `Effect` and `VfxBurst` by name, no WIT change), `vfx_effects_world_hash_is_identical_with_and_without_the_vfx_module_running` (every `state_digest` part, against an engine registering the types only), `vfx_effects_replay_checkpoints_are_unchanged_by_effects` (a 600-tick recording with bursts, stops and restarts verifies at 11 checkpoints with the module running at 1 and 8 threads and with it not running).
  - **Left:** `PauseWhenHidden` is only carried (culling is 11.6's); a reloaded effect bumping `generation` is 11.11's; the renderer draining `VfxPlay` per frame is 11.6's; `concordia new` writing a `[vfx]` table is 11.11's CLI work.
- **11.4, template codegen (2026-11-30).** In `concordia-sparx`: the new `codegen` (`mod.rs`, `template.rs`, `compile.rs`, `prelude.slang`); `validate` gains the `Compile` kind. In `concordia-render`: the new `sparx` module, holding only the engine's kernel compiler adapter.
  - **`assemble(&EmitterSource { effect_path, effect, emitter }, &AttributeLayout, &KernelInputs) -> Result<GeneratedKernels, Vec<VfxDiagnostic>>`.** `KernelInputs { modules, interfaces, defines }`: module code by reference (`ModuleCode { name, file, descriptor, source }`, from `ModuleCode::builtin` or `::project(&ProjectModule, file)`; `KernelInputs::builtins()` has all nineteen), data interface APIs by name (`InterfaceCode { version, slang }`; the seam for 11.10, empty on main) and defines. One kernel per stage, each a single `.slang` with only its stage's modules. Template v1 (`TEMPLATE_VERSION`), in order: `#line 2 "<effect path>#<emitter>"`, a header and `import bindless;`, the prelude, `layout.slang_declarations()`, the interfaces' APIs the stage's modules name, `SparxEffectParams` (the effect's parameters; a name that isn't a Slang identifier becomes `sparx_param_<i>`), then per distinct module function in first-use order its `<Name>Reads`/`Writes`/`Params` (`module_structs`; an empty struct gets `uint sparx_pad`), `#line 1 "<module file>"`, its source, and `#line <n> "<effect path>#<emitter>"` with `n` the next line of the generated file, so glue errors point at the generated kernel's own line. Built-ins are reported at `crates/concordia-sparx/modules/<name>.slang`, project modules at the path the caller gives (project-relative).
  - **The glue** is `uint sparx_spawn_particle(uint* pool, uint instance, uint slot, SparxEffectParams e, SparxCtx ctx)` (and `sparx_update_particle`), returning the alive flag: a local per layout attribute (`a_<name>`) and `a_alive = 1` (kernel-local, never in the layout); per module a block that sets `ctx.module`, fills `r` from the locals, **fills `w` from the locals before the call** (inout, 11.3b), sets every parameter and copies the writes back. Spawn starts every attribute at zero (`id` at `ctx.id`) and stores them all. Update loads what its stack touches plus `id`, `age`, `position` and `velocity`, sets `ctx.id = a_id`, **ages the particle (`age += dt`) before the stack and moves it (`position += velocity * dt`) after it** (no module integrates position), and stores what the stack writes plus `age` and `position`. 11.6's reference simulator must step the same way.
  - **Module index and arguments.** `ctx.module` is the module's index across the emitter's stacks: Spawn `i`, Update `spawn_stack.len() + j`. Parameters: a missing argument is the default literal; `Lit` a literal (shortest round-trip `f32`, `7u`, `int(-3)`); `Param { name, scale }` reads `e.<field>`, times `scale` unless it is 1; `Random { min, max }` is `lerp(min, max, sparx_argument_random(ctx, 4k + c))` per component `c` of the `k`-th parameter (`sparx_argument_between` for `U32`/`I32`, both ends included), on streams from `ARGUMENT_STREAM` (`0x8000_0000`) and **with the tick left out, so a particle keeps its draw for life**; `reference::random::sparx_argument_random` mirrors it. `Curve` waits for 11.10's `curve` interface and `Texture` is refused, both as diagnostics.
  - **Checks** (all collected, kind `Compile`, pathed into the effect): an unresolved module, a module, attribute or parameter name that isn't a Slang identifier, an attribute missing from the layout or of another type, `alive` not `U32`, an unknown argument or one of the wrong type, an unknown effect parameter, two modules defining one function, an interface with no Slang API (so `inherit_velocity` needs `transform`'s stub until 11.10, as in 11.3b's harness).
  - **`SparxCtx` and `sparx_random` live in the template now** (`src/codegen/prelude.slang`, `codegen::prelude()`): 11.3b's `SparxCtx { dt, emitter_age, uint2 seed, id, module, tick }` and the chained PCG, bit for bit, plus `sparx_argument_random`, `sparx_argument_between` and word-level pool access (`sparx_get_<type>`/`sparx_set_<type>` on a bindless `uint*` at the layout's `sparx_<name>_address`). That is the one pool access path: 11.2's `sparx_load_<name>`/`sparx_store_<name>` over a `RWByteAddressBuffer`, which can't be bound under the bindless ABI, are removed from `slang_declarations()` (its constants, address functions and `struct SparxPool` stay; `layout_matches_slang_reflection` still passes, its probe now going through the address functions, and `instances_own_whole_disjoint_slices` asserts no other path is generated). `tests/module.rs`'s harness uses `prelude()` and `module_structs`; its own `SparxCtx`, `sparx_random` and struct writer are gone.
  - **Layout from descriptors:** `attribute_uses` gives one `AttributeUse` per stack module (reads and writes, `alive` removed) plus the simulation's (age, position, velocity); `layout_for` builds the `AttributeLayout` and paths its errors from the effect root (`/emitters/<e>/attributes/<name>`). Renderers' uses are 11.8's.
  - **Keys, the DDC and sharing.** Each kernel's `key` is BLAKE3 over the template version, the stage, the interfaces' names and versions, the defines and the generated source **with the glue's file name left out** (the source already holds the layout, the module sources and the arguments); `GeneratedKernels::key` combines both stages. `compile_kernels(&kernels, KernelTarget, &KernelStore, &dyn KernelCompiler<Module = M>) -> Result<CompiledKernels<M>, …>` writes each source to `<ddc>/sparx-kernels/<kernel key>.slang` (`KernelStore::in_ddc`; atomically, and only if absent) and compiles its entry (`sparx_spawn`, `sparx_update`) through the injected compiler. Emitters with identical stacks, arguments and layouts get one key and one stored file, so they compile once and share modules; a different glue name only changes how a failure is reported.
  - **The compiler is injected (V1, open question 4: the crate stays free of the GPU and of `concordia-rhi`).** `concordia-sparx` defines `KernelCompiler { type Module; fn compile_kernel(&KernelRequest { path, entry, stage, target: KernelTarget::{Msl, SpirV}, defines }) -> Result<Module, Vec<KernelError { file, line, col, message }>> }` and never names a `concordia-shaders` type. The engine's adapter is `concordia_render::sparx::SparxKernelCompiler<C: ShaderCompiler>` (`Module = ShaderModule`; it adds the built-in shader directory and maps `ShaderError::Compile`'s diagnostics, other errors becoming one positionless `KernelError`), the start of the plan's GPU-side `concordia-render::sparx`; with the project's `CachedCompiler` inside, an unchanged kernel is a cache hit. `concordia-shaders` is a dev-dependency of `concordia-sparx` again (the tests implement the trait over the shader compiler they use). `cargo tree -p concordia-sparx -e normal` lists neither `concordia-rhi` nor `concordia-shaders` (its `concordia-*` normal dependencies: api, assets, cluster, command, core, reflect, reflect-derive, scene, terra, terra-sim). **11.11's `vfx.validate` gets its `KernelCompiler` injected by whoever starts the `vfx` engine module; without one it skips compiling and says so in its result** (the seam, recorded here; the work is 11.11's).
  - **Diagnostics:** each `KernelError` maps to a `VfxDiagnostic { kind: Compile, path, message: "<file>:<line>:<col>: <message>", compile: Some(CompileSite { module, emitter, stage, file, line, col }) }`: a diagnostic in a module's file names that module, its stack position (`/emitters/<e>/<stack>/<i>`) and its file; anything else is glue (`module: None`, `file: "<effect path>#<emitter>"`, path `/emitters/<e>`). `compile` is skipped when serializing `None`, so `Schema` and `Contract` diagnostics serialize as before. An error without a position (toolchain, IO) becomes one glue diagnostic.
  - **Provisional bindings (11.6 replaces them, with a template bump):** each kernel's entry takes `uniform SparxPush { pool, params, alive, instance, first_slot, count, first_id, tick, seed, dt, emitter_age }` (bindless indices), runs one particle per thread from `first_slot` and writes the alive flag to `alive[slot]`. The alive and dead lists, `scan` compaction and per-definition dispatch are 11.6's.
  - **Measured** (V10, reported by `compile_times_are_reported`, debug test build, Linux, RTX 3090 machine): cold compile of `flames` (3 Spawn and 5 Update modules), both stages, **361 ms on MSL and 377 ms on SPIR-V**; a cache hit (generate, store check, cache lookup, both stages) **0.39 ms on MSL and 0.82 ms on SPIR-V**. Inside the provisional targets (≤ 1.5 s, ≤ 5 ms); the M3 Pro's numbers are still to measure.
  - Tests (`tests/codegen.rs`; each seen failing against a stub `assemble` first, except `gpu_and_cpu_random_agree`, which checks the moved Slang): `generated_kernels_are_byte_identical_across_runs_and_thread_counts` (1, 2 and 8 threads), `generated_kernels_snapshot` (insta, both stages of the fixture `tests/fixtures/codegen/campfire.vfx.ron`'s `flames` and `embers`, every argument kind but `Curve`; the gate effects don't exist yet), `module_order_is_preserved_in_the_kernel` (calls and definitions), `compile_error_names_the_module_file_and_line` (fixture `broken.slang`, error on line 7, reported at line 7 of that file with its module and stage, MSL and SPIR-V), `error_in_generated_glue_names_the_effect_and_emitter` (a module whose source lacks its function: the call's generated line, in `<effect>#flames`), `unchanged_emitter_hits_the_cache` and `changing_one_module_recompiles_only_its_users` (a counting `slangc` behind `CachedCompiler` on a fresh DDC: no compile on a hit; editing one module recompiles only the Update kernel of the emitter using it, and two emitters with one Spawn stack compile it once), `identical_stacks_share_one_kernel` (two effects, one key, one compile per stage, equal modules), `writing_an_undeclared_attribute_fails_to_compile` (deferred from 11.3; fixture `sneaky.slang` line 6), `every_builtin_module_compiles_in_a_generated_kernel` (all nineteen in one emitter's two stacks, `transform` stubbed, MSL and SPIR-V), `gpu_and_cpu_random_agree` (a probe kernel built on `prelude()` dispatched on the test device, 4096 draws of `sparx_random` and `sparx_argument_random` bit-equal to the Rust ones; ran on Vulkan here, skips without a device unless one is required), `the_layout_comes_from_the_module_descriptors`, `arguments_the_template_cannot_fill_are_diagnostics`, `the_template_holds_the_one_sparx_random`, `compile_times_are_reported`, and `random_arguments_are_fixed_for_a_particles_life`. The last one checks the rule on the CPU mirror (`sparx_argument_random`: unchanged over 50 ticks, different between particles, between two arguments of one module and between two uses of one module). Then it dispatches the generated Update kernel of a `clear`, `stamp`, `stamp` stack (`stamp` records its `Random` arguments `a` and `b`) over ticks 3, 4, 5 and 90. The pool's values must never change, must equal the mirror's bits, and must differ between particles, arguments and the two `stamp`s. With the prelude's `ctx.tick = 0u` removed it fails ("tick 4: the draws never change"), so it guards the rule; the Rust mirror alone was tick-free from the start, so its CPU half could not fail first. In `concordia-render`, `tests/sparx.rs` covers the adapter: `generated_kernels_compile_through_the_engine_adapter` and `kernel_errors_keep_the_module_file_and_line` (MSL and SPIR-V).
  - **Left:** the kernels' real bindings and passes (11.6); renderer attribute uses (11.8); data interfaces and `Curve` arguments (11.10; `KernelInputs::interfaces` is the seam); `ShaderLibrary` hot reload of kernels when a module changes (11.11); the Metal (M3 Pro) run of `gpu_and_cpu_random_agree` and the compile times there (on the Pre-release testing list); every gate emitter generating and compiling waits for the gate effects (11.0).
- **11.3b, the rest of the library, CPU mirrors, the importer, the interface check (2026-11-30).** In `concordia-sparx`: `modules/`, `module`, `contract`, the new `reference` (`random`, `modules`) and `module_import`; and a small extension to `concordia-assets`.
  - **Built-ins (19):** the five of 11.3a plus `spawn_point` (param `location`; `point` is an HLSL keyword), `spawn_box` (`center`, half-size `extent`), `spawn_cone` (uniform in a cone opening along +Y from `apex`: height by cube root, radius by square root), `init_velocity_cone` (uniform over the spherical cap of half-angle `angle` around `direction`, in Duff et al.'s (JCGT 2017) branchless basis; speed between `slowest` and `fastest`), `inherit_velocity` (adds `factor` times the emitter's velocity; `interfaces: ["transform"]`), `curl_noise_force` (Bridson et al. 2007: the curl of a vector potential, so divergence-free; each potential component is two fixed plane waves, `sin(a·q + φ) + 0.5 sin(b·q + χ)`, differentiated analytically, with `q = position * frequency + scroll * emitter_age`; gradient noise can replace the waves later if the gate effects need it), `vortex_force` (spin around an axis line by the right-hand rule, plus `pull`), `point_attractor` (linear falloff to `radius`, 0 for none; negative `strength` repels), `size_over_life`, `rotate` (wrapped into [0, 2π)), `kill_by_age`, `kill_in_box` (`invert` kills outside), `collide_plane` (push-out, reflection by `restitution`, tangential loss by `friction`), `flipbook_frame` (writes a custom `frame: U32` the emitter declares; once over life or looping at `rate`). Every one passes the source lint, `builtin_module_docs_are_present`, `every_builtin_module_compiles_alone` and the canonical round trip.
  - **Killing:** the new `contract::ALIVE` (`"alive"`, `U32`) is a per-tick flag the Update kernel sets to 1 before the stack; a module kills its particle by writing 0. `check_stacks` treats it as written by the simulation with type `U32`. 11.1b's `validate::INTERNAL_ATTRIBUTES` is `[ALIVE]`, one definition of the name. It is not stored in the pool: **11.4 must keep `alive` out of the `AttributeUse` it feeds the layout** (the layout would reject it as undeclared) and give the kill modules a kernel-local slot.
  - **Writes are inout:** a module's `Writes` start as the attributes' current values (the mirrors do this), so modules write conditionally (`collide_plane`, the kill modules). 11.4's template must load writes before calling a module.
  - **RNG:** `reference::random::sparx_random(&RandomKey { instance_seed, id, module, tick }, stream)` is `pcg_hash` (Jarzynski and Olano 2020) chained over (seed low word, seed high word, id, module index, tick, stream), each word xored into the previous hash, keeping the top 24 bits as `f32` in [0, 1). The compile harness's provisional Slang `SparxCtx { dt, emitter_age, uint2 seed, id, module, tick }` and `sparx_random` compute the same bits; 11.4's template supplies the real ones and must match. Streams are per module (the module index separates modules); 11.3a's `init_lifetime` keeps stream 3.
  - **CPU mirrors (`reference::modules`):** `MODULE_MIRRORS` (one `ModuleMirror { name, run }` per built-in), `module_mirror`, `run_builtin(name, particle, args, ctx)` and `run_module(descriptor, mirror, …)`, which build the mirror's `Slots` from the descriptor (reads from the particle, writes inout with `alive` starting at 1, params from defaults then the effect's arguments), so a mirror touching an undeclared name, a missing read, an unknown argument or a wrong type is a `ReferenceError`. `MirrorCtx { dt, emitter_age, random, emitter_velocity }`: `emitter_velocity` stands in for the `transform` interface's CPU mirror until 11.10. `reference` is public because 11.6's oracle runs from `concordia-render` tests; it is documented as a test oracle, never a runtime path.
  - **`VfxModuleImporter`** (`module_import.rs`; importer `vfx-module` v1, extension `vfxmod.ron`, artifact kind the new `AssetKind::VfxModule`, a postcard `ProjectModule { name, descriptor, source }`). `read_project_module(path, descriptor, source)` returns every problem as a `VfxDiagnostic` whose message starts `<file>:<line>: `: descriptor errors at the syntax error's line or the JSON Pointer followed through the text's keys; lint errors at the `.slang` line; a name that isn't a Slang identifier; a source that doesn't define the generated signature (`module::module_signature`, with `pascal_case`). The importer joins them into `AssetError::Import`. `load_project_module(&mut AssetDb, "asset:<id>")` loads an imported module (`None` when nothing is imported under the id); wrapped in a closure it is 11.1b's `asset:` `ModuleResolver` (`imported_modules_resolve_asset_references`), so there is no second lookup; the test runs `validate_with` through it and sees the imported module's parameters checked. With `curl_noise_force` built in, 11.1b's `embers_fixture_reports_the_modules_it_lacks` and `effect_import_fails_with_every_diagnostic` no longer expect `/emitters/embers/update_stack/1/module`. **`concordia-assets` change:** the `Importer` trait gains `companions(path) -> Vec<String>` (default none), files beside the source that `AssetDb` hashes into the import key (`AssetDb::keyed_bytes`; keys of importers without companions are unchanged), so editing only the `.slang` re-imports. Hot reload watching the `.slang` is 11.11's.
  - **Interface check:** `Stacks` gains `interfaces: &BTreeSet<String>`, the data interfaces the emitter has; a module naming one outside it is a `Contract` diagnostic at its stack position, suggesting the nearest available name. No interface names are hard-coded (V7's `scene_sdf` included); 11.10's `DataInterface` registry fills the set. **`validate_with` passes an empty set for now** (main has no interface source before 11.10), so an effect using `inherit_velocity` fails validation naming `transform` until then (`module_needing_an_unavailable_interface_is_a_contract_error`).
  - Tests: `tests/module.rs` (`descriptor_roundtrips_canonically` over 19, `unavailable_interface_is_an_error`, `every_builtin_kill_module_writes_the_alive_flag`; the harness stubs `sparx_transform_velocity(ctx)` for modules naming `transform`, the provisional name of that interface's Slang API until 11.10 defines it), `tests/reference.rs` (`every_builtin_module_has_a_cpu_mirror` and the reverse, `every_mirror_runs_on_its_declared_attributes_alone`, `mirror_inputs_are_checked_against_the_descriptor`, `sparx_random_matches_the_pcg_hash_known_answers` (values computed independently), `sparx_random_stays_in_the_unit_interval`, and one hand-computed test per mirror; `curl_noise_force_is_the_curl_of_its_potential` checks the analytic curl against central differences of the potential in `f64` and that the field is divergence-free), `tests/module_import.rs` (`imported_modules_resolve_asset_references`, `module_import_is_deterministic_and_cached`, including a source-only edit re-importing; `bad_descriptor_is_a_diagnostic_with_file_and_line`; `source_lint_failure_is_a_diagnostic_with_file_and_line`; `module_source_must_define_the_generated_signature`).
  - **Left:** `collide_depth` waits for 11.10 (`scene_depth`), `spawn_mesh_surface` is later; `writing_an_undeclared_attribute_fails_to_compile` needs 11.4's generated structs (done in 11.4); `inherit_velocity` compiles alone only against the harness's stub, so its real Slang API is 11.10's; GPU-vs-mirror agreement is 11.6's (`gpu_matches_cpu_reference_for_core_modules`, `…_for_curl_noise`).
- **11.1b, effect stacks against module descriptors, and `EffectImporter` (2026-11-30).** In `concordia-sparx`: `validate` gains the module checks, and the new `effect_import`.
  - **Two levels of validation.** `validate(&Effect)` and `read_effect(text)` stay structural (modules not looked at), so the outline's example still reads. `validate_with(&Effect, &dyn ModuleResolver)` and `read_effect_with(text, resolver)` add the module checks and the contract, every problem collected and sorted by path.
  - **Resolving modules.** `builtin:vfx-module/<name>` through `module::builtin_module` (its descriptor read with `read_module`); `asset:<id>` through the `ModuleResolver` trait (`resolve_asset(reference) -> Result<Option<ModuleDescriptor>, String>`; any closure of that shape is one; `NoAssetModules` resolves none), where 11.3b's `VfxModuleImporter` plugs in. Diagnostics at `…/<stack>/<i>/module`: an unknown built-in (nearest built-in suggested through `did_you_mean`), an unknown asset (`Ok(None)`), a failed load (`Err(reason)`, with the reason), and a reference with neither prefix (a bare `gravity` suggests `builtin:vfx-module/gravity`).
  - **Arguments** (`…/args/<name>`): a name the descriptor lacks (nearest parameter suggested, or the list); missing arguments take the parameter's default (every `ModuleParam` has one). Types: a `Lit` (`…/Lit`) or both ends of a `Random` (`…/Random`) must be the parameter's `AttrType`; a `Param` (`…/Param/name`) must name an effect parameter of that type; a `Curve` (`…/Curve`) is allowed for the float types (it is sampled over normalized age and gives the parameter's type) and refused for `U32`/`I32`; a `Texture` (`…/Texture`) is refused for every parameter type, since no descriptor can declare a texture parameter (modules reach textures through data interfaces, 11.10). Literals (including `Random` ends) must be finite and, when the parameter has a range, inside it on every component. Messages name the argument, the module and the expected type. `Param` values aren't range-checked (they change at run time).
  - **Contract.** `contract::check_stacks` runs per emitter from `validate_with` (Contract diagnostics), but only when every module in the emitter resolved: an unresolved module may write what a later one reads, so guessing would report false read-before-write errors. **Attribute defaults:** the format as built has no place to declare them (`Emitter::attributes` maps names to types only), so `Stacks::defaults` is empty: a custom attribute must be written by a module before it is read. Adding a default to `Emitter::attributes` is a format change for later, if effects need it.
  - **Reserved names** are `validate::is_reserved_attribute`: `layout::Builtin::ALL` (in any case) plus `INTERNAL_ATTRIBUTES = ["alive"]` (11.6's alive flag). `RESERVED_ATTRIBUTES` is gone. `seed` is no longer reserved: it is `SparxCtx::seed`, not a per-particle attribute, so it can't collide.
  - **`EffectImporter`** (`src/effect_import.rs`): importer `vfx`, version 1, `*.vfx.ron`, no settings; it runs `read_effect_with` through its resolver (`EffectImporter::new(Arc<dyn ModuleResolver + Send + Sync>)`, `default()` resolves no assets) and stores the postcard-encoded `Effect` as the main artifact of the new `AssetKind::VfxEffect` (`concordia-assets`). A failed import is `AssetError::Import` listing every diagnostic as `path: message (suggestion)`. **Registration is 11.5's** (the `vfx` engine module); nothing registers it yet. The import key covers the effect's text only: a changed module asset doesn't re-import the effects that use it (asset dependencies, for 11.5 or 11.11's hot reload).
  - **Fixtures.** `embers.vfx.ron` (the outline's example) is unchanged and its snapshot holds: it is structurally valid, and `embers_fixture_reports_the_modules_it_lacks` asserts exactly what `validate_with` finds against the built-ins: the outline's `init_lifetime` arguments `min`/`max` (the built-in's are `shortest`/`longest`), `curl_noise_force` (until 11.3b adds it), the unresolved asset module, and `color_over_life`'s `gradient` (the built-in takes `start`/`end`). The new `sparks.vfx.ron` validates fully against the built-ins plus two test asset modules (through a closure resolver).
  - Tests (`tests/validate.rs`, `tests/effect_import.rs`; each seen failing first): `module_argument_type_mismatch_names_the_argument_and_expected_type`, `module_argument_literals_stay_inside_the_parameter_range`, `unknown_module_suggests_the_nearest_builtin`, `unresolvable_asset_modules_are_diagnostics`, `unknown_module_argument_suggests_the_nearest_parameter`, `missing_arguments_take_the_parameter_default`, `contract_problems_are_reported_by_validate`, `every_layout_builtin_is_rejected_as_a_custom_attribute`, `sparks_fixture_validates_against_its_modules`, `embers_fixture_reports_the_modules_it_lacks`, `effect_import_is_deterministic_and_cached` (same import key twice, a DDC hit the second time, the same key and effect from another project), `effect_import_fails_with_every_diagnostic`.
  - **Not done:** module attributes that are neither built in nor declared in `Emitter::attributes`, and declared types that disagree with a module's, are still caught only by 11.2's layout (11.4 builds it from the descriptors); `Param` values against parameter ranges; the importer's dependency on module assets.
- **11.3a, module contract and the first built-ins (2026-11-29).** In `concordia-sparx`: `module` and `contract`, plus `modules/`.
  - `module`: the reflected `.vfxmod.ron` descriptor `ModuleDescriptor { stages: [Spawn | Update], reads, writes (attribute to `AttrType`), params (name to `ModuleParam { ty, default, range: Option<ParamRange { min, max }>, doc }`), interfaces, doc }`; `read_module` (every problem as a `VfxDiagnostic`, through the same `document_json` and `validate_json_all` path as effects), `validate_module` (ADR-0068 names, a default of the parameter's type, finite ranges, non-empty docs) and `write_module` through `concordia_scene::write_document`. `BUILTIN_MODULES` and `builtin_module("builtin:vfx-module/<name>")` embed the built-ins.
  - `contract`: `check_stacks(&Stacks { at, spawn, update, defaults })` returns `VfxDiagnostic`s of the new kind `Contract` (pathed `/emitters/<e>/<stack>/<i>`): a read with no earlier writer, built-in default or declared default (the Update stack sees all Spawn writes and earlier Update writes; when a later module writes it, the message names both); a module in a stage it doesn't allow; attribute types that disagree with a built-in or an earlier module (both named). Built-in types and the always-present built-ins (written by the simulation) come from 11.2's `layout::Builtin`; an optional built-in (`mass`, `color`, ...) read with no writer is an error, as in the layout. `lint_module_source(file, source)` rejects `static`, `groupshared`, `uniform`, buffer, texture, sampler and constant-buffer types, and any top-level statement ending in `;` (a global), each as `file:line` in the message, ignoring comments and strings.
  - Built-ins, as `<name>.vfxmod.ron` plus `<name>.slang` with the generated signature `void <name>(in <Name>Reads r, inout <Name>Writes w, <Name>Params p, SparxCtx ctx)`: `spawn_sphere`, `init_lifetime`, `gravity`, `drag`, `color_over_life`. Randomness comes from `sparx_random(ctx, stream)`; the provisional `SparxCtx { dt, emitter_age, seed }` and `sparx_random` are declared by the test harness only, and 11.4's template must supply both.
  - Tests (`tests/module.rs`): `descriptor_roundtrips_canonically` (insta, every built-in, and the files are stored canonically), `read_before_write_is_an_error_naming_both_modules`, `spawn_only_module_in_update_stack_is_an_error`, `type_conflict_between_modules_is_an_error`, `module_source_lint_rejects_static_and_resources` (and every built-in passes it), `builtin_module_docs_are_present` (plus the generated signature), `every_builtin_module_compiles_alone` (a test-only harness declares the structs and a stub `SparxCtx` and compiles each module through the tests' `SlangcCompiler` for MSL and SPIR-V; `concordia-shaders` and `concordia-testkit` are dev-dependencies only).
  - **Left for 11.3b:** the CPU mirrors (`reference::modules`, `every_builtin_module_has_a_cpu_mirror`), `VfxModuleImporter`, the rest of the library, interface availability checks, `writing_an_undeclared_attribute_fails_to_compile` (needs 11.4's generated structs), and 11.1b (checking effect stacks' module args against these descriptors and wiring `check_stacks` into `validate`; done, see 11.1b). Where an emitter declares attribute defaults is open (`Stacks::defaults` takes them); feeding `ModuleDescriptor`s into 11.2's `AttributeUse` is 11.4's.
- **11.2, attribute layouts (2026-11-29).** New module `concordia_sparx::layout`, GPU-free (`concordia-shaders` and `tempfile` are dev-dependencies, for the reflection test only).
  - `Builtin` (`ALL` in layout order: `position`, `velocity`, `age`, `lifetime`, `id` always present; then the optional `color`, `size`, `rotation`, `mass`, `ribbon_id`, `spawn_index`), with `name`, `ty`, `always_present`, `from_name`. Names are snake_case, as in modules and generated Slang.
  - `AttributeUse { reads, writes, defaults }` is the input, one per user (module in a stage, renderer, data interface). It is defined here so 11.2 doesn't depend on 11.3; 11.3's descriptors and the renderers produce it. Stage order isn't checked here (an earlier writer in the stack is 11.3's contract check).
  - `AttributeLayout::new(capacity, &emitter.attributes, &uses)`: always-present built-ins are allocated regardless; any other attribute only if some use reads, writes or defaults it. Errors, as `VfxDiagnostic` (kind `Schema` until 11.1b adds `Contract`) at `/attributes/<name>` relative to the emitter, all collected and sorted by path: a read with no writer and no declared default (always-present built-ins are written by the simulation), a name neither built in nor declared (with a nearest-name suggestion), a custom attribute named like a built-in.
  - **Layout rule:** structure-of-arrays, one region of `capacity` elements per attribute, built-ins first in `Builtin::ALL` order, then custom attributes by name. Strides: scalars 4, `Float2` 8, `Float3` **16** and `Float4` 16; a region starts at its element alignment (the stride) and the pool rounds up to 16 bytes. That is exactly Slang's layout of a struct of arrays on MSL and on SPIR-V (std430), which the test checks. Packed `float3` streams (12 bytes) were not chosen.
  - **Per-definition pools (open question 14):** instance `n` owns the whole pool at `instance_offset(n) = n * pool_bytes()`, so slices are disjoint and growing the buffer by whole pools never moves a live instance. Only the arithmetic; the GPU pool is `concordia-render::sparx`.
  - `bytes_per_particle()` (the sum of strides, for `vfx.validate`), `pool_bytes()`, `regions()` (the Rust description: name, type, built-in, offset, stride, size), `region(name)`.
  - `slang_declarations()` (for 11.4): `SPARX_CAPACITY`, `SPARX_POOL_BYTES`, `SPARX_<NAME>_OFFSET`/`_STRIDE`, `struct SparxPool` (one instance's pool as a struct of arrays), and `sparx_<name>_address(instance, slot)` (11.4 removed the `RWByteAddressBuffer` load and store helpers first written here; kernels reach the pool through the codegen prelude's bindless accessors at these addresses). Byte addresses are 32-bit: a definition's buffer must stay under 4 GiB (enforced when the GPU pool is built).
  - Tests (`crates/concordia-sparx/tests/layout.rs`, each seen failing against a `todo!()` stub): `builtin_attributes_are_always_present_and_ordered`, `unused_attributes_are_pruned` (also the byte count), `read_without_writer_or_default_is_an_error`, `layout_is_deterministic_and_independent_of_declaration_order` (proptest: same layout and Slang for uses split and reordered; regions disjoint and aligned), `layout_matches_slang_reflection` (compiles the declarations with `SlangcCompiler` on MSL and SPIR-V and checks `SparxPool`, as the entry's `uniform push`, against the Rust description through `check_layout`, at capacity 3 so every region after a scalar one is off a 16-byte boundary; a 12-byte `float3` stride fails the same check), `instances_own_whole_disjoint_slices`.
  - **Not done:** `pool_slices_never_overlap` over instance churn and `pool_grows_by_whole_slices_and_never_moves_live_instances` need the allocator, which comes with the GPU pool; ~~the reserved names in `validate` (`alive`, `seed`) and the built-ins here (`ribbon_id`, `spawn_index`) differ; reconcile in 11.1b~~ (done in 11.1b: `validate` derives its reserved names from `Builtin::ALL`).
- **11.1a, effect format and structural validation (2026-11-29).** New GPU-free crate `concordia-sparx` (`format`, `validate`; the other V1 modules come with their phases), with no `concordia-rhi` or `concordia-render` dependency.
  - `format`: reflected types (`deny_unknown_fields`, one-line docs, ranges) `Effect { version, params, emitters }`, `Emitter { capacity, sim_space, bounds, spawn, attributes, spawn_stack, update_stack, renderers, duration, cull }`, `SpawnRule::{Rate, Burst, PerDistance}`, `ModuleUse { module, args }`, `ParamValue::{Lit, Param, Curve, Texture, Random}`, the literal `Value::{F32, Float2, Float3, Float4, U32, I32}`, `AttrType`, `RendererDesc::{Sprite, Ribbon, Mesh}` with `Blend`, `Facing`, `SortMode`. Emitter names are map keys; stacks are ordered lists. `write_effect` goes through `concordia_scene::write_document`.
  - **Differences from the outline's example:** `Param("intensity", scale: 200.0)` is not valid RON (positional and named fields mixed), so it is `Param(name: "intensity", scale: 200.0)` (`scale` defaults to 1.0); the canonical writer prints nested structs unnamed (`"embers": (capacity: …)`, not `Emitter(…)`), and both forms read; `PerDistance` takes `per_metre`; `duration` and `cull` are optional (`None`: spawn until stopped, never culled). Module and asset references are strings for now (`AssetRef` checks come with the importer).
  - `validate`: `read_effect(text)` returns the effect or every `VfxDiagnostic { kind: Schema, path (JSON Pointer), message, suggestion }`; `validate(&Effect)` checks a model built in code. Shape errors (unknown fields with their path and a nearest-field suggestion, missing fields, capacity 1..=4,194,304, version 1) come from the new `concordia_reflect::validate_json_all` (the existing validator now collects every error; `validate_json` still returns the first), fed by the new `concordia_scene::document_json` (RON to JSON without validation). Structural checks: ADR-0068 names for params, emitters, attributes and arguments; reserved built-in attribute names; non-empty bounds; rates (`Rate`, `PerDistance`) finite and ≥ 0 as `F32` literals, parameters or random ranges; burst times ≥ 0; duration and cull distance > 0; unknown `Param` references with a nearest-name suggestion (`concordia_core::suggest::did_you_mean`); `Random` ranges of one type. Syntax and RON-to-JSON conversion errors still stop at the first.
  - Tests (`crates/concordia-sparx/tests/`): `effect_roundtrips_canonically` (insta, on the outline's example as `tests/fixtures/embers.vfx.ron`, since `examples/m11-sparx/` belongs to 11.0's gate effects), `effect_text_is_canonical_after_any_edit` (proptest), `unknown_fields_are_errors_with_their_path`, `every_schema_error_is_reported_not_just_the_first`, `unknown_param_reference_suggests_the_nearest_name`, `capacity_and_rate_bounds_are_enforced`, `schema_snapshot_of_vfx_types` (insta over `schema_for`, what `schema.get` serves). The editor schemas are unchanged: no registry the CLI exports registers the Sparx types yet (the `vfx` engine module does, in 11.5).
  - **Deferred to 11.1b (after 11.3):** checks against module descriptors (`module_argument_type_mismatch_names_the_argument_and_expected_type`, unknown modules and assets), parameter type matching against module arguments, `EffectImporter` and `effect_import_is_deterministic_and_cached`.

### What is built (checked in code, 2026-11-29)
- **Indirect draws:** `Command::DrawIndirect` and `Command::DrawIndexedIndirect` exist on Metal and Vulkan (M4 4.3a, D5). **The outline's phase 11.7 is done**, and spike 3 (indirect instanced draws from a compute-written buffer with no CPU wait) is retired: the meshlet path does exactly that.
- **Deterministic compaction:** `concordia-render::scan` (`scan.slang`, M4 4.4) is a deterministic GPU exclusive prefix sum, "integer sums in a fixed tree, so the result is the same on every run and backend"; its header already names M11 as a user. Open question 5 is answered by it (V4).
- **Atomics:** storage-buffer and fragment-shader atomics are in `RhiCaps` and used by VSM page marking (M4 4.7). Spike 2 shrinks to a throughput measurement.
- **The Vulkan backend** (M4 4.1v; the RTX 3090 since M8 8.12): every Sparx kernel and renderer runs on both backends. The outline's "Vulkan when it exists" is out of date.
- **Perf:** per-pass GPU timing, `concordia perf run`, budget files and `tests/perf/reference.ron` (M4 4.1, M8 8.13). The outline's perf-plumbing deliverable is done.
- **Shaders:** `ShaderLibrary` hot reload with `ReloadOutcome`, `CompileRequest` (path-based; MSL and SPIR-V targets), `Diagnostic { file, line, col }`, the content-addressed cache (`CachedCompiler`), and since #227 a test shader cache shared by test processes. Spike 1 (`#line` attribution) is still open and must now pass on both MSL and SPIR-V.
- **Transparency and the frame:** a sorted translucent forward pass with the TAA reactive mask (M9 9.8a1); froxel fog applied to opaque and blended surfaces through `fogged` (9.8a2); a lighting volume of six irradiances per froxel fed from Photon's radiance cache or the probes (9.8b1); a depth prepass every frame Photon or VSM runs (9.0b4).
- **Scene queries on the GPU:** the global signed distance field clipmap (M9 9.2, `concordia-sdf`), sampled by Photon's tracers. Particles can collide against it, not only against the depth buffer.
- **Gameplay and tooling:** Terra signals, templates and presentation-only components (M2); replay and checkpoint hashes (M2 2.8); the Studio roster with a `vfx-artist` role written but disabled (`crates/concordia-studio/roster/team.toml`, `enabled = false`); per-role tool budgets (ADR-0073); the known-gap mechanism (M9 9.6c).
- **Waiting on M11 elsewhere:** M8's small debris stays a fragment without collision until it can become a particle burst (M8 8.5a, "turning small debris into particles waits for M11"); M2's port ledger keeps particle effects `untranslated`.

### Decisions (V1–V12; all approved: V1 and V4 on 2026-11-29, the rest on 2026-11-30)
- **V1 (approved 2026-11-29): the outline's architecture stands** (ADR-0015's four choices: `.vfx.ron`, template codegen, GPU-driven execution, the agent hot-reload loop), as do its open-question recommendations 1–4 and 6–8, 10–15 (file and API names `vfx`, the VFX artist owning `vfx_validate`/`vfx_stats`, the GPU-free `concordia-sparx` plus `concordia-render::sparx`, per-tick updates, no edit-world preview, no simulation stages, pools per definition, no hook at first).
- **V2 (approved 2026-11-30): phase 11.7 is dropped as built work.** Sparx uses the existing indirect commands; ADR-0241 references ADR-0222's original intent and M4's D5 instead of recording new commands. The phase becomes a 0.5-week check that the sprite and ribbon renderers' vertex pulling works with `DrawIndirect` on both backends (folded into 11.8).
- **V3 (approved 2026-11-30): 11.0's spikes shrink to one.** Spike 1 (`#line` directives in generated Slang reported at the module's file and line) on **both** MSL and SPIR-V; the fallback (a line map beside each generated file) stays. Spike 2 becomes a measurement only (atomics are proven); spike 3 is retired.
- **V4 (approved 2026-11-29): deterministic compaction by default, through `scan`.** Alive lists are built by prefix sums over alive flags (`scan.slang`), so slot order and blended images are identical run to run; atomics keep only the counters. Open question 5 is closed. Atomic appends are not built unless 11.0 measures prefix sums more than 0.1 ms slower at 1M particles.
- **V5 (approved 2026-11-30): particles composite inside the existing translucent pass,** not a separate pass. They sort with blended surfaces by view depth at the granularity of an emitter instance (a bounds centroid), particles inside an emitter sorted by `sort.rs`, and write the TAA reactive mask as blended surfaces do (9.8a1). Additive emitters skip sorting.
- **V6 (approved 2026-11-30): lit particles read M9's lighting volume, and fog applies to particles** (the outline's non-goal is now cheap). Open question 9 becomes: a closure budget of 1 (unlit, or single-slab lit), where *lit* means direct light from the clustered lights and the sun, **shadowed** through the existing VSM (or CSM) sampling that blended surfaces already use in the translucent pass (9.8a1's `translucent_surfaces_receive_vsm_shadows`), plus indirect light from the 9.8b1 lighting volume at the particle's position, and fog applied through `fogged` with the particle's coverage. Without Photon, the probes' volume is used (as 9.8b1 does); with GI off, direct light only.
- **V7 (approved 2026-11-30): a sixth data interface, `scene_sdf`,** for collision against the global distance field (M9 9.2): it works off-screen, where `scene_depth` collision can't. `scene_depth` stays, for devices or projects without Photon's clipmap. The gate's spark fountain checks both.
- **V8 (approved 2026-11-30): particles cast no shadows in M11, but lit particles receive them** (V6). M10's translucent-shadow transmittance layers (M10 S5) are the seam for casting; it is a later item, recorded in `later-backlog.md`, and needs M10 10.3 first. Once M10's coloured shadows land, light through tinted glass tints lit particles with no extra work, since particles sample the same shadow data.
- **V8b (approved 2026-11-30): the temporal resolve is shared with M10.** M10 10.5 (S7) changes how TAA rejects stale history to fix the moving-shadow trail; Sparx's sprites and ribbons write the reactive mask that the same resolve reads. Neither depends on the other, but whichever lands second adds a cross-test: `particles_stay_unsmeared_after_the_shadow_trail_fix` (M11 after M10) or `shadow_trail_fix_holds_with_particles_on_screen` (M10 after M11).
- **V9 (approved 2026-11-30): M8's debris becomes the first in-engine user.** M8's fragments below the size cutoff turn into a Sparx burst with no gameplay effect (open question 13's recommendation), in a small step after 11.8 (11.8b), with M8's debris budget test extended.
- **V10 (approved 2026-11-30): perf is measured and reported, never asserted** (as M9's P4 and M10's S9). The outline's gate item 8 becomes a reported target; budgets are written with M7 7.0b's measurement on both reference machines and live in M7.
- **V11 (approved 2026-11-30): M5 cross-reference.** Open question 12 (Godot particles mapped to `.vfx.ron`) is answered *yes*; the note is in `plans/M5-bring-your-game.md`.
- **V12 (approved 2026-11-30): ADR numbers stay** (0240–0243); ADR-0241 no longer records indirect draw commands (V2) and gains the compaction (V4) and transparency composition (V5) decisions.

### Phases, revised
| Phase | Status | Change |
|---|---|---|
| 11.0 Refinement, spikes, measurement | **spike done** (#239; measurements and gate files still to do) | V3: one spike (`#line` on MSL and SPIR-V); throughput measurements on both machines; gate files fail first |
| 11.1 Effect format and schema | **built** (11.1a format, canonical text, structural validation; 11.1b module-argument and contract checks, `EffectImporter`) | module-descriptor checks and `EffectImporter` moved to 11.1b; the importer's registration is 11.5's |
| 11.2 Attribute layouts and pools | planned | unchanged |
| 11.3 Module contract and library | **built** (11.3a: descriptor, contract checks, source lint, five built-ins; 11.3b: nineteen built-ins, CPU mirrors and `sparx_random`, `VfxModuleImporter`, the interface check) | `collide_depth` moves to 11.10, `spawn_mesh_surface` later; `writing_an_undeclared_attribute_fails_to_compile` to 11.4 |
| 11.4 Template codegen | **built** (`codegen`: template v1, `SparxCtx` and `sparx_random` in the template, `#line` diagnostics, kernels in the DDC through `CachedCompiler`, MSL and SPIR-V) | kernels compile through `CachedCompiler`; both targets; the kernel's bindings are provisional until 11.6 |
| 11.5 Component, triggers, clock | **built** (`VfxEffect`, `VfxBurst`, `VfxRuntime` and `vfx.triggers`, the particle clock, seeds, durations, extraction records, the `vfx` module) | `vfx.triggers` is an exclusive Presentation system (a declared one can't insert); excess catch-up steps are skipped |
| 11.6 GPU spawn and update | **built** (11.6a: `reference::simulate`, the shared spawn rules in `sim`; 11.6b: pools per definition, the five passes through the shared `scan`, template v2, culling; Metal run pending) | V4: alive lists by `scan`; both backends; no atomics; renderer wiring moves to 11.8 |
| ~~11.7 Indirect draws~~ | **done in M4** (4.3a) | V2; a vertex-pulling check folds into 11.8 |
| 11.8 Sprite and mesh renderers | planned | V5: inside the translucent pass, reactive mask; V6: lit through the lighting volume, fogged |
| **11.8b M8 debris as particles** (new) | planned | V9 |
| 11.9 Ribbons | planned | V5, V6 as for sprites |
| 11.10 Data interfaces | planned | V7: `scene_sdf` added (six interfaces) |
| 11.11 Hot reload, validation, telemetry | planned | unchanged |
| 11.12 Studio enablement | planned | enable `vfx-artist` in `team.toml`; sync snapshots |
| 11.13 Gate | planned | below |

### Tests first, added by this refinement
- **11.0:** `generated_kernel_errors_name_the_module_file_and_line` on MSL and SPIR-V (spike 1 as a test).
- **11.6:** `alive_list_order_is_identical_run_to_run` (two runs, byte-identical attribute buffers); `compaction_uses_the_shared_scan` (no second prefix-sum implementation; a source check like the repo's no-duplicates rule).
- **11.8:** `particles_sort_with_translucent_surfaces` (a sprite between two glass panels draws between them); `particles_write_the_reactive_mask`; `lit_smoke_darkens_in_shadow` (a lit smoke column crossing a VSM shadow edge is darker inside it, on VSM and on CSM); `lit_sprite_receives_bounce_light_from_the_volume` (a sprite in a room lit only by bounce light matches the path tracer's indirect light at its position, within 9.8b1's 15 % bar); `fog_applies_to_particles` (coverage-weighted, as 9.8a2's translucent test); `unlit_and_additive_emitters_ignore_the_volume`.
- **11.8b:** `small_debris_becomes_a_particle_burst` and M8's debris budget test still passing.
- **11.10:** `sdf_collision_bounces_off_geometry_outside_the_view` (a fountain whose floor is off-screen: `scene_depth` misses it, `scene_sdf` doesn't); `sdf_interface_falls_back_cleanly_without_the_clipmap` (validation names the missing requirement).

### Milestone gate, revised
The outline's six scenes stay (campfire, spark fountain, comet trail, shard burst, million motes, brazier hall), with one more: **glass and fog** (a lit smoke column between two glass panels in fog, under Photon). Changes to the asserted items:
- **Item 4 (images):** goldens per backend (Vulkan and Metal), mean FLIP ≤ 0.01; misses are known gaps.
- **New item:** the glass-and-fog scene's sprites sort with the panels, are fogged, are shadowed where the sun is blocked, and take bounce light from the volume within 15 % of the path tracer.
- **New item:** the spark fountain bounces off its off-screen step through `scene_sdf`.
- **Item 8 (scale):** reported, never failing (V10); the outline's numbers become the targets in the report.
- Items 1–3, 5–7 and 9 stand, on both backends.

### Effort, re-estimated
| Phase | Weeks |
|---|---|
| 11.0 Refinement, one spike, measurement | 0.5 |
| 11.1–11.5 Format, layouts, modules, codegen, component | 6.5 |
| 11.6 GPU spawn and update (both backends) | 2.5 |
| 11.8 Sprite and mesh renderers (lit, fogged, sorted) | 2.5 |
| 11.8b M8 debris as particles | 0.5 |
| 11.9 Ribbons | 1 |
| 11.10 Data interfaces (six) | 2 |
| 11.11 Hot reload, validation, telemetry | 1.5 |
| 11.12 Studio enablement | 0.5 |
| 11.13 Gate | 1 |
| **Total** | **~18.5 weeks** (range 14–23) |

The outline's 19 weeks lose the indirect-draw phase, two spikes and the perf plumbing (about 2 weeks), and gain lit and fogged particles, `scene_sdf`, the debris step and two-backend coverage (about 1.5 weeks).

### Open questions for the author (new; answered 2026-11-30)
- **Q16: lit particles by default?** *Answer (approved 2026-11-30):* no default; every emitter chooses `unlit` or `lit` explicitly, so an agent writing a flame doesn't pay for lighting it doesn't want, and a smoke column gets the volume's bounce light when asked.
- **Q17: sorting granularity.** Sorting every particle with every blended surface is exact but costly. *Answer (approved 2026-11-30):* as V5: per emitter instance against blended surfaces, per particle within an emitter. The known case is recorded: where two emitters (or an emitter and a glass panel) interpenetrate, their particles can mis-order, since each instance sorts as one item at its bounds' centroid. Revisit if the port's effects show it.


## Goal & context
The engine has no particles. M1 left them out, M2 reports the port's particle effects as unmapped (M2's open question on particles), and the default Studio team ships its VFX artist disabled for want of them.

**Sparx** is a GPU particle runtime in the style of Unreal's Niagara, **without** Niagara's node-graph editor, timeline scrubbing or visual debugger. Those tools carry most of Niagara's engineering cost. What stays are the parts AI agents are good at generating: small text files and small pure functions.
- **Hierarchy:** an *effect* (Niagara's System) holds named *emitters*; each emitter runs an ordered stack of *modules* in two stages, Spawn and Update.
- **Attributes:** typed Struct-of-Arrays buffers (`Position`, `Velocity`, `Age`, `Lifetime`, `Id`, plus custom attributes), one GPU region per attribute.
- **Modules:** small stateless Slang functions (`drag`, `curl_noise_force`, `color_over_life`, …) that declare what they read and write and take a flat, typed parameter map.
- **Data interfaces:** six typed hooks (transforms, scene depth and the global distance field for collision, curves, textures, gameplay parameters; V7) through which effects read the world without touching engine internals.

**Four architectural choices** (ADR-0015):
1. **A declarative effect file**, `.vfx.ron`: canonical RON, schema from `concordia-reflect`. The author's notes said JSON or YAML; in this engine text formats are canonical RON (ADR-0009), and the JSON Schema that agents read is generated from the same reflected types (`schema.get`), so agents still get a JSON Schema to write against.
2. **Template code generation:** a string-template assembler concatenates an emitter's module functions into one Spawn and one Update compute kernel in Slang, with `#line` directives so compiler errors name the module file and line. No graph compiler, no bytecode, no scratch pad.
3. **GPU-driven execution:** persistent attribute buffers, alive and dead lists with atomic counters, and sprites, ribbons and meshes drawn with indirect instanced draws. The frame path never reads back from the GPU.
4. **A hot-reload loop for agents:** the asset watcher rebuilds an effect when its files change, and `vfx.validate` and `vfx.stats` report schema, contract and compile errors with file and line, particle counts and GPU time, so an agent iterates on an effect alone.

**Left out on purpose:** a dual CPU/GPU bytecode VM (everything is GPU compute; the rare gameplay-relevant particle is a plain Terra entity in native code), the scratch pad and graph compiler (agents write Slang and RON directly), and multi-pass simulation stages for grids and fluids (Spawn and Update cover most effects; a seam is left, open question 8).

**What the code gives us today:**
- `concordia-rhi` `Command`: `Dispatch`, `DispatchIndirect`, `Draw` and `DrawIndexed` with instance ranges, `PushConstants`, buffer barriers with `INDIRECT_READ` access, `BufferUsage::{STORAGE, INDIRECT}`, `BlendMode::{Opaque, PremultipliedAlpha, Additive}`. There is **no indirect draw**. M10 (10.7) plans `Command::DrawIndexedIndirect { buffer, offset, count }`, and M4 4.3 plans indirect indexed draws for meshlets. Sparx needs the same command plus a non-indexed `DrawIndirect` for vertex-pulled sprites and ribbons (phase 11.7 coordinates).
- `concordia-shaders`: `ShaderLibrary` (named modules that recompile when their files change, keeping the last good version on errors, `ReloadOutcome`), `CompileRequest` (a root `.slang` path, entry, stage, defines, include dirs), `Diagnostic { file, line, col, message }`, the content-addressed cache, and `ShaderError::Layout` checks of Rust structs against Slang.
- `concordia-render`: the render graph (`graph/`), the forward pass (`forward.slang`) with alpha-blended draws, clustered lights (`cluster.rs`, `lighting.rs`), `cull.rs` `Frustum`, `FrameStats` behind `render.stats`, and `ViewMode` (including `overdraw`).
- `concordia-assets`: the `Importer` trait, `AssetDb::register`, `on_files_changed` hot reload with per-asset `generation`, the DDC, and `.material.ron` (ADR-0068).
- Terra: phases and presentation-only components (ADR-0063), signals (ADR-0069), templates (ADR-0070); the scripting tiers (ADR-0061, ADR-0062) write components and raise signals by name.

**Clean room.** Niagara is part of Unreal Engine, which is source-available, not open source. Sparx uses only Epic's public documentation and public talks about Niagara, for its concepts and vocabulary, plus open research and permissively licensed code (see References). No Unreal source may be read, ported or paraphrased (`docs/clean-room.md`). Every Sparx module's `AGENTS.md` lists its references.

## Scope / Non-goals
**Scope**
- The `.vfx.ron` effect format, validated with errors an agent can act on.
- Attribute layouts and SoA GPU buffers, pooled per emitter definition.
- The module contract and a built-in module library of about 20 modules, plus project modules under `assets/vfx/modules/`.
- Template code generation into one Spawn and one Update kernel per emitter, deterministic and cached.
- GPU spawn and update with alive and dead lists, a CPU reference simulator as the test oracle, and no frame-path readbacks.
- Renderers: camera-facing and velocity-aligned sprites with flipbooks and soft depth fade, ribbons, and instanced meshes, all drawn indirectly.
- Six data interfaces: `transform`, `scene_depth`, `scene_sdf` (V7), `curve`, `texture`, `game_params`.
- Gameplay integration: the `Effect` component, burst signals, the simulation clock, and a written determinism and replay policy.
- The agent loop: hot reload, `vfx.validate`, `vfx.stats`, `render.stats` totals, the CLI, and the VFX artist role.

**Non-goals (deferred; see `later-backlog.md`)**
- A node-graph editor, timeline scrubbing, a visual particle debugger and Niagara-style scratch pads.
- A CPU particle VM or a CPU execution path. Gameplay-relevant particles are Terra entities (open question 13).
- Simulation stages: grids, fluids, neighbor grids (open question 8).
- Skeletal-mesh sampling, heightfield queries and audio spectrum; each is a later data interface (distance-field collision is in M11 as `scene_sdf`, V7).
- Shadows cast by particles (V8; `later-backlog.md`). Lit and fogged particles are in M11 (V6).
- Importing Niagara, Unity VFX Graph or Godot particle systems (M5; open question 12).
- Scalability tiers beyond a project-wide spawn scale.

## Dependencies (what must already exist, from which milestone)
| Needed | From |
|---|---|
| Compute pipelines, `Dispatch`, `DispatchIndirect`, storage and indirect buffers, barriers | M1 1.2 |
| `concordia-shaders`: Slang compile, reflection, cache, `ShaderLibrary` hot reload | M1 1.3 |
| Asset database, importers, DDC, file watching and hot reload | M1 1.4 |
| Render graph, forward pass, clustered lights, `capture.screenshot` | M1 1.5–1.6 |
| `render.stats` (`FrameStats`), `ViewMode`, goldens with FLIP, the self-hosted GPU runner | M1 |
| Presentation-only components and phases (ADR-0063); signals (ADR-0069); templates (ADR-0070) | M2 2.0–2.0c |
| Substrate-style materials in the renderer (ADR-0068) | M2 2.3b |
| Script modules that write components and raise signals by name | M2 2.6 |
| Replay v0 and checkpoint hashes (ADR-0072) | M2 2.8 |
| Studio roster, `studio sync`, per-role tool budgets (ADR-0073) | M3 3.3–3.6 |
| Indirect draws in the RHI | M10 10.7 or M4 4.3, if one has landed (else 11.7 adds them, and they reuse it) |
| Per-pass GPU timing (`PassTimer`), `tests/perf/reference.ron`, budget files | M4 4.1, if it has landed (else M10 10.0's minimum, or 11.0 builds it) |
| TAA reactive mask | M4 4.6, optional (sprites write it once it exists) |

## Crates, modules & directories (created / touched)
**Created**
- `crates/concordia-sparx/` *(proposed; open question 4)*: everything that needs no GPU. Modules: `format` (the effect model and `.vfx.ron`), `layout` (attribute layouts), `module` (the module contract, descriptors and the built-in library in `modules/`), `codegen` (the template assembler), `interface` (the `DataInterface` trait and the six built-ins' Slang APIs and CPU mirrors), `reference` (the CPU reference simulator, a test oracle only), `validate` (diagnostics), `engine` (the `vfx` engine module: `[vfx]`, `vfx.validate`, `vfx.stats`, the `Effect` component).
- `concordia-render::sparx` (module): `pool.rs` (attribute pools per emitter definition), `sim.rs` (spawn, update and compaction passes), `sort.rs`, `draw.rs` (sprite, ribbon and mesh renderers), `bind.rs` (data-interface bindings), `telemetry.rs` (the delayed counter ring). It implements the `VfxTelemetry` trait from `concordia-sparx`, so the engine module never depends on the renderer.
- `examples/m11-sparx/`: original gate effects and scenes (below), procedural textures, CC0.
- `tests/gates/m11_sparx.rs`, `tests/gates/m11_sparx_perf.rs`, `tests/gates/m11_live_vfx.rs`; `tests/golden/m11_sparx/`.

**Touched**
- `concordia-rhi` (+ Metal, and Vulkan when it exists): no new commands (V2: `Command::DrawIndirect` and `Command::DrawIndexedIndirect` exist since M4 4.3a), and a conformance test for atomics on storage buffers.
- `concordia-shaders`: `CompileRequest` stays path-based; generated kernels are written to the DDC and compiled from there (11.4). `Diagnostic` gains nothing: `#line` sets its `file` and `line`.
- `concordia-render`: graph pass `sparx.simulate` (before the forward pass), with particles drawn inside 9.8a1's translucent pass (V5); `FrameStats` gains `vfx: Option<VfxFrameStats>`; `ViewMode` gains `vfx_overdraw`, appended; `overdraw` counts particles.
- `concordia-assets`: no change to the crate; the `vfx` module registers its importers (`EffectImporter`, `VfxModuleImporter`).
- `concordia-cli`: `concordia vfx validate <path>`; `concordia new` writes a commented `[vfx]` table and `assets/vfx/{modules,shaders,textures}/`.
- `concordia-studio`: the `vfx-artist` role's scope and prompt, the `concordia-author-vfx` skill, `team.toml` enables the role; sync snapshots.
- `editor/ui`: regenerated schemas (`just editor-schemas`).
- `plans/M2-port-begins.md` and `plans/M4-unreal-class-visuals.md`: cross-reference notes (written with this plan).

## Phases
### Phase 11.0: Refinement, spikes and measurement
- **Objective:** reconcile with the renderer and RHI as built, retire the three technical risks, and fix the gate's numbers.
- **Deliverables:**
  - the updated plan, with the author's answers to the open questions;
  - spike 1: a generated Slang file with `#line` directives pointing into two source files; a deliberate error in each is reported by `slangc` (through `Diagnostic`) at the original file and line, on the MSL target;
  - spike 2: `InterlockedAdd` on a `RWStructuredBuffer<uint>` across 1M threads on Metal gives the exact count; a prefix-sum compaction of 1M flags costs what, against atomic appends;
  - spike 3: indirect instanced draws on Metal (`drawPrimitives:indirectBuffer:` and the indexed form) from a compute-written argument buffer, with no CPU wait;
  - measurements on the reference M3 Pro: update throughput for 1M particles at 32, 64 and 128 bytes per particle; the fixed cost per dispatch; additive sprite fill at 1080p for 8, 32 and 128 pixel sprites; a bitonic sort of 64k and 256k keys;
  - the gate effects in `examples/m11-sparx/` as files that parse (they fail validation until their modules exist);
  - perf plumbing: reuse M4 4.1's harness, or M10 10.0's minimum, or build that minimum so the others extend it;
  - ADR-0240 (format, module contract, codegen) drafted.
- **Tests first:**
  - `m11_gate_scenes_load_headless`;
  - the gate test files exist and fail (`tests/gates/m11_*.rs`).
- **Done criteria:** budgets are written to `tests/perf/budgets/m11-*.budget.ron`, never to code; each spike has a result in the plan; the open questions are answered or deferred by name.
- **Spike 1 result (2026-11-29):** passes on MSL and SPIR-V with slangc 2026.22 (`target/toolchain/slang/2026.22`). A kernel that concatenates two modules under `#line 1 "<module path>"` reports each module's type error at that module's file and exact line, through `Diagnostic`; without the directives both errors point into the generated file (`crates/concordia-shaders/tests/line_directives.rs`, `generated_kernel_errors_name_the_module_file_and_line` and its control). The line-map fallback isn't needed. Not covered: errors raised only by a target's back end, after the front end has checked the code.

### Phase 11.1: Effect format and schema validation
- **Objective:** an agent writes a `.vfx.ron` file and gets either a valid effect or errors that name the field and say how to fix it.
- **Deliverables:**
  - reflected types (`deny_unknown_fields`, one-line docs, ranges): `Effect { version, params, emitters }`, `Emitter { capacity, sim_space, bounds, spawn, attributes, spawn_stack, update_stack, renderers, duration, cull }`, `SpawnRule::{Rate, Burst, PerDistance}`, `ModuleUse { module, args }`, `ParamValue::{Lit, Param, Curve, Texture, Random}`, `RendererDesc::{Sprite, Ribbon, Mesh}`, `AttrType::{F32, Float2, Float3, Float4, U32, I32}`;
  - an example, canonical through `concordia-scene`'s document writer (sorted keys; emitter names are map keys, module stacks are ordered lists):
    ```ron
    Effect(
      version: 1,
      params: { "intensity": F32(1.0), "tint": Float4((1.0, 0.55, 0.2, 1.0)) },
      emitters: {
        "embers": Emitter(
          capacity: 4096,
          sim_space: World,
          bounds: (min: (-2.0, 0.0, -2.0), max: (2.0, 6.0, 2.0)),
          spawn: [Rate(per_second: Param("intensity", scale: 200.0)), Burst(at: 0.0, count: 40)],
          attributes: { "heat": F32 },
          spawn_stack: [
            (module: "builtin:vfx-module/spawn_sphere", args: { "radius": Lit(F32(0.4)) }),
            (module: "builtin:vfx-module/init_lifetime", args: { "min": Lit(F32(1.2)), "max": Lit(F32(2.4)) }),
          ],
          update_stack: [
            (module: "builtin:vfx-module/gravity", args: { "acceleration": Lit(Float3((0.0, 1.5, 0.0))) }),
            (module: "builtin:vfx-module/curl_noise_force", args: { "strength": Lit(F32(2.0)), "frequency": Lit(F32(0.7)) }),
            (module: "builtin:vfx-module/drag", args: { "coefficient": Lit(F32(0.8)) }),
            (module: "asset:0193c1d2-…", args: {}),
            (module: "builtin:vfx-module/color_over_life", args: { "gradient": Curve("asset:0193c1d3-…") }),
          ],
          renderers: [Sprite(material: "asset:0193c1d4-…", blend: Additive, facing: Camera, sort: None)],
        ),
      },
    )
    ```
  - schema validation, all errors collected (not first-only), each a `VfxDiagnostic { kind: Schema, path (JSON Pointer), message, suggestion }`: unknown module or asset, argument names and types against the module's descriptor, ranges (capacity 1..=4,194,304; rates finite and ≥ 0; bounds non-empty), parameter references that exist and match types, duplicate attribute names, reserved built-in names;
  - `EffectImporter` (`.vfx.ron` → validated effect artifact in the DDC), registered by the `vfx` engine module.
- **Tests first:**
  - `effect_roundtrips_canonically` (`insta`, every example file);
  - `effect_text_is_canonical_after_any_edit` (`proptest`: parse, mutate, write, parse: same model, same bytes);
  - `unknown_fields_are_errors_with_their_path`;
  - `every_schema_error_is_reported_not_just_the_first`;
  - `module_argument_type_mismatch_names_the_argument_and_expected_type`;
  - `unknown_param_reference_suggests_the_nearest_name`;
  - `capacity_and_rate_bounds_are_enforced` (each bound; no panic);
  - `schema_snapshot_of_vfx_types` (`insta` over the JSON Schema `schema.get` serves);
  - `effect_import_is_deterministic_and_cached` (same artifact key twice).
- **Implementation notes:** reflection has no recursive types, which suits flat stacks. Names follow ADR-0068's rule (`[A-Za-z0-9_-]+`). Run `just editor-schemas` after the reflected types change.
- **Done criteria:** every gate effect parses and validates up to its (not yet written) modules.

### Phase 11.2: Attribute layouts and SoA buffers
- **Objective:** from an emitter's modules and renderers, decide exactly which attributes exist and where each lives in GPU memory.
- **Deliverables:**
  - built-in attributes: `Position: Float3`, `Velocity: Float3`, `Age: F32`, `Lifetime: F32`, `Id: U32` (always present), and the optional `Color: Float4`, `Size: Float2`, `Rotation: F32`, `Mass: F32`, `RibbonId: U32`, `SpawnIndex: U32`;
  - **pruning:** an attribute is allocated only if some module, renderer or data interface reads or writes it; an attribute read but never written is an error unless it has a declared default;
  - `AttributeLayout`: built-ins first in a fixed order, then custom attributes by name; each a region of `capacity` elements of its GPU type (`Float3` at a 16-byte stride, as Slang lays out `float3` in structured buffers; 11.0 may choose packed streams instead);
  - per-definition pools: all live instances of one emitter definition share one buffer set and one dispatch; each instance owns a fixed slice of `capacity` slots (open question 14);
  - the generated Slang declarations of the layout (consumed by 11.4) and a matching Rust description for the CPU reference.
- **Tests first:**
  - `unused_attributes_are_pruned`;
  - `read_without_writer_or_default_is_an_error`;
  - `layout_is_deterministic_and_independent_of_declaration_order` (`proptest`);
  - `layout_matches_slang_reflection` (through `concordia-shaders`' layout check, `ShaderError::Layout` on a mismatch);
  - `bytes_per_particle_is_reported` (the number `vfx.validate` shows);
  - `pool_slices_never_overlap` (`proptest` over instance churn);
  - `pool_grows_by_whole_slices_and_never_moves_live_instances`.
- **Done criteria:** every gate effect has a layout and a byte count.

### Phase 11.3: The module contract and the built-in library
- **Objective:** a module is a small pure Slang function with a descriptor, checked at load, so a stack can't read what nothing wrote or write what it didn't declare.
- **Deliverables:**
  - a module is two files with one stem: `<name>.vfxmod.ron` (descriptor) and `<name>.slang` (one function);
  - the descriptor (reflected): `stages: [Spawn | Update]`, `reads: { attr: type }`, `writes: { attr: type }`, `params: { name: (type, default, range, doc) }`, `interfaces: [name]`, `doc`;
  - the function's signature is generated from the descriptor: `void <name>(in <Name>Reads r, inout <Name>Writes w, <Name>Params p, SparxCtx ctx)`, where `SparxCtx` holds `dt`, the emitter's age, the RNG stream and the bound interfaces. A module can touch only what its structs hold, so undeclared access is a compile error, not a convention;
  - contract checks over a stack: every read has an earlier writer in the stack (Spawn stack, then Update stack across frames), a built-in default or a declared default; stage allowed; interface available; types agree across modules;
  - the built-in library (`concordia-sparx/modules/`, referenced as `builtin:vfx-module/<name>`): spawn shapes (`spawn_point`, `spawn_sphere`, `spawn_box`, `spawn_cone`, `spawn_mesh_surface` later), `init_lifetime`, `init_velocity_cone`, `inherit_velocity`, `gravity`, `drag`, `curl_noise_force`, `vortex_force`, `point_attractor`, `color_over_life`, `size_over_life`, `rotate`, `kill_by_age`, `kill_in_box`, `collide_plane`, `collide_depth` (11.9), `flipbook_frame`;
  - each built-in has a Rust mirror for the CPU reference (`reference::modules`), written from the same descriptor;
  - `VfxModuleImporter` for project modules under `assets/vfx/modules/`.
- **Tests first:**
  - `descriptor_roundtrips_canonically` (`insta`, every built-in);
  - `read_before_write_is_an_error_naming_both_modules`;
  - `writing_an_undeclared_attribute_fails_to_compile` (a fixture module; the diagnostic names its file and line);
  - `spawn_only_module_in_update_stack_is_an_error`;
  - `type_conflict_between_modules_is_an_error`;
  - `every_builtin_module_compiles_alone` (each in a one-module emitter);
  - `every_builtin_module_has_a_cpu_mirror` (and the reverse);
  - `builtin_module_docs_are_present` (every param documented, for agents).
- **Implementation notes:** module functions must be pure: no globals, no `static` state, no buffer access except through `SparxCtx` interfaces. A lint pass over the Slang source rejects `static` and resource declarations, with file and line, like ADR-0061's `check_module_source` does for native scripts. Curl noise: Bridson, Hourihan, Nordenstam, "Curl-Noise for Procedural Fluid Flow" (SIGGRAPH 2007).
- **Done criteria:** all built-ins pass alone and in the gate effects' stacks.

### Phase 11.4: Template code generation
- **Objective:** turn an emitter into one Spawn and one Update kernel, byte-identically every time, with errors traced to module and line.
- **Deliverables:**
  - `codegen::assemble(emitter, layout, modules) -> GeneratedKernels`: a fixed template (header, layout declarations, interface declarations, module functions in stack order, a kernel body that loads the declared attributes, calls each module, and stores the writes), filled by plain string substitution;
  - each module's body is preceded by `#line 1 "<module path>"` and the generated glue by `#line <n> "<effect path>#<emitter>"`, so `Diagnostic.file` and `line` point at the source a human or agent edits;
  - each Diagnostic is mapped to a `VfxDiagnostic { kind: Compile, module, emitter, stage, file, line, col, message }`;
  - generated source is written to the DDC under the BLAKE3 hash of (template version, layout, module sources, interface versions, defines), and compiled through `ShaderLibrary`, so an unchanged emitter never recompiles;
  - emitters with identical stacks and layouts share kernels.
- **Tests first:**
  - `generated_kernels_are_byte_identical_across_runs_and_thread_counts`;
  - `generated_kernels_snapshot` (`insta`, two gate emitters);
  - `module_order_is_preserved_in_the_kernel`;
  - `compile_error_names_the_module_file_and_line` (a fixture module with an error on line 7 reports line 7 of that file);
  - `error_in_generated_glue_names_the_effect_and_emitter`;
  - `unchanged_emitter_hits_the_cache`;
  - `changing_one_module_recompiles_only_its_users`;
  - `identical_stacks_share_one_kernel`.
- **Implementation notes:** no AST, no IR, no optimizer: Slang does the optimizing. The template has a version number that is part of the cache key. If spike 1 fails for MSL, attribute diagnostics by a line map kept beside the generated file.
- **Done criteria:** every gate emitter generates and compiles; cold compile of a typical emitter ≤ 1.5 s and a cache hit ≤ 5 ms on reference (provisional).

### Phase 11.5: The `VfxEffect` component, triggers and the simulation clock
- **Objective:** gameplay starts, stops, bursts and parameterizes effects through ordinary components and signals, and nothing in the simulation ever depends on particles.
- **Deliverables:**
  - `VfxEffect` (reflected component; first planned as `Effect`, renamed so it doesn't clash with the `.vfx.ron` root type): `effect: AssetRef`, `playing: bool`, `params: BTreeMap<String, ParamValue>` (overrides), `seed: Option<u64>`, `cull: Simulate | PauseWhenHidden`;
  - `VfxBurst { emitter, count }` signal (ADR-0069), raised by gameplay or scripts on the effect's entity;
  - the presentation-only `VfxRuntime` component (`World::register_presentation`): local time, pending bursts, generation; written by a `Presentation`-phase processor `vfx.triggers` that receives `VfxBurst` and `Effect` changes;
  - **the clock:** in the play world, particles advance by the scaled simulation step (`SimClock`), one update per tick, catching up at most `[vfx] max_catch_up_ticks` per frame; hit-stop (`time_scale` 0) freezes them. The edit world never simulates particles (open question 7);
  - **finite effects end deterministically:** an effect's `duration` is computed from its emitters (spawn window plus maximum lifetime), so gameplay can despawn a one-shot with a `Timer`, never by asking the GPU whether it's done;
  - **seeds:** an instance's seed is the first 8 bytes of BLAKE3 over (session seed, entity id, emitter name), or `seed` when set; particle randomness is a PCG hash of (instance seed, particle `Id`, module index, tick, stream) for module code (`sparx_random`), and of the same key with the tick left out for `Random` module arguments, which stay fixed for a particle's life (ADR-0240 item 7; 11.4);
  - extraction reads `VfxEffect` and `VfxRuntime` into `EffectInstance` records for the renderer, through `SceneCache`.
- **Tests first:**
  - `world_hash_is_identical_with_and_without_the_vfx_module_running` (same scene, same ticks; the renderer present or absent);
  - `effect_runtime_is_presentation_only` (excluded from `state_digest`; a non-presentation processor reading it is a `ScheduleError`);
  - `burst_signal_is_delivered_once_on_the_next_tick`;
  - `script_module_can_burst_and_set_params` (a 2.6 conformance-style script, by name, no WIT change);
  - `effect_duration_matches_its_emitters`;
  - `hit_stop_freezes_particle_time`;
  - `instance_seed_is_stable_across_runs_and_thread_counts`;
  - `effect_component_roundtrips_in_scene_text` (`insta`);
  - `replay_checkpoints_are_unchanged_by_effects` (record and verify a 600-tick replay with effects; ADR-0072).
- **Implementation notes:** this phase needs no GPU. Check during 11.0 that a `Presentation`-phase processor may receive signals under ADR-0063 rule 4; if not, `vfx.triggers` runs at tick end with `&World` (ADR-0072's hooks) and keeps its state beside the play world (`Engine::play_state`).
- **Done criteria:** a scene's effects start, burst and stop by ticks, with the world hash untouched.

### Phase 11.6: GPU spawn and update
- **Objective:** run the generated kernels on persistent buffers, with alive and dead lists, matching a CPU reference, and with no readbacks in the frame.
- **Deliverables:**
  - per pool: attribute regions, a dead list (initially all slots), alive lists A and B (ping-pong), and a counters buffer (alive, dead, spawned, killed, dropped);
  - passes per tick in `sparx.simulate`: (1) **spawn setup**, one thread per instance: spawn count from rules, clamped to free slots, the excess counted in `dropped`; (2) **spawn**, indirect dispatch over the spawned count: take slots from the dead list, run the Spawn kernel; (3) **update**, indirect dispatch over the alive count: run the Update kernel, mark kills; (4) **compaction**: write survivors to the other alive list and kills to the dead list; (5) **finalize**: write indirect dispatch and draw arguments;
  - **deterministic ordering** (open question 5): compaction by a prefix sum, so slot assignment, list order and the image are identical run to run on one machine; atomic counters still hold the totals. Atomic appends stay as a measured alternative behind `[vfx] ordering`;
  - particle `Id` = the instance's spawn counter (a `u32`, wrapping with a test), the RNG key and the sort tie-break;
  - `reference::simulate(effect, ticks) -> ParticleSet`: the CPU reference simulator, running the modules' Rust mirrors in `f32` with the same RNG; **a test oracle only**, never a runtime path;
  - culling: an instance's bounds are tested with `cull.rs` `Frustum`; hidden instances skip drawing, and also simulation when `PauseWhenHidden`;
  - frame-path rule: no `CopyBufferToBuffer` into host memory is waited on during a frame; counters reach the CPU through a ring of three readback buffers, read two frames late (11.10).
- **Tests first:**
  - `gpu_matches_cpu_reference_for_core_modules` (spawn_sphere, init_lifetime, gravity, drag, color_over_life, kill_by_age; 240 ticks; attributes matched by `Id`, relative error ≤ 1e-4; readback in the test only);
  - `gpu_matches_cpu_reference_for_curl_noise` (tolerance set in 11.0 after measuring transcendental differences);
  - `alive_plus_dead_always_equals_capacity` (every tick, `proptest` over spawn and kill rates);
  - `spawns_beyond_capacity_are_dropped_and_counted_never_silent`;
  - `no_slot_is_alive_twice` (readback of the alive list);
  - `two_runs_give_byte_identical_attribute_buffers` (deterministic ordering on);
  - `dead_particles_never_render` (a kill-everything module: zero drawn);
  - `id_wraparound_keeps_rng_and_sort_valid`;
  - `frame_path_has_no_blocking_readbacks` (the recording test backend counts host waits: 0);
  - `instances_of_one_definition_share_one_dispatch` (dispatch count by definitions, not instances);
  - `paused_hidden_instances_resume_where_they_stopped`.
- **Implementation notes:** references: Latta, "Building a Million Particle System" (GDC 2004; state-preserving GPU particles); Gareth Thomas, "Compute-Based GPU Particle Systems" (GDC 2014); Blelloch, "Prefix Sums and Their Applications" (1990) and Harris, Sengupta, Owens, "Parallel Prefix Sum (Scan) with CUDA" (GPU Gems 3, ch. 39); Jarzynski & Olano, "Hash Functions for GPU Rendering" (JCGT 2020; PCG hash).
- **Done criteria:** all tests green on the reference machine; 1M particles update within the 11.0 budget.

### Phase 11.7: Indirect draws in the RHI (shared)
*Dropped as built work (V2, approved 2026-11-30): the commands exist since M4 4.3a; the vertex-pulling check folds into 11.8. The text below is the outline's.*
- **Objective:** one indirect draw command set for every GPU-driven user: Sparx, M10's MDI path and M4's meshlet fallback.
- **Deliverables:**
  - if M10 10.7 or M4 4.3 has landed: reuse its command; add only `DrawIndirect` if it is missing;
  - otherwise add both, with the shape M10 planned: `Command::DrawIndirect { buffer, offset, count }` (vertex pulling; four `u32` per draw) and `Command::DrawIndexedIndirect { indices, buffer, offset, count }` (five `u32` per draw); `count > 1` loops single draws where the backend lacks multi-draw;
  - `CommandList::validate` rules (inside a render pass, buffer has `INDIRECT` usage, offsets aligned), the recording test backend, and Metal encoding;
  - an ADR addendum: ADR-0222 (M10) records the shared command if M10 writes it first; otherwise ADR-0241 records it and M10 and M4 reuse it.
- **Tests first:**
  - `draw_indirect_matches_direct_draw` (RHI conformance: identical images);
  - `draw_indexed_indirect_matches_direct_draw`;
  - `compute_written_arguments_draw_without_cpu_wait`;
  - `zero_instance_indirect_draw_draws_nothing`;
  - `indirect_draw_outside_a_pass_is_rejected_by_validate`;
  - `indirect_buffer_without_indirect_usage_is_rejected`.
- **Done criteria:** conformance green on Metal; M10's and M4's plans point at the one command.

### Phase 11.8: Sprite and mesh renderers
- **Objective:** draw particles as sprites and instanced meshes, indirectly, sorted when needed, with materials.
- **Deliverables:**
  - `Sprite { material, blend, facing: Camera | Velocity | Axis(Float3), sort: None | ViewDepth, size_attr, color_attr, flipbook: Option<(columns, rows)>, soft_fade: Option<f32> }`: four vertices per particle, pulled from the attribute regions through the alive list; soft fade against scene depth;
  - `Mesh { mesh, material, orient: Velocity | Rotation | None, sort }`: `DrawIndexedIndirect` over the alive count;
  - **sorting:** a bitonic sort of (quantized view depth, `Id`) keys in compute for `ViewDepth`, per instance or per pool (11.0 picks), deterministic;
  - **materials** (ADR-0068): a renderer names a `.material.ron`. Particles use it with a closure budget of 1: unlit materials (emission × `Color`) and single-slab lit materials, shaded by the clustered punctual lights and the environment; multi-closure materials are downgraded by ADR-0068's deterministic rule and a warning is reported (open question 9);
  - blending: `Additive`, `PremultipliedAlpha` (sorted), and `AlphaClip`;
  - inside 9.8a1's translucent pass (V5), depth test on, depth write off; `overdraw` counts particles, and `vfx_overdraw` shows only particles;
  - the TAA reactive mask from M4 4.6, written by sprites, if 4.6 exists.
- **Tests first:**
  - `sprite_faces_the_camera_and_velocity` (analytic: projected corners against a CPU reference);
  - `flipbook_frame_selects_the_right_cell`;
  - `soft_fade_reaches_zero_at_the_surface`;
  - `sorted_alpha_sprites_draw_back_to_front` (a two-layer golden, also with equal depths: tie-break by `Id`);
  - `mesh_particles_draw_indexed_indirect` (draw-call count 1 per pool);
  - `multi_closure_material_is_downgraded_with_a_warning`;
  - `lit_particles_receive_clustered_lights` (golden);
  - `renderer_goldens` (`tests/golden/m11_sparx/sprite_*`, `mesh_*`; mean FLIP ≤ 0.01);
  - `vfx_overdraw_view_mode_golden`; `view_mode_order_is_stable`;
  - `no_effects_render_byte_identical_to_before` (the existing goldens are unchanged).
- **Implementation notes:** references: Lorach, "Soft Particles" (NVIDIA whitepaper, 2007); Batcher, "Sorting Networks and Their Applications" (AFIPS 1968); Persson's particle trimming (SIGGRAPH 2012 course) as a measured option for overdraw.
- **Done criteria:** the campfire and shard-burst effects look right by eye; goldens blessed and passing.

### Phase 11.9: Ribbons
- **Objective:** trails and beams: particles joined in spawn order into camera-facing strips.
- **Deliverables:**
  - `Ribbon { material, width_attr, color_attr, uv: Stretch | Tile(f32), facing: Camera | Axis(Float3), max_segments }`; it needs `RibbonId` and `SpawnIndex`;
  - a compute pass sorts each ribbon's particles by `SpawnIndex` (the 11.8 sort, keyed by ribbon then spawn index) and writes strip vertices; `DrawIndirect` draws them;
  - gaps: a ribbon breaks where neighbors are farther apart than a set distance, so killed middles don't bridge;
  - `PerDistance` spawning (11.1) gives evenly spaced trail points from a moving emitter.
- **Tests first:**
  - `ribbon_follows_spawn_order`;
  - `ribbon_width_and_uv_follow_their_attributes`;
  - `killed_middle_particles_split_the_ribbon`;
  - `per_distance_spawn_spaces_points_evenly` (CPU reference);
  - `ribbon_goldens` (mean FLIP ≤ 0.01).
- **Done criteria:** the comet-trail effect follows its moving entity without kinks or bridges.

### Phase 11.10: Data interfaces
- **Objective:** six small, typed, deterministic hooks into the world, each with a Slang API, a CPU mirror and one binding path.
- **Deliverables:**
  - the `DataInterface` trait in `concordia-sparx`: `name`, `slang_api` (declarations the codegen includes), `params` (reflected), `bind(&FrameInputs) -> InterfaceBinding`, `cpu_mirror`; new interfaces extend it, never the codegen;
  - **`transform`:** the effect entity's world transform and last tick's (for `inherit_velocity`), plus named entity transforms passed as `Param` entity ids;
  - **`scene_depth`:** last frame's depth and view-projection; `collide_depth` reprojects, tests and reflects with restitution and friction; particles off screen don't collide (documented);
  - **`scene_sdf`** (V7): samples M9 9.2's global distance field clipmap (`distance`, `gradient`, `collide_sdf`), so particles collide off-screen; requires the clipmap, and `scene_depth` stays the fallback;
  - **`curve`:** 1D curves and gradients from text (`ParamValue::Curve`) or assets, baked to 256-entry LUTs in the DDC; sampled with linear filtering;
  - **`texture`:** sample a 2D texture asset (flipbooks, spawn masks) through the bindless table;
  - **`game_params`:** typed values the simulation publishes: an effect param bound to a component field on its entity (`Bind("Health/current")`, a JSON Pointer through reflection), read during extraction and uploaded once per frame. This is how agents pull gameplay state into VFX without engine internals;
  - later interfaces (not in M11): skeletal mesh sampling (M2 skinning), heightfield queries, audio spectrum (`concordia-audio`).
- **Tests first:**
  - `each_interface_matches_its_cpu_mirror` (a probe emitter per interface; readback in the test);
  - `inherit_velocity_uses_last_tick_transform`;
  - `depth_collision_bounces_off_a_plane` (against the analytic plane, within one depth texel);
  - `curve_lut_matches_the_curve` (max error bound);
  - `game_param_binding_follows_a_component_field` (field changes on tick N appear in particles on tick N's frame);
  - `bad_binding_path_is_a_schema_error_naming_the_field`;
  - `new_interface_needs_no_codegen_change` (a test-only interface plugs in through the trait).
- **Implementation notes:** depth collision follows the screen-space approach in Thomas's GDC 2014 talk and Epic's public Niagara documentation on depth-buffer collision (concepts only).
- **Done criteria:** the spark fountain bounces off the floor; the campfire's flames follow a `game_params` intensity.

### Phase 11.11: Hot reload, validation and telemetry for agents
- **Objective:** an agent edits an effect or module, and within about two seconds knows whether it worked, why not, and what it costs.
- **Deliverables:**
  - hot reload: `AssetDb::on_files_changed` re-imports changed `.vfx.ron`, `.vfxmod.ron`, `.slang` and texture files; affected emitters regenerate and recompile; on success the new kernels swap in at the next tick; on failure the **last good kernels keep running** (as `ShaderLibrary` does) and the diagnostics are kept; a layout change resets that emitter's pool;
  - **`vfx.validate`** (MCP `vfx_validate`), read-only, works without a GPU: params `{ path } | { effect: AssetRef }`; result `{ ok, diagnostics: [VfxDiagnostic], emitters: [{ name, bytes_per_particle, capacity, kernels: { spawn, update } }] }`. An invalid effect is a result, not an error, so no new error code;
  - **`vfx.stats`** (MCP `vfx_stats`), read-only: params `{ entity?, effect? }`; result per instance and emitter: alive, capacity, spawned, killed, dropped, GPU µs for simulate and draw (from `PassTimer` where it exists), kernel generation, last reload outcome and its diagnostics, and `counts_frame` (the frame the delayed counts describe);
  - `FrameStats.vfx: Option<VfxFrameStats>` in `render.stats`: totals only (instances, alive, dropped, GPU ms), null without effects;
  - CLI: `concordia vfx validate <path>` prints diagnostics as `file:line:col: message` and exits non-zero on errors;
  - log lines for reloads and failures under `vfx` (visible in `log.tail`).
- **Tests first:**
  - `editing_a_module_reloads_its_emitters_without_restart`;
  - `broken_module_keeps_the_last_good_kernels_running` (frames continue; `vfx.stats` shows the failure);
  - `validate_reports_compile_errors_with_module_file_and_line`;
  - `validate_reports_schema_and_contract_errors_together`;
  - `validate_works_without_a_gpu` (headless, no device);
  - `stats_counts_match_a_readback_two_frames_later`;
  - `render_stats_reports_vfx_totals` (schema snapshot, `insta`);
  - `reload_to_visible_change_within_budget` (≤ 2 s on reference, provisional, `just perf-smoke`);
  - `cli_validate_exit_code_and_format`;
  - `method_schemas_snapshot` (`insta`; schemas generated from reflection);
  - `vfx_methods_exist_only_with_the_vfx_module` (projects without `[vfx]` keep their tool set).
- **Done criteria:** the loop works end to end from a test client over MCP.

### Phase 11.12: Studio enablement (the VFX artist)
- **Objective:** the default team's VFX artist does real work with Sparx, within its tool budget.
- **Deliverables:**
  - `roster/agents/vfx-artist.md`: scope adds `vfx_validate`, `vfx_stats`, and what its prompt now uses to place and trigger an effect in a test scene (`scene_open`, `scene_save`, `schema_get`, `query_run`, `txn_begin`, `txn_commit`, `txn_abort`, `component_patch`, `sim_stop`); write paths `assets/vfx/**` (effects, `modules/`, `shaders/`, `textures/`) and `tests/golden/m11_sparx/**` only if open question 3 says so; the "disabled until M2" note goes;
  - `team.toml`: the `vfx-artist` is enabled (its reason, "particles and VFX arrive in M2", was never true);
  - a new skill `concordia-author-vfx`: the effect format, the module contract, the edit → `vfx_validate` → `sim_step` → `capture_screenshot` (`view_mode: "vfx_overdraw"`) → `vfx_stats` loop, budgets, and when to write a module versus using a built-in;
  - the tech artist keeps materials and the general shader library; the VFX artist uses materials and asks the tech artist for new ones (`studio_ask`).
- **Tests first:**
  - `vfx_artist_scope_names_only_existing_tools` (3.3's rule);
  - `vfx_artist_prompt_and_skills_use_every_scoped_tool` and the reverse (ADR-0073 rule 3);
  - `every_enabled_default_role_stays_under_its_tool_budget` passes with the VFX artist enabled (22k);
  - `studio_sync_snapshots` updated (`insta`: the generated agent and skill files);
  - `vfx_artist_can_author_and_measure_over_mcp` (deterministic agent-gate step: scripted MCP calls from the role's scope create, validate, place and measure an effect).
- **Done criteria:** `studio sync` on a new project yields an enabled VFX artist with the skill, under budget.

### Phase 11.13: Gate
Write the gate tests at the start of the milestone (11.0); this phase makes them pass on the reference machine and updates the plan's Status.

## Milestone gate
`just gate M11` runs `tests/gates/m11_sparx.rs` and `m11_sparx_perf.rs` on original effects in `examples/m11-sparx/` (our own content: procedural textures and meshes, CC0; no recreation of any existing game's effects):
- **campfire:** flame flipbook sprites (lit by nothing, additive), embers with curl noise, sorted soft smoke, intensity bound through `game_params`;
- **spark fountain:** bursts with depth-buffer collision and bounces on a stepped floor;
- **comet trail:** a ribbon behind an entity moving on a scripted path, with `PerDistance` spawning;
- **shard burst:** mesh particles from a `VfxBurst` raised by a script on a timer;
- **million motes:** 1,000,000 particles in one pool, gravity, drag and curl noise (the throughput scene);
- **brazier hall:** 128 campfire instances in an isometric view (the many-instances scene).

It asserts:
1. **Format:** every sample effect round-trips canonically and validates with no diagnostics.
2. **Codegen:** kernels are byte-identical across two runs and across thread counts; the second run is all cache hits.
3. **Correctness:** GPU attributes match the CPU reference for the core modules (11.6) after 240 ticks.
4. **Images:** each scene at fixed ticks matches its goldens within mean FLIP 0.01; two runs give identical images with deterministic ordering.
5. **Determinism policy:** play-world hashes are identical with Sparx running, absent, or reloading mid-run; a 600-tick replay of the brazier hall verifies.
6. **Agent loop:** breaking a module reports its file and line through `vfx_validate` and `vfx_stats` within 2 s, earlier kernels keep drawing, and fixing it swaps the new kernels in without a restart.
7. **No readbacks:** zero blocking host waits in the frame path.
8. **Scale on reference** (provisional, set in 11.0; 1920×1080): million motes update ≤ 1.5 ms GPU (≥ 0.65M particles per ms); its spawn-and-kill churn of 200k particles per second adds ≤ 0.2 ms; the brazier hall's simulate plus draw ≤ 1.5 ms GPU and ≤ 0.3 ms CPU per frame; 250,000 additive 8-pixel sprites draw in ≤ 1.0 ms. Off-reference runs report `NotReference`.
9. **No silent loss:** dropped spawns are counted in `vfx.stats` and logged.

`just gate-live M11` runs `m11_live_vfx_artist_builds_an_effect`: a real `claude -p` VFX artist, on the subscription, takes a task ("a pickup sparkle readable at 10 m, under 0.3 ms GPU"), and the test asserts outcomes: the effect file validates, it is placed in the scene, and `vfx.stats` shows it within budget.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Slang's MSL path ignores `#line`, so errors can't be traced to modules | Spike 1 in 11.0; fallback: a line map stored beside each generated file. |
| Atomic appends make slot order, and so blended images, differ run to run | Prefix-sum compaction by default (11.6), measured against atomics in 11.0. |
| Compile times make the agent loop slow | Kernels cached by content in the DDC; identical stacks share kernels; only changed modules' users recompile; a budget test. |
| Overdraw from large alpha sprites dominates the frame | `vfx_overdraw`, GPU ms per emitter in `vfx.stats`, the skill's budget rules; particle trimming as a measured option. |
| Many small instances cost one dispatch each | Pools per emitter definition: one dispatch per definition, not per instance. |
| Scope creep back toward a node graph, a VM or a debugger | ADR-0015 rules them out; open questions name the only seams left (stages, CPU-drawn particles). |
| Simulation starts depending on particles (despawn when done, hit tests) | `VfxRuntime` is presentation-only, enforced by `SimLoop`; durations are computed, never read back; the hash test in the gate. |
| Module functions with hidden state | Generated signatures expose only declared data; a source lint rejects `static` and resources. |
| Duplicating M10's or M4's indirect draws | One command set (11.7), recorded in one ADR, reused by all three. |
| Clean-room contamination (Niagara is an Unreal feature) | Concepts from Epic's public docs and talks only; open papers for every technique; references in each `AGENTS.md`. |

## Open questions
Each is for the author, with a recommendation.
1. **File names:** `.vfx.ron` for effects and `.vfxmod.ron` plus `.slang` for modules, or `.sparx.ron`? *Recommendation:* `.vfx.ron`, which the VFX artist's roster example already uses; Sparx is the system's name, not the file kind.
2. **API names:** `vfx.*` and `[vfx]`, or `sparx.*` and `[sparx]`? *Recommendation:* `vfx.validate` and `vfx.stats`, enabled by `[vfx]`: the domain says what it does, matching the role and the extension (like `script.reload` and `[scripts]`).
3. **Which role gets the tools?** The brief suggested the tech artist, but the roster has a VFX artist whose mission is exactly this. *Recommendation:* the VFX artist gets `vfx_validate` and `vfx_stats`; the tech artist gets none (it keeps materials and the general shader library). Should the VFX artist also write `tests/golden/m11_sparx/**`? Recommendation: no; goldens stay with the tech artist and QA.
4. **Crate split:** one `concordia-sparx` with GPU code inside, or a GPU-free `concordia-sparx` plus a `concordia-render::sparx` module? *Recommendation:* the split, so `vfx.validate` and the CPU reference run headless with no device, and the renderer stays the only GPU owner.
5. **Ordering:** prefix-sum compaction (deterministic images run to run) or atomic appends (the author's sketch; slightly cheaper, nondeterministic slot order)? *Recommendation:* prefix sums by default if 11.0 measures them within 0.1 ms of atomics at 1M particles; atomics stay as an option. Atomic counters are kept either way.
6. **Clock:** one particle update per simulation tick, or per rendered frame with the frame's `dt`? *Recommendation:* per tick in the play world, so `sim_step` then `capture_screenshot` is reproducible; render interpolation between ticks can come later if 60 Hz ticks look choppy at 120 Hz.
7. **Previews in the edit world:** the edit world never simulates. Should the editor get a presentation-only preview clock? *Recommendation:* not in M11: agents preview with `sim_step`, humans with play. Revisit with the editor after the gate.
8. **Simulation stages** (grids, fluids, neighbor queries): when? *Recommendation:* not in M11. `Stage` stays a non-exhaustive enum and the codegen template has one kernel per stage, so a stage can be added later without changing effect files.
9. **Particle materials:** a closure budget of 1 (unlit and single-slab lit), or full Substrate programs, or custom per-effect shading modules in Slang? *Recommendation:* budget 1 in M11, plus a `shade` stage for sprite modules only if the gate effects need it; Photon's translucency volume lights particles in M9.
10. **When does M11 run?** *Recommendation:* after M2 2.3b and the Studio track, independent of M4; before the port's effects are needed in M5. 11.1–11.5 need no GPU and may start any time after M2 2.8.
11. **M2's open question** ("a minimal CPU emitter in M2, or wait for an M4 VFX graph?"): M4 plans no VFX graph kind. *Recommendation:* answer it as "wait for M11 Sparx", with no CPU emitter in M2; the port ledger keeps particles `untranslated` until M11.
12. **Porting particle effects:** should M5's Godot importer map particle process materials to `.vfx.ron` with built-in modules? *Recommendation:* yes, a mapped subset (emission shapes, velocity, gravity, damping, color and scale curves), unmapped parameters reported in the port ledger. Niagara and Unity VFX Graph stay out of scope (M5's non-goals).
13. **Gameplay-relevant particles:** should Terra entities (projectiles, M8 debris below its size cutoff) be drawable by Sparx renderers through an "external source" pool the CPU fills? *Recommendation:* later (backlog). M8's small debris uses a Sparx burst effect instead, with no gameplay effect.
14. **Pooling:** one pool per emitter definition with fixed slices per instance, or a pool per instance? *Recommendation:* per definition, for one dispatch per definition; a pool grows by slices and never moves live instances.
15. **Hook-driven validation:** should `studio sync` also generate a Claude Code hook that runs `concordia vfx validate` after edits under `assets/vfx/`? *Recommendation:* not at first; the skill calls `vfx_validate`. Add the hook if the live gate shows agents forgetting.

## ADRs to write
- **ADR-0015** (design block, written, Proposed): the Advanced particles milestone (M11, Sparx).
- **ADR-0240:** the effect format, the module contract and template codegen (after open questions 1, 2 and 4).
- **ADR-0241:** GPU execution: pools, alive and dead lists, ordering, sorting, transparency composition, telemetry without readbacks; it references M4's existing indirect draws and ADR-0222's original intent instead of recording commands (V2, V12).
- **ADR-0242:** gameplay integration and determinism: `VfxEffect`, `VfxBurst`, `VfxRuntime` as presentation, the clock, seeds, and the replay policy.
- **ADR-0243:** the data-interface contract and the six built-ins (V7).

## Effort estimate
| Phase | Weeks |
|---|---|
| 11.0 Refinement, spikes, measurement | 1 |
| 11.1 Effect format and schema | 1 |
| 11.2 Attribute layouts and pools | 1 |
| 11.3 Module contract and library | 2 |
| 11.4 Template codegen | 1.5 |
| 11.5 Component, triggers, clock | 1 |
| 11.6 GPU spawn and update | 2.5 |
| 11.7 Indirect draws (0.5 if reused) | 1 |
| 11.8 Sprite and mesh renderers | 2 |
| 11.9 Ribbons | 1 |
| 11.10 Data interfaces | 1.5 |
| 11.11 Hot reload, validation, telemetry | 1.5 |
| 11.12 Studio enablement | 0.5 |
| 11.13 Gate | 1 |
| **Total** | **~19 weeks** (range 15–25) |

## References (appendix)
Public papers, talks, documentation and permissively licensed code only; no Unreal source.
- Epic Games, Niagara public documentation ("Niagara Overview", "Niagara Key Concepts": systems, emitters, modules, parameters, data interfaces, simulation stages): concepts and vocabulary only.
- Epic Games' public GDC and Unreal Fest talks introducing Niagara: architecture at the level presented in the talks only.
- Lutz Latta, "Building a Million Particle System" (GDC 2004): state-preserving GPU particles.
- Gareth Thomas, "Compute-Based GPU Particle Systems" (AMD, GDC 2014): dead lists, sorting, depth-buffer collision.
- William Reeves, "Particle Systems: A Technique for Modeling a Class of Fuzzy Objects" (SIGGRAPH 1983).
- Robert Bridson, Jim Hourihan, Marcus Nordenstam, "Curl-Noise for Procedural Fluid Flow" (SIGGRAPH 2007).
- Guy Blelloch, "Prefix Sums and Their Applications" (CMU, 1990); Harris, Sengupta, Owens, "Parallel Prefix Sum (Scan) with CUDA" (GPU Gems 3, ch. 39, 2007).
- Kenneth Batcher, "Sorting Networks and Their Applications" (AFIPS 1968): bitonic sort.
- Mark Jarzynski, Marc Olano, "Hash Functions for GPU Rendering" (JCGT 2020): the PCG hash.
- Tristan Lorach, "Soft Particles" (NVIDIA whitepaper, 2007).
- Emil Persson, "Graphics Gems for Games: Findings from Avalanche Studios" (SIGGRAPH 2012 course): particle trimming.
- Godot Engine 4 (MIT): GPU particles and particle process material documentation, for M5's mapping (open question 12).
- Slang documentation: `#line` directives, structured buffers and atomics (Apache-2.0 with LLVM exception).
