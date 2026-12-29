# Game AI (`concordia-ai`)

Runtime AI that needs no LLM: brains that run behavior trees over a blackboard, utility scoring, and perception. Everything is deterministic and replayable.

## Brains
- Add `[ai]` to `concordia.toml` (`agents_per_tick`, `sight_per_tick`, default 64 each; `query_points_per_tick`, default 256; `preload`, below). Without it, no AI runs.
- Give an entity `ai.Brain { tree: "ai/guard.bt.ron" }`. The `.bt.ron` file is an `ai.BehaviorTree`: declared blackboard `keys` and the nodes, depth first. Play start loads it and adds `ai.Blackboard` and `ai.BtState`.
- Nodes: Sequence, Selector, Parallel (`All`/`One`), UtilitySelector, RandomSelector (seeded); Condition (key compared with a value; `abort`: `None`, `SelfOnly`, `Lower`), Cooldown, Loop, TimeLimit, TakeTurn (below), Inverter; tasks MoveTo (`NavAgent.target`, done on `NavArrived`; `follow` keeps up with a moving target), Wait, PlayAnim (an `AnimGraphPlayer` trigger), FaceTarget (`turn_speed` in degrees a second; 0: at once), SetBlackboard, FindPosition and Act (below), CastSkill (`ai.Cast`), RunGraph (`ai.Run`), Plan (below).
- Every choice raises `ai.Decision`: assert on it with `event("ai.Decision")`, and inspect a brain with `ai.inspect` and `ai.trace`.

## Actors under the game's control
The engine gives an actor the means to decide. The game's scripts say who, when and what it means.
- **Appearing in play:** spawn an entity with `ai.Brain` and it thinks from the next tick. No file is read during play, so list trees that no placed brain names: `[ai] preload = ["ai/pup.graph.ron"]`. A brain whose tree isn't loaded stays idle, and the log says why.
- **Off and on:** insert `ai.Agent { enabled: false }`. The actor stops its task that same tick, drops its walking goal and senses nothing new. It keeps its blackboard, and its memories fade as usual. On again, it decides from the top of its tree; cooldowns kept counting.
- **Another brain:** insert a new `ai.Brain`. The old tree stops, and blackboard values whose name and type the new tree declares are kept.
- **Telling it something:** raise `ai.Tell { key, value }` on the actor. A key the tree doesn't declare, or a value of another type, is refused with a warning. To read what it knows, read `ai.Blackboard`.
- **`Act { action, target_key, limit_seconds }`** asks the game to do something: a bite, a greeting, a lever. The engine doesn't know what the name means.
  1. The actor raises `ai.ActStarted { act, action, target }`.
  2. The game carries it out, then raises `ai.ActDone { act, success }` on the actor with the same `act` number. The task succeeds or fails with it.
  3. If the tree drops it first, or the actor is switched off, `ai.ActAborted { act, action }` says so once: stop what you were doing.
  With no answer in `limit_seconds` (default 10; 0: never), the task fails and the log names the action.
- Prefer `Act` to `CastSkill` and `RunGraph` in new brains: those succeed at once and can't tell how it went.
- **Losing a target:** an actor that remembers its target follows it to where it last sensed it, waits there until the memory fades, then the `MoveTo` fails and the tree moves on.

## Taking turns
A **pool** is a named limit on any entity: how many may strike the player at once, talk to the shopkeeper, or sit on a bench. Only the game knows what a turn is for.
```ron
"ai.TurnPools": (pools: { "strike": (limit: 2, order: Fair, hold_seconds: 10.0) })
```
The decorator `TakeTurn { pool, key, cost }` runs its branch only while the actor holds a turn from the pool on the entity in `key`. Put what the actor does meanwhile in a later branch of the same selector:
```
Selector
  Condition (target is set)
    TakeTurn (pool "strike", key "target")
      Act "slash"
  ...circle the target
```
- **While it waits,** `TakeTurn` fails and the later branch runs undisturbed. When its turn comes, it interrupts that branch at once. This works through conditions, cooldowns, loops and time limits between the selector and the `TakeTurn`, and waiting never starts a cooldown.
- **A turn comes back** when its branch ends or is dropped, when its holder despawns, is switched off or gets another tree, when the pool's entity despawns, and after `hold_seconds` (0: never), which also stops the branch. The engine doesn't know when an actor is dead: switch it off (`ai.Agent`) or despawn it.
- **`order`:** `Fair` (the default) is a strict queue, so a costly turn is never passed over by cheap ones. `Nearest` favours whoever is closest and passes over a turn that doesn't fit.
- **`cost`** (default 1) counts toward `limit`. A turn that costs more than the limit never comes, and is logged. `limit: 0` gives nobody a turn.
- A pool nobody declared has no limit, and is logged once.
- `ai.Turns` on an actor shows what it waits for and holds. Asking takes a tick, so a turn starts the tick after.

