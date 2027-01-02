# M7: Terra (large-scale entity simulation)
Status: Phase 7.0 done (2026-11-18). **Phase 7.0d in progress** (2026-11-30: Photon's per-frame cost, step 1: the release-build measurement, the card lookup through a hierarchy, the gathers in GPU memory, lobe skipping and the atrium's budget files from the RTX 3090; the high tier is 14.6 ms of GI against 4.0). **Phase 7.0b planned** (2026-11-28: CPU and wall-clock perf measurement, run spread, every perf scene on every OS, then the budgets). **Phase 7.0o planned** (2026-12-06: a known gap, C# gameplay modules start .NET on every run, 8× the default fuel). **Phase 7.0n done** (2026-12-12: not a solver bug; the e2e's stroke held the garment still, and the spec is corrected for the author's review). **Phase 7.0e planned** (2026-12-01: engine shader hot reload through one pipeline registry, M1 1.3's promise; ADR-0162 Proposed; it starts after M11's close-out). **Phase 7.0f planned** (approved by the author 2026-12-01, scheduled with 7.0e: per-piece GI for fractured bodies, closing the `moved_pieces` known gap). **ADR-0067: phases 7.1–7.6 and the basic crowd and traffic work of 7.7 moved to M2** (2.0, 2.0b, 2.0c, 2.4b, 2.5); the `terra.*` tools arrive with them. M7 keeps large-scale performance, AI-driven crowd and traffic behavior (after M4) and its gate (7.9), planned after M4 · Depends on: M0 (ECS), M1 (render instancing), M2 (nav and Detour crowds), M4 (runtime AI, virtualized geometry) · Detail level: **Needs refinement after M4** (decisions P1–P2 recorded 2026-11-27) · Estimated effort: ~12 weeks (range 10–16) after 7.0, author plus agents

> Outline plan. Phase 7.0 (the rename) is small and fully specified; phases 7.1–7.9 are refined when M4 lands, because representation and behavior depend on M1/M4 rendering and M4 runtime AI.

## Goal & context
**Terra** is Concordia's entity system: the archetype ECS from M0, renamed from `concordia-ecs` to `concordia-terra`, grown into a framework for simulating very large numbers of entities (crowds, traffic, swarms, ecosystems) the way Unreal's Mass framework does. It is designed from public documentation and talks about that framework's concepts only (clean room), and from the ECS literature already cited by M0.

What Terra adds on top of the M0 store:
- **Entity templates and traits:** reusable, text-defined compositions of components (traits) that spawn thousands of entities in batches.
- **Processors:** systems that declare their component access, so the scheduler can run non-conflicting processors in parallel (the parallel system scheduling M0 deferred), grouped into processing phases.
- **Shared and chunk components:** per-archetype shared data and per-chunk data (e.g. LOD buckets), plus tags.
- **Deferred structural changes:** command buffers that batch spawns, despawns and component moves at phase boundaries.
- **LOD:** simulation LOD (lower tick rates and cheaper processors far away) and representation LOD (full entity → instanced mesh → nothing).
- **Signals and observers:** named per-entity events and add/remove observers (the change detection M0 deferred).
- **Spawners and representation:** placing large populations, switching how they are drawn.
- **Crowds and traffic:** Detour-based avoidance at scale and lane-based traffic, with behavior from M4 runtime AI.

Concordia rules still apply: determinism (same inputs, same hash, any thread count), text as source of truth (templates are `.template.ron`), AI-first tooling (`terra.*` API methods with generated schemas), and the edit/play split (Terra simulation runs in the play world; templates and spawner definitions are edited through the command log).

## Scope / Non-goals
**In scope:** the rename; templates and traits; processors with access declarations and parallel scheduling; processing phases; shared/chunk components and tags; deferred command buffers; simulation and representation LOD; signals and observers; spawners; representation switching to instanced rendering; crowd and traffic integration; `terra.*` Engine API methods and debug views; performance and determinism gates.

**Non-goals (M7):** networking and replication of Terra entities (backlog: multiplayer); world-partition streaming of populations (backlog: large worlds); GPU-driven simulation; a smart-object system (open question).

## Dependencies (what must already exist, from which milestone)
| Need | From |
|---|---|
| Archetype store, queries, `SimLoop`, `WorldHash`, reflection, command log, scenes | M0 |
| Render graph, instanced draws, input | M1 |
| Navmesh, Detour crowds, animation (for representation) | M2 |
| Runtime AI (behavior trees, utility AI), meshlet GPU culling for dense crowds (ADR-0100) | M4 |
| Evolve (optional): Terra traits and processors can ship as plugins | M6 |

## Crates, modules & directories (created / touched)
```
crates/concordia-terra/        the M0 ECS, renamed; gains access declarations, parallel scheduler, shared/chunk
                               components, tags, command buffers, observers
crates/concordia-terra-sim/    templates and traits, processing phases, LOD, signals, spawners, representation
crates/concordia-terra-crowd/  crowd and traffic over concordia-nav
crates/concordia-api/          terra.* methods
```

## Author's decisions before the refinement (2026-11-27)
The full refinement (findings against the code, sub-phases, tests) comes next; these two decisions frame it.
- **P1: performance is M7's core.** The gate's "100,000 agents at 60 Hz" stays a real, asserted budget, which ends the M4-era deferral of heavy perf work for this milestone.
  - M7 opens with a small phase that recalibrates the reference machine's budgets (M4's D1 recalibration, deferred until now).
  - Perf runs never share the machine with other heavy work (for example a regression run).
- **P2: crowds think in groups.** A group of pedestrians is steered by one brain (an M4 behavior tree over a group blackboard); a crowd is many groups. Each member keeps only a small per-agent state (its place in the group, its own avoidance and arrival).
  - **`group_size`** (members per group) is configurable. With a default of 100, 1,000 pedestrians make 10 groups of 100 (the author's example) and 100,000 make 1,000 groups, about the cost of M4's 500-agent brain test.
  - **Groups form by place** (spawner and neighbourhood), not by list order, so a group moves as a believable cluster.
  - **A few hundred "important" agents** (named characters, anything the player engages) keep a full per-entity brain: thinking LOD, alongside simulation LOD.

## What is left, measured (2026-12-31, approved by the author the same day)
M7 runs on the Linux machine with the RTX 3090 (author, 2026-12-31). Measured on `main` at b7896362, release builds, 1 run each (`just perf`, `cargo bench`); median ms.

| What | Now | Target |
|---|---|---|
| 100,000 instanced entities, all moving: cache update 404.6, interpolate 69.0, the frame call 144.6 (a full extraction, which a normal frame skips, is 89.5) | about 620 | all within 16.7, beside the simulation |
| 10,000 crowd agents, one tick, 8 threads, avoidance: 12.8; with LOD 13.8 | 12.8 | 100,000 within the same 16.7 |
| Photon, atrium, high tier, 1280 × 720 | GI 15.3 | GI 4.0 |
| Photon, canyon from above with upscaling | GI 39.7, frame 44.7 | none yet |
| Lantern hall: `vsm.bin` 15.7, forward 13.3 | frame 33.2 | none yet |
| Spell arena: forward 13.4, `vsm.render` 13.3 | frame 29.9 | none yet |

M2's `crowd_100k` figure (113 ms to re-extract) came from the M3 Pro; the drawing benchmarks couldn't open a Vulkan device until now, so nothing had measured this on Linux. `m11-brazier-hall` didn't run: `just perf` doesn't make its flipbook texture.

**Already done, so not in the work below:** 7.0b2 on Vulkan, 7.0n, 7.0r, and 7.1 to 7.6 (built in M2).

**Baseline with 7.0b's tool (RTX 3090, i7-13700KF, release, median of 3 runs, ms).** Runs agreed within 3%. `interval` is the time between finished frames; game = simulate + extract. Scenes under 16.7 with nothing notable are left out.

| Scene | Interval | GPU (GI) | Game | Render thread | Held back by |
|---|---|---|---|---|---|
| m10-lantern-hall | 59.6 | 21.2 | 0 | **59.4** | render thread: `vsm_caster_draws` (sorting casters per light) in every sample |
| m4-canyon-overhead-taau | 45.1 | 45.1 (40.0) | 0 | 3.4 | GPU |
| m4-canyon-overhead | 32.3 | 32.3 (28.4) | 0 | 3.4 | GPU |
| m4-canyon-ground-taau | 31.3 | 31.3 (25.4) | 0 | 3.5 | GPU |
| m10-spell-arena | 30.2 | 30.2 | 0 | 4.7 | GPU |
| m4-canyon-ground | 26.0 | 26.0 (21.2) | 0 | 3.5 | GPU |
| lamplight-play | 17.1 | 12.0 (10.1) | 12.6 | **17.0** | render thread: samples show it waiting on the GPU while it builds acceleration structures |
| m9-atrium-high, -epic | 16.9 | 16.9 (15.4) | 0 | 0.7 | GPU |
| m23-arena | 13.1 | 4.8 | 13.1 | 1.7 | game |
| lamplight-night | 11.2 | 11.2 (9.2) | 0 | 3.6 | GPU |

**The crowd's profile (stack samples of `crowd_100k`):** about two thirds of the cache update and of applying it is copying the large per-entity `EntityItems` in and out of ordered maps. The frame call includes about a fifth waiting for the GPU (the benchmark reads each image back); the rest is spread over per-draw loops: `instance_data`, the motion history's hash map, `represented`'s copies, uploads, asset lookups by path.

**Order**
1. **7.0b, measurement:** CPU and wall-clock time beside GPU time; the missing texture. **Done (2026-12-31).**
2. **7.7 to 7.9, the crowd:** columnar extraction, the crowd's sequential steps, groups with one brain (P2), the gate.
3. **7.0d, Photon's cost:** the gather's resolve, the reflections' hit lighting, the cache's fine cascade, card radiosity in large scenes.
4. **Many lights:** `vsm.bin`, `vsm.render` and the forward pass in the lantern hall and the spell arena (new). **Done (2027-01-01, `m7-many-lights`)**, RTX 3090, 1280 × 720, ms between frames:

   | Scene | At the start | After the crowd work | Now |
   |---|---|---|---|
   | Lantern hall | 59.6 | 24.3 | 6.8 |
   | Spell arena | 30.2 | 29.9 | 15.1 |

   - Shadow casters go only to the faces of a lamp's map they reach (`LocalReach`), not to all six.
   - A light with nothing to add isn't shaded; a shadow kernel reads four texels at a time and looks each page up once; pages store their texels in 4 × 4 blocks.
   - The arena's picture changes by at most one step of 255. The hall's gains shadows it was missing: at a pool of 12,288 pages its first frame wanted 867,000 page draws, 457,000 didn't fit, and the cached pages kept the holes. The lists now grow up to 8 times and the pages are redrawn (`PairRoom`, reset reason `Overflow`).
   - **For the author:** the arena wants 4,632 shadow pages and the default pool has 4,096, so some of its shadows are coarser or missing (0.47 % of pixels differ by more than 8 of 255). The log now says so. 12,288 pages fix it and take 13.4 ms instead of 15.1, for about 570 MB more GPU memory. Not done.
   - Every perf scene is now under 16.7 ms between frames except `m7-crowd` (100,000 walkers, GI high): 131 ms, held back by the render thread (GPU 40.8, simulation 67.3).
   - **100,000 walkers, the simulation (2027-01-01): 67.3 → 15.2 ms a tick** while the scene is drawn (11.8 alone, was 21.9 after the first step). Per-tick systems find their entities by component instead of walking every entity; `World::get` looks ids up in a hash map; perception reads only the places it can use; navigation's scan looks only at what it builds from. World hashes are unchanged. `m7_crowd_perf` asserts 60 Hz (gate item 3, the simulation's half).
   - **100,000 walkers, the drawing (2027-01-01): 30.8 ms between frames, but the crowd stood still (found 2027-01-02, see the animated crowd below)** with the simulation running beside it (render thread 30.5, game thread about 27, GPU 21.4). One set of draw kinds a frame, a represented world kept between frames, GI prepared beside the shadows and instances, card shadows by ray query (no distance field is updated on ray-tracing devices), no CPU wait for top-level builds. The perf tool now holds a play scene's ticks to the frames drawn: they used to finish first, so the timed frames had the machine to themselves and earlier play-scene times are too low. The author accepts this rate (gate item 3).
