# M23a: Enemy AI, the engine (choosing positions, group fights, richer moves, enemy cards)
Status: Planned (author decisions, 2026-12-29); **awaiting the author's approval of T1–T6** · Depends on: M2 (navigation, crowds, scripts, replay), M4 4.12 (`concordia-ai`) · Detail level: Refined, except where 23a.0 says otherwise · Size: large

> M23 is "Enemy AI, round two" (`later-backlog.md` §14). It has three parts, done in this order: **M23a the AI and engine changes** (this file), [M23b the editor](M23b-behavior-editor.md) and [M23c the playable arena](M23c-arena.md), which is the acceptance test. ADR block 0300–0319.

## Goal & context
Enemies that fight as a group. About 50 of them surround the player, take turns striking, look for good positions, call for help and flee, and the same brains drive allies.

`concordia-ai` already has behavior trees, a blackboard, utility scoring, sight, hearing, memory and Behavior graphs. It has no teamwork, no way to choose a position, and few moves.

### The author's decisions (2026-12-29)
| # | Decision |
|---|---|
| D1 | **Pressure with limits:** many enemies close in and surround, but only a set number may strike at once. The number is adjustable per game and per enemy type. |
| D2 | About **50** enemies thinking and fighting on screen at 60 fps on the author's Mac (M3 Pro). |
| D3 | Wind-ups, ground warnings, interrupts and boss phases are in M23, but **combat lives in the sample, not the engine** (M23c). The engine has no health, damage or attacks. |
| D4 | A **full** visual behavior tree editor (M23b), not only a live viewer. |
| D5 | Proof is a new public arena. No game-specific port work in M23. |
| D6 | Enemies **and allies** use the same AI. Peaceful characters are out of scope. |
| D7 | Difficulty can make enemies **smarter**, adjustable per game. |
| D8 | Three parts, in order: AI and engine, editor, arena. |
| D9 | A new enemy kind is a **card** (a small file) that points to a **shared brain**. |
| D10 | Arena art is simple first, then dressed with original models. |
| D11 | A **bare test room** in M23a, so the author can see the behaviour early. |
| D12 | Alerting is a **shout** to those in earshot, answered after a short, varied delay. Range is per kind. |
| D13 | **Ready for co-op** (several targets, strike limits per target), but tested with one player. |
| D14 | Arena line-up: swarmer, brute, archer, caller, an allied guard and a three-phase boss. |
| D15 | Passing work may be merged freely. Between 8 am and 10:30 pm, questions and assumptions go to the author, with a recommendation. |

### Gaps found in the code while planning
These aren't in the backlog. 23a.1 closes them first, because everything else needs them.
| # | Gap | Where |
|---|---|---|
| G1 | **Enemies that appear during play never think.** Trees are loaded, and `ai.Blackboard` and `ai.BtState` added, only when play starts. Waves and summoned allies need this. | `AiModule::start_play_in`, `crates/concordia-ai/src/module.rs` |
| G2 | **Chasing goes to where the target was.** `MoveTo` sets its goal once, when it starts, and never follows a moving entity. | `EngineHost::start` / `update`, `src/engine.rs` |
| G3 | **A brain can't wait for a game's own action.** `CastSkill` succeeds at once and a host-defined task always fails, so a brain can't tell when an attack ends or is interrupted. | `EngineHost`, `src/engine.rs` |
| G4 | **Turning is instant.** `FaceTarget` snaps the rotation in one tick, so nobody can get behind a slow enemy. | `EngineHost::start`, `src/engine.rs` |

## Scope / Non-goals
**In scope**
- G1–G4.
- Position queries, squads, strike limits, shouts, richer moves, utility selectors in Behavior graphs, enemy cards and difficulty rows.
- Engine API methods, MCP tools, debug layers and agent docs for all of it.
- The test room.

**Not in scope**
- Health, damage, resistances, knockback, attack timing and ground warnings: the sample's (D3).
- Any editor UI: M23b.
- Peaceful characters' routines (D6), networked play (D13), and machine-learned behaviour.

## Dependencies (what must already exist, from which milestone)
- **M2:** `NavMesh` queries (`nearest_point_within`, `path`, `raycast`), `NavAgent`, `CrowdAgent` steering, physics rays, scripts, replay.
- **M4 4.12:** all of `concordia-ai`.
- **M19** can finish in parallel. Of the files its open PR #683 changes (checked 2026-12-29), none are in `concordia-ai` and one is in `concordia-runtime`.
- **M22** isn't needed. Its co-op sample can use this AI later.

## Crates, modules & directories (created / touched)
- `crates/concordia-ai`: new modules `query`, `squad`, `shout`, `card`, `difficulty`; changes to `bt`, `engine`, `module`, `perception`, `behavior_graph`.
- `crates/concordia-graph`: the `behavior.*` node library.
- `crates/concordia-runtime`: `[ai]` settings.
- `crates/concordia-mcp`, `.claude/` agent files, `docs/guides/ai.md`.
- `examples/m23-arena`: the project; M23a adds only `scenes/test_room.scene.ron`.

