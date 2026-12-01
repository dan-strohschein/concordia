# ADR-0242: Sparx gameplay integration and determinism
- Status: Proposed (M11; V1 approved by the author 2026-11-29, which covers open questions 6, 7 and 13's recommendations; V9 approved 2026-11-30; the rest follows the M11 plan's phase 11.5)
- Date: 2026-11-29
- Builds on: ADR-0015 (M11, Sparx; decision 6, particles are presentation), ADR-0063 (determinism contract, presentation state, `SimClock`), ADR-0069 (signals), ADR-0072 (replay and checkpoints), ADR-0240 (effects), ADR-0241 (GPU execution)

## Context
ADR-0015 decided that particles are presentation: GPU particle state is never read by the simulation and never hashed, and replays reproduce particles because they reproduce their triggers. This ADR fixes how that is built. Terra already has what it needs: presentation-only components that `SimLoop` keeps out of the world hash and away from non-presentation processors (ADR-0063 rule 4), a play-world `SimClock` with `time_scale` for hit-stop (rule 5), entity-targeted signals hashed while pending (ADR-0069), and checkpoint hashes at tick ends that name the part that diverged (ADR-0072). M8's small debris waits for M11 to become particles (8.5a). Phase 11.5 needs no GPU: everything here is testable headless with the renderer absent.

## Decision
1. **`VfxEffect` is simulation data.** A reflected component (named `VfxEffect`, not `Effect`, so it doesn't clash with the `.vfx.ron` document's root type `Effect` in the type registry; decided by the author 2026-11-30), `VfxEffect { effect: AssetRef, playing: bool, params: BTreeMap<String, ParamValue>, seed: Option<u64>, cull: Simulate | PauseWhenHidden }`. It is hashed and saved in scene text like any component; `params` overrides the effect's typed `params` (ADR-0240 item 3), the only values gameplay sets. Gameplay and scripts start and stop an effect by writing `playing` and change it by writing `params`; a script does it by component name with no WIT change.
2. **`VfxBurst` is a signal.** `VfxBurst { emitter, count }` (ADR-0069) targets an effect's entity, is raised by gameplay or scripts, is hashed while pending and is delivered once, on the next tick.
3. **`VfxRuntime` is presentation-only (ADR-0063).** Registered with `World::register_presentation`, it holds an instance's local time, pending bursts and generation (bumped on restart; as built in M11 11.11b, not on a reload: the renderer swaps an edited effect's kernels under the running instance, keeping its particles unless the layout changed, so a reload changes nothing in the world). Only the `Presentation`-phase processor `vfx.triggers` writes it, from `VfxBurst` and `VfxEffect` changes; any other phase's processor that reads or writes it makes `SimLoop` refuse the schedule with a `ScheduleError`, and it is left out of `state_digest`. If 11.0 finds a `Presentation` processor may not receive signals under rule 4, `vfx.triggers` runs as a tick-end hook with `&World` (ADR-0072 item 4) and keeps its state beside the play world in `Engine::play_state`; the guarantee is the same.
4. **One update per simulation tick (open question 6).** In the play world particles advance by the tick's scaled step from `SimClock`, one update per tick, catching up at most `[vfx] max_catch_up_ticks` per frame; `time_scale` 0 freezes them. So `sim.step` then `capture_screenshot` is reproducible. The edit world never simulates particles (open question 7). Interpolation between ticks, if 60 Hz ticks look choppy at 120 Hz, is a later rendering change that keeps this clock.
5. **Finite effects end by computation.** An effect's duration is computed from its emitters (spawn window plus maximum lifetime). Gameplay despawns a one-shot with a `Timer`, never by asking the GPU whether it is done; there is no API that would let it.
6. **Seeds.** An instance's seed is the first 8 bytes of BLAKE3 over (session seed, entity id, emitter name), or `VfxEffect.seed` when set. Particle randomness is a PCG hash of (instance seed, particle `Id`, module index, tick), so it depends on no thread count, dispatch order or frame rate.
7. **The replay policy.** Play-world hashes and every ADR-0072 checkpoint are identical whether Sparx is running, absent (no `[vfx]`, no renderer, headless) or reloading an effect or module mid-run. Only `VfxEffect` and pending `VfxBurst` signals enter the hash; a reload changes no component at all (M11 11.11b: the renderer swaps kernels under running instances; 11.11a's bump of the presentation-only generation on reload was dropped because the renderer keys instances by it, so the bump restarted them). Replays reproduce particle images on the same machine, backend and build, because they reproduce the triggers and ADR-0241 orders the GPU work deterministically; they make no claim across machines.
8. **Gameplay-relevant particles stay Terra entities (open question 13).** Anything the simulation must see (a projectile, debris that collides or deals damage) is an entity, simulated and hashed by Terra. Sparx renderers drawing CPU-filled "external source" pools is deferred to the backlog.
9. **M8's small debris becomes a burst (V9).** Fragments below M8's size cutoff, which today keep their fragment without collision (8.5a), become a `VfxBurst` on a debris effect instead, with no gameplay effect, in a step after 11.8 (11.8b). M8's debris budget test is extended. Those fragments stop being entities, so play-world hashes of scenes that fracture change once, deliberately, in that step's PR.

## Consequences
- `world_hash_is_identical_with_and_without_the_vfx_module_running` and `replay_checkpoints_are_unchanged_by_effects` (a 600-tick replay) carry the whole policy; a regression shows as an `@`-part or component name in ADR-0072's diff, not as a flaky image.
- An agent can test gameplay that fires effects with no GPU, and the CI runs it headless.
- Particle time is tick-quantized: at high frame rates without interpolation, motion steps at the tick rate.
- The simulation can't ask whether particles hit something or finished; effects that need that must be modelled as entities (item 8), which is a design cost the plan accepts.
- Small M8 debris (which already had no collision) costs GPU slots instead of Terra entities (V9).

## Alternatives considered
- **Updating per rendered frame with the frame's `dt`.** Smoother on fast displays, but particle images would depend on the frame rate and `sim.step` followed by a screenshot would not reproduce.
- **Hashing particle state, or reading it back.** It would make the hash depend on GPU timing and the backend, stall the frame, and let gameplay depend on presentation.
- **Driving bursts through `VfxEffect` fields instead of a signal.** A counter field works, but every burst would change a hashed component even when no one reads it again; signals are the engine's one-shot event (ADR-0069).
- **External-source pools for gameplay particles now.** Useful, but it needs a CPU-to-GPU path per tick and a second ownership rule; nothing in M11's gate needs it.

## References
- Mark Jarzynski, Marc Olano, "Hash Functions for GPU Rendering" (JCGT 2020): the PCG hash.
- BLAKE3 specification (O'Connor, Aumasson, Neves, Wilcox-O'Hearn, 2020).
- Glenn Fiedler, "Fix Your Timestep!" (Gaffer on Games, 2004): fixed simulation steps and render interpolation.
- Epic Games, Niagara public documentation ("Niagara Overview", "Niagara Key Concepts"): concepts and vocabulary only (`docs/clean-room.md`). No Unreal source was consulted.
- `plans/M11-sparx-particles.md`: the refinement (V1, V9), phase 11.5, open questions 6, 7 and 13, the risks.