5. **Picture quality, 7.0d and 7.0f to 7.0h, 7.0l:** the fog behind windows, bounced light without ray tracing, pieces of broken walls, trails.
   - **Older gates that M7's merged changes broke (found 2027-01-01 on the RTX 3090):** 12 tests. Judging the pictures against the path tracer, instead of re-blessing them, found four faults in Photon, all fixed:
     - A new object was lit by the stand-in for objects without atlas space on its first frame, which flashed for about seven frames (since #736).
     - Of surfaces facing alike near a hit, the first found won: a lit panel close to a wall lost its light.
     - A hit on an object without cards took its light from what was near: a lamp's housing showed the bulb sealed inside. Ray queries now name what they hit; the distance-field tracer (no ray tracing) still goes by position.
     - Kinds of object without cards showed their material's colour without its texture. An eighth of the card atlas now holds a small sample of each such kind.
   - **Left of the 12:** four pictures for the author to judge (`m2` title and mid-night, `m11` glass_and_fog, `m12` crowd); the Snuffer's replay, to record anew (#733 and #734 changed how crowds move); and `m10`'s `lantern_hall_walker_1_vsm` trail, 13.83 against a recorded 13.43 + 0.25, for 7.0h (all three VSM trails grew a little; probably #740's restored shadows, not proven).
   - **Lesson:** a rendering change runs the older milestones' picture gates, not only the affected crates' tests.
   - **The author's verdicts and what was built (2027-01-01):** the crowd approved; the glass room's seam, the unlit lamps' ground and the carts without shadows to fix. The seam was sunlight past a wall's joint with the roof (the sun's bias now follows the surface's slope) and GI rebuilding points with the camera the temporal AA had shifted. Lamplight's moon and lamps cast shadows; `near` on a local light's shadows lets a lantern's head not block its own lamp, and GI's and the path tracer's rays skip what the maps skip (`shadow_near.slang`). Against the path tracer: title 8.96 to 4.34, the square with its lamps lit 4.98. The author approved seven of the eight pictures and the night's ambience 1 dB louder (2027-01-01); they are re-blessed. The glass room's corner blobs were its picture taken before bounced light settled, not fog: the gate now settles that view 64 frames, approved too.
   - **Not fixed here, for step 5:** M9's fog hall (eye 0.1970 against its recorded 0.1853, the same on main since before this work; iso fog ratio 1.046 against 1.024): black windows where the tracer sees lit fog, blotches, and flat shading. Lighting ray hits from the side they are seen from, with a shorter shadow lift, was tried: 0.194 with ray tracing, but 0.275 from 0.221 without, so dropped.
   - **Then, an animated crowd (author, 2027-01-01):** `m7-crowd`'s walkers are rigid. A new performance scene, after the gate pictures: about 200 to 500 skinned, animated characters near the camera with several thousand simpler ones behind them, with a budget file.
     **Built (2027-01-02):** `m7-strollers`: 5,000 people, about 430 of them skinned and animated, 16.1 ms between frames at 1080p with GI high (RTX 3090), with a budget file. `MoveSpeed` (`concordia-anim`) feeds an animation graph from how fast its entity moves.
   - **The crowds stood still (found 2027-01-02).** A mind with a bare `ai.Brain` never gets the `home` its tree wanders from, so every walker stayed put, and the 30.8 ms above was for a still crowd. Minds now have an `ai.Agent` profile and the gate checks that more than 900 of 1,000 walk. Really walking, 100,000 first took 173 ms between frames, now **33.0**; 10,000 take 14.3. What did it, no setting lowered:
     - the radiance cache hears only of moves near its probes, merged into boxes of whole probe cells;
     - changed entities are extracted side by side, and poses are shared, not copied;
     - bounding-volume trees are split with a partition, not a sort, and built side by side; with ray queries the instances are followed in one pass and the CPU tree isn't rebuilt;
     - Photon's cards follow the scene beside the radiance cache's preparation;
     - Vulkan buffers are filled without the device's lock (`RHI Vulkan`; no gain measured here, kept because one thread's copy no longer stops the others).
   - **Benchmarks are documented (author, 2027-01-01):** every performance scene's results, with what was drawn and how, go in `docs/performance.md`, on the reference PC and the M3 Pro.
6. **7.0q's security findings** (S7 to S10): **done (2027-01-01).** A plugin method declared read-only can't make a mutating call, whatever it was granted (S7); a process provider's time limit lasts until its output closes, and nothing it started outlives the run (S8); launchers must be commands on `PATH` whose arguments stay in the hashed plugin, skipped folders match in any letter case, and the process runs in the plugin's folder (S9); native copies are created exclusively in a private random folder and hashed through their handle (S10; loading stays by path, as loading by descriptor makes glibc reuse the first library).
7. **7.0e, engine shader hot reload.**
8. **Everything at once (author's goal, 2027-01-01):** Concordia can build an AAA-level game that runs well on a modern GPU, and the same game runs well on a lesser Mac, perhaps at lower settings: 50 enemies, effects everywhere and audio playing, with no input or frame lag. The design below is proposed (from the agent on the Mac); its limits are not approved budgets.
   - **Scene, our own:** 50 enemies fighting a scripted player, effects firing all the time, music and many positioned sounds, a fight's lights and shadows; fixed seed and camera path, so it repeats exactly. It extends the M23 arena's rules where it can.
   - **Short run,** offscreen through `concordia perf run`: regressions and each pass's cost. **Long run,** 10 to 15 minutes in a real window: this one decides the goal.
   - **Suggested limits for the long run:** 99% of displayed frames within 16.7 ms (plus about 1 ms of timer jitter); no frame over 33 ms after warm-up; no audio underruns; the last minute's median and p99 like the first's; no steady memory growth after 2 minutes; input lag as the author chooses (below).
   - **To build, tests first:** p99, largest-frame and frames-over-a-threshold bounds in `concordia-perf`'s `Limit` (today median and p95 only); input lag from `viewport.stats`' `input_time_ms` and `presented_ms`, carried by game input too; real display times on Vulkan (`presented_ms` is when the frame retired there; look at `VK_KHR_present_wait`); late audio callbacks, if `audio.inspect` misses them (its underruns count streamed sounds only); heat and memory each minute.
   - **Machines:** the RTX 3090 at high, the M3 Pro at the highest settings that pass. At 2560 × 1440 the Mac drew the arena's 50 enemies in 13.56 ms of GPU time (3c7c0d09), leaving about 3 ms for effects.
   - **Decided (author, 2027-01-01):** it stays in M7, before the close. On the Mac, upscaling from a lower resolution is tried first; any other setting that would drop is asked about with numbers. The input lag limit is chosen by feel, once it can be measured.
   - **Input lag, a starting point for that choice:** no official standard was found. Published figures: 63 ms for Halo 5 at 60 fps (Digital Foundry, as reported by Windows Central); 50 to 100 ms of system latency for most PC players (NVIDIA, 2020); and in a study of 27 players (WPI, 2026), 75 ms of *added* lag made an aiming task unacceptable to more than half, while Rocket League stayed acceptable to most at 225 ms added. **Starting target (author agreed, 2027-01-01)**, from an input's arrival to its frame's display at 60 fps: median 50 ms (three frames), p99 67 ms (four); then the author plays at about 35, 50, 67 and 100 ms and sets the limit. The keyboard and the screen's own delay come on top.
9. **The close:** full regression, mutants, one Mac prompt for every M3 Pro measurement (exact commit, commands, report format, disk needed; builds there use `CARGO_BUILD_JOBS=3` or less, and 10 GB of its disk stays free).

**Decisions (author, 2026-12-31)**
- **Q1, the lighting target:** 4.0 ms of GI at the high tier on the RTX 3090 (Linux). The Mac only has to hold 60 fps at the quality level where it can.
- **Q2, heavy scenes:** every perf scene reaches 60 fps (16.7 ms) on the RTX 3090. **Fidelity comes last:** every available optimization is tried and measured before any setting, resolution, ray count or range that changes the picture is lowered, and lowering one is the author's decision, asked with the numbers.
- **Q3, quality gaps:** fix the large ones; accept small ones with their numbers.
- **Q4, small leftovers:** 7.0i, 7.0j, 7.0k, 7.0m, 7.0o, 7.0p and 7.0q without S7 to S10 move to the backlog as post-M7 fixes and tests (`later-backlog.md`, "After M7"). Their text stays below as the description.

## Phases

### Phase 7.0: Rename `concordia-ecs` to `concordia-terra` (right after the M0 PR merges)
- **Objective:** adopt the Terra name while only four crates depend on the ECS.
- **Tests first:** the existing `concordia-ecs` suite (31 tests, model proptest, determinism, perf smoke) passes unchanged under the new crate name; a hygiene test asserts no `concordia-ecs` / `concordia_ecs` references remain outside ADRs and plan history.
- **Implementation notes:** `git mv crates/concordia-ecs crates/concordia-terra`; update the workspace, dependents (`concordia-command`, `concordia-scene`, `concordia-api`, `concordia-mcp`), `AGENTS.md`/README, `plans/README.md` and the M1–M5 plans (the consistency pass replaces `concordia-ecs` with `concordia-terra`). No API changes. The ECS benchmark baseline moves with the crate.
- **Done criteria:** `just gate M0` green; all docs say Terra.
- **Done (2026-11-18):** `git mv` keeps history; the hygiene test `ecs_is_called_terra_everywhere` allows the old name only in ADRs and plan history (M0 plan, M7 plan, `plans/README.md`).

### Phase 7.0b: Perf measurement that answers "does it hold the frame rate?", then the budgets
- **Status:** **done on Linux (2026-12-31)** (author, 2026-11-28, after M8 8.13–8.14). Reports hold the CPU's work, the time between frames, the limiting stream and several runs' spread; budgets can bound them. Two mistakes in the tool itself were found by its first runs and fixed: it let only one frame overlap (the editor's setting; a game's window uses two), and it hashed the world on every tick, which a running game doesn't. The time between *displayed* frames (a present mode) is not built: offscreen frames answer the milestone's question. Budgets are written at the close, when the costs have come down.
- **Why:** after M8 8.13 the runner measures **GPU work per pass** well: frames match the sum of
  their named passes (1.01–1.16), two runs agree within 3 %, and readback is reported apart. It
  doesn't yet say **how fast the game runs**:
  - It reports GPU time only. On the RTX 3090 the GPU was ~47 % busy even with frames queued, so
    the render thread's CPU work (extraction, recording) is likely the canyon's real limit.
  - This milestone's gate asserts 100,000 agents **at 60 Hz**, which needs the CPU and the
    wall-clock frame rate measured.
- **Work, in order of value:**
  1. **CPU time and wall-clock rate in every report.** The render thread's CPU time per frame
     (`render.stats` already records `cpu_ms`; perf frames report it beside their GPU times), the
     simulation's time per tick when a scene simulates, and the wall-clock interval between frames.
     The report shows each stream, names which one limits the frame (CPU or GPU), and the verdict
     checks budgets against all of them.
  2. **Several runs per scene, with their spread.** `concordia perf run --runs <n>` (default 3)
     reports the median of the runs' medians and the spread between runs. A run whose spread passes
     a threshold says so in its notes instead of reporting a number it can't stand behind. Sub-ms
     scenes (`m1-gate`, `lamplight-night`; 3–10 % between runs on the RTX 3090) get budget margins
     wide enough for that noise.
  3. **Every perf scene runs on every OS (N4).** `gen.restore` regenerates `assets/urn.glb` with a
     different hash on Linux than the macOS recording, so `m4-courtyard-csm`, `m4-courtyard-vsm`
     and `m4-spell-arena-256` can't be measured off the Mac. Find the non-deterministic step (likely
     libm trigonometry or FMA contraction in the generator), make it bit-identical, and test the
     hash on both OSes.
     **Done in M9 9.10u (2026-11-30, pulled into M9's gate):** the cause was the platform `sinf`/
     `cosf` in `concordia_assets::shapes::sphere`: glibc and macOS round 14–16 of the urn's
     angles differently in the last bit (the column, rock and quarry ball happened to avoid them).
     The sphere, the swept shapes (`concordia-gen`'s capsule, cylinder, torus, lathe) and the
     audio synths now use `libm` (pure Rust, the same bits everywhere; `libm` equals the f64
     reference rounded to f32 on every urn angle). The urn's recorded hash moved to `e8e1410d…`;
     `urn_generation_is_bit_identical_across_platforms` pins it and the swept shapes' hashes, and
     `every_example_recipe_restores_to_its_recorded_hash` checks every procedural recipe in
     `examples/` on whichever OS runs the suite. Left for the Mac: the test passing there
     (the regression workflow's macOS job, or `cargo nextest run -p concordia-gen`).
  4. **A presented-frame mode (optional).** `--present` measures through a real window's
     swapchain (under `xvfb-run` on Linux): present cost and frame pacing, which offscreen frames
     can't show.
- **Then the budgets** (P1's recalibration, and M8 8.13's Q5): re-derive `m1-gate`'s and
  `lamplight-night`'s on the reference Mac by the existing rule (worst of three runs × 1.25,
  rounded up to 0.05 ms), now covering CPU and wall-clock as well as GPU; their `transfer.readback`
  values have stood unchanged since 8.13. Propose budgets for the other scenes for the author to
  approve.
- **Tests first:** `report_names_the_limiting_stream` (CPU-bound and GPU-bound samples),
  `budgets_bound_cpu_and_wall_clock_too`, `runs_report_their_spread_and_flag_unstable_ones`,
  `urn_generation_is_bit_identical_across_platforms` (its hash committed from the Mac and checked on
  Linux), and, if 4 is built, `present_mode_reports_pacing`.
- **Done when:** `just perf` on the reference Mac and on the RTX 3090 measures all nine scenes,
  every report names its limiting stream, and the author approves the re-derived budgets.
- **Not in this phase:** removing the Vulkan backend's global barrier between passes. The
  measurement shows today's serialized passes honestly; overlap is a renderer change of its own.

### Phase 7.0b2: Particle draw time on stage-boundary GPUs (the replay measurement pass)
- **Status:** **built on Linux/Vulkan (2026-12-01); Mac pending** (pre-release testing); approved by the author 2026-12-01. Built after the in-pass draw timers (ADR-0089's second amendment, #289), as its own PR from `main`.
- **Why:** perf mode now times the particle draws inside the forward pass with draw-boundary timestamps (`gpu_us.draw`, `draw_timing: measured`), but Apple GPUs sample only at encoder boundaries, so on the reference M3 Pro `draw_timing` is `unsupported` and the M11 live gate (Mac only) can't hold the draws to its 0.3 ms budget. Splitting the forward pass's encoder there was rejected: each split stores and reloads every attachment (about 0.25 GB at 1080p with 4× MSAA, 1.5–2 ms), many times what is measured.
- **Design:** in timed perf frames on stage-boundary devices (and, behind a test/debug switch, on Vulkan, to validate it against the native timestamps), after `forward`, a `sparx.draw` pass re-issues **only the particle draws** (sprites, ribbons, mesh particles) with the same pipelines, push constants, commands and order, in their own timed encoder, into scratch colour targets of the forward pass's formats and sample count (cleared, `DontCare` stores: on a tile-based GPU they cost no bandwidth) with the frame's depth loaded for the depth test. `gpu_us.draw` is its time and `draw_timing` is `replayed`; the M11 checker accepts `replayed` like `measured`. Untimed frames never record it.
- **Caveats (recorded with the numbers):**
  - **Depth:** the forward pass stores its multisampled depth only when the frame keeps it (`keep_depth`) or for the early part; timed frames must store it (perf mode only), or the replay draws at 1× against the resolved depth with 1× pipeline variants, which isn't the same cost.
  - **No interleaving effects:** the replay's draws aren't interleaved with the glass, so cache and tile state differ from the real frame; blending onto a cleared target costs what blending onto the scene does.
  - **Cost:** a timed frame draws the particles twice (once more than a game would), so perf mode's frame time grows by about the draw time; normal frames are unchanged.
- **Tests first:** the frame's image is byte-identical with and without the replay; the replay records only in timed perf frames; on Vulkan, the replayed `gpu_us.draw` agrees with the native in-pass timestamps within a measured tolerance for the brazier hall and the million motes (both numbers reported; the measured ratio is the tolerance's basis).
- **Done when:** the tests pass on Vulkan, and on the pre-release list: the replay runs on the M3 Pro, the live gate budgets `draw` there, and the replayed time is recorded in the M11 plan.
- **As built (2026-12-01):**
  - **The pass is `sparx.draw_replay`** (`forward_pass::REPLAY_PASS`), not `sparx.draw`, so a forced replay and the in-place spans (`sparx.draw`) can be read in the same frames. `add_forward` takes the particle draws (`Draw::is_particle`, in the forward pass's order: mesh particles with the opaque draws, then sprites and ribbons as sorted among the glass) and adds the pass after `forward` (or `forward_late`) when the frame replays: a render pass on two transient scratch targets (`replay_hdr`, `replay_motion`; the HDR and motion formats at the frame's sample count, cleared, `DontCare`) and the frame's depth (loaded, `DontCare`), recorded by the same `draw_m1` as the forward pass, no draw timers. The forward pass stores its depth in those frames (`Targets::store_depth`); with 4× MSAA that is the multisampled depth, so the replay runs the same pipelines at the same sample count.
  - **When:** `Renderer::replays_draws`: perf mode on, the device times passes, and it can't time draws in place (`!times_draws()`: Apple GPUs) or `draw_replay` is set (`Renderer::set_draw_replay`, `RenderModule::with_draw_replay`, `[render] draw_replay`, `RunOptions::draw_replay`, `concordia perf run --draw-replay`). Then `draw_timing` is `replayed` and `gpu_us.draw` is the pass's time (0 when no particle drew); untimed frames, and devices that can't time passes, never record it. The M11 checker accepts `replayed` like `measured` (required, budgeted).
  - **Measured** (RTX 3090, Vulkan, a debug test build, the M11 perf scenes at 1920 × 1080 through the perf runner with `draw_replay`, medians; in place and replayed in the same frames): 

    | Scene | In place (`sparx.draw`) | Replayed (`sparx.draw_replay`) | Ratio |
    |---|---|---|---|
    | Million motes | 1.330 / 1.339 / 1.328 ms | 1.346 / 1.355 / 1.360 ms | 1.012 / 1.012 / 1.024 |
    | Brazier hall | 0.423 / 0.422 / 0.424 ms | 0.462 / 0.471 / 0.473 ms | 1.092 / 1.117 / 1.116 |

    The replay reads a little high, most where the draws are cheapest (about +0.05 ms in the brazier hall): its own render pass start, depth load and scratch clears. The tolerance, 0.90–1.25, is about twice the worst deviation above and 10 % below. (#289 measured the brazier hall's in-place draw at 1.658 ms on a machine at load 60; on a quiet one it is 0.42 ms.)
  - **Tests** (`concordia-render` `draw_replay_runs_only_in_timed_frames_and_leaves_the_image_unchanged`: no replay pass with perf mode off, one in a timed frame, timed and positive, the image byte-identical with and without it, none where draws are timed in place and the switch is off, none where passes can't be timed (timestamps masked); `concordia-app` `particle_draw_time_is_reported_in_perf_mode_only` now expects `replayed` and a positive draw where the device can't time draws; the checker's `a_replayed_draw_is_required_and_counted_like_a_measured_one`; gate item 8's `m11_perf_replayed_draw_agrees_with_the_native_spans`, which holds the replayed-over-in-place ratio within 0.90–1.25 for both scenes and prints both numbers). That check needs the GPU to itself: in a full gate run beside other GPU tests the motes' replay read 2.98× (4.006 against 1.342 ms), so `.config/nextest.toml` gives it the repo's rule for GPU timing comparisons (`threads-required = "num-test-threads"`, two retries, as `pass_timer_overhead_under_2_percent`). **Pre-existing and load-sensitive:** `pass_timer_overhead_under_2_percent` (no particles, so no replay) read 0.873–1.100 on `main` (06af5090) and 0.937–1.108 on this branch over eight alternating runs on a quiet machine, failing on both; its retries pass it. **M11 gate** (`just gate-tests M11`, now no-fail-fast by default): **67 of 68 pass** (the replay check added; in that run 1.017× for the motes and 1.087× for the brazier hall); the one failure is still item 4's Mac goldens.
  - **Also here:** `just gate-tests <M>` now always runs with `--no-fail-fast` (in the recipe, filter unchanged), so a known failure such as M11's Mac-only goldens can't hide the full count; two agents had lost a gate run to it.

### Phase 7.0c: M8's agent demo and performance (moved from M8 8.11d and 8.11e, 2026-11-28)
The author moved these here so M8's perf targets are set and checked with 7.0b's measurement, on a quiet machine.
- **M8's gate item 5, the agent demo:** Claude Code on the author's subscription, through MCP:
  - fractures a mesh with `fracture.generate`, places it, breaks it with a strain field, steps the simulation;
  - describes what `capture_screenshot` shows.

  It runs two ways: scripted through the Engine API in CI (as M3's Studio loop is), and `just gate-live M8` (a real `claude -p` asserting outcomes, never transcripts).
- **Destruction at 120 Hz:** the 2,000-brick wall bench (`concordia-destruction` `benches/BASELINE.md`, first recorded 2026-11-28 at about 31–43 ms a tick, against an 8.3 ms budget).
  - Profile where the time goes (Jolt's step, shape creation during splits, the fragment pass).
  - Bring the realistic case (with the debris budget) under 120 Hz, and set the budget with 7.0b's numbers.
- **Cloth on the GPU:** M8 recorded about 2.2 ms a character (cape and skirt; `ClothStatus.gpu_ms`) against a 1.5 ms target. Measure with 7.0b and set the budget. This also takes M8's cloth timing follow-ups (moved here by the author, 2026-11-28):
  - break a garment step's GPU time down (dispatches and barriers per step: substeps × colours × kernels; time per kernel);
  - try one GPU submission per character instead of one per garment, kept only if it measurably helps with bit-identical results;
  - then the deeper options: fewer or fused dispatches, fewer colours, and keeping state on the GPU (no per-step readback).
- **Done when:**
  - the scripted demo passes in CI, and the live demo has passed once on the author's subscription;
  - both destruction and cloth have measured budgets the author approves.

### Phase 7.0d: M9 lighting quality and cost gaps (moved from M9, 2026-11-29)
**Why:** the author made M7 the performance and quality milestone. M9's gate checks every view against the plan's bars; views that miss one are recorded as known gaps (`tests/golden/m4_reference/m9_quality_gaps.ron`, read by `concordia_tests::known_gap`), so they can't get worse and fail as soon as they pass until they are removed. Closing them is this phase's work, measured with 7.0b's harness on the reference machines.

**Work** (each gap with its value on the RTX 3090, Vulkan, 2026-11-29, M9 9.6c; M10 10.7 (2026-12-01) closed three gallery gaps by fixing card rays' start offset on coarse clipmap levels, a bug since 9.4a, noted per row):
- **Photon's indirect light against the path tracer** (bar: mean FLIP ≤ 0.08; `photon_gi_matches_path_traced_indirect`):

  | View | hardware RT | ray tracing masked |
  |---|---|---|
  | atrium eye / iso | 0.136 / 0.136 | 0.541 / 0.453 |
  | dark room eye / iso | 0.148 / 0.154 | 0.157 / 0.167 |
  | gallery eye | (meets: 0.079) | 0.094 |
  | gallery iso | (meets since M10 10.7: 0.0743) | 0.126 |

  Door meets on both paths (0.031–0.036).
- **Contact GI** (bar: Photon's indirect FLIP below the probes'; `photon_beats_ddgi_on_contact_gi`): the dark room iso view, Photon 0.154 against the probes' 0.127 with hardware RT (0.167 / 0.152 masked); the gallery iso view now meets on both paths (masked since M10 10.7, 0.0082 under the probes; hardware RT, 0.085 / 0.102 at 9.6c).
- **Reflections against the path tracer** (M9 9.7d; mean FLIP over the object's pixels in the gallery's full-light references; `mirror_reflection_matches_path_traced`, bar 0.05): the mirror, eye / iso, **0.225 / 0.117 with hardware RT, 0.278 / 0.309 masked**. The glossy ball and the clear-coated block meet their 0.08 on both paths (the masked eye ball at 0.0799). Known causes: with hardware RT, hits the radiance cache doesn't cover (the gallery's south wall, behind the eye camera) keep the cards' radiosity, which is short, so the reflected wall is about 25% too dark; reflected objects show no specular highlights (hits are lit from the cards, diffuse only; hit shading is unbuilt); the reference's own noise over the mirror is 0.016–0.017. Masked, the medium tier traces no reflections (M9 9.9b), so the mirror shows a blur of the screen gather's light.
- **Known causes:**
  - On the software path the atrium's walls come out black with rings: the distance-field tracer's gather rays fail on them (0.77 without the radiance cache, so it isn't the cache). Find whether rays start inside the coarse clipmap levels' surface (normal offset against voxel size) or the cards under the hits are missing.
  - Photon's own tracing loses far bounce light: in 9.6c's dark hall the floor gathered 1.01 lux tracing every ray on, against a radiosity solution's 3.35 (the panel's direct light alone is 1.05); the cards' radiosity doesn't carry light that far. The radiance cache recovers it (3.57), but anything the cache doesn't cover still depends on it.
  - Not yet diagnosed: the atrium and dark room at 0.14–0.15 with hardware RT. Candidates: the cache's probe spacing and leaks near walls, the half-resolution gather, the screen probes 9.6b left out, and the dark room's contact shadows under its furniture.
- **Open-sky visibility with the radiance cache** (M9 9.8b2, #235; bar: `sky_visibility` ≥ 0.95 under an open sky, as with the cache off, 0.96–1; `open_sky_visibility_with_the_radiance_cache_is_a_known_gap` in `concordia-render`, its gap in `m9_sky_gaps.ron` as the shortfall 1 − visibility, margin 0.03): on the medium tier with the cache on (the default), a metal floor under the HDRI with nothing over it reads **0.80** (shortfall 0.20; the same floor reads at least 0.95 with the cache off, which the test also checks). Cause: the radiance cache's radiance for a missed ray falls short of the sky's, so the gathered irradiance under an open sky is below the gather's own open-sky SH irradiance that `sky_visibility` divides by. Found in 9.8b2's fix after merge (#235).
- **The `radiance_cache` view golden on Vulkan** (recorded 2026-11-30; bar: the `m9_views` suite's tolerance, mean FLIP ≤ 0.02, p99 ≤ 0.3; `view_modes_render_goldens` in `concordia-render`, its gap in `tests/golden/m4_reference/m9_views_gaps.ron` under the bar's `backends`, margin 0.001): on the RTX 3090 (Vulkan) `m9_views/radiance_cache` scores mean FLIP **0.0239** (0.023947, p99 0.1254), the same in three runs and on main before the gap was recorded. The suite's other five goldens pass on Vulkan (0.0001–0.0085), and every golden, this one included, keeps the strict check on Metal. Cause: M9 9.10c (#257) re-blessed the `m9_views` goldens on the M3 Pro, goldens are blessed on Metal only (D4), and Vulkan's radiance cache view differs from Metal's by more than the tolerance; first noted in #262. Fix: find whether Vulkan's radiance cache view differs for a real reason (the cache's probe update or blend order, half-precision storage, the view pass's sampling) and fix it so Vulkan meets the Metal golden; or, if the repo later allows per-backend goldens, bless a Vulkan one. Not re-blessed and no tolerance widened. The test fails with "known gap now passes: remove it" once Vulkan meets 0.02.
- **Card radiosity underestimates bounce light** (M9 9.7d, #230; bar: the `surface_cache` view against the path tracer): in the gallery, the floor in the red block's shadow reads 21 of 255 on the cards against the reference's 63. Cause: the surface cache's radiosity (M9 9.4) doesn't carry the bounce light that dominates there (as 9.6c's dark hall showed for far bounces). 9.7d works around it in hit lighting with the larger of the card's radiosity and the cache's irradiance where the cache covers a hit; hits it doesn't cover keep the short radiosity. No test of its own: it is covered indirectly by the mirror's reflection gaps above (the reflected south wall about 25% too dark).
- **Photon's full frame against the path tracer** (M9 9.10b1; bar: mean FLIP ≤ 0.10 on the atrium, dark room and gallery; `photon_full_frame_matches_path_traced`, bar `full`): with hardware RT atrium eye / iso 0.135 / 0.134, dark room 0.133 / 0.143 (the gallery meets, 0.064 / 0.066); masked atrium 0.534 / 0.446, dark room 0.136 / 0.153; the gallery now meets masked too (iso 0.0931 since M10 10.7, eye 0.081). Same causes as the indirect gaps.
- **Photon against the probes** (M9 9.10b1; bar: FLIP(Photon) ≤ 0.7 × FLIP(probes), judged as Photon's FLIP minus 0.7 × the probes' ≤ 0; `photon_beats_probes_by_thirty_percent`, bar `vs_probes`): the atrium eye / iso, Photon 0.135 / 0.134 against the probes' 0.143 / 0.187 with hardware RT (0.0347 / 0.0023 over), masked 0.534 / 0.446 against 0.146 / 0.188 (0.432 / 0.314 over). `iso_arena`, Photon 0.068 against the probes' 0.046 with hardware RT (0.0355 over), 0.107 against 0.042 masked (0.0776 over); `cornell_spell` masked, 0.234 against 0.137 (0.1380 over; it meets with hardware RT, 0.089 against 0.141). Photon loses to the probes on `iso_arena`'s isometric view, the reference port's camera.
- **M10's fog-filled glass hall against the path tracer** (from M10 10.0, 2026-12-01; bar: mean FLIP ≤ 0.1, `m10_quality`, its gap in `tests/golden/m4_reference/m10_quality_gaps.ron`): `m10_glass_hall_eye` **0.2787** on the RTX 3090 (Vulkan); every other M10 gate view meets (0.007–0.066). Cause: the froxel fog lifts the view's shaded half and thins the coloured shafts, and the windows show the clear colour where the tracer sees sunlit fog — the same fog differences as M9's fog hall.
- **Probe GI's regression goldens differ between Vulkan and Metal** (found in M10 10.4, 2026-12-01, when the M4 lighting gate first ran on Vulkan; bar: the goldens' tolerance, mean FLIP ≤ 0.005, p99 ≤ 0.1; `gi_regression_goldens` in `m4_lighting_quality`, its gaps per backend in `tests/golden/m4_reference/m4_gi_golden_gaps.ron`): the goldens were blessed on Metal; on the RTX 3090 (Vulkan) `cornell_spell` scores mean 0.0187 (p99 0.176) and `iso_arena` 0.0210 (p99 0.259), on main as well as with M10's changes (neither scene has a sized light). Either bless per backend, or find and close the backend difference in probe GI.
- **Sized-light penumbrae on M10's rubble close-up** (from M10 10.4, 2026-12-01; bar: FLIP with the 0.4 m lights over FLIP with them made points ≤ 0.8, `m10_rubble_sized_lights_soften_as_the_path_tracer`, bar `rubble_over_hard` in `tests/golden/m4_reference/m10_quality_gaps.ron`): with PCSS (radius fixed in 10.4) the close-up scores 0.0206 against hard 0.0234, ratio **0.880**; M4's rubble views meet the same bar (SMRT 0.775 / 0.757, PCSS 0.82). Re-measure with SMRT if Q2 makes it the default; candidates are SMRT's ray count on near contact and PCSS's blocker search radius at close range.
- **Fog no longer brings the fog hall's iso view nearer the path tracer** (from M10 10.9, 2026-12-02; bar: the fogged frame's FLIP over the clear frame's ≤ 1.0, `fog_hall_fog_renders_and_brings_the_frame_nearer_the_path_tracer`, bar `fog_over_clear` in `tests/golden/m4_reference/m9_fog_hall_gaps.ron`): `m9_fog_hall_iso` **1.0240** with hardware RT (fogged 0.2134, clear 0.2084); the eye view meets (0.9033). M10 10.7's far card shadows moved the clear frame from 0.2156 to 0.2084 while the fogged frame didn't gain (0.2134 before and after). Find why the fog's lighting doesn't share the surface cache's improvement (the froxels' indirect term, or the fog hiding the floor where the gain is).
- **The GI tiers' cost and budgets** (M9 9.10b1, `m9_perf`, the atrium at 1280 × 720, indicative: debug test build, shared RTX 3090): Photon's passes at the high tier about 1,929 ms against the plan's 4.0 ms target (`gi.gather` 745, `gi.reflect` 598, `gi.reflect_haze` 262, `gi.reflect_second` 259, `gi.cache0.trace` 41); medium about 871 ms (`gi.gather` 781); low (probes) about 13–23 ms. The gather costs as much on the distance field as with hardware ray queries, so the tracer isn't its cost (suspect: hit lighting's card lookup looping over every instance's bounds, 9.4b). Budget files written from the RTX 3090 (2026-11-30, the work item below): re-derive them on the M3 Pro. In a release build the high tier is 14.6 ms of GI and medium 10.1 ms (the work item's As built).
- **Fix Photon's per-frame cost (work item, the author asked 2026-11-30; do this first in 7.0d):** M9 9.10b1 measured the high tier at about 1,929 ms and medium at about 871 ms of GI a frame, against the 4.0 ms target (about 480× over). Steps:
  1. Measure in a release build on an otherwise idle GPU (the 9.10b1 numbers are a debug test build on a shared RTX 3090), with GPU timestamps around each sub-pass of `gi.gather` and `gi.reflect*`, and a GPU profiler capture (Nsight Graphics on Vulkan, Xcode's GPU capture on Metal).
  2. Confirm or rule out the suspect: hit lighting's card lookup (M9 9.4b) loops over every instance's bounds for each hit. The gather costs the same on the distance field as with hardware ray queries, so tracing isn't the cost. If confirmed, find a hit's cards in constant or logarithmic time instead: the instance index from the hit itself (the ray query's instance ID; the global SDF's per-brick instance index on the software path), or a spatial grid or BVH over card bounds.
  3. Apply the same check to `gi.reflect`, `gi.reflect_haze` and `gi.reflect_second`, and skip a lobe's gather when nothing in view needs it (the item below).
  4. Measure every tier again with 7.0b's harness and write `tests/perf/budgets/m9-atrium-{low,medium,high,epic}.budget.ron`.
  - **Tests first:** a GI cost test where the gather's time doesn't grow with instance count: the same view with 10 and with 1,000 off-screen instances stays within the noise margin. The high tier then meets its budget in `m9_perf`.
  - **As built (step 1 of the work item, `m7/7.0d-photon-cost`, 2026-11-30): the measurement, the card lookup, the gathers' memory and lobe skipping; the 4.0 ms target is not met yet.**
    - **Measured** with `concordia perf run` (7.0b's harness: `tests/perf/scenes/m9-atrium-<tier>.perf.ron`, 64 warm-up and 120 measured frames, the atrium's iso view at 1280 × 720, VSM), release build, RTX 3090 on Vulkan with hardware RT. The GPU also drove the desktop (GNOME, a browser, remote desktop): `nvidia-smi` read 20–50% utilization and 1.2 GB used before each run, at P2 and 1.8–1.9 GHz. No Nsight capture: each gather's four dispatches (`gather_rays`, the world tracer with hit lighting, `gather_resolve`, `gather_filter`) were timed as passes of their own by a local, uncommitted split of the gather's pass at its barriers.
    - **The debug build was most of 9.10b1's number.** In a release build the high tier's GI was 42.9 ms (median sum of `gi.*`; frame 44.5 ms), not 1,929 ms; medium 10.1 ms (frame 11.6), not 871; low 1.25 ms. 9.10b1's figures came from a debug test build with the GPU shared by the gate's other tests.
    - **The suspect, ruled out at the atrium's scale, fixed anyway.** With hit lighting's card lookup disabled `gi.gather`'s trace dispatch stayed at 0.18 ms; `card_find`'s loop over the atrium's 15 instances cost about 0.15 ms of `gi.reflect`'s 2.97 ms trace (the rest is the 5 × 5 texel average and the radiance cache at each hit, 9.7d). It does grow with the instance count: with 1,004 instances, 617 of them in the card table, out of view, the gathers cost 33% more (4.1 → 5.5 ms). `card_find` now walks a hierarchy over the instances' bounds (`concordia_bvh::Tree`, packed with the new `GpuBvh::tree_rows` after the instance rows; `bvh.slang`'s new `bvh_point_walk`): at most 5 nodes visited for 617 instances (3 for 10), and the gathers within 5% (4.1 → 4.3 ms). The instance index from the hit (ray query or SDF brick) was not used: the hierarchy serves every tracer and the radiosity and view passes alike.
    - **The cost on the RTX 3090 was memory:** each gather's rays and hits (88 MB for the diffuse gather, 44 MB for each reflections lobe at 1280 × 720) were CPU-visible `Slot`s. The four gathers outgrew the device-local CPU-visible window and the last, `gi.reflect_haze`, spilled to system memory: 28.2 ms (its ray generation alone 12.4 ms) for a lobe no pixel in the atrium has. They are GPU memory now (`Slot::gpu`).
    - **Lobe skipping:** a reflections lobe's gather runs only while a drawn material has the lobe (`technique::LobeUse`, from each material's program: two slabs or more give the second lobe and haze, as the closure budget may merge a coat into haze; a slab's haze gives haze; an unknown material gives both). A skipped lobe reads the first lobe's reflection in the forward pass, as an untraced lobe did, and its gather restarts its blend when the lobe returns. This is per drawn material, not per pixel in view: the prepass's lobes target is on the GPU, and skipping from it would need a readback a frame late or indirect dispatches.
    - **Before → after, median ms, release, high tier** (sums of each pass's dispatches): `gi.gather` 3.90 → 3.91 (trace 0.18, resolve 3.52, filter 0.07); `gi.reflect` 3.15 → 3.14 (trace 2.97); `gi.reflect_haze` 28.2 → not run; `gi.reflect_second` 0.09 → not run; `gi.cache0.trace` 3.65 → 3.63; `gi.cache0.blend` 0.82; `gi.cache1.blend` 0.74; `gi.cache1.trace` 0.40; `gi.card_radiosity` 1.74 → 1.69; GI **42.9 → 14.6**, frame 44.5 → 15.9. Epic the same (48.9 → 14.6). Medium 10.1 → 10.1 (`gi.gather` 2.49 → 2.46, of which the resolve 2.0; `gi.cache0.trace` 3.6, `gi.card_radiosity` 1.8). Low 1.25 → 1.22.
    - **Budgets:** `tests/perf/budgets/m9-atrium-{low,medium,high,epic}.budget.ron`, every pass and the frame by 7.0b's rule (the worst of three runs × 1.25, rounded up to 0.05 ms) from three runs of the fixed build. **They are the RTX 3090's numbers, not the reference machine's**: re-derive them on the M3 Pro (pre-release testing list) before the gate judges them there. Worst medians over the three runs: frame low 3.04, medium 11.57, high 16.05, epic 16.08 ms; GI 1.24, 10.13, 14.70, 14.68 ms.
    - **Tests:** `card_lookup_visits_grow_logarithmically_with_instances` (the lookup's nodes visited, from `card_find_counted` through the `card_check.slang` kernel: failed at 617 visits for 617 instances before, 5 after), `perf_smoke_photon_gather_is_flat_in_off_screen_instances` (`concordia-render` `tests/perf.rs`, release only, `just perf-smoke`: the gathers with 1,004 instances within 25% and 0.1 ms of the same view with 10 measured before and after; failed at +33%, passes at +5%), `gather_rays_and_hits_live_in_gpu_memory`, `lobe_gathers_run_only_when_a_drawn_material_has_the_lobe` (no second or haze gather with one closure per surface; both once a clear-coated block is drawn), `tree_rows_pack_each_node_as_two_rows`.
    - **Correctness:** `concordia-tests`' `m9_quality::` and `volume_light` pass on both tracing paths (17 of 17 each), every known gap within 0.0002 of its recorded value (mirror eye / iso 0.2253 / 0.1168 with hardware RT, 0.2776 / 0.3091 masked); `concordia-render`'s GI tests, fog hall, open-sky, furnace and leak tests pass, except `view_modes_render_goldens`, whose `m9_views/radiance_cache` golden fails on Vulkan at FLIP mean 0.0239 (tolerance 0.02) with each of this step's changes reverted too: M9 9.10c (#257) re-blessed the `m9_views` goldens on the M3 Pro. Not re-blessed here. Two tests changed with the behaviour: `one_slab_material_reads_only_its_first_lobe` now checks that the second and haze gathers don't run (they traced zeros before), and `photon_passes_are_each_reported_and_timed` draws a clear-coated block so every lobe's pass is still reported and timed.
    - **The 4.0 ms target is met (2027-01-02, `m7-photon-budget`, RTX 3090): the high tier is 3.96 ms**, from 5.12 after #735 and #745; no setting lowered. What did it: the probes' trace groups rays by bricks of probes (fine cascade 1.16 → 0.77); the distance blend's list of near rays is laid out by texel, and the irradiance blend holds less group memory and doesn't branch (both cascades 1.13 → 0.65); the blends write the tile textures themselves (`finish` 0.29 → 0.01); a probe lookup divides once, not for each of its eight probes, and doesn't fetch the light of probes that can't see the point. Low 0.66, medium 5.83, epic as high. Tried without gain: reading rays and directions straight from their buffers, skipping idle probes' borders, unrolling the lookup.
    - **For the author: the medium tier costs more than the high one (5.83 against 3.96 ms)**, as it traces the cards' bounce light through the distance field (2.9 ms) even where the GPU traces rays. With ray queries there, and still without traced reflections, medium takes **3.10 ms**. Not done: it changes what the tier is and its pictures.
    - **Found and fixed (2027-01-02, `m7-vsm-bin`):** `vsm.bin` took 0.69 ms in the atrium against 0.35 in November, and 2.2 ms in the strollers: casters that don't move walked every page under them each frame, due or not. The draw list now bounds each view's pages to redraw (`PageWork::due`) and binning walks only those: **0.04 and 0.10 ms**, the same pairs.
    - **What was left for the 4.0 ms target then (high tier, 14.6 ms on the RTX 3090):** the diffuse gather's resolve (3.5 ms: a radiance-cache lookup, eight probes with visibility, for each of 8 rays a pixel that ends in the cache; resolve once per pixel and direction bin, or fewer rays where history is stable); the reflections' hit lighting (3.0 ms: the 5 × 5 card-texel average and a cache lookup per hit; average once in a prefiltered card mip instead); the radiance cache's fine cascade trace (3.6 ms, 128 rays a probe over 16k probes) and both cascades' blends (1.6 ms); card radiosity (1.7 ms). Then the Mac: its GI was 231 ms in 9.10b1's debug run, with unified memory, so the spill above wasn't its cost; measure it in a release build.
- **The fog hall against the path tracer** (M9 9.10a2; bar: Photon's full-frame mean FLIP ≤ the scene's tolerance 0.125; `fog_hall_matches_path_traced_on_both_tracing_paths`, its gaps in `m9_fog_hall_gaps.ron`, margin 0.01): eye / iso **0.185 / 0.213 with hardware RT, 0.248 / 0.249 masked**. Known causes: through the two high windows the path tracer sees the sunlit fog outside the hall (white), while the renderer shows the clear colour unfogged (black; the fogged clear colour was left out in M9 9.8a2), the largest error by far (FLIP near 1 over the windows); the froxel volume's sun shafts are blotchier and fainter than the traced ones (no jitter or history, 9.8a2). Fix the background first (fog the clear colour and sky up to `max_distance`), then measure the shafts. **The background is fogged (2027-01-02):** the eye goes from 0.1965 to 0.1828 with hardware RT and to 0.2081 masked, iso masked to 0.2351, and the glass hall's eye to 0.2587. Left: the shafts, and the iso view.
- **The lighting volume on the software path** (M9 9.10a1, first measured there; `volume_light`, gaps in `m9_volume_gaps.ron`, margin 0.03; bar: within 15% of the path tracer's indirect light, 25% for the worst 8 × 8 block): with ray tracing masked Photon's translucent panel reads **0.341** against the tracer's 0.271 (`translucent_gi` 0.204; 0.097 with hardware RT); probe GI misses `fog_bounce` (0.192), `fog_bounce_blocks` (0.259) and `translucent_gi` (0.310), as it does with hardware RT. Photon's fog meets both fog bars there (0.131, 0.145).
- **Lit particles' bounce light** (M11 11.8.2; `volume_light::lit_sprite_receives_bounce_light_from_the_volume`, bar `lit_sprite_gi` in `m9_volume_gaps.ron`, within 15%): a lit sprite where 9.8b1's panel stands reads over the path tracer's panel on both GI paths: Photon **0.1751** (0.329 against 0.271) with hardware RT and 0.1863 with it masked, probes 0.2084 and 0.2931. The reference is the traced *panel*, which shades the room it stands in, while a sprite casts nothing (V8), so part of the gap is the reference, not the volume: a fairer reference (the traced room's irradiance at the sprite's place, with no surface there) would show how much is the volume's.
- **The high GI tier's cost:** about 175.6 ms at 1280 × 720 on the RTX 3090 (M9 9.9b): `gi.reflect` 98.1 ms, `gi.reflect_second` 35.5 ms, `gi.reflect_haze` 37.4 ms, because 9.7c's per-layer reflection gathers run even when nothing in view has that layer. Skip a lobe's gather when no pixel in view needs it (the prepass's lobes target already says which), then measure the tier against its budget. **Lobe skipping done** (2026-11-30, the work item below: per drawn material, not per pixel); the tier is 14.6 ms of GI in a release build, against 4.0.

- **Moved pieces of a fractured body are missing from GI** (found by the M8 quarry's dark pop, 2026-12-01, `m9/fracture-lighting-pop`; bar: gathered irradiance within 0.02 of the same bricks as plain meshes; `concordia-render`'s `gi::photon::fracture_tests::moved_pieces_are_missing_from_gi_a_known_gap`, its gap `moved_pieces` / `wall_half_fallen` in `tests/golden/m4_reference/fracture_gi_gaps.ron`, margin 0.01): **0.1715 with hardware RT, 0.1104 masked** (in place: 0.0004 / 0.0005). Cause: GI places a `PieceRenderer` group's whole mesh at its anchor part. **The fix is its own step, 7.0f.**

**Tests first:**
- each gap fixed is removed from `m9_quality_gaps.ron` (the gate fails with "known gap now passes: remove it" until it is);
- a GI cost test at the high tier on a scene with one closure per surface: no `gi.reflect_second` or `gi.reflect_haze` work, and the tier within its 7.0b budget.

**Done when:** `m9_quality_gaps.ron` has no gaps left on either tracing path, or the author accepts what remains with its measured values; and the high tier meets its budget at 1280 × 720 on the RTX 3090 (Q1, 2026-12-31).

### Phase 7.0e: Engine shader hot reload through one pipeline registry (M1 1.3's promise; ADR-0162)
- **Status:** planned (2026-12-01). It starts after M11's close-out merges, including the `m11/reload-fixes` PR that adds `Device::destroy_pipeline`.
- **Why here:** M1 promised the feature (1.3: "`*.slang` change → recompile → the render thread recreates dependent pipelines between frames", `plans/M1-see-it.md:804`), but M1's gate has passed and M1 is closed. M7 is the performance-and-quality milestone, already holding the renderer work moved from M8 (7.0c) and M9 (7.0d). Doing this before M10 also means M10's new shadow passes register their pipelines from the start, so 7.0e(c) doesn't have to migrate them later.
- **Objective:** saving an engine `.slang` file in a development build rebuilds every pipeline that depends on it, between frames. A broken edit keeps the last good pipeline and reports its file and line. Sparx's kernel swap runs on the same path. A guard stops new code from creating pipelines outside the registry.
- **The problem, measured on `main` at 3098fb21** (ADR-0162's context has every reference):
  - `ShaderLibrary::on_files_changed` (`crates/concordia-shaders/src/library.rs:71`) has no caller.
  - The renderer compiles through free helpers (`crates/concordia-render/src/pipelines.rs:59-118`). It has **39 pipeline-creation call sites in 15 files** and **110 `Pipeline`-typed fields in 27 files**: 116 grep lines, minus 4 parameters and 3 test literals, plus 1 inline variant field. The backlog's earlier count was 113. No map says which pipelines a source file feeds.
  - Engine shaders are outside the project watcher (`crates/concordia-app/src/project.rs:54-66`).
  - Sparx swaps kernels on its own path (`crates/concordia-render/src/sparx/effects.rs:750-818`).
- **Deliverables**
  - `concordia-shaders`: `ShaderLibrary` keyed by `CompileRequest`, with per-module dependencies, a reverse index from file to modules, and per-module outcomes (`Reloaded`, `Unchanged`, `Failed` with `Diagnostic`s).
  - `concordia-render`: `PipelineRegistry` (`registry.rs`), `PipelineDesc`, `ShaderKey`, `PipelineId`, `PassContext::pipeline`, injectable `ShaderRoots`, `Job::ShadersChanged`, `RenderModule::with_shader_watch`, and the `render.stats` `shaders` record. Every pipeline in the crate is created through the registry.
  - `concordia-app`: the engine-shader watcher, behind the `engine-shader-watch` feature (on by default). It runs one `FileWatcher` per shader root, only when the project watches files.
  - `concordia-tests`: the hygiene guard `pipelines_are_created_only_by_the_registry`.
  - Docs: ADR-0162 accepted at the end, `concordia-shaders` and `concordia-render` `AGENTS.md` and AID files, and an *As built* entry here for each step.
- **Implementation notes:** ADR-0162's decision items 1–7. Hot paths keep their small typed keys mapping to `PipelineId`s, so a full description is compared only at registration. Ids are resolved each frame and never stored. Reloads run only between frames. A reload whose reflection changes (thread-group size, push layout, bindings) is refused and reported. Replaced pipelines go to `Renderer.retired` and are destroyed through `Device::destroy_pipeline` when that frame retires. Out of scope: `concordia-pathtrace` (ADR-0101) and `concordia-cloth`'s solver (`crates/concordia-cloth/src/gpu.rs:166`). Each keeps its own device and pipelines, and the guard names them.

Five PRs, each with its tests written first and seen failing. Each runs the touched crates' suites and clippy (tier 2). Branches are `m7/7.0e-<step>-…`, from `main`, never stacked.

#### 7.0e(a): dependency tracking and the engine-shader watcher
- **Work:** re-key `ShaderLibrary` by `CompileRequest` (it has no callers yet, so nothing else changes). Keep the dependency list per module plus the reverse index. Report `Unchanged` when a recompile equals the live module (`ShaderModule: PartialEq`). Make the renderer's shader roots injectable (`ShaderRoots` replaces the `CARGO_MANIFEST_DIR` constants at `pipelines.rs:33-45`; the defaults stay the same). Add the watcher in `concordia-app` (reusing `concordia_assets::{WatchFactory, FileChanges}`), `RenderModule::with_shader_watch`, and its `poll` that forwards paths. Until 7.0e(b), the render thread only logs the paths it gets.
- **Tests first:**
  - `concordia-shaders` `tests/library.rs`:
    - `editing_a_shared_include_reloads_every_dependent`: two roots import `common.slang` and a third doesn't. Editing `common.slang` reloads exactly the two.
    - `recompiling_unchanged_sources_reports_unchanged`
    - `failed_reload_names_the_included_file_and_line`: a syntax error inside the include gives a `Diagnostic` with that file and line, and the module stays the last good one.
    - `dependencies_cover_slangs_depfile`: for every fixture entry, the scanner's list contains `slangc -depfile`'s.
  - `concordia-app`:
    - `engine_shader_watch_reports_saved_slang_files`: over temporary roots, a saved `.slang` file arrives once, debounced, and a `.txt` file never does.
    - `shader_watch_is_off_without_file_watching`: a `Project` without `with_file_watching(true)` opens no watcher.
    - `without_the_feature_nothing_watches_engine_shaders` (`cfg(not(feature = "engine-shader-watch"))`, run with `--no-default-features`).
  - `concordia-render`: `renderer_compiles_from_injected_shader_roots`.
- **Done when:** the tests pass, and a served engine logs the engine `.slang` files saved under it.

#### 7.0e(b): the registry and handles, with Sparx migrated first
- **Work:** add `PipelineRegistry` (register, get, release, `on_files_changed`, rebuild, retire), `PassContext::pipeline`, `Job::ShadersChanged` handled between frames, the `render.stats` `shaders` record (shaped like `vfx.stats`' `ReloadReport`) and the `concordia::shaders` warning. Migrate Sparx and the shared scan: `sparx/sim.rs` (the kernels and `SparxPasses`), `sparx/sort.rs`, `sparx/ribbon.rs`, `sparx/draw.rs`, `sparx/effects.rs` and `scan.rs` (18 fields, 7 creation sites). Kernel ids are released when a definition is replaced, which replaces `SparxSim::release_kernels`. The old helpers stay for the files not yet migrated.
- **Tests first:**
  - `concordia-render` `tests/pipeline_registry.rs`, over `RecordingDevice`:
    - `equal_descriptions_share_one_pipeline`: the scan pipelines are created once for the renderer and Sparx together.
    - `registered_pipeline_rebuilds_when_its_source_changes`
    - `broken_edit_keeps_the_last_good_pipeline_and_reports_file_and_line`: the same handle is resolved, the `render.stats` `shaders.last` outcome is `failed` with the file and line, and the warning is logged.
    - `reload_that_changes_reflection_is_refused`
    - `replaced_pipelines_are_destroyed_once_their_frame_retires`: `live_pipelines` drops back after the frames in flight.
    - `stale_pipeline_id_is_an_error`
  - Sparx:
    - `editing_an_imported_engine_shader_rebuilds_sparx_kernels_in_place`: a temporary copy's `sparx_sim.slang` or `clipmap.slang` is edited. The kernels are rebuilt, the alive count is unchanged, and the pool is kept.
    - 11.11b's `sparx_reload` tests and `reloading_an_effect_destroys_the_replaced_pipelines` (from `m11/reload-fixes`) pass unchanged.
  - The bench `pipeline_resolve` (criterion, `crates/concordia-render/benches/`), with its result in `BASELINE.md`. ADR-0162 bounds it at about 1.3 ns per resolve.
- **Done when:** the tests pass, the Sparx GPU suites and M11's gate tests pass unchanged on Vulkan, and the Metal runs are added to the pre-release list.

#### 7.0e(c): migrate the renderer's other files (two agents, split by file ownership)
- **c0 (one small PR, merged before the split):** move `vsm_set`, `VsmSet` and `VsmCasters` out of `pipelines.rs` (`:141-211`) into a new `vsm/pipelines.rs`, with no behaviour change, so the two batches share no file except the call lines named below.
- **c1, raster core (agent 1):** `pipelines.rs`, `forward_pass.rs`, `renderer.rs`, `meshlet_pass.rs`, `shadow_pass.rs`, `hzb.rs`, `cull_stats.rs`, `cluster.rs` and `temporal/own.rs`. That is 9 files, 39 fields, and 16 creation sites (`pipelines.rs` 15, `cluster.rs` 1). The lazy variant maps (`pipelines.rs:247-286`) become maps to `PipelineId`.
- **c2, shadows, GI, fog and cloth (agent 2):** `vsm/pipelines.rs` (new), `vsm/gpu.rs`, `vsm/bin.rs`, `vsm/job.rs`, `gi/gpu.rs`, `gi/photon/{tracer,gather,capture,card_light,view,clipmap_gpu}.rs`, `fog/volume.rs`, `cloth.rs` and the test helper `test_gpu.rs`. That is 14 files, 53 fields, and 16 creation sites.
- **The seam:** `renderer.rs` belongs to c1. c2 may change only the lines in `renderer.rs` that construct its own subsystems (their constructors take `&mut PipelineRegistry` instead of `(device, compiler)`). Record functions don't change signature, because they resolve through `PassContext`. Whichever batch merges second rebases.
- **Tests first** (per batch):
  - c1: `forward_variants_reload_with_forward_slang`: on a temporary copy, an edit to `fs`'s output changes the next capture, and the lazily made variants that exist are rebuilt.
  - c2: `vsm_gi_and_fog_pipelines_reload_with_their_sources`: one edit each to `vsm_page.slang`, `gather.slang` and `fog.slang`, each rebuilding exactly that file's entries.
  - Both: the touched modules' existing suites and goldens pass unchanged (no re-bless).
- **Done when:** no `Pipeline` field is left in `concordia-render/src` outside the registry (ids only), and the old helpers have no callers.

#### 7.0e(d): the guard and the walk over every pipeline
- **Work:** delete `pipelines::compute_pipeline(_with)?`, add the hygiene guard, and add the engine-level tests that walk the registry. Accept ADR-0162.
- **Tests first:**
  - `concordia-tests` `repo_hygiene::pipelines_are_created_only_by_the_registry`: fails on any `create_{compute,graphics,mesh}_pipeline(` in `crates/concordia-render/src` outside `registry.rs`. Other crates are named with their reasons. Seen failing by adding a direct call.
  - `concordia-render` `tests/shader_reload.rs`, over a temporary copy of the shader roots, after one frame of a scene that uses every feature (meshlets, VSM, GI high, fog, particles and ribbons, UI, overlays, temporal):
    - `every_registered_pipeline_rebuilds_when_its_source_changes`: walks every registry entry, reloads its root file with a forced rebuild, and checks that it gets a new handle and that the old one is retired.
    - `every_registered_entry_covers_slangs_depfile`
    - `a_shared_include_reloads_all_its_dependents`: an edit to `wrap.slang` recompiles every entry whose dependencies hold it and rebuilds only those whose code changed. Nothing outside its dependents is touched.
    - `broken_engine_shader_edit_keeps_rendering_and_reports`: the capture after the edit equals the capture before it, the record shows `failed` with `forward.slang` and the line, and `log.tail` shows the warning.
    - `reloading_unchanged_sources_is_pixel_identical`: byte-identical captures.
    - `pipeline_count_stays_flat_over_100_reloads`: `RecordingDevice::live_pipelines` after 100 forced reloads with frames between equals the count before.
  - Existing goldens don't move.
- **Done when:** the tests pass on Vulkan (the Metal runs are added to the pre-release list), the guard is green, and ADR-0162 is Accepted.

- **Effort:** about 3 weeks (range 2.5–4), author plus agents. (a) 3–4 days. (b) 4–6 days. (c) 0.5 day for c0, then c1 and c2 in parallel at 3–5 days each. (d) 1–2 days. The range is mostly (c): the forward variants and VSM are the densest files, and any reflection-change refusals found while migrating have to be fixed.
- **Risks:**
  - The registry makes recording slower. Measured at about 1.3 ns per resolve, and description lookups stay off hot paths. The bench guards it.
  - Migration churn conflicts with other renderer work. Keep (c) short, merge c0 first, split by file, and start after M11's close-out.
  - A shader edit changes a layout that Rust mirrors. Such reloads are refused and reported (ADR-0162 item 5).

### Phase 7.0f: Per-piece GI for fractured bodies (approved by the author 2026-12-01, scheduled with 7.0e)
- **Why:** Photon's GI inputs never read a skinned draw's palette. A breakable (`PieceRenderer`, M8 8.5b–c) is one draw per mesh holding every piece, so the distance-field clipmap (`PhotonScene`), the ray-tracing proxies (`HardwareScene`, through `GiScene`), the radiance cache's proxies (its own `GiScene`) and the surface cache's cards (`SurfaceCache`, placed per mesh) all see the whole intact mesh at the draw's world. Until 2026-12-01 that world was the group's lowest-id part, which in the M8 quarry is a flying brick, so GI's copy of the whole wall rode on it and the wall's back face went black for about a second (`m9/fracture-lighting-pop`, recorded in M8's As built notes). The interim fix places the group at the part showing the most pieces, which stops the pop, but the pieces that move away still light and shadow from their sockets in GI and have no GI where they are drawn: the hole stays filled for GI, and debris neither bounces nor occludes.
- **The known gap it closes:** `moved_pieces` / `wall_half_fallen` in `tests/golden/m4_reference/fracture_gi_gaps.ron` (`concordia-render`'s `gi::photon::fracture_tests::moved_pieces_are_missing_from_gi_a_known_gap`): a 6 × 4-brick wall whose two left columns fall flat behind it gathers irradiance 0.1715 (hardware RT) / 0.1104 (masked) away from the same bricks drawn as plain meshes (mean absolute difference over the mean; limit 0.02). The same split with every part left in place scores 0.0004 / 0.0005 (`a_split_group_in_place_gathers_as_plain_meshes_do`), so the whole gap is the moved pieces. Listed in 7.0d's known gaps.
- **Design:**
  - **Per-piece geometry for GI:** when a piece mesh arrives (`Technique::add_mesh`, joints and weights present with one joint per vertex at weight 1), split it by joint into one sub-mesh per piece, keyed by (mesh, piece). Each piece gets its own distance field (`MeshSdf`; identical shapes share one by a hash of their triangles, so the quarry's 2,025 bricks need two or three fields), its own proxy BLAS on ray-query devices, and its own cards (`place_cards` on the piece's triangles). Unskinned meshes are unchanged.
  - **Placement from the palette:** `RenderWorld` already holds each group's `SkinView` (palette in the draw's space). For a piece-mesh draw, GI's instance list expands to one instance per shown piece at `draw.world × palette[piece]`; zero matrices (pieces no part shows) are skipped. `PhotonScene::prepare` (clipmap bricks marked per moved piece, as for any instance), `HardwareScene` and the radiance cache's `GiScene` (TLAS instances per piece) and `SurfaceCache::track`/`plan` (entries keyed by (entity, piece, card)) all take the expanded list, so no "group space" choice matters any more.
  - **Moving pieces:** a piece whose matrix changed is recaptured and its cards' lighting restarts, as an instance that moves does today (9.4c); pieces that don't move keep their cards. A split therefore changes nothing for the pieces that stay, and the moving ones start from their parent's captured cards (same surface at the moment of the split, so seed their atlas squares by copy rather than waiting a capture).
  - **Change marking:** today any moved instance marks every card dirty and restarts the gathers (`mark_dirty_all`, `Gather::reset`); with hundreds of debris pieces moving every frame that would reset GI every frame (grain). Mark only the cards whose bounds the moved pieces' old and new bounds touch, and restart the gather only where they're on screen, or cap the reset rate (9.6b's noted follow-up: localized marking).
  - **Budgets:** card capture and lighting are already budgeted per frame; per-piece cards raise the card count (the quarry: about 12,000 small cards against 86 today), so the card table, `card_find`'s hierarchy (7.0d) and the atlas (1024², 32 texels/m: a brick face is about 6 × 3 texels) need checking at that count.
- **Tests first:**
  - `moved_pieces_are_missing_from_gi_a_known_gap` then fails with "known gap now passes: remove it"; remove the gap (and the file if it is the last).
  - `a_split_wall_keeps_its_gathered_light` and `a_split_group_in_place_gathers_as_plain_meshes_do` stay green (the split's band 90–110%, today 99.8–100.9%).
  - `a_piece_mesh_gives_gi_one_instance_per_shown_piece`: a group of 8 pieces in 3 parts gives `PhotonScene`, the proxies and the surface cache 7 instances at `world × palette[p]`, none for the unheld piece.
  - `identical_pieces_share_one_distance_field`.
  - `a_moving_piece_recaptures_only_its_own_cards`: one brick of a 24-brick group moves; its cards recapture, the other 23 bricks' cards keep their capture and lighting.
  - `debris_moving_every_frame_does_not_restart_the_gather_off_screen`: 32 pieces falling out of view leave the in-view gather's history (frames since reset) growing.
  - The M8 gate and the quarry's GI cost: `m8_destruction` unchanged; GI per frame on the quarry within 7.0d's high-tier budget plus the measured per-piece cost (recorded, then budgeted by 7.0b's rule).
- **Effort:** 3–5 days, author plus agents: the piece split and shared fields (1), placement through the three scenes and the cache (1–2), recapture seeding and local change marking (1), tests and the quarry's measurements (1).
- **Done when:** the known gap is removed on both tracing paths, the M8 gate passes, and the quarry's back face shows light through the hole and under the fallen bricks in the `surface_cache` view.

### Phase 7.0g: TAA reconvergence where a moving object stops (from M10 10.5, 2026-12-01)
- **Why:** M10 10.5 fixed the trail a moving shadow left under the own TAA (still rejection in `temporal.slang`), but S7's bound on the whole swept path is a known gap: `moving_shadow_does_not_ghost_under_taa` (`concordia-render`, `tests/vsm.rs`; bar `swept_path` in `tests/golden/m4_reference/m10_taa_trail_gaps.ron`, value error − 3 × control ≤ 0, margin 0.25). On the RTX 3090 (Vulkan) the path's error 4 frames after the box stops is CSM 4.64 against a control's 0.60 and VSM 4.27 against 0.40 (recorded 2.8414 and 3.0576). The trail itself meets its bar (0.39 / 0.35 against 0). What is left is where the box stopped: its own edges and the floor it uncovered on its last step restart their history and hold 4 frames of samples against a control converged over 8.
- **Re-recorded (the lead, 2026-12-02, M10 10.5 follow-up #304):** still rejection now runs only while something that changes lighting changed in the last `phases` frames, so a still scene converges as without it (M1's physics-stack golden had drifted to FLIP 0.0161; back to 0.00015). The gate's glass-hall crate records (bar `gate_scenes`) moved from 3.0000 → **4.0467** (CSM) and 2.4694 → **3.5578** (VSM), margin unchanged: the frames 4 after the stop are bitwise identical to before (hashed on both builds); only the converged reference and the control moved, being true still convergences now instead of still rejection's clipped steady state. The yard's `swept_path` values (CSM 2.1172, VSM 2.4748) stay within their records.
- **Candidates:** keep a moving object's history sharp enough to keep at the stop instead of restarting it (less resampling blur: a count cap with motion improved panning, 0.0486 → 0.0442, but alone didn't help the stop); a better first frame for a restarted pixel than its nearest sample (a 3 × 3 Gaussian restart measured worse, 7.2); restarting only the pixels whose history disagrees with this frame.
- **Tests first:** the gap then fails with "known gap now passes: remove it"; remove it (and the file). `still_scenes_keep_their_taa_convergence`, `taa_panning_camera_converges` and the `m4_temporal` goldens stay green. Measure the gap on the M3 Pro (Metal) before then, and record it there if it differs.
- **Done when:** the swept path meets S7's bound on CSM and VSM on both reference machines.

### Phase 7.0h: The trail behind local-light shadows under TAA (from M10 10.0, 2026-12-01)
- **Why:** M10 10.5's still rejection cut the trail a moving *sun* shadow leaves under the own TAA (the glass hall's crate, 4 frames after it stops: 29.9 → 4.9 on VSM, 32.8 → 5.4 on CSM), but barely touched the trail behind shadows cast by *local* lights: on the M10 gate scenes (`m10_temporal`, 320 × 180, RTX 3090, Vulkan) the lantern hall's walker under its lanterns 15.21 → 15.09 against a control's 0.64, and the spell arena's character under its spot and point lights 14.31 → 10.74 against 1.06. Recorded as known gaps under the bar `gate_scenes` in `tests/golden/m4_reference/m10_taa_trail_gaps.ron` (value error − 3 × control; `lantern_hall_walker_1_vsm` 13.17, `spell_arena_character_0_vsm` 7.55).
- **Candidates (to measure):** why still rejection's depth-continuity gate keeps stale history under a local light's moving shadow (local VSM's coarser pages and their filtering giving a wider, softer moving edge; the receivers' own lighting falloff hiding the change from the neighbourhood clip); a shadow-change term from the local VSM pass; whether 7.0g's fix (the mover's stop) covers part of it.
- **Tests first:** the two gaps then fail with "known gap now passes: remove it"; `moving_shadow_does_not_ghost_under_taa`, `still_scenes_keep_their_taa_convergence` and the `m4_temporal` goldens stay green. Measure on the M3 Pro (Metal) too.
- **Done when:** the gate scenes' local-light trails meet S7's bound (3 × the control) on both reference machines.

### Phase 7.0i: Rig evaluation budgets (from M12, 2026-12-02)
- **Moved to the backlog (author, 2026-12-31):** after M7.
- **Why:** M12's gate item 8 (R9) sets provisional CPU bars for rig evaluation: the mannequin rig at ≥ 2,000 instances per ms on all cores and ≥ 300 on one thread, a 12-joint FABRIK solve at 10 iterations in ≤ 2 µs, and the crowd's rig work at ≤ 1.0 ms CPU per tick. Step 12.0b measures them on the RTX 3090 Linux machine in release; any bar missed there is a known gap in `m12_rig_perf.rs` (`known_gap::judge`), and its fix lands here.
- **Gaps (M12 12.0b, 2026-12-03, release, RTX 3090 Linux box, i7-13700KF, 24 threads; `tests/perf/m12_rig_gaps.ron`):**
  - mannequin rig on all cores: 0.736–0.812 µs per instance (1,232–1,359 per ms) against 0.5 µs (≥ 2,000 per ms);
  - mannequin rig on one thread: 3.272–3.357 µs against 3.33 µs (on the bar; it flips between runs);
  - a 12-joint FABRIK solve at 10 iterations: 2.710–2.747 µs against 2.0 µs;
  - the crowd's rig work per tick: 0.76–0.81 ms, **met** (≤ 1.0 ms).
- **Candidates (measured by 12.0b's spike 2):** a slot column for controls built at play start plus a reused `RigFrame` (setting 14 controls by name costs 443 ns per instance against 185 ns by slot, and a fresh frame 231 ns; together −18% on a whole solve, enough to close the one-thread bar alone); all-core scaling is only about 4.3× on 24 threads (find the serial part: chunk size, the shared library lookup, or the pose write-back); FABRIK's inner loop (2.7 µs for 12 joints × 10 iterations).
- **Also:** measure on the M3 Pro (the reference) and decide whether CPU budgets get a budget-file format (`BudgetFile` is GPU-only today).
- **Done when:** every M12 rig bar is met on both machines and its known gap is removed.

### Phase 7.0j: Test robustness found by M13's milestone-end check (2026-12-03)
- **Moved to the backlog (author, 2026-12-31):** after M7.
- **Why:** M13's gate met every bar, so it adds no performance gaps. Its `just check full` run found two robustness problems outside M13.
- **The M9 gate shares a journal:** `tests/gates/m9_quality.rs` and `m9_fallbacks.rs` open `examples/m9-photon` in place, and the journal under its git-ignored `.concordia/journal/` keeps their commits (actor `tool:m9-gate`). A killed or overlapping run left a truncated line, and every later run failed with "journal line 11 is corrupt". Moving the file aside fixed it (16 of 16 pass). The tests should open a temporary copy of the scene, as other gates do.
- **The editor e2e tests time out cold:** on Vulkan, all 27 Playwright tests failed with `capture.screenshot timed out after 10000 ms` (`editor/ui/src/api/client.ts:106`), because the first shader compile takes about 11 s. Warm the shader cache before the suite, or give the first capture a longer timeout; measure the cold compile itself as a perf item.
- **Done when:** both suites pass from a cold start and after a killed run.

### Phase 7.0k: M5's known gaps (from M5's close-out, 2026-12-04)
- **Moved to the backlog (author, 2026-12-31):** after M7.
- **Why:** M5's gate (`just gate-tests M5`, Linux/Vulkan, strict validation) judges every bar it can't meet through `concordia_tests::known_gap`, so a gap can't get worse and fails with "known gap now passes: remove it" once it meets its bar. The rest below are behaviour differences the step As built entries record without a bar of their own. Values are from the RTX 3090 (Vulkan), 2026-12-04.
- **Gaps judged by the gate:**
  - **The score is one tick late** (M5 5.8; `m5_godot_playable::godot_sample_trace_replays_within_tolerance`, bar `trace` in `tests/fixtures/godot/playable_known_gaps.ron`, |engine − Godot| / tolerance ≤ 1, margin 0.05): `name("GameState").grove.GameState.score@78` measured **2.0** (an exact value that misses scores 1 + |diff|: the score is 0 on frame 78 and 1 from 79). Godot's pickup calls `GameState.add_score` directly; the translation raises `AddScore`, which ADR-0069 delivers the next tick. **Plan:** same-tick cross-entity calls for translated scripts: a signal raised in a phase is handled by a later processor in the same tick when the schedule orders them (a deterministic in-tick delivery list), or a native-module call that writes another entity's component through a command buffer flushed before the next processor. The fix also removes the sound's restart delay below and BP_Door's two-tick overlap catch-up (M5 5.12).
  - **The courtyard's uncovered sky** (M5 5.14; `m5_unreal_import::m5_unreal_import_sky_is_covered_by_fog`, bar `clear_fraction` in `tests/fixtures/unreal/courtyard_known_gaps.ron`, limit 0.0, margin 0.01): `courtyard_camera` measured **0.1003** of the level camera's frame left at the clear colour. Unreal's exponential height fog covers the sky out to infinity; the engine's froxel fog stops at `max_distance` (100 m), and the level has no sky actor, so above the horizon and past the ground's and landscape's edges nothing is drawn. **Plan:** fog the background analytically past the froxel volume's reach (height fog's closed-form integral along the view ray to infinity, lit by the sun and the sky's ambient), applied to the clear colour and the sky. It is the same fix 7.0d's fog hall item asks for ("fog the clear colour and sky up to `max_distance`"); do them together. **Done (2027-01-02):** the fog covers an empty background, 0.0000 of the frame is left at the clear colour, and the gap is removed.
  - **The imported AnimationTree's steady walk** (M5 5.5; `godot_anim::imported_tree_matches_godot_oracle` and `m5_godot_anim::m5_godot_anim_tree_matches_godot_poses_within_1e_4`, bar `max_error` in `tests/fixtures/godot/anim_tree_known_differences.ron`, limit 1e-4, margin 1e-5): `godot_sample_tree_steady_walk` measured **0.0016** (worst tick 45, `thigh_l` rotation.x), the walk alone after its cross-fade (ticks 35–55), aligned at Godot's switch lag of 2. Not yet attributed. **Plan:** attribute the residual by bisecting the chain on the walk clip alone (the import's sampled keys against Godot's track values at the same times, then the pose blend, then the bone composition); candidates are the resampling of resource clips onto a fixed rate (M5 5.5's clip decision), cubic tracks sampled linearly, and quaternion blending in the cross-fade's tail (nlerp, ADR-0282 point 1). The full run's `godot_sample_tree` (**0.0534**, worst tick 145, `shin_l`) is by design (ADR-0282 point 3: Godot runs two ticks behind after each switch, at different lags for the walk, the lean and the shot) and stays recorded; it is not this phase's work.
- **Gaps without a bar of their own** (recorded in M5's As built entries):
  - **The player has no visible mesh** (M5 5.8, 5.5): in the `m5_godot_playable` goldens the skinned mannequin isn't drawn, because the imported `Animator` and its graph aren't attached to a lowered skinned mesh, so the walk trace's `anim_state` is ignored (`examples/godot-sample-port/port/oracle/walk.bindings.ron`). **Plan:** lower the model scene's skinned mesh with its skeleton (the `SkinnedMesh` path M5 left open) and put the `Animator` on that entity, then bind `anim_state` in the walk trace and re-bless the two goldens (and the Metal re-bless on the pre-release list).
  - **The goldens' background is black, not the sample's `background_color`** (M5 5.8): the engine draws no flat background colour, and the importer reports `environment/background_color` as approximated. **Plan:** an `Environment` background colour the clear pass uses, mapped by the Godot importer; it pairs with the courtyard's sky fix above.
  - **A restarted sound starts one tick late** (M5 5.8, `grove.sound`): restarting a playing cue needs a tick with `AudioEmitter.playing` off, because the engine starts a cue when `playing` turns true. **Plan:** a restart request on the emitter (a counter or a `PlayCue` with `from_start`) the audio module honours in the same tick; `grove-port`'s `sound::tests::a_repeat_play_restarts_the_cue_on_the_next_tick` then becomes a same-tick test.
  - **The door's swing starts from `Door::yaw`, 0 by default** (M5 5.8): Godot starts from the hinge's own `rotation.y`, but the translation can't read another entity's transform, so a hinge with a rest yaw needs `yaw` set by hand (the sample's hinge has none, so the gate can't see it). **Plan:** the importer writes the hinge's rest yaw into the binding's exported value when it resolves the `nodes` path, or translated scripts get read access to another entity's `Transform` (with the backlog's "Graphs beyond their own entity"); add a sample hinge with a rest yaw to the trace.
  - **BP_Door's yaw on the overlap's delivery tick** (M5 5.12; `m5_unreal_import::m5_unreal_import_bp_door_replays_within_half_a_degree`, ±0.5°): 0.293° on the delivery tick (0.0006 per quaternion component against 0.004), exact to 1e-4° on every other tick. It **meets** its bar; the cause is the two-tick contact delivery that the handler's catch-up covers, so the same-tick fix above should make it exact.
  - **Trace files aren't validated** (M5 5.12): `concordia-import-unreal`'s `bundle.rs` validates every JSON sidecar against `ixbundle-v1.schema.json` except `oracle/*.trace.json`. **Plan:** add the trace's `$defs` entry to the bundle schema and validate it in `Bundle::open`, with a refused-bundle test.
- **Not here:** the private port gate (`just gate-port M5`, D14) and the real BP_Door PIE trace are on the [pre-release list](README.md#pre-release-testing); the trigger collider moved onto BP_Door's entity waits for the backlog's "Graphs beyond their own entity"; unmapped Godot and Unreal features (5.4b, 5.6, 5.11 As built) are mapped when a port needs them.
- **Tests first:** each judged gap, once fixed, fails with "known gap now passes: remove it"; remove its entry (and the file when empty). For the gaps without a bar, write the test named in each plan first and see it fail.
- **Done when:** the three gaps files hold only `godot_sample_tree` (by design), and each unjudged gap is fixed with its test or accepted by the author with its reason.

### Phase 7.0l: M16's known gaps (from M16, 2026-12-04)
- **Why:** M16's tests judge every bar an effect can't meet through `concordia_tests::known_gap`, so a gap can't get worse and fails with "known gap now passes: remove it" once it meets its bar. Values are from the RTX 3090 (Vulkan).
- **Bloom flicker without TAA** (M16 16.1; `concordia-render`'s `bloom_is_stable_under_camera_motion`, bar `halo_flicker` in `tests/golden/m4_reference/m16_bloom_gaps.ron`, limit 0.05, margin 0.01): with TAA off the halo measures **0.0953** (`temporal_off`). The Karis weights of the first downsample level are per texel, so they follow the emitters' aliased edges as they cross pixels, and the halo flickers about 2.6 × a linear chain's (0.036). With TAA on it meets the bar (0.038). **Plan:** a temporally stable firefly filter (weights from a pre-filtered luminance, or a 3 × 3 neighbourhood clamp before the Karis average), or a first level that reads anti-aliased input; keep the Karis average's firefly suppression (its CPU-reference test) green.
- **A Godot scene with no `WorldEnvironment` auto-exposes** (M16 16.8): Godot's auto-exposure is off by default, but the camera mapper can't see whether the scene has an environment, and writing Manual on the camera would override an environment that does turn auto-exposure on. **Plan:** lower the camera's exposure after the environment (or have the lowering default a camera with no environment exposure to Manual), with a test that a bare Godot scene imports as Manual.
- **Vulkan synchronization validation is off** in the strict validation profile (M16 close-out): barriers are checked by reading (16.2's histogram clear), not by the validator. **Plan:** turn on synchronization validation for the render suites, fix or record what it reports.
- **Motion blur's `target_fps` is exact only at 60 fps** (M16 16.5): the shutter is scaled by a fixed 1/60 s until the frame clock reaches the renderer. **Plan:** pass the frame's delta time and test a 30 fps strafe's blur length.
- **The whole post stack is over the 0.8 ms `post` line** (M16 gate item 9; RTX 3090, Vulkan, release, 1920 × 1080): with every effect on, the `post.*` passes take 0.830 ms and the tonemap 0.298 ms, **1.127 ms** in all (depth of field 0.323, its gather 0.231; bloom 0.372; motion blur 0.098). The new defaults (bloom and auto-exposure) fit at 0.653 ms. **Plan:** a cheaper DoF gather (fewer taps in the half-resolution rings, or a fast path for in-focus tiles) and bloom's first downsample at quarter resolution; measure on the M3 Pro (pre-release list); the line becomes a budget row through 7.0b.
- **Tests first:** the judged gap, once fixed, fails with "known gap now passes: remove it"; remove its entry (and the file when empty).
- **Done when:** `m16_bloom_gaps.ron` is gone, or the author accepts what remains with its reason.

### Phase 7.0m: M15's known gaps (from M15, 2026-12-05)
- **Moved to the backlog (author, 2026-12-31):** after M7.
- **Godot `generate_lods` never reaches the sidecar** (found in M15 15.2c): the Godot importer maps `meshes/generate_lods`, but since interchange 1.2 the mapped value has never been written to the model's sidecar. 15.2c added the path that writes planned model settings over the importer's defaults (it carries `uv1: generate`). **Plan:** emit `lods` from the mapping through the same overlay, with a test that a Godot model with `generate_lods = true` imports with LODs.
- **`gen.run` imports a generated mesh twice** (M15 15.3): one `gen.run` imports the generated mesh twice, so the unwrap runs (or is looked up) twice. **Plan:** find the second import and drop it; test one import per generated mesh.
- **The canyon example's `uv1` is unreviewed** (M15 15.3): the `CanyonTile` generator asks for `uv1: generate`, but `examples/` needs `just canyon-build` and a GPU to re-import and review it. **Plan:** rebuild the canyon example, review its `uv1` view by eye, and add it to the canyon's goldens if it holds.
- **Unwrap time is over the 1 s per 100k triangles line on the two largest meshes** (M15 R4, reported, not asserted; RTX 3090 box, 24 threads, release, idle, median of 5, `cargo nextest run -p concordia-unwrap --release --test perf --run-ignored only --no-capture`): `gen_sdf_rock` (151,092 triangles) takes 2,392 ms, **1.58 s per 100k**; `flight_helmet` (94,722) 973 ms, **1.03 s per 100k**; `canyon_tile` (76,800) meets it at 0.36 s. On the rock, packing is 193 ms and the rest is chart growth, flattening and merging. **Plan:** profile the rock; parallel solves within one chart (below) and cheaper merge rounds are the likely levers; measure on the M3 Pro too.
- **Packing has a fixed cost of about 75 ms per mesh** (M15, same run): small meshes are dominated by it (the Fox, 576 triangles, 81 ms in all, 77 ms of it packing; `lamplighter` 38 of 38 ms), so per-100k figures for small meshes are meaningless and every small import pays it. **Plan:** profile the packer on a small mesh and cut its fixed cost; add a release timing for a small mesh to the perf report.
- **Parallel solves within one chart** (M15 15.1d, a follow-up, not a missed bar): charts flatten in parallel, but one large chart is one sequential sparse Cholesky. **Plan:** a supernodal or parallel factorisation if a large single chart ever dominates import time.
- **Done when:** each item is fixed with its test, or the author accepts what remains with its reason.

### Phase 7.0n: Free garment vertices barely move in play (known bug, recorded 2026-12-06; to evaluate and fix)
- **The symptom:** the editor e2e test `garment-paint.spec.ts::paint_max_distance_and_play_the_painted_region_stays_skinned` (M8 8.10c, #177) fails at Play. The garment is set to free everywhere (`max_distance` at its free value) except a region painted back to skinned, then Play. The test waits up to 20 s for some free vertex to move more than 1 cm from its skinned position (`cloth.vertices` in the play world: `positions` against `skinned`). The farthest moves only about **1 mm**: 0.00105, 0.00108 and 0.00108 m in three runs on the M3 Pro (Metal, debug build). Painting, the one-commit stroke and the painted vertices following the skin all pass.
- **Not a speed problem:** it still fails after the e2e speed fixes (#438 shared shader cache, #439 the stream continuing its history), which fixed the other two slow-engine failures. It also failed on `main` throughout M18 (logged under 18.7–18.9); when it started isn't known.
- **To evaluate first:**
  - Reproduce it over the API with no editor: dress the mannequin as the test's `dress` does, fill `max_distance`, play, and read `cloth.vertices` and `ClothStatus` (is the cloth stepping, CPU or GPU backend, `gpu_ms`).
  - Decide whether it's a bug or the test's assumption. The mannequin is still, so the free cloth only moves under gravity and wind. A 1 mm sag could be correct if the backstop, tethers or body collision now hold it (8.9 collision, 8.16's backstop and stiffness maps landed after the test was written).
  - If it's a bug, bisect from #177, where the test was written and passed, through 8.9, 8.10 and 8.16, and check that a free vertex's `max_distance` actually releases it in the solver on both the CPU and GPU.
- **Done when:** the cause is known. Either the solver is fixed, with a cloth unit test that a free vertex under gravity falls past 1 cm, and the e2e test passes; or the test is corrected deliberately, with the author's approval, to a motion the garment really should show.
- **As found (2026-12-12):** the test's premise, not the solver. The worn part (the tallest, `Cloth` material) is five closed boxes: pelvis, thighs and shins (40 vertices, 60 triangles, no boundary edges). A closed box is rigid under the solver's inextensible links (`stretch_compliance` 0). The still mannequin (no animator, rest pose) leaves gravity as the only force. The panel's Mirror (on by default since 8.10c) and the 0.12 m brush, with dabs logged at (−0.016, 1.067, 0.09), (0.036, 1.081, 0.09), (0.145, 1.1, 0.064) and (0.15, 1.043, −0.084), pinned 6 pelvis corners. Each thigh was pinned at two opposite top corners, (±0.03, 0.95, 0.07) and (±0.17, 0.95, −0.07): its top face's diagonal, over its centre of mass, a balanced hinge. The shins hang below their straight-line tethers. Nothing can move, and the farthest vertex drifts 0.9–1.6 mm: ClothStatus showed 1,083–1,199 CPU ticks, no error and no colliders. The solver is unchanged at stiffness 1 since #177 (#217's digests are bit for bit), and so are the simulation mesh and weld. So #177 passed because its stroke landed elsewhere: the dabs depend on the viewport's size and the timing of in-flight dabs. A 1600 × 900 window gave the same diagonal. **Fix (test):** the press dabs the aimed pelvis corner (a press always dabs; later moves may be skipped), the stroke runs left across the front face, and the brush is 0.05 m (under the 0.14 m between corners). So only the pelvis's top-front corners are pinned and it hangs off balance from that edge. The assertions are unchanged; 5 of 5 runs pass. The physics is pinned by `a_closed_box_hangs_still_from_its_diagonal_and_swings_from_a_corner` (`crates/concordia-cloth/tests/solver.rs`).

### Phase 7.0o: C# gameplay modules pay .NET's start-up on every run (known gap, recorded 2026-12-06)
- **Moved to the backlog (author, 2026-12-31):** after M7.
- **What was found:** the polyglot check (`just polyglot-test`, `crates/concordia-script-wasm/tests/polyglot.rs`) proved C++ and C# WASM modules work: each declares the same types as the Rust conformance module and integrates bit for bit like it. But every `describe` and `run` instantiates the component afresh (the M2 2.6 decision: no guest state survives a run), so a C# module starts the .NET runtime on every processor call. Measured on the M3 Pro, release build, one processor over 200 entities: **about 80M fuel per run** against the default budget of 10M (the default fails with `OutOfFuel`), and **2.6 ms per tick**, against 0.15 ms for the same processor in C++. The test gives C# a 160M budget for now.
- **Options to evaluate:**
  - Snapshot the module after the runtime starts (Wizer-style pre-initialization, at build or load time), so each fresh instance begins initialized. This keeps fresh instances and their determinism, and is the likely fix.
  - A per-module fuel budget declared in the manifest. It hides the cost rather than removing it.
  - Reusing a C# module's instance between runs. That breaks the M2 decision and would need the author's approval.
- **Done when:** a C# module runs within the default fuel budget and within 2× the C++ module's time per tick, or the author accepts the cost with its reason; the test's larger budget is then removed.

### Phase 7.0p: M6's known gaps (from M6, 2026-12-06)
- **Moved to the backlog (author, 2026-12-31):** after M7.
- **The gate binaries' nested build stalls** (M6 6.2b, 6.8): `tests/src/bins.rs` runs `cargo build -q` inside the test process, so the first MCP gate tests wait about 4 minutes even on a warm tree, and longer under load or a cargo lock held by another worktree (`-q` hides why). It rebuilt under a running suite when a gate file changed, and a second warm build was not a no-op (628 s, W1 suites). M6's gate needed a 60 s × 10 nextest limit for `m6_evolve::`. **Plan:** build the gate binaries once in the recipe, before nextest, and have `bins.rs` only locate them (fail with the build command if they're missing); find what invalidates the second build.
- **A WASM gen provider's `info` is `{}`** (M6 6.5b): the `concordia:evolve` world has no way to return `info`, so a WASM provider's `gen.run` reports none. **Plan:** add `info` in a world minor (ADR-0144's N-1 rule keeps older plugins loading), with a test that a WASM provider's `info` reaches `gen.run`.
- **A plugin whose modules need more than one host is refused** (M6 6.7b): `plugin.enable` and `plugin check` refuse a plugin mixing native, WASM and process modules ("split it into one plugin per kind"), rather than loading part of it. **Plan:** load each module through its own host under one plugin id, with one approval and one disable; test a native plus process plugin enables, serves both, and disables as a unit.
- **Enabling or disabling a plugin marks the open scene unsaved** (M6 6.5b, UX): `plugin.enable`/`disable` edit `concordia.toml` through `Engine::write_text`, which the editor shows as an unsaved change of the scene. **Plan:** keep project-file edits out of the scene's dirty state (they're still undoable and attributed), with an editor test.

### Phase 7.0q: Findings of the M6 code review (from the M6 review, 2026-12-06)
- **Split (author, 2026-12-31):** S7 to S10 stay in M7; everything else here is in the backlog, after M7.
- **Why:** the review after M6 (`target/m6-review/report.md`, kept locally) found 8 issues that were fixed before M7 (#445–#448) and these, which are real but not urgent. IDs are the review's: S = M6 security, C = M6 correctness, U = M15, P = M16.
- **M6, security:**
  - [S7] **Plugin methods declare their own `mutates`** (M6 review S7): Studio's read-only gate, its mutation budget and other plugins' `api.read` trust that declaration, so a granted plugin can expose mutations as read-only tools. **Plan:** derive "mutating" from the plugin's grants (or charge nested mutations to the outer call); test that an `api.read`-only caller can't mutate through a "read-only" plugin method.
  - [S8] **A process provider's timeout ignores background children** (M6 review S8): `process::run` stops timing when the direct child exits, then waits for stdout and stderr to close, so `sleep 1000 & exit 0` blocks `gen.run` for 1000 s and leaves the child running. **Plan:** keep the deadline until both pipes close, and kill the process group afterwards; test with `sh -c "sleep 12 & exit 0"` and `timeout_s = 2`.
  - [S9] **Process launchers bypass the content hash** (M6 review S9): `launcher` items aren't checked, so a launcher can run a file in the plugin's unhashed `target/`. `check_process_path` is case-sensitive, so `Target/x` slips through on macOS and Windows, and the child's cwd is the engine's. **Plan:** validate launchers (no project-relative paths), compare excluded names case-insensitively, and run in the plugin folder; tests for each.
  - [S10] **Native copy-on-load has a path race** (M6 review S10): the staged copy lives at a predictable project path, is created with `fs::copy` (which follows symlinks), and is hashed and `dlopen`ed by path. **Plan:** create the file exclusively in a private directory, hash from the handle, and load from the descriptor; test a planted symlink.
  - [S11] **Revoking a grant isn't live** (M6 review S11): WASM policies and process approvals are captured at load, so `concordia plugin revoke`/`remove` doesn't affect a running engine until a reload. **Plan:** re-read the lock entry per call (or watch `evolve.lock`); test that revoke applies on the next call.
  - [S12] **Plugin method calls all see random seed 0** (M6 review S12): methods, imports and `describe` run with `seed = 0` and time 0, so `getrandom` returns the same bytes on every call. **Plan:** derive a per-call seed (deterministic from the journal sequence) and test that two calls differ.
  - [S13] **Plugin ids and method namespaces can be squatted** (M6 review S13): `concordia.*` isn't reserved, a WASM manifest under a first-party id loads, and `<last-segment>.<verb>` makes `acme.obj` and `concordia.obj` collide, with the first one loaded winning. **Plan:** reserve the engine's vendor and core domains; test refusals.
  - [S14] **Hashing a plugin can hang or exhaust memory** (M6 review S14): `content_hash` opens FIFOs (blocking) and reads whole files into RAM, on every list, check and process run. **Plan:** refuse non-regular files and stream the hash; test a FIFO.
  - [S15] **Approval has no expected hash** (M6 review S15): `approve` silently re-locks changed content and approves it. **Plan:** require the reviewed hash (`--hash`) when the content changed since it was locked; test it.
- **M6, correctness:**
  - [C4] **A reload that fails while forwarding half-applies** (M6 6.5b): `plugin.reload` swaps the build and its methods, removes the old importers and providers, then fails on a gen provider of unknown kind, so it reports an error while the new build runs without extensions. **Plan:** check the new descriptor's kinds (`PluginDesc::validate` or a pre-pass) before `host.reload`, with a test that a refused reload leaves the old build, importers and providers in place. (M6 review)
  - [C5] **Plugins listed after the engine started aren't "known"** (M6 6.5a/6.5b): `EngineConfig::known_plugins` is fixed at start, so a plugin added with `concordia plugin add` while an engine runs can be enabled live, but after a disable its components stay typed and writable on reopen, and `plugin.check` doesn't list them. **Plan:** extend the known set when a plugin loads, with a test. (M6 review)
  - [C6] **`plugin.disable` trusts the file it didn't write** (M6 6.5b): if `concordia.toml` already says `enabled = false` (an outside edit), disable writes nothing, so the plugin stays loaded (debug builds panic on the `debug_assert`). **Plan:** reconcile when nothing is written, with a test. (M6 review)
  - [C7] **Plugin tools don't reconnect** (M6 6.2b): after the hosting engine exits, a call to a plugin tool fails as unknown instead of reconnecting like a core tool. **Plan:** reconnect, then resolve again, before answering "no tool named", with a test. (M6 review)
  - [C8] **`tools/list` can drop plugin tools under contention** (M6 6.2b): `current_methods` uses `try_lock` on the connection and falls back to the static set. **Plan:** read the connection without blocking (`ArcSwap`) and add a concurrency test. (M6 review)
  - [C9] **Plugin errors suggest `script.reload` and `plugin add <id>`** (M6 6.5b): the default ScriptFailed and NotPermitted suggestions reach plugin errors, and the opaque-write error suggests `plugin add` with an id. **Plan:** plugin-specific suggestions, and a test over each plugin error path. (M6 review)
  - [C10] **A native reload outside play doesn't migrate the edit scene** (M6 6.5b): `NativeHost` migrates an empty world when there's no play world. **Plan:** migrate the edit world's values (undoably) or refuse a reload that changes a layout, with a test. (M6 review)
  - [C11] **Packages drop exec bits** (M6 6.6b/6.7b): every entry is 0644. **Plan:** 0755 for executable files (deterministic), with a test on a process module. (M6 review)
  - [F1] **Module query methods aren't marked pure** (found fixing S4, #446): `api.read` covers only methods marked `PURE`, and only `concordia-api`'s core methods were audited, so a plugin with only `api.read` can't call module queries such as `asset.list` or `render.stats` (fail-closed). **Plan:** audit each module's methods and mark the pure ones, with a test per module.
  - [F2] **A plugin's granted side-effect call is recorded under the session's actor** (found fixing S5, #446): a plugin holding `api.mutate` for `scene.save` saves as the calling session, not `plugin:<id>` (unchanged by the fix). **Plan:** attribute every call a plugin makes to the plugin, with a journal test.
- **M15 and M16:**
  - [U1] **UV metrics are super-linear on stacked UVs** (found in the M15/M16 review): `asset.uv_stats` measured 2,000 quads, each mapped to [0,1]², in 31 s (release). The overlap count walks every pair in each grid cell, so it costs about n³, and its buckets hold n² ids. Every full-square triangle rasterises about 0.5 M texels. `asset.unwrap` returns these stats, so unwrapping such a mesh stalls too. **Plan:** have the overlap count visit only owner-cell pairs and stop at a cap, skip already-covered boxes in utilisation, and add a timing test on a stacked mesh.
  - [U2] **`asset.uv_layout` file names can collide** (found in the M15/M16 review): the part name is sanitised to `[A-Za-z0-9.-]`, so `Body Mesh` and `Body_Mesh`, or two non-ASCII names of the same length, write one PNG. **Plan:** add a hash of the exact part name to the file name, and test with two colliding names.
  - [P1] **`.cube` files with a BOM are refused** (found in the M15/M16 review): `parse_cube` keeps U+FEFF on line 1, so `TITLE` or `#` reads as an unknown keyword. A Latin-1 title fails the whole UTF-8 decode. **Plan:** strip the BOM, decode the title lossily, and test both.
  - [P2] **`--pin-post-off` drops compensation** (found in the M15/M16 review): `Camera::post_off` rewrites the whole `Exposure`, so pinning a scene resets an authored compensation to 0. **Plan:** keep compensation when pinning, with a fmt test.
  - [P3] **Motion blur's tile dilation is quadratic in reach** (found in the M15/M16 review): `motion_blur_neighbours` loops (2r+1)² tiles, so `max: 1` at 8192² is about 2.8·10¹⁰ loads a frame. **Plan:** dilate separably (two 1D max passes), with a CPU-reference equality test.

### Phase 7.0r: A saved Vulkan pipeline cache (found in M18 18.27c, 2026-12-07)
- **The gap:** `concordia-rhi-vulkan` creates every graphics and compute pipeline with `vk::PipelineCache::null()` (`src/pipeline.rs`), so the engine relies on the driver's own disk cache. NVIDIA's defaults to 1 GB; once it is full, pipelines are evicted between runs and rebuilt. Measured on the path tracer: about 28 s per test process to build its pipeline (the Slang compile is cached, about 10 ms), against 1.6 s when the driver cache holds it. The author's machine now sets `__GL_SHADER_DISK_CACHE_SIZE` to 12 GB as a stop-gap; CI runners and users' machines don't.
- **Plan:** one `vk::PipelineCache` per device, loaded at start from the project DDC (`.concordia/ddc/pipeline-cache/<vendor>-<device>-<driver>.bin`, falling back to the user cache folder without a project) and written back on shutdown and after long compiles, atomically. Validate the header (`VkPipelineCacheHeaderVersionOne`: vendor, device, UUID) and drop a cache that doesn't match or fails to load: never an error. Pass it to every `create_*_pipelines`, including 7.0e's pipeline registry. Metal: the same idea through `MTLBinaryArchive`, or record that Metal's own cache is enough.
- **Tests:** a second device creation with the saved cache builds the path-tracer kernel at least 5× faster than with an empty one (measured cold with the driver cache disabled, `__GL_SHADER_DISK_CACHE=0`); a corrupted or foreign cache file is ignored with a log line; the saved file stays within a size cap.

### Phase 7.1: Processors, access declarations & parallel scheduling (moved to M2 phase 2.0)
- **Tests first:** `conflicting_processors_never_run_concurrently`; `independent_processors_run_in_parallel`; `declared_order_constraints_are_respected`; `schedule_cycle_is_an_error_naming_the_cycle`; `world_hash_identical_for_1_and_8_threads_with_parallel_processors`.
- **Notes:** processors declare reads/writes (components, resources); the scheduler builds a conflict graph per phase and runs a deterministic topological order; results never depend on thread timing.

### Phase 7.2: Shared components, chunk components, tags & command buffers (moved to M2 phase 2.0b)
- **Tests first:** `shared_component_is_stored_once_per_archetype_value`; `chunk_component_is_per_chunk_and_survives_moves`; `tags_filter_queries_without_storage`; `deferred_spawns_apply_at_phase_end_in_deterministic_order`; `model_proptest_with_command_buffers_matches_the_model`.

### Phase 7.3: Templates & traits (moved to M2 phase 2.0c; done, ADR-0070)
- **Tests first:** `template_composes_traits_into_an_archetype`; `trait_conflicts_are_reported_with_both_traits`; `template_roundtrips_byte_identical`; `batch_spawn_of_100k_from_template_is_deterministic`; `template_schemas_come_from_reflection`.
- **Notes:** `.template.ron` holds traits and defaults; traits are reflected types plus the processors they require.

### Phase 7.4: Simulation & representation LOD (moved to M2 phase 2.4b; done, ADR-0076)
- **Tests first:** `far_entities_tick_at_their_lod_rate`; `lod_transitions_are_hysteresis_damped`; `simulation_lod_depends_only_on_deterministic_inputs`; `representation_lod_follows_the_camera_without_affecting_world_hash`.
- **Notes:** simulation LOD is driven by LOD reference points that are part of simulation state (e.g. the player in the play world), never by the render camera, so replays stay deterministic; representation LOD may use the camera.

### Phase 7.5: Signals & observers (moved to M2 phase 2.0b)
- **Tests first:** `signal_raised_this_tick_is_delivered_next_tick_in_entity_order`; `observers_fire_on_add_and_remove_once` (both done in M2 2.0b, ADR-0069); `signals_survive_lod_changes` (moved to M2 2.4b, with LOD).

### Phase 7.6: Spawners & representation switching (moved to M2 phases 2.0c and 2.4b; done)
- **Tests first:** `spawner_places_count_with_seeded_distribution`; `representation_switches_between_full_instanced_and_hidden`; `instanced_representation_draws_100k_in_one_pass` (GPU, golden image).

### Phase 7.7: Crowds & traffic (basic crowds and lane traffic moved to M2 phase 2.5; AI-driven behavior and 10k+ scale stay here)
- **Status (2026-12-31):** the crowd's drawing and its sequential steps are done; so are groups with one brain (P2).
  - **Drawing:** 100,000 movers cost the render thread 14 ms and the game thread 3.5 ms (235 and 405 before), no golden changed. Extraction sends places, not items, for what only moved; the frame asks once per kind of draw, shares per-draw work among cores and writes instance rows straight into upload memory. Not columnar chunk flags as first sketched: Terra's column ticks (M22 22.2a) already say what moved.
  - **Simulation:** 100,000 agents with avoidance and LOD take 16.4 ms a tick on 8 threads and 13.3 on 24 (84.8 on 8 before). Steps and gains: `concordia-terra-crowd/benches/BASELINE.md`. Neighbours and collisions now follow simulation LOD (ADR-0077's update).
  - `terra.stats` lists the slowest steps with their times (7.8).
  - **Groups (P2):** agents with a `CrowdMind` near each other are led by one group entity, spawned from the mind's template with its brain (100 to a group by default, `group_size`). `nav.plan` plans for the group only; members join its path. 100,000 agents in 1,000 groups take 14.3 ms a tick on 16 threads (no brains in that figure). An agent without a `CrowdMind` keeps its own target or brain.
  - **Found by the gate's map (`examples/m7-crowd`): Photon's cost grows with every walker.** GPU times at 1,000 and 10,000 walkers: `gi.card_radiosity` 23 and 239 ms, `gi.gather` 4 and 89, `gi.reflect` 6 and 128; at 100,000 no frame finished. `crowd_100k`'s 14 ms did not include it. So the drawing half of gate item 3 is not met yet and waits for 7.0d. The far mesh of a `Representation` was also never loaded unless something else used it (fixed).
  - **Mostly fixed (7.0d, 2026-12-31), without lowering any setting.** `examples/m7-crowd`, 1080p, RTX 3090, in ms:

    | Walkers | GPU frame, before | GPU frame, now | Render thread, before | Render thread, now | Frame interval, now |
    |---|---|---|---|---|---|
    | 1,000 | 41 | 11.8 | 10 | 1.7 | 11.7 |
    | 10,000 | 478 | 14.6 | 110 | 9.4 | 14.6 |

    - GPU: far objects are found through a hierarchy (every ray tested every one of them), and card radiosity uses ray queries where the device has them.
    - Render thread: a full card atlas is remembered, the per-draw lists are compared sorted, GI's scene is uploaded once for the probes and the tracers, and shadow units once for both page classes.
    - Both threads: scheduled systems marked every column of the archetypes they visited as written, and the renderer followed all of `SimLod`. So every walker was extracted and applied anew each tick (14.6 ms of extraction, now 0.3). Any world with moving entities gains from this.
    - Left then: 9,955 of the 10,000 walkers had no card, so they read black in GI (fixed next: shared cards, choice E); a distance cutoff (choice C); 100,000 walkers with GI are not measured yet.
  - **Light that was missing (2027-01-01, `m7-shared-cards`).** Compared with the path tracer, three faults left large areas without bounced light:
    - **Objects without cards (choice E).** The atlas had no room for most walkers and for 308 of the canyon's rocks, and a moving object's cards were dropped every frame, so all of them were black in GI. Such an object now reads the captured surface of an identical one (or its own from before it moved) and its own light, gathered every frame for the six faces of its box (`gi/photon/loose.rs`, `card_loose.slang`); without an identical one it shows its material's mean colour. An object at rest that only waits for its first capture is left out: approximate light from those frames lingered in the history (a dark room's walls stayed 23% too bright).
    - **Valleys counted as solid.** An open mesh's distance field took "inside" from how much of the view it fills, so the air in a canyon was inside. It now goes by the side of the nearest surface (ADR-0201, amended).
    - **Stand-in meshes too far off.** GI's simplified meshes may differ by 1% of their size: 1.6 m on a 160 m ground strip, so rays started under them. They now also stay within 5 cm.
    - **The canyon's indirect light against the path tracer** (mean absolute difference of 8-bit display values, 1280 × 720, high tier): overhead 28.3 → 4.1, ground 37.1 → 7.6.
    - **Cost:** the canyon's true price shows now that rays travel: overhead 26.0 ms a frame and ground 26.4 (before the fixes 21.9 and 18.2), 10,000 walkers 16.5 ms, the atrium unchanged (16.8). The canyon still has to reach 16.7.
    - **Found, not fixed (picture quality, step 5):** the medium tier (no ray tracing) differs from the path tracer by 41 overhead and 29 on the canyon's ground, with patches and black rocks; finer distance fields (0.6 m instead of 2.5 m voxels) did not help. The crowd's flat floor gets faint indirect light near the camera where the path tracer has none.
  - **The same picture for less (2027-01-01, `m7-gather-cost`).** GPU frame on the RTX 3090 at 1080p, in ms:

    | Scene | Before | Now |
    |---|---|---|
    | Canyon, overhead | 26.0 | 14.4 |
    | Canyon, ground | 26.4 | 16.2 |
    | Atrium, high tier | 16.8 | 11.5 |
    | 10,000 walkers | 16.5 | 13.6 |
    | 1,000 walkers | 12.6 | 10.6 |

    - Probe lookups read filtered textures, copied from the probes' full-precision buffers (`gi/tiles.rs`), instead of 64 loads each.
    - An evenly scaled object's distance needs no gradient (six more samples each time).
    - A rebuilt block of the distance field rules out far objects for 64 voxels at once (1.4 → 0.1 ms in the canyon).
    - A ray query's hit takes its triangle's normal instead of sampling the distance field round it.
    - The canyon's indirect light is as near the path tracer as before (4.1 and 7.5). GI still takes more than the 4.0 ms of Q1: about 9 to 10 ms in the canyon and the atrium.
  - **Less again (2027-01-01, `m7-radiosity-rays`).** GPU frame and GI on the RTX 3090, in ms (the atrium at 1280 × 720, the canyon at 1080p):

    | Scene | Frame before | Frame now | GI now |
    |---|---|---|---|
    | Atrium, high tier | 11.4 | 6.8 | 5.4 |
    | Canyon, overhead | 14.4 | 12.7 | 7.7 |
    | Canyon, ground | 16.2 | 14.8 | 8.5 |

    - Radiosity sends its whole rays through ray queries; it marched the distance field inside the clipmap (atrium 2.84 → 0.26).
    - The 5 × 5 card average a reflection reads is made once per lit card texel (`card_means.slang`, 0.07 ms, 32 MB), not once per ray (`gi.reflect` 2.49 → 0.89).
    - The rays near each distance texel are listed once a frame, not once a probe (cache blends 1.48 → 1.13).
    - Gathers work in 8 × 8 tiles of pixels (`gi.gather` 1.35 → 1.13).
    - The picture changes by at most one step of 255.
    - Tried, no gain, not kept: lighting cards by listed tiles; a probe lookup with fewer integer divisions; limiting the distance blend to a run of rays; skipping unchanged probes' tile copies.
    - **For the author:** refreshing half the radiance cache's probes each frame (`turns: 2`) brings the atrium's GI to 4.1 ms and the canyon's ground frame to 13.6, but light follows a change in about twice the frames. Not done.
  - **A least size on screen (choice C, 2027-01-01, `m7-small-objects`).** `[render] min_object_pixels` (0 by default: every size) leaves out of the camera's view any object whose bounding sphere covers fewer pixels across; it still casts shadows and bounces light. The GPU's culling and the CPU draw path both apply it. Measured on the RTX 3090, GPU frame in ms, with the share of pixels that change by more than 8 of 255:

    | Least size | Canyon, overhead | Canyon, ground | 10,000 walkers | Overhead pixels changed | Ground pixels changed |
    |---|---|---|---|---|---|
    | every size | 12.75 | 14.79 | 11.78 | | |
    | 4 px | 12.80 | 14.87 | 11.86 | 0 % | 0.002 % |
    | 8 px | 12.80 | 14.80 | 11.86 | 0.022 % | 0.005 % |
    | 16 px | 12.78 | 14.63 | 11.11 | 0.132 % | 0.026 % |

    - It gains nothing below 16 px: culling, meshlets and the search tree already make small far objects cheap. **For the author:** the default (off is suggested).
    - Not done: leaving such objects out of the bounced light. They would cross the line as the camera moves, and each crossing restarts the light's history; ray queries already find far objects cheaply.
- **Tests first:** `crowd_of_10k_agents_avoids_overlap`; `traffic_follows_lanes_and_yields_at_junctions`; `behavior_from_runtime_ai_drives_terra_agents`; `crowd_is_deterministic_across_runs_and_threads`.
- **Notes:** builds on M2 2.5c's crowds (per-agent Terra processors in the parallel scheduler, N1) and M4 runtime AI. `crowd_of_10k_agents_avoids_overlap` is a perf test on the reference machine and lives here (M2 2.5 refinement); M2 proves overlap at 1,000 agents and determinism at 10,000. The columnar extraction below is the natural first user of ADR-0069's chunk components (per-chunk "moved" flags).
- **Carry-overs from M2 (M2 completion, 2026-11-23):**
  - ADR-0069's chunk components (the natural first user is the columnar extraction below);
  - the crowd's sequential steps at 10,000 agents;
  - physics queries seeing last-step bodies (`PhysicsQueries`, `concordia-physics/src/module.rs`: queries find nothing on tick 0, and syncing at play start would change every play hash);
  - the crowd's arrival at an unreachable target (M2 2.10c.1: a partial corridor never sets `at_end`, so no `NavArrived`);
  - townsfolk at a few hundred (a spawner's template is one entity and can't carry a skinned prefab hierarchy).
- **Render extraction at crowd scale (from M2 2.4b.2).** Today extraction builds one `DrawItem` per entity and the scene cache diffs them: a 100k crowd that moves every tick costs about 113 ms to re-extract (`crowd_100k`, render `BASELINE.md`), far over a 60 Hz frame. Make it columnar and incremental: copy changed transform columns per archetype straight into instance data, and touch mesh, material and representation only when they change. This replaces the per-entity path rather than adding a second one.
  - **Tests first:** `moving_crowd_extraction_matches_full_extraction` (same draws as a fresh `RenderWorld::extract`); `unchanged_entities_are_not_reextracted`; every render golden unchanged.
  - **Target:** 100k instanced entities that all moved this tick: extraction, interpolation and the frame together fit the 60 Hz budget on the reference machine, measured with `crowd_100k`; exact split set at refinement.

### Phase 7.8: Agent tooling & debug views (the basic `terra.*` tools move to M2 phase 2.0c; scale views stay here)
- **Tests first:** `terra_methods_have_generated_schemas_and_mcp_tools`; `terra_stats_reports_counts_lod_buckets_and_processor_times`; `agent_spawns_a_crowd_from_a_template_over_mcp`.
- **Notes:** `terra.spawn_batch`, `terra.despawn_batch`, `terra.stats`, `terra.inspect`, `terra.set_debug_view`. `terra.set_debug_view` is dropped: the view's debug layers already do this, so new views are layers.

### Phase 7.9: Gate assembly, perf baseline, docs pass

## Milestone gate
`just gate M7` (`tests/gates/m7_*.rs`):
1. Over MCP (no API key), an agent creates a `.template.ron` for a pedestrian, a spawner for 100,000 of them on a test map, and runs `sim.step`.
2. Determinism: world hashes at ticks 1, 100 and 1000 are identical for 1 and 8 threads and across two runs.
3. Performance (reference machine, `tests/perf/reference.ron`): 100,000 crowd agents simulate at 60 Hz with simulation LOD, and the moving crowd, simulated beside it, draws at 30 fps or better (33.3 ms between frames). *Amended 2027-01-01: it was 60 fps; the author accepts 33 fps, since no game shows 100,000 characters at once. Met 2027-01-02 with the crowd really walking: 33.0 ms.*
4. LOD: entities beyond the LOD distance tick at their reduced rate; representation switches without changing the world hash.
5. Golden image of the instanced crowd (FLIP tolerance).

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Parallel scheduling breaks determinism | Conflict-graph scheduling with deterministic order; thread-count hash tests in every phase |
| LOD makes replays diverge | Simulation LOD only from simulation-state inputs; representation LOD excluded from the hash |
| Storage changes regress M0 performance | Keep the M0 benchmarks and perf smoke; compare against `BASELINE.md` |
| Rename churn | Do it in 7.0 while only four crates depend on the ECS |

## Open questions
1. Smart objects (reservable interaction points) in Terra, or in M4 runtime AI?
2. Should traits be able to ship as Evolve plugins from day one (needs M6)?
3. GPU simulation for very large swarms: backlog or a Terra phase?

## ADRs to write
- ADR-0010 (design): Terra, the entity system (written with this plan).
- ADR-0160: Processor access declarations and deterministic parallel scheduling.
- ADR-0161: Simulation LOD and determinism.
- ADR-0162: One pipeline registry for the renderer, and engine shader hot reload (written with 7.0e, Proposed; accepted at 7.0e(d)).

## Effort estimate
| Phase | Estimate |
|---|---|
| 7.0 Rename | 1 day |
| 7.0e Pipeline registry and engine shader hot reload | ~3 weeks (2.5–4), on top of the total (like 7.0b–7.0d, it isn't in it) |
| 7.0f Per-piece GI for fractured bodies | 3–5 days, on top of the total, scheduled with 7.0e |
| 7.1 Processors & parallel scheduling | 2.5 weeks |
| 7.2 Shared/chunk components, tags, command buffers | 2 weeks |
| 7.3 Templates & traits | 1.5 weeks |
| 7.4 LOD | 1.5 weeks |
| 7.5 Signals & observers | 1 week |
| 7.6 Spawners & representation | 1.5 weeks |
| 7.7 Crowds & traffic | 1.5 weeks |
| 7.8 Agent tooling | 0.5 week |
| 7.9 Gate & docs | 0.5 week |
| **Total** | **~12 weeks (10–16) after 7.0** |

## Proposed convention additions
- Crates `concordia-terra` (renamed from `concordia-ecs`), `concordia-terra-sim`, `concordia-terra-crowd`.
- File format `.template.ron` (Terra entity templates).
- API methods `terra.spawn_batch/despawn_batch/stats/inspect/set_debug_view`.
- ADR block 0160–0179 for M7.