## Where should I stand?
A **position query** (`.query.ron`) makes candidate points, drops the bad ones and scores the rest. The task `FindPosition { query, key }` runs one and writes the best point to a `Vec3` key; it fails if no point is left. Flanking, for example:
```ron
PositionQuery(
    generator: Ring(around: Key("target"), radii: [3.0, 5.0], count: 12),
    filters: [Within(measure: Angle(Key("target")), min: 60.0, max: 120.0), Reachable],
    scores: [(measure: PathLength, range: (30.0, 0.0))],
)
```
- **Subjects** are `Me` or `Key("name")`, a blackboard key holding an entity or a point.
- **Generators:** `Ring`, `Grid`, `NavPoints` (within a radius, on the navmesh) and `HiddenFrom` (those out of someone's sight: cover, or a quiet corner). At most 1,024 points.
- **Filters:** `Within { measure, min, max }`, `SeenBy`, `HiddenFrom`, `Reachable`.
- **Measures:** `Distance`, `Angle` (0° in front of the subject, 180° behind), `PathLength`, `Sight`.
- **Scores:** `range: (a, b)` says which measure counts as 0 and which as 1 (`(30.0, 0.0)`: nearer is better), then an optional `curve`. Scores multiply, as in utility selectors, so one 0 drops the point. Ties go to the earlier point.
- In a level with a navmesh, points move onto it and those beside it are dropped (`on_navmesh: false` turns that off).
- Queries run over ticks (`[ai] query_points_per_tick`) and compare every point with the places as they were at the start. Ask again if the world has moved on.
- **To tune one:** `ai.query_run { entity, query }` lists every point with its measures and score, or why it was dropped. It reads the file afresh, so there's no need to restart play.

## Behavior graphs
- A brain can name a Behavior `.graph.ron` instead of a `.bt.ron` (`ai.Brain { tree: "ai/guard.graph.ron" }`); play start compiles it to the same tree.
- Nodes are the `behavior.*` set in `graph_list_nodes` (one per tree node above, plus `behavior.fail`). Composites order children by `child0`–`child3`; decorators have one `child`; parameters are constant inputs (`op`: eq, ne, lt, le, gt, ge, set, unset; `abort`: none, self, lower).
- The graph's variables are the blackboard keys (bool, i32/i64, f32, Vec3, EntityId, String). A wrong value or unknown key is a diagnostic naming the node and pin.
- Utility selectors and their curves are written in `.bt.ron` for now.

## Perception
- `ai.Perceiver` (sight range and cone, hearing range, memory length, eye height, factions noticed) and `ai.Faction`.
- Sight checks line of sight through physics. Raise `ai.Noise` on a noise's source and `ai.Damaged` on a victim. `ai.Memory` decays.
- The strongest hostile fills `target` and `target_position` when the tree declares them.
- **Interests** let one actor track several things: `ai.Interests { by_name: { "ward": (notices: Sides(["town"]), pick: Nearest), "threat": (notices: OtherSides) } }`. Each fills `<name>` and `<name>_position`, where the tree declares them. `pick` is `Strongest` (default) or `Nearest` to where it was last sensed. `enabled: false` makes one let go.

## LLM plans (opt-in)
- A `Plan { goal, deadline_ticks, options, key }` task asks an `LlmProvider` to pick one of `options`; the answer must match a schema generated from the reflected `ai.PlannerReply`. It lands in `key`, or the task fails (invalid, failed or late) and the tree's fallback runs.
- Requests never block the simulation: the provider works on its own threads and is polled.
- Every applied answer is recorded in the replay (`external`, replay format 2), so replays need no provider and give the same world.
- **The default build has no provider, no model runtime and no network client.** A shipped game brings a provider *the game developer* chose and bundled (`AiModule::with_provider`). The developer's Claude subscription is never available at runtime: agents build the game; they don't run inside it.