## Rules every step keeps
- Results never depend on the thread count, and replays stay exact. New randomness comes only from `SimRng`.
- The world changes only through commands and signals.
- Work is time-sliced with a fixed budget **counted in items, never in milliseconds**, or replays would differ between machines.
- Every feature reaches agents first: an API method, an MCP tool within its role's budget, and a guide entry.
- **How it's built** (the author's standing order, 2026-12-11): build a step, then write its new tests, run only the new and directly affected ones, and leave the full regression to the end of M23.

## Phases
### Phase 23a.0: ADRs and spikes
- **Objective:** settle the formats before code depends on them.
- **Deliverables:** ADR-0300 to 0303 as Proposed; a spike of the card format with the four kinds and the guard written out by hand.
- **Done criteria:** the author has approved T1–T6.

### Phase 23a.1: Foundations (G1–G4)
- **Objective:** brains work for entities that appear in play, follow moving targets, and wait for a game's own actions.
- **Deliverables:**
  - Brains, blackboards and memory are set up for entities spawned in play. Trees a card or `[ai] preload` names are loaded at play start, so no spawn reads a file.
  - `MoveTo` gains `follow`: it re-aims when the target has moved past the arrival distance.
  - **`Act { action, target_key }`**, a task the game carries out. It raises `ai.ActStarted`, runs until the game answers `ai.ActDone { success }`, and raises `ai.ActAborted` when the tree drops it. A time limit guards against a game that never answers.
  - `FaceTarget` gains a turn speed; the default keeps today's snap.
- **Tests:**
  - `a_brain_spawned_in_play_thinks_on_its_next_turn`
  - `move_to_follows_a_target_that_moves`
  - `an_act_waits_for_the_games_answer`, `an_unanswered_act_fails_at_its_limit`, `dropping_an_act_tells_the_game_once`
  - `turning_takes_as_long_as_its_speed_says`
  - Existing Lamplight and replay tests pass unchanged.

### Phase 23a.2: Position queries
- **Objective:** a brain can ask "where should I stand?"
- **Deliverables:**
  - A `.query.ron` file: one **generator** (ring, grid, navmesh points, points behind cover), then **filters** and **scores** (distance, line of sight, path length, angle to the target's facing, distance from squad mates).
  - A `FindPosition { query, key }` task, and an `ai.query` processor that works through a fixed number of points a tick.
  - `ai.query_run` (MCP): run a query once and return every point with its scores and the reason it was dropped.
- **Tests:**
  - `each_generator_makes_its_hand_computed_points`
  - `a_flank_query_lands_beside_the_target`, `a_cover_query_breaks_line_of_sight`
  - `unreachable_points_are_dropped`
  - `queries_give_the_same_answer_at_1_and_8_threads`
  - `a_query_over_budget_finishes_on_a_later_tick`

### Phase 23a.3: Squads, strike limits and shouts
- **Objective:** D1, D12 and D13.
- **Deliverables:**
  - `ai.Squad` with a shared blackboard and roles, for groups placed together or formed by a shout.
  - **Strike permits:** a `TakePermit` decorator. Each target has a pool; heavy attacks cost more; a permit returns when the branch ends, the holder dies or despawns, or it times out. Waiting enemies circle and close gaps instead of standing still.
  - **Surround slots:** places around a target, shared out so nobody crosses the ring to reach theirs.
  - `Shout` and `ai.Alert`: heard within the kind's range, answered after a seeded delay. A shout isn't repeated by those who heard it.
  - Target choice between several hostiles, with some stickiness.
- **Tests:**
  - `no_more_than_the_limit_strike_one_target`
  - `a_dead_or_despawned_holder_gives_its_permit_back`
  - `two_targets_have_separate_limits`
  - `every_waiting_enemy_strikes_in_the_end`
  - `a_shout_reaches_only_those_in_earshot_after_their_delay`, `a_shout_does_not_chain`
  - `an_allied_guard_and_an_enemy_use_separate_squads`

### Phase 23a.4: Richer moves
- **Objective:** the moves the line-up needs.
- **Deliverables:** `Strafe`, `KeepDistance`, `Dodge`, `Flee`, `Patrol`, `Investigate` (go to a noise and look around) and `Guard` (stay near an ally or a place). Each is a `TaskKind`, an engine task and a `behavior.*` node. `Dodge` reads a danger area the game raises as `ai.Danger`; the engine doesn't know what causes it.
- **Tests:** one per move against hand-computed motion, `a_move_stopped_midway_leaves_no_goal_behind`, and `dodging_leaves_the_danger_area_by_the_short_side`.

### Phase 23a.5: Scoring in Behavior graphs
- **Objective:** everything a brain can do can be written as a graph, which M23b edits.
- **Deliverables:**
  - Any number of children (today a node has four: `child0`–`child3`).
  - Utility selectors, options and curves as nodes, and scores from a Function graph.
  - `ai.convert`: `.bt.ron` to `.graph.ron`, checked to compile back to the same tree.
- **Tests:** `every_node_kind_round_trips_through_a_graph`, `a_function_graph_scores_an_option`, `old_four_child_graphs_still_load`.

### Phase 23a.6: Enemy cards and difficulty
- **Objective:** D7 and D9.
- **Deliverables:**
  - `.agent.ron` cards: shared brain, side, speeds, senses, shout range, role, permit cost, blackboard overrides, and a list of actions with range band, weight and cooldown. Actions are only names; the game gives them meaning (D3).
  - `ai.Agent { card }`, which fills in the entity's AI components. A value set on the entity wins over the card.
  - Difficulty rows in the card and `[ai]`: strike limit, reaction delay, shout range, and which actions and branches are unlocked. The game sets the level while playing.
  - `ai.card_check` (MCP): unknown actions, an action range longer than sight, a missing brain.
- **Tests:** `a_card_fills_only_what_the_entity_leaves_out`, `two_kinds_share_one_brain`, `difficulty_changes_the_strike_limit_in_play`, `card_check_names_each_mistake`.

### Phase 23a.7: Seeing it, and the test room
- **Objective:** D11, and enough debug data for M23b.
- **Deliverables:**
  - Debug layers for sight cones, hearing, memory, permits, surround slots and query points. They use the engine's existing debug layers, as `navmesh` does, so they need no renderer changes.
  - `ai.history`: an agent's last few seconds of decisions, scores and stop reasons, read **without** stepping the game (`ai.trace` steps it, so it can't watch live play).
  - `test_room.scene.ron`: plain shapes and no combat. Keys spawn each kind, an ally or 50 at once. `Act` is answered by a stub that only waits.
  - `docs/guides/ai.md` and the crate's `AGENTS.md`.
