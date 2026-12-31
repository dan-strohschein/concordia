# M23a: Actor Intelligence, the engine (behavior profiles, choosing positions, groups, richer moves)
Status: **Approved by the author, 2026-12-29**; **done**: 23a.0 to 23a.7 built, checkpoint 1 passed and the gate green on the Mac the same day; M23's full regression passed 2026-12-31 · Depends on: M2 (navigation, crowds, scripts, replay), M4 4.12 (`concordia-ai`) · Detail level: Refined, except where 23a.0 says otherwise · Size: large

> M23 grew out of "Enemy AI, round two" (`later-backlog.md` §14); the author widened it to any actor on 2026-12-29 (D16). It has three parts, done in this order: **M23a the AI and engine changes** (this file), [M23b the editor](M23b-behavior-editor.md) and [M23c the playable arena](M23c-arena.md), which is the acceptance test. ADR block 0300–0319.

## Goal & context
**The engine gives game developers the means to make actors intelligent. The game decides everything else.**

- **Who** is intelligent: an enemy, an ally, a shopkeeper, a dog, a door, or nobody. The engine has no such types.
- **How** an actor behaves: whatever its **behavior profile** says. The engine's job is to run the profile faithfully.
- **What** an action means: the game's scripts. "Attack", "open the shop" and "bark" are only names to the engine.
- **When and where**: scripts can switch an actor's intelligence on or off, or swap its profile, at any moment in play.

A game may have no intelligence at all, or no combat. It may also have hunters that stalk the player, or guards that protect them. All are equal uses of the same tools.

**The test for every feature here:** could a game with no combat use it, and could a game that doesn't want it ignore it? If not, it belongs in the game or the sample.

`concordia-ai` already has behavior trees, a blackboard, utility scoring, sight, hearing, memory and Behavior graphs. It has no teamwork, no way to choose a position and few moves, and a script can't readily change an actor's behaviour during play.

