# concordia-ai: agent guide

## Purpose
Runtime AI that needs no LLM (M4 4.12): a typed blackboard, event-driven behavior trees in a flat array, utility scoring; then (4.12b–e) the engine module, perception, an opt-in LLM seam, and Behavior/Utility graphs on this runtime.

## Public entry points
- `Blackboard` (`ai.Blackboard`: declared keys, values, version), `BbType`, `BbValue`, `BlackboardError`.
- `BehaviorTree` (`ai.BehaviorTree`: keys + nodes depth first, each with its subtree's `end`), `Spec` (nested, flattened by `BehaviorTree::build`), `NodeKind`, `TaskKind`, `Abort`, `CmpOp`, `ParallelPolicy`, `TreeError`.
- `Ticker { tree, state, bb, host, rng, dt, decisions }.tick()`, `BtState` (`ai.BtState`), `NodeMem`, `Status`, `Decision`, `TaskHost` (what the engine implements).
- Utility: `Curve`, `Input`, `Consideration`, `UtilityOption`, `Selection`, `score`, `choose`.
- Engine (4.12b): `AiModule` (`[ai] agents_per_tick`), components `ai.Brain { tree }`, `ai.Blackboard`, `ai.BtState`; signals `ai.Decision`, `ai.Cast`, `ai.Run`; `add_ai_processors`/`insert_ai_resources` (`ai.think`, PostPhysics), `Trees`, `AiStats`; methods `ai.inspect`, `ai.trace`.

## Invariants
- Composites keep memory: a running child resumes next tick. Conditions re-check per `abort`: `None` on entry only, `SelfOnly` while their child runs, `Lower` while lower-priority siblings under a selector run (they abort them).
- Time counts from the tick a node starts (`Wait`, `TimeLimit`, `Cooldown` use the tree clock `BtState::time`).
- Randomness only from the caller's `SimRng` (`RandomSelector`, `Selection::TopN`); everything else is a pure function of the inputs.
- Curves clamp to [0, 1]; a consideration at 0 vetoes its option; scores use Mark's IAUS compensation.

- Actors in play (M23a 23a.1, `agent.rs`, `act.rs`, `interest.rs`): `ai.prepare` runs before `ai.sense`; it sets up brains and perceivers that appear in play and applies `ai.Tell`. `ai.Agent { enabled }` switches an actor off and on; switching off and swapping `ai.Brain.tree` stop the running tree in the same tick, outside the time-slicing budget. `RunningTrees` (a resource, not hashed) remembers each brain's last tree to find swaps.
- `Act` waits for the game: `ai.Acting` holds the unanswered ones, and `act` numbers only grow, so a late answer is ignored. An agent with an answer re-thinks that tick.
- Position queries (23a.2, `query.rs`, `asking.rs`): `PositionQuery::judge` judges one point, and both `ai.query` and `ai.query_run` use it. `ai.query` runs between `ai.sense` and `ai.think`, judges `query_points_per_tick` points a tick, and starts with the actor it stopped at. Scores share `utility::combine` with utility options.
- Turns (23a.3, `turns.rs`): `ai.turns` hands them out in one serial step before `ai.think`. The holders' own `ai.Turns` are the only record of who holds what, so a despawned holder frees its turn by itself. A place in the queue lasts only while the tree asks for it each time it thinks (`EngineHost::settle`).
- Together (23a.3): `ai.groups` (`group.rs`) settles roles and copies noticeboards into `group.*` keys; `Share` is an `ai.Tell` to the group. `ai.places` (`circle.rs`) matches spots to actors in angle order, turned by the circular mean of their offsets. `ai.calls` (`call.rs`) stores a call told to a hearer as a `Sense::Told` memory, which becomes a target only if the hearer is hostile to it or has an interest in it.
- Moves (23a.4, `moves.rs`): each picks goals for navigation and keeps its `Step` in `ai.Moving`; every end and abort clears the goal. An arrival or failure counts only for the goal the agent has now (`arrival`, `path_failed`). `ai.face` (`facing.rs`) turns actors before `ai.think`; `FaceTarget` turns its own. `ai.dangers` (`danger.rs`) knows areas, never their cause.
- Every reflected type is named `ai.<Name>`: a plain name clashes with a game's own type and stops it from loading (`tests/module.rs` checks).
- Applying a brain (23b.2, `loading.rs`): `ai.apply` puts a new `Loaded` in the inbox; `Trees::after` keeps the trees it replaced, so for one tick `ai.think` can stop what the old one was doing. Whether play is recorded comes from `Engine::recording`, never from the replay crate. `tests/applying.rs`.
- Files (23b.3, `files.rs`): `ai.profile_read`, `ai.query_read`, `ai.file_edit`. A new setting in a layer also needs its default in `defaults()`. `tests/files.rs`.
- Renaming a key (23b.3, `key_rename.rs`): a use counts only where a probe name put there alone reads back as the key, so text is changed in place and comments stay. A new node setting that names a key goes in `KEY_FIELDS`, and a key the engine starts to write goes in `ENGINE_KEYS`. `tests/renaming.rs`.
- Names (23b.1, ADR-0304): `BtNode.name` comes from a graph's label; it reaches only `ai.history`. `step_order` (`behavior_graph.rs`) lists a graph's steps as `compile_behavior` numbers them, even in a broken graph; `ai.brain_read` gives both to the editor. `tests/naming.rs` holds them together.
- Graphs hold every node a tree can (23a.5): `behavior_to_graph` (`to_graph.rs`) is `compile_behavior` backwards. A new node kind goes in both and in `everything()` in `tests/scoring.rs`, which checks the library against it. `Scorer` (`scorer.rs`) runs a Function graph as a utility input, loaded with the trees that use it.
- Profiles (23a.6, `settings.rs`, `profile.rs`): `ai.profiles` runs before `ai.prepare` and acts only on actors whose layers changed. `ai.Given` holds what the layers gave, so a direct edit shows as a difference and becomes an override. A new setting goes in a `layer!`, and a new component in `parts!`. Blackboard values wait in `Given::due` until the brain they are for is in place.
- Choosing (23a.6, `choosing.rs`): a `UseAction` node keeps its draw in `ai.Using` until the action is used or no longer possible, so it holds its place in a pool's queue. `turn_ready` treats it as a `TakeTurn`. Every end of an act goes through `cool`.
- Chasing (23a.6, `chase.rs`): all following goes through `follow`. Without an `ai.Following` it adds no component, so old recordings stay valid.
- Watching (23a.7, `history.rs`, `debug.rs`): `Ticker` reports to `TaskHost::log`, and a task that fails says why with `EngineHost::fail`. `ai.History` is an unhashed resource. It keeps entries, where repeats are counted, and moments (23b.4), which are exact: `remember` compares each blackboard with the last look, so no writer of a key has to tell it. Neither it nor the debug layers may write to the world (`tests/watching.rs`).
- Files (`loading.rs`): read only at play start and, with `AiModule::with_live_edits` (development), when a profile changes. Changes wait in an `Inbox` and the play world takes them between ticks.
- New state goes in **new** components: recorded replays hash every field of `ai.Brain`, `ai.Blackboard`, `ai.BtState`, `ai.Perceiver` and `ai.Memory`.
- `MoveTo { follow }` aims at the remembered place of an entity the agent remembers, so it can't see through walls; only the arrival check uses the true position.

- `ai.think` changes the world only through commands (`NavAgent.target`, `AnimGraphPlayer` triggers, `Transform` facing) and signals, from a parallel loop with per-piece buffers: results never depend on the thread count. Each agent's randomness is `processor_seed(sim seed, tick, "ai.think")` forked by its id.
- Time slicing: `agents_per_tick` agents re-think per tick in rotation, plus every agent whose `MoveTo` heard `NavArrived`/`NavPathFailed` this tick; a skipped agent's tree clock catches up (`BtState::last_tick`).

- Perception (4.12c): `ai.sense` runs before `ai.think`. Sight: `sight_per_tick` perceivers look a tick in rotation (cone around +Z, range, line of sight by `PhysicsQueries::raycast` from eye height; no physics, no occlusion); every perceiver hears `ai.Noise` (linear falloff to the noise's radius, capped by `hearing_range`) and feels `ai.Damaged`. Hostility: `notices` factions, or every faction but its own. Memory decays linearly over `memory_seconds`; the strongest entry fills `target` / `target_position` where the tree declares them. With `ai.Interests`, each interest fills its own keys, and only hostiles count for `target`.

- LLM (4.12d): `LlmProvider` (submit/poll, never blocking), `MockLlmProvider`, `LlmService` (the world's provider and pending plans), `action_schema` (from the reflected `ai.PlannerReply`), `validate_reply`. A `Plan` task's answer is logged to `concordia_core::external::ExternalInputs` (failures too, as `!error: …`), in source order per tick; a replay plays the log back and never asks. No provider: `Plan` fails at once. `tests/deps.rs` keeps HTTP clients and model runtimes out of the default build.

- Behavior graphs (4.12e): `compile_behavior` checks a Behavior `.graph.ron` and builds the same `BehaviorTree` (variables → keys, exec pins in order → children, constant inputs → parameters); `ai.Brain.tree` may name a `.graph.ron`. Utility selectors aren't graph nodes yet (backlog).

- MoveTo succeeds at once when the agent already stands within its arrival distance (navigation raises `NavArrived` only on reaching a target; 4.13a).
- **Network sides** (M22 22.3-pre-a): every `ai.*` system is `server_only`; a networked client never thinks, senses or turns actors.

## How to test
`cargo nextest run -p concordia-ai`

## Common tasks
- A new task kind: add it to `TaskKind` (with validation in `bt.rs`), carry it out in `EngineHost` (`engine.rs`), and add its `behavior.*` node to the graph library and `compile_behavior`.
- A new sense: add it to `perception.rs`'s sensing and `Sense`, with a test in `tests/perception.rs`.

## Don'ts
- Don't block the sim thread on an LLM: providers are submitted to and polled; a late answer fails its task.
- Don't add a model runtime or network client to the default build (`tests/deps.rs` checks).
- Don't apply commands inside the parallel brain loop; defer them so results don't depend on thread count.

## References
Colledanchise & Ögren, *Behavior Trees in Robotics and AI* (CRC 2018) for composite semantics; Champandard's AiGameDev articles on event-driven BTs (2007–2012) and UE's public behavior-tree documentation for abort modes (no code); Mark & Dill, "Improving AI Decision Modeling Through Utility Theory" (GDC 2010); Mark, "Building a Better Centaur: AI at Massive Scale" (GDC 2015) for the compensation factor; Graham, "An Introduction to Utility Theory" (Game AI Pro, 2013) for curves.

## Status
M4 4.12a–e: the pure runtime, the engine module, perception, the LLM seam and Behavior graphs on the runtime. M23a (done, gate `tests/gates/m23a_actors.rs`): actors the game controls in play, position queries, turns, groups, places, calls, moves, graph nodes, profiles and variants, choosing actions, giving up, `ai.history` and debug layers.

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
