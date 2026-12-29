# M23c: Actor Intelligence, the playable arena
Status: Planned (author decision, 2026-12-29) · Depends on: M23a, M23b, M11 (particles), M16 (post), M19 (packaging, for the final build) · Detail level: Outline; refined at 23c.0 · Size: large

> Part three of M23 and its acceptance test. The author's decisions (D1–D16) are in [M23a](M23a-actor-intelligence.md).

## Goal & context
A small, original combat arena that a person enjoys playing and that uses every new AI feature at least once. It is **one example** of what a developer can build. A fight is the hardest test of these tools, not their only purpose; M23a's test room covers a peaceful actor. **All combat is written here, not in the engine** (D3): health, damage, wind-ups, ground warnings, interrupts and boss phases.

It has its own setting and names. Nothing in it comes from the reference port.

## Scope / Non-goals
**In scope:** one arena, the player with a few attacks and a dodge, the line-up below, waves, a boss, difficulty levels, sound, and simple art that is dressed later (D10).
**Not in scope:** loot, levelling, saving, networked play, and a reusable combat library. If the sample's combat proves useful, moving it into the engine is a separate decision.

### The line-up (D14)
| Who | How it fights | What it proves |
|---|---|---|
| Swarmer | Many, weak; surrounds and strikes in turn | Turn-taking, shared places |
| Brute | Slow, heavy blows with a long wind-up and a warning on the ground; can be interrupted | `Act`, turn speed, turn cost |
| Archer | Keeps its distance, uses cover, sidesteps | Queries, `KeepDistance`, `Strafe`, `Dodge` |
| Caller | Shouts for help, then flees | Calls, `Flee`, actors spawned in play |
| Guard | Fights beside the player | Two interests at once, `StayNear`, separate groups |
| Boss | Three phases that change its moves as its health falls | Utility scoring, variants, the blackboard |

## Dependencies (what must already exist, from which milestone)
- **M23a** and **M23b**. The brains are built with the editor where that is practical, which tests the editor too.
- Ground warnings use the engine's existing decal materials, or flat shapes if decals prove too costly. 23c.0 measures both.

## Crates, modules & directories (created / touched)
- `examples/m23-arena/`: scenes, profiles, brains, queries, rules script, art.
- `tests/integration/m23_arena.rs`, `tests/replays/`, `tests/perf/scenes/m23-arena.perf.ron`.

## Phases
### Phase 23c.0: Refine
- **Deliverables:** the arena's theme, controls, player moves and boss phases, each asked of the author with a recommendation (D15); a first measurement of 50 animated characters on the M3 Pro.
- **Done criteria:** the author has answered.

### Phase 23c.1: The rules of combat
- **Deliverables:** health, damage, hits, wind-up, strike, recovery, interrupts, ground warnings and `ai.Danger`, in the sample's script.
- **Tests:** `a_warning_shows_before_every_heavy_strike`, `leaving_the_warning_area_avoids_the_hit`, `an_interrupt_during_the_wind_up_stops_the_strike`, `the_guard_and_player_cannot_hurt_each_other`.

### Phase 23c.2: The four kinds and the guard
- **Deliverables:** profiles, brains, tinted existing characters, one encounter per kind and one mixed.
- **Done criteria:** **checkpoint 4:** the author plays the group fights.

### Phase 23c.3: Waves, difficulty and the boss
- **Deliverables:** waves up to 50, at least three difficulty levels, and the boss with three phases.
- **Tests:** `each_phase_starts_at_its_health_mark_once`, `harder_levels_let_more_strike`.
- **Done criteria:** **checkpoint 5:** the author fights the boss.

### Phase 23c.4: Dress it
- **Deliverables:** original models, animations, particles and sound, made through the Blender bridge, only after the fights feel right.

### Phase 23c.5: Speed and close
- **Deliverables:** the perf scene, a packaged Mac build, goldens, the full regression and a disk clean-up.

## Milestone gate (the executable acceptance test: exact command and what it asserts)
`just gate-tests M23c`, then the author's playthrough:
1. A recorded run beats every wave and the boss, and replays exactly at 1 and 8 threads.
2. The run uses every feature in the line-up table, shown by signals.
3. The strike limit is never broken.
4. In a packaged build on the M3 Pro, at the quality its first launch chooses, a 60 s fight with 50 enemies averages at least 58 fps.
5. **The author plays it through and accepts it.** M23 is done only then.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| **Drawing 50 characters may not fit.** Lamplight uses 15.5–16.2 ms of 16.7 ms on this Mac with far fewer (2026-12-29). | Measure in 23c.0, before any art. The arena is lit more simply than Lamplight. If it can't fit, tell the author with numbers and options; don't quietly lower the 50. |
| Fights feel wrong late | Checkpoints 4 and 5 come before the art. |
| Combat built here is wanted in the engine later | Keep it in one module with its own tests, so it can be moved. |

## Open questions
Asked at 23c.0: theme, controls (mouse or gamepad first), the player's moves, and the boss's three phases.

## ADRs to write
None planned.

## Effort estimate
23c.0 small; 23c.1 medium; 23c.2 large; 23c.3 large; 23c.4 large; 23c.5 medium. The author's checkpoints set the pace.