- **Tests:** `history_reads_do_not_change_the_world_hash`, `the_test_room_replays_exactly_at_1_and_8_threads`.
- **Done criteria:** **checkpoint 1:** the author walks around the test room.

## Milestone gate (the executable acceptance test: exact command and what it asserts)
`just gate-tests M23a`:
1. A scripted test-room session shows, from signals, enemies surrounding, taking turns, flanking, shouting, fleeing and an ally guarding.
2. The strike limit is never broken over 60 s with 50 enemies.
3. The session replays exactly at 1 and 8 threads.
4. Report only: AI time per tick with 50 enemies in a release build on the M3 Pro. The target is **2 ms** of the 16.7 ms frame; it's a planning figure to be corrected by the first measurement.

Then checkpoint 1.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Permits make enemies look polite, waiting in a ring | Waiting enemies circle, feint and close gaps. Checkpoint 1 exists to judge this. |
| 50 enemies cost too much | Sight rays run one after another today, and each perceiver checks every entity with a transform. Measure in 23a.7; use the crowd's grid to find neighbours if needed. |
| Without combat, the test room misleads | It judges movement only. Fights are judged in M23c, and M23c may send changes back here. |
| Two sessions share one Mac | One heavy job at a time. AI builds pause when M19 needs measurements. |

## Open questions
Technical choices the author hasn't been asked about. Each has a recommendation, and approval of this plan settles them.
| # | Question | Recommendation |
|---|---|---|
| T1 | Which file does the visual editor edit: `.graph.ron` or `.bt.ron`? | `.graph.ron`. It already has node names, positions and undo. `.bt.ron` keeps working and can be converted. |
| T2 | What happens to someone waiting too long for a permit? | They get the next one, so nobody waits for ever. |
| T3 | Can enemies hurt each other? | Not by default. Each game decides, since damage is the game's. |
| T4 | Do enemies give up the chase? | Yes, at a distance set on the card, then they walk home. Off for the boss. |
| T5 | Do enemies know where you are when they can't see you? | No. They go to where they last saw or heard you and search. |
| T6 | Does the player see debug drawings in a shipped game? | No. They're only in development builds. |

## ADRs to write
Block 0300–0319 (unused in the registry until now):
- **0300** group fights: squads, strike permits and shouts
- **0301** position queries: format and time-slicing
- **0302** game actions (`Act`) and why combat stays out of the engine
- **0303** agent cards and difficulty
- **0304** the behavior tree editor (M23b)

## Effort estimate
Steps by size: 23a.0 small; 23a.1 medium; 23a.2 large; 23a.3 large; 23a.4 medium; 23a.5 medium; 23a.6 medium; 23a.7 medium. 23a.2, 23a.4 and 23a.5 can run in parallel once 23a.1 is merged.

## References (clean room)
Public talks, papers and documentation only; no engine source.
- Dawe, "Beyond the Kung-Fu Circle" (*Game AI Pro*, 2013), for strike permits.
- Zielinski, "Asking the Environment Smart Questions", and Jack, "Tactical Position Selection" (*Game AI Pro*, 2013), for position queries.
- Unreal's public documentation on behavior trees and environment queries, for terms and expectations.
