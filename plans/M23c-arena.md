# M23c: Actor Intelligence, the lean test arena
Status: **Done 2026-12-31, and M23 with it:** the author played every fight and the boss and approved them, 50 enemies hold 60 fps on the M3 Pro, and the full regression is green · Depends on: M23a, M23b · Detail level: Refined 2026-12-30 · Size: medium

> Part three of M23 and its acceptance test. The author's decisions (D1–D16) are in [M23a](M23a-actor-intelligence.md).

## Goal & context
Small, playable test scenarios that prove the AI system, written the way a game developer would write them. **All combat is written here, not in the engine** (D3): health, damage, wind-ups, ground warnings, interrupts and boss phases. The author chose this lean version on 2026-12-30; a showcase is a separate game, later.

It has its own setting and names. Nothing in it comes from the reference port.

## The author's decisions (2026-12-30)
| # | Decision |
|---|---|
| A1 | **Lean:** simple tinted characters the repository already has, a plain floor and a few walls. |
| A2 | **Controls:** keyboard and mouse; a gamepad later. |
| A3 | **The player:** a quick attack, a heavy attack that interrupts, and a dodge. |
| A4 | **The boss:** slow heavy blows, then calls for help, then faster and more aggressive. |
| A5 | **An engine gap is reported to the author first,** and fixed in the engine only if any game would need it. |

## Scope / Non-goals
**In scope:** a scenario per kind, one mixed fight, a boss, a normal and a hard setting, and a crowd of 50 for the speed check.
**Not in scope:** original art, animations, particles and sound, a long wave mode, a third difficulty level and a packaged build (`later-backlog.md` §14); loot, levelling, saving, networked play, and a reusable combat library.

### The line-up (D14)
| Who | How it fights | What it proves |
|---|---|---|
| Swarmer | Many, weak; surrounds and strikes in turn | Turn-taking, shared places |
| Brute | Slow, heavy blows with a long wind-up and a warning on the ground; can be interrupted | `Act`, turn speed, turn cost |
| Archer | Keeps its distance, uses cover, sidesteps | Queries, `KeepDistance`, `Strafe`, `Dodge` |
| Caller | Shouts for help, then flees | Calls, `Flee`, actors spawned in play |
| Guard | Fights beside the player | Two interests at once, `StayNear`, separate groups |
| Boss | Three phases that change its moves as its health falls | Utility scoring, variants, the blackboard |

## Crates, modules & directories (created / touched)
- `examples/m23-arena/`: scenes, profiles, brains, queries, the rules script.
- `tests/integration/m23_arena.rs`, `tests/gates/m23c_arena.rs`, `tests/perf/scenes/m23-arena.perf.ron`.

## Phases
### Phase 23c.0: Refine
- **Deliverables:** this plan; a first measurement of 50 moving animated characters on the M3 Pro.
- **Done criteria:** if 60 fps doesn't fit, the author gets numbers and options before 23c.1.
- **Status: done (2026-12-30).** Fifty fit easily. GPU time a frame at 1920×1080 on the M3 Pro, in the test room with Lamplight's person and the real brains (median of 240 frames):

  | Light | Empty | 50 | 100 |
  |---|---|---|---|
  | Bounced light at the lowest quality, virtual shadow maps | 17.5 ms | 17.7 ms | 18.3 ms |
  | No bounced light, cascaded shadows | 7.6 ms | 7.7 ms | 7.9 ms |

  So the arena runs with `gi = "off"` and `shadows = "csm"`. Whole frames on screen are measured in 23c.4.

### Phase 23c.1: The rules of combat
- **Deliverables:** health, damage, hits, wind-up, strike, recovery, interrupts, ground warnings and `ai.Danger`, in the sample's script; the player's moves.
- **Tests:** `a_warning_shows_before_every_heavy_strike`, `leaving_the_warning_area_avoids_the_hit`, `an_interrupt_during_the_wind_up_stops_the_strike`, `the_guard_and_player_cannot_hurt_each_other`.
- **Status: built (2026-12-30).** The player also turns to the nearest foe within 3.5 m by themself, so mouse aiming isn't needed.

### Phase 23c.2: The four kinds and the guard
- **Deliverables:** profiles, brains, one scenario per kind and one mixed fight.
- **Status: built (2026-12-30).** `just arena`, keys 1 to 6. Brains are written as `.bt.ron` files.
- **Done criteria:** **checkpoint 4:** the author plays them.

### Phase 23c.3: The boss, and hard
- **Deliverables:** the boss with three phases, a normal and a hard setting, the crowd of 50.
- **Tests:** `each_phase_starts_at_its_health_mark_once`, `hard_lets_more_strike`.
- **Status: built (2026-12-30).** Keys 7, 0 and H.
- **Done criteria:** **checkpoint 5:** the author fights the boss.

### Phase 23c.4: Close
- **Deliverables:** the perf scene and the gate. After M22 and 23b.5: the latest `main`, the full regression, the mutants and a disk clean-up.
- **The perf scene (2026-12-31):** `tests/perf/scenes/m23-arena.perf.ron` presses `0` for the crowd: perf scenes can now tap keys as play starts (`play: Some((press: ["Digit0"], ..))`).
- **Checkpoints 4 and 5: approved by the author (2026-12-31)** on Linux, all fights and the boss. The boss was hard to handle alone, which the author is fine with.
- **Status: done (2026-12-31).**
  - **Full regression on Linux:** 8,307 tests pass; the 61 that can't run there are the Metal backend's. Every test program that uses the GPU ran on Vulkan with strict validation on the RTX 3090. `m6_no_plugins_unchanged` passes with the arena's scene.
  - **Mutants:** all 31 are caught. One survived at first: no test noticed when an interest's memory outlived the variant that gave it (`whom_an_interest_tracked_is_forgotten_with_the_variant_that_gave_it`).
  - **A crash found on the way, older than M23:** on Vulkan, a program that closed its device and opened another could crash as it ended. Every device now installs the exit hook (`concordia-rhi-vulkan`, `a_second_device_after_the_first_closed_exits_cleanly`).

## Milestone gate (the executable acceptance test: exact command and what it asserts)
`just gate-tests M23c`, then the author's playthrough:
1. A recorded run of the mixed fight and the boss replays exactly at 1 and 8 threads.
2. The runs use every feature in the line-up table, shown by signals.
3. The strike limit is never broken.
4. In a release build on the M3 Pro, a 60 s fight with 50 enemies averages at least 58 fps. **Met at 3c7c0d09 (2026-12-31):** 59.99 fps on mains, 59.9 to 60.0 in every 10 seconds, one gap over 17 ms (25 ms) in 3600 frames; GPU time median 13.6 ms, p95 14.1 ms, at 2560 × 1440.
5. **The author plays it and accepts it.** M23 is done only then.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| **Drawing 50 characters may not fit.** Lamplight uses 15.5–16.2 ms of 16.7 ms on this Mac with far fewer (2026-12-29). | Measured in 23c.0. The arena is lit more simply than Lamplight. If it can't fit, tell the author with numbers and options; don't quietly lower the 50. |
| Combat built here is wanted in the engine later | Keep it in one module with its own tests, so it can be moved. |

## Open questions
None.

## ADRs to write
None planned.