### The author's decisions (2026-12-29)
| # | Decision |
|---|---|
| D1 | **Pressure with limits:** many enemies close in and surround, but only a set number may strike at once. The number is adjustable per game and per enemy type. |
| D2 | About **50** enemies thinking and fighting on screen at 60 fps on the author's Mac (M3 Pro). |
| D3 | Wind-ups, ground warnings, interrupts and boss phases are in M23, but **combat lives in the sample, not the engine** (M23c). The engine has no health, damage or attacks. |
| D4 | A **full** visual behavior tree editor (M23b), not only a live viewer. |
| D5 | Proof is a new public arena. No game-specific port work in M23. |
| D6 | Enemies **and allies** use the same AI. (Widened by D16 to any actor; ready-made daily routines for townsfolk stay out.) |
| D7 | Difficulty can make enemies **smarter**, adjustable per game. (Through D16 this is a profile's **variants**, which a game may use for any reason.) |
| D8 | Three parts, in order: AI and engine, editor, arena. |
| D9 | A new kind of actor is a small file, its **behavior profile**, that points to a **shared brain**. |
| D10 | Arena art is simple first, then dressed with original models. |
| D11 | A **bare test room** in M23a, so the author can see the behaviour early. |
| D12 | Alerting is a **shout** to those in earshot, answered after a short, varied delay. Range is per kind. |
| D13 | **Ready for co-op** (several targets, strike limits per target), but tested with one player. |
| D14 | Arena line-up: swarmer, brute, archer, caller, an allied guard and a three-phase boss. |
| D15 | Passing work may be merged freely. Between 8 am and 10:30 pm, questions and assumptions go to the author, with a recommendation. |
| D16 | **The concept above.** The engine provides intelligence for any actor; the game's profiles and scripts choose who, how, what, when and where, or none at all. |

### Gaps found in the code while planning
These aren't in the backlog. 23a.1 closes them first, because everything else needs them.
| # | Gap | Where |
|---|---|---|
| G1 | **Enemies that appear during play never think.** Trees are loaded, and `ai.Blackboard` and `ai.BtState` added, only when play starts. Waves and summoned allies need this. | `AiModule::start_play_in`, `crates/concordia-ai/src/module.rs` |
| G2 | **Chasing goes to where the target was.** `MoveTo` sets its goal once, when it starts, and never follows a moving entity. | `EngineHost::start` / `update`, `src/engine.rs` |
| G3 | **A brain can't wait for a game's own action.** `CastSkill` succeeds at once and a host-defined task always fails, so a brain can't tell when an attack ends or is interrupted. | `EngineHost`, `src/engine.rs` |
| G4 | **Turning is instant.** `FaceTarget` snaps the rotation in one tick, so nobody can get behind a slow actor. | `EngineHost::start`, `src/engine.rs` |
| G5 | **An actor can care about only one thing.** The strongest memory fills the one `target` key, so it can't protect someone *and* watch a threat. By default it notices only other sides. | `to_blackboard`, `hostile`, `src/perception.rs` |
| G6 | **Behaviour can't be changed in play.** There's no switch to turn a brain off, and a swapped tree isn't loaded. | `Brain`, `src/engine.rs`; `src/module.rs` |

## Scope / Non-goals
**In scope**
- G1–G6.
- Behavior profiles with variants, position queries, groups, turn-taking, calls, richer moves, and utility selectors in Behavior graphs.
- Engine API methods, MCP tools, debug layers and agent docs for all of it.
- The test room.

**Not in scope**
- Health, damage, resistances, knockback, attack timing and ground warnings: the sample's (D3).
- Any editor UI: M23b.
- Rules about who may hurt whom: always the game's.
- Ready-made daily routines or crowds for townsfolk. A game can build them from these parts.
- Networked play (D13) and machine-learned behaviour.

## Dependencies (what must already exist, from which milestone)
- **M2:** `NavMesh` queries (`nearest_point_within`, `path`, `raycast`), `NavAgent`, `CrowdAgent` steering, physics rays, scripts, replay.
- **M4 4.12:** all of `concordia-ai`.
- **M19** can finish in parallel. Of the files its open PR #683 changes (checked 2026-12-29), none are in `concordia-ai` and one is in `concordia-runtime`.
- **M22** isn't needed. Its co-op sample can use this AI later.

## Crates, modules & directories (created / touched)
- `crates/concordia-ai`: new modules `profile`, `query`, `group`, `turns`, `call`; changes to `bt`, `engine`, `module`, `perception`, `behavior_graph`.
- `crates/concordia-graph`: the `behavior.*` node library.
- `crates/concordia-runtime`: `[ai]` settings.
- `crates/concordia-mcp`, `.claude/` agent files, `docs/guides/ai.md`.
- `examples/m23-arena`: the project; M23a adds only `scenes/test_room.scene.ron`.

## Rules every step keeps
- **No hidden behaviour.** Anything an actor does by itself is a profile setting with a written default, and can be switched off. No type, method or node is named after enemies or combat.
- **Unused means free.** Without `[ai]`, no AI processor is added and no AI component is stored.
- Results never depend on the thread count, and replays stay exact. New randomness comes only from `SimRng`.
- The world changes only through commands and signals.
- Work is time-sliced with a fixed budget **counted in items, never in milliseconds**, or replays would differ between machines.
- Every feature reaches agents first: an API method, an MCP tool within its role's budget, and a guide entry.
- **How it's built** (the author's standing order, 2026-12-11): build a step, then write its new tests, run only the new and directly affected ones, and leave the full regression to the end of M23.

## Phases
### Phase 23a.0: ADRs and spikes
- **Objective:** settle the formats before code depends on them.
- **Deliverables:** ADR-0300 to 0303 as Proposed; a spike of the profile format with six actors written out by hand: the arena's four kinds, its guard, and the peaceful animal.
- **Done criteria:** the author has approved this plan.
- **Status: done (2026-12-29).** The profiles load with the engine's own reader (`crates/concordia-ai/tests/profiles/`). The author settled four points: variants stack; a script's setting beats profile and variants until cleared; an actor switched back on keeps its facts but decides afresh; by default one that loses sight goes to the last place seen, then stops (ADR-0303).

### Phase 23a.1: Foundations (G1–G6)
- **Objective:** scripts control who thinks and when; brains work for entities that appear in play, follow moving targets, and wait for a game's own actions.
- **Deliverables:**
  - Brains, blackboards and memory are set up for entities spawned in play. Trees a profile or `[ai] preload` names are loaded at play start, so no spawn reads a file.
  - `MoveTo` gains `follow`: it re-aims when the target has moved past the arrival distance.
  - **`Act { action, target_key }`**, a task the game carries out. It raises `ai.ActStarted`, runs until the game answers `ai.ActDone { success }`, and raises `ai.ActAborted` when the tree drops it. A time limit guards against a game that never answers.
  - `FaceTarget` gains a turn speed; the default keeps today's snap.
  - **On, off and swap:** a script can switch an actor's intelligence off and on, or give it another profile. Switching off stops its current task, clears its walking goal and gives back any turn it holds. A swap keeps blackboard values whose name and type match.
  - **Interests:** a profile names what the actor tracks and why, such as `threat`, `ward` or `food`. Each has its own sides and rule for choosing, and fills its own blackboard key. The old `target` key keeps working.
  - Scripts can read and write an actor's blackboard, so a game may tell an actor anything, including where the player is.
- **Tests:**
  - `a_brain_spawned_in_play_thinks_on_its_next_turn`
  - `move_to_follows_a_target_that_moves`
  - `an_act_waits_for_the_games_answer`, `an_unanswered_act_fails_at_its_limit`, `dropping_an_act_tells_the_game_once`
  - `turning_takes_as_long_as_its_speed_says`
  - `an_actor_switched_off_stops_and_keeps_nothing_running`, `a_swapped_profile_runs_on_the_next_turn`
  - `an_actor_tracks_a_ward_and_a_threat_at_once`
  - `a_project_without_ai_adds_no_ai_work`
  - Existing Lamplight and replay tests pass unchanged.
- **As built (2026-12-29):**
  - The new state is in new components (`ai.Agent`, `ai.Interests`, `ai.Acting`), because replays hash every field of the old ones.
  - `ai.Agent` holds only `enabled` so far, and a swap is a new `ai.Brain.tree`. 23a.6 adds `profile`, `variants` and `overrides` to `ai.Agent`.
  - A script tells an actor something with the signal `ai.Tell { key, value }`, which checks the key and its type.
  - A `follow` that loses its target waits at the last sensed place until its memory fades, then fails (the author's default for lost sight). The other choices come with 23a.6.
  - `[ai]` gained `preload`, and `sight_per_tick`, which the guide listed but the manifest refused.

### Phase 23a.2: Position queries
- **Objective:** a brain can ask "where should I stand?"
- **Deliverables:**
  - A `.query.ron` file: one **generator** (ring, grid, navmesh points, points out of sight of something), then **filters** and **scores** (distance, line of sight, path length, angle to the target's facing, distance from group members).
  - A `FindPosition { query, key }` task, and an `ai.query` processor that works through a fixed number of points a tick.
  - `ai.query_run` (MCP): run a query once and return every point with its scores and the reason it was dropped.
- **Tests:**
  - `each_generator_makes_its_hand_computed_points`
  - `a_flank_query_lands_beside_the_target`, `a_cover_query_breaks_line_of_sight`
  - `unreachable_points_are_dropped`
  - `queries_give_the_same_answer_at_1_and_8_threads`
  - `a_query_over_budget_finishes_on_a_later_tick`
- **As built (2026-12-29):** the measure "distance from group members" waits for groups, so it moves to 23a.3. A query names the blackboard keys it is about, so `FindPosition` needs no target of its own. Budget: `[ai] query_points_per_tick`, default 256 (unmeasured until 23a.7).

### Phase 23a.3: Groups, turn-taking and calls
- **Objective:** actors can act together. D1, D12 and D13 are what the arena does with it.
- **Deliverables:**
  - `ai.Group` with a shared blackboard and roles, for actors placed together, or gathered by a script or a call.
  - **Turn-taking:** a `TakeTurn { pool, cost }` decorator. A pool is a named limit on any entity: who may strike the player, who may talk to them, who may sit on a bench. A turn returns when the branch ends, its holder dies, despawns or is switched off, or it times out. What an actor does while waiting is its own branch of the tree.
  - **Places around something:** spots shared out so nobody crosses the circle to reach theirs. It serves a pack around the player as well as a crowd around a fire.
  - The position-query measure "distance from the nearest group member" (from 23a.2).
  - `Call { topic }` and `ai.Called`: heard within the profile's range, answered after a seeded delay, if the profile answers that topic. "Help" and "dinner" are the same to the engine. Whether hearers pass it on is a setting, off by default.
- **Tests:**
  - `no_more_than_the_limit_hold_turns_in_a_pool`
  - `a_dead_despawned_or_switched_off_holder_gives_its_turn_back`
  - `pools_on_two_entities_are_separate`
  - `with_fair_turns_every_waiter_gets_one_in_the_end`
  - `a_waiting_actor_keeps_doing_its_other_branch_until_its_turn_comes`
  - `a_call_reaches_only_those_in_range_who_answer_its_topic`, `a_call_does_not_chain_by_default`

- **In two PRs:** (a) turn-taking, done 2026-12-29; (b) groups, places around something, calls, and the group measure, done 2026-12-29. The author settled what the plan left open: members share only what they choose to; each role says whether it passes on or stays vacant; calls pass through walls; an answer tells where the caller last saw them.

### Phase 23a.4: Richer moves
- **Objective:** common ways to move that any actor may use.
- **Deliverables:** `Strafe`, `KeepDistance`, `Dodge`, `Flee`, `Patrol`, `Wander`, `Investigate` (go to a place and look around) and `StayNear` (an actor or a place). Each is a `TaskKind`, an engine task and a `behavior.*` node. `Dodge` reads a danger area the game raises as `ai.Danger`; the engine doesn't know what causes it.
- **Tests:** one per move against hand-computed motion, `a_move_stopped_midway_leaves_no_goal_behind`, and `dodging_leaves_the_danger_area_by_the_short_side`.
- **As built (2026-12-29):** also `ai.Moves` (speeds, turning, reaction), `MoveTo`'s `pace`, `ai.Route`, and `ai.face`. The author chose: actors with `ai.Moves` face where they walk, with an off switch; a quarter-second reaction; a cornered flight fails.

### Phase 23a.5: Scoring in Behavior graphs
- **Objective:** everything a brain can do can be written as a graph, which M23b edits.
- **Deliverables:**
  - Any number of children (today a node has four: `child0`–`child3`).
  - Utility selectors, options and curves as nodes, and scores from a Function graph.
  - `ai.convert`: `.bt.ron` to `.graph.ron`, checked to compile back to the same tree.
- **Tests:** `every_node_kind_round_trips_through_a_graph`, `a_function_graph_scores_an_option`, `old_four_child_graphs_still_load`.
- **As built (2026-12-29):** options are `behavior.option` nodes whose factors link from curve nodes; a curve can read a Function graph. The existing graph tests cover four-child graphs. `behavior.custom` and clearing a key (`behavior.set_key` without a value) were missing from graphs and are there now. **For M23b:** the editor draws only the pins `exec_out` and `inputs` list, so it must also draw numbered ones (`more_exec_out`, `more_inputs`).

### Phase 23a.6: Behavior profiles and variants
- **Objective:** D7, D9 and D16. The profile is the one place a developer says how an actor behaves.
- **Deliverables:**
  - `.profile.ron`: shared brain, side, speeds, senses, interests, call topics and range, roles, blackboard overrides, and a list of actions with range band, weight and cooldown. Actions are only names; the game gives them meaning (D3).
  - **Settings with defaults, not engine rules:** whether and when to give up a chase, whether to search for something lost from sight, and whether to pass calls on. How waiters for a turn are ordered is set on the pool, not on each waiter (ADR-0300). Each can be switched off.
  - `ai.Agent { profile }`, which fills in the entity's AI components. A value set on the entity wins over the profile.
  - **Variants:** named changes to a profile, such as `hard`, `night` or `frightened`: limits, delays, senses, and which actions and branches are available. Scripts choose the variant for one actor or for all, in play. Difficulty is one use.
  - `ai.profile_check` (MCP): unknown actions, an action range longer than sight, a missing brain.
- **Tests:** `a_profile_fills_only_what_the_entity_leaves_out`, `two_kinds_share_one_brain`, `a_variant_changes_a_limit_in_play`, `every_default_behaviour_can_be_switched_off`, `profile_check_names_each_mistake`.
- **As built, part 1 (2026-12-29):** profiles, stacked variants, `ai.Variants` for everyone, overrides, live edits in development, `ai.profile_check`, and settings with their layer in `ai.inspect`. Roles are left to groups. 
- **As built, part 2 (2026-12-29):** the task `UseAction` draws among a profile's actions, waits for turns and can walk into range. `lost_sight` and `give_up` guide every follower, with a rest after giving up. `ai.Home` and the key `home`. Tests: `tests/choices.rs`.

### Phase 23a.7: Seeing it, and the test room
- **Objective:** D11, and enough debug data for M23b.
- **Deliverables:**
  - Debug layers for sight cones, hearing, memory, turns, places and query points. They use the engine's existing debug layers, as `navmesh` does, so they need no renderer changes.
  - `ai.history`: an agent's last few seconds of decisions, scores and stop reasons, read **without** stepping the game (`ai.trace` steps it, so it can't watch live play).
  - `test_room.scene.ron`: plain shapes and no combat. Keys spawn each kind, an ally or 50 at once, and switch intelligence off and on. `Act` is answered by a stub that only waits.
  - **A peaceful actor** in the test room: an animal that wanders, follows the player and runs from loud noises. It is built from a profile alone, with no engine code of its own.
  - `docs/guides/ai.md` and the crate's `AGENTS.md`.
- **Tests:** `history_reads_do_not_change_the_world_hash`, `the_test_room_replays_exactly_at_1_and_8_threads`.
- **In two PRs:** (a) `ai.history`, five debug layers (`ai_senses`, `ai_memory`, `ai_turns`, `ai_places`, `ai_queries`) and `concordia run --scene`/`--debug-layers` (F3 hides them), done 2026-12-29; (b) the test room, a small project of its own (`examples/m23-test-room`, `just test-room`), built 2026-12-29. The author chose for it: a high camera and one behind the shoulder, switched with a key; a strike flashes and nudges the player; the drawings start on. Building it showed two things: 38 actors don't fit on one circle, so the pack's brain has an inner one behind a turn pool and an outer one; and `ai.profile_check` missed a broken position query, which it now names.
- **Done criteria:** **checkpoint 1:** the author walks around the test room. **Passed 2026-12-29:** the author tried every option, and the actors behaved as expected.

## Milestone gate (the executable acceptance test: exact command and what it asserts)
`just gate-tests M23a`:
1. A scripted test-room session shows, from what the actors do and `ai.history`, a pack surrounding, taking turns, flanking, calling and fleeing, an ally guarding, and the animal wandering, following and running from a noise.
2. A turn limit is never broken over 60 s with 50 actors.
3. The session replays exactly at 1 and 8 threads.
4. A project without `[ai]` runs no AI processor and stores no AI component.
5. No public type, method or node added by M23a is named after enemies or combat.
6. Report only: AI time per tick with 50 actors in a release build on the M3 Pro. The target is **2 ms** of the 16.7 ms frame; it's a planning figure to be corrected by the first measurement.

**Results (2026-12-29, `tests/gates/m23a_actors.rs`):** items 1 to 5 pass. Item 6: the AI takes a median of **1.41 ms** a tick (99th percentile 1.56 ms) with 50 actors, on 8 threads and on battery; shared waves count whole, so this errs high. The rest of the tick wasn't measured on its own.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Turn-taking makes a pack look polite, waiting in a ring | The sample brains circle, feint and close gaps while they wait. Checkpoint 1 exists to judge this. |
| General tools are harder to pick up than ready-made enemies | The guide opens with whole example profiles to copy: a hunter, a guard, an animal. |
| 50 actors cost too much | Sight rays run one after another today, and each perceiver checks every entity with a transform. Measure in 23a.7; use the crowd's grid to find neighbours if needed. |
| Without combat, the test room misleads | It judges movement only. Fights are judged in M23c, and M23c may send changes back here. |
| Two sessions share one Mac | One heavy job at a time. AI builds pause when M19 needs measurements. |

## Open questions
Two technical choices, each with a recommendation. Approval of this plan settles them. Earlier questions about giving up a chase, searching, waiting for a turn and hurting each other are gone: giving up and searching are profile settings (23a.6), the order of waiting is the pool's (ADR-0300), and the last is the game's.
| # | Question | Recommendation |
|---|---|---|
| T1 | Which file does the visual editor edit: `.graph.ron` or `.bt.ron`? | **Decided 2026-12-29:** `.graph.ron`. It already has node names, positions and undo. `.bt.ron` keeps working and can be converted. |
| T2 | Are debug drawings available in a shipped game? | **Decided 2026-12-29:** no, only in development builds. |

## ADRs to write
Block 0300–0319 (unused in the registry until now):
- **0300** the concept (D16), and groups, turn-taking and calls
- **0301** position queries: format and time-slicing
- **0302** game actions (`Act`) and why combat stays out of the engine
- **0303** behavior profiles and variants
- **0304** the behavior tree editor (M23b)

## Effort estimate
Steps by size: 23a.0 small; 23a.1 large; 23a.2 large; 23a.3 large; 23a.4 medium; 23a.5 medium; 23a.6 medium; 23a.7 medium. 23a.2, 23a.4 and 23a.5 can run in parallel once 23a.1 is merged.

## References (clean room)
Public talks, papers and documentation only; no engine source.
- Dawe, "Beyond the Kung-Fu Circle" (*Game AI Pro*, 2013), for turn-taking.
- Zielinski, "Asking the Environment Smart Questions", and Jack, "Tactical Position Selection" (*Game AI Pro*, 2013), for position queries.
- Unreal's public documentation on behavior trees and environment queries, for terms and expectations.
