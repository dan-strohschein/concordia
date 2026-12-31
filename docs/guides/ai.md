# Game AI (`concordia-ai`)

Runtime AI that needs no LLM: brains that run behavior trees over a blackboard, utility scoring, and perception. Everything is deterministic and replayable.

**See it work:** `just test-room` opens a room with six kinds of actor, built from profiles alone (`examples/m23-test-room`). `just arena` plays small fights, with health, blows and a boss written as a game would (`examples/m23-arena`).

## Brains
- Add `[ai]` to `concordia.toml` (`agents_per_tick`, `sight_per_tick`, default 64 each; `query_points_per_tick`, default 256; `preload`, below). Without it, no AI runs.
- Give an entity `ai.Brain { tree: "ai/guard.bt.ron" }`. The `.bt.ron` file is an `ai.BehaviorTree`: declared blackboard `keys` and the nodes, depth first. Play start loads it and adds `ai.Blackboard` and `ai.BtState`.
- Nodes: Sequence, Selector, Parallel (`All`/`One`), UtilitySelector, RandomSelector (seeded); Condition (key compared with a value; `abort`: `None`, `SelfOnly`, `Lower`), Cooldown, Loop, TimeLimit, TakeTurn and TakePlace (below), Inverter; tasks MoveTo (`NavAgent.target`, done on `NavArrived`; `follow` keeps up with a moving target), Wait, PlayAnim (an `AnimGraphPlayer` trigger), FaceTarget (`turn_speed` in degrees a second; 0: at once), SetBlackboard, FindPosition, Act, Call, Share and the moves (below), CastSkill (`ai.Cast`), RunGraph (`ai.Run`), Plan (below).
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

## Behavior profiles
A `.profile.ron` says in one small file how a kind of actor behaves. Many kinds can share one brain.
```ron
Profile(
    format: 1,
    brain: "ai/grazer.graph.ron",
    settings: (
        side: "animals",
        moves: (walk: 1.0, run: 4.0),
        interests: { "friend": (notices: Sides(["town"]), pick: Nearest) },
        calls: (answers: { "dinner": true }),
        keys: { "wander_radius": Float(8.0) },
    ),
    variants: { "frightened": (interests: { "friend": (enabled: false) }) },
)
```
- **Using one:** give an entity `ai.Agent { profile: "ai/goat.profile.ron" }`. It needs no `ai.Brain`: the engine fills in its AI components.
- **Settings:** `side`, `moves`, `senses`, `interests`, `lost_sight`, `give_up`, `calls`, `pools`, `keys` (blackboard values), `actions`, and `brain` in a layer that changes it. Leave out what the engine's defaults cover.
- **Variants** are named changes. A script sets `ai.Agent.variants`, for example `["hard", "frightened"]`; they stack, and the last wins. To give every actor a variant, present and future, put `ai.Variants { variants: ["hard"] }` on any entity. Profiles without that variant ignore it.
- **The script wins:** what a script sets in `ai.Agent.overrides` stays over every layer until it is cleared. A component changed directly counts too: it becomes an override the next time the actor's layers change. The same goes for what the scene sets on the entity, if it differs from the engine's default.
- **Switching off:** a layer can't take an entry out, but `enabled: false` turns off an interest or action, and an answer can be `false`.
- **Another profile:** the actor drops what it does and decides from the top. Blackboard values that the new brain also declares are kept. A change of variant interrupts nothing, unless it changes the brain.
- **Appearing in play:** list profiles that no placed actor names in `[ai] preload`. Their brains, and those of their variants, load with them.
- **Editing during play:** in the editor, a saved profile changes its actors at once. If it has a mistake, they keep their settings and the log says why. Shipped games never look.
- **Checking:** `ai.profile_check { path }` names each mistake: a missing brain or position query, a key the brain doesn't declare, an action that reaches farther than the actor sees. `ai.inspect` shows every setting in force and the layer it came from.

### Choosing what to do
List what a kind can do, and let the brain pick:
```ron
actions: {
    "bite": (max_range: 1.4, weight: 3.0, cooldown: 1.2, turn: (pool: "strike", cost: 1)),
    "leap": (min_range: 3.0, max_range: 6.0, cooldown: 6.0),
}
```
- **`UseAction { target_key, approach, limit_seconds }`** draws one by weight from the actions that are on, off cooldown and in range, then runs it as an `Act`. With `approach`, it also takes actions up to that many metres out of range, and walks there first.
- An action with a `turn` waits for it like `TakeTurn`. Put what the actor does meanwhile in a later branch of the same selector: `[UseAction, Strafe]`.
- A cooldown counts from the action's end, also when it was interrupted.
- `Act { action }` still names one itself. If the actor's list has that action, its switch and cooldown count, but not its range.

### Following and giving up
These apply to `MoveTo` with `follow`, and to walking into range.
- **`lost_sight`:** after half a second without sensing its target, the actor goes to where it last sensed it and waits until the memory fades (`GoToLastSeen`, the default), stops at once (`Stop`), or looks around there (`Search(seconds: 6.0, radius: 8.0)`). It doesn't repeat a vain search until it senses the target again.
- **`give_up`:** `after_seconds: At(10.0)` or `beyond_home: At(20.0)` ends a chase. The actor then leaves that target alone for `rest_seconds` (5 by default), and doesn't use actions on it either. If the target hurts it, the rest ends at once.
- **Home** is where an actor with a profile first appeared. A script can move it: `ai.Home { position }`. A brain that declares the `Vec3` key `home` finds it there, so `MoveTo { key: "home" }` walks back.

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

## Acting together
**Groups.** Put `ai.Group { keys, roles }` on any entity, and `ai.Member { group }` on each actor in it. A scene, a script or an answered call can add members.
```ron
"ai.Group": (
    keys: { "enemy": Entity },
    roles: { "leader": (count: 1, when_lost: PassOn), "flanker": (count: 2) },
)
```
- **The noticeboard** is the group entity's own `ai.Blackboard`. Members know only what somebody writes there: the task `Share { key, group_key }`, or `ai.Tell` from the game. A member reads it through keys its tree declares as `group.<key>`, such as `group.enemy`.
- **Roles** go to members without one. A member reads its own as `group.role` (Text), and the number of members as `group.size` (Int). The game may set `ai.Member.role` itself.
- **When a holder is lost** (gone, switched off, or out of the group), `when_lost` decides: `PassOn` (the default) gives the role to the free member nearest to where the holder was; `StayVacant` leaves it empty until the game sets it.

**Places.** The decorator `TakePlace { around, radius, key }` runs its branch while the actor has a place on a circle around the entity in `around`, and keeps the place's position in the `Vec3` key. Everyone with the same centre and radius shares the circle evenly, in the order they already stand, so nobody crosses it. Put `MoveTo { key, follow: true }` inside. A place beside the navmesh is pulled in toward the centre. **A big crowd** needs a second, wider circle: wrap the inner `TakePlace` in a `TakeTurn` with its own pool, say `"close": (limit: 8, order: Nearest)`, and put a wider `TakePlace` in the next branch.

**Calls.** The task `Call { topic, about_key }` raises `ai.Called`; the game can raise it on any entity, such as a dinner bell. Give each actor that calls or answers an `ai.Calls`:
```ron
"ai.Calls": (range: 20.0, answers: { "help": true }, delay: (0.2, 1.0), pass_on: false, join: false)
```
- A call reaches those within the **caller's** `range` who answer its topic. Walls don't stop it. Each answers after its own seeded delay.
- An answer writes the keys the tree declares among `call` (Text), `call_from` (Entity), `call_position` (Vec3), `call_about` (Entity) and `call_about_position` (Vec3). They stay until the next call, so clear `call` when done with it.
- The hearer also remembers whom the call was about, **where the caller last knew it to be**. That memory fades like any other and becomes a target only if the hearer's own perception settings would make it one.
- `pass_on` calls it out again for others, once per call. `join` puts an answerer without a group in the caller's.

## Moving
Tasks any actor with a `NavAgent` may use. A `key` holds an entity or a point; an entity the actor remembers is where it last sensed it.

| Task | Does | Ends |
|---|---|---|
| `Strafe { key, radius, clockwise, seconds }` | Circles it, watching it | Succeeds after `seconds` (0: never); fails if the way is blocked |
| `KeepDistance { key, min, max }` | Steps back or closer, watching it | Succeeds between the two; fails with no room |
| `Dodge` | Leaves every danger it has noticed by the shortest way | Succeeds once out; fails with nothing to dodge or no way out |
| `Flee { key, distance }` | Runs away | Succeeds that far away; **fails when cornered**, so the tree says what then |
| `Patrol { route_key }` | Walks an `ai.Route { points, order, wait_seconds }`, its own or another entity's, from the nearest point | `Loop` and `BackAndForth` never end; `Once` succeeds |
| `Wander { radius, around_key }` | Walks to a random point | Succeeds there |
| `Investigate { key, seconds }` | Goes to where it was when the task began, then looks both ways | Succeeds after looking |
| `StayNear { key, distance }` | Follows whenever it is farther away | Never; fails if there is nobody |

**How an actor moves** is `ai.Moves { walk, run, turn, face_travel, can_dodge, reaction }`, all optional. `MoveTo` takes `pace: Walk` or `Run`; keeping a distance, dodging and fleeing run. An actor with `ai.Moves` faces where it walks at `turn` degrees a second (`face_travel: false` leaves that to the game). Without the component, only the moves that watch something turn it.

**Danger.** Put `ai.Danger { shape: Circle(radius: 2.0) }` or `Rect(half_x: 4.0, half_z: 1.0)` on an entity for as long as its area is dangerous. An actor in it notices after its `reaction`, 0.2 to 0.3 s unless set. If its tree declares the `Bool` key `in_danger`, that turns true, so a condition with `abort: Lower` can interrupt whatever it is doing:
```ron
Condition(key: "in_danger", op: Eq, value: Bool(true), abort: Lower)  // child: Dodge
```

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
- **Measures:** `Distance`, `Angle` (0° in front of the subject, 180° behind), `PathLength`, `Sight`, `NearestMate` (the nearest other member of the asker's group; a million if there is none).
- **Scores:** `range: (a, b)` says which measure counts as 0 and which as 1 (`(30.0, 0.0)`: nearer is better), then an optional `curve`. Scores multiply, as in utility selectors, so one 0 drops the point. Ties go to the earlier point.
- In a level with a navmesh, points move onto it and those beside it are dropped (`on_navmesh: false` turns that off).
- Queries run over ticks (`[ai] query_points_per_tick`) and compare every point with the places as they were at the start. Ask again if the world has moved on.
- **To tune one:** `ai.query_run { entity, query }` lists every point with its measures and score, or why it was dropped. It reads the file afresh, so there's no need to restart play.

## Behavior graphs
- A brain can name a Behavior `.graph.ron` instead of a `.bt.ron` (`ai.Brain { tree: "ai/guard.graph.ron" }`); play start compiles it to the same tree.
- Nodes are the `behavior.*` set in `graph_list_nodes` (one per tree node above, plus `behavior.fail`). Composites take any number of children, in the order of `child0`, `child1`, …; decorators have one `child`; parameters are constant inputs (`op`: eq, ne, lt, le, gt, ge, set, unset; `abort`: none, self, lower).
- The graph's variables are the blackboard keys (bool, i32/i64, f32, Vec3, EntityId, String). A wrong value or unknown key is a diagnostic naming the node and pin.
- **Weighing options:** `behavior.utility { momentum, top_n }` runs the `behavior.option { name, weight }` child that scores best. A score is the weight times the option's factors (`factor0`, `factor1`, …), each linked from a curve node: `utility.linear`, `polynomial`, `logistic`, `logit` or `piecewise`. A curve reads one of `key` (a number or bool), `value` (a constant) or `graph`.
- **Your own scoring:** `graph` names a pure Function `.graph.ron` with one f32 output, whose inputs are blackboard keys of the same name and type (in `.bt.ron`: `input: Graph("ai/worry.graph.ron")`). Unset keys read as 0. If it is missing or doesn't fit the tree's keys, the tree doesn't load, and the log says why.
- **From text to graph:** `ai.convert { path: "ai/guard.bt.ron" }` writes `ai/guard.graph.ron`, checked to compile to exactly the same tree, and leaves the original. Point `ai.Brain` at the graph to use it.
- **Names and notes:** name a step so people and agents can follow a brain: `graph.apply` with `SetLabel { node, name, note }`, or `name: "Keep company"` on a `.bt.ron` node. `ai.history` gives the name. Names and notes never change what an actor does. A `.bt.ron` holds names only.
- **Trying a change during play:** `ai.apply { path }` hands the file as it is now to every actor in play that uses it (development only). Each stops what it was doing and decides afresh, knowing what it knew. A brain with a mistake is refused and actors keep theirs. `ai.brain_read` says in `play` whether actors run an `older` version.
- **While play is being recorded,** `ai.apply` is refused, since a recording holds what the player did and not changes to files. `restart: true` saves the recording, starts play from the beginning with the new brain and records that under a new name. A saved recording replays only with the brains it was made with. Edited profiles wait until the recording ends.
- **Changing a profile or a position query:** `ai.profile_read` gives what the file sets, the default of everything it doesn't, and what its brain offers; `ai.query_read` gives a query. `ai.file_edit { path, changes: [{ at: "/settings/moves/walk", value: 2.0 }] }` changes only those values, as one undo step, and leaves your comments and layout alone. `value: null` takes a setting out. During play, actors take the edited file at once.
- **Renaming what it remembers:** `ai.key_rename { path, from, to }` changes a key everywhere it is used, as one undo step: the brain, its profiles and their variants, scoring graphs, position queries, and other brains that share one of those. Scripts and scenes that name it are listed, not changed. Ask with `preview: true` first. The keys the engine fills (`home`, `in_danger`, `call…`) and a group's can't be renamed.
- **Reading one as a tree:** `ai.brain_read { path }` takes either kind of file and gives its graph, its steps in the order they are tried (the numbers `ai.history` uses) and its problems.

## The behavior editor
Everything above can be done by hand in the editor (`just editor <project>`). It uses the same API as agents, so each sees the other's changes at once, and every gesture is one undo step.

- **Making files:** the File menu has New Behavior…, New Profile… and New Position Query…. A new profile uses the brain whose tab shows, if one does.
- **Opening files:** double-click one in the FileSystem dock. Hold ⌥ to open a profile or query as text.
- **A brain** is a tree that reads left to right and arranges itself. Conditions and limits sit on top of the step they guard, and the numbers are the order steps are tried.
  - Click a step in the list to add it by the picked card, or drag it to its place.
  - Drag a card to change its order or parent. Copy, cut, paste and Delete take the whole branch.
  - The side panel changes a step's settings, name and note. With no step picked, it shows what the brain remembers; click a name to rename it everywhere.
  - A `.bt.ron` opens to look at. Convert makes a graph from it that you can edit, and keeps the original.
- **A profile** is a form. Bright values are set in the file; dim ones come from the engine's defaults or, in a variant, from the profile. Reset takes a value out again.
- **A position query** is a form too. During play, "Try it" draws every point it weighs for an actor.
- **Scores:** a step under "Pick what scores best" shows its factors, each with a curve you can drag.

**To change an actor while the game plays:**
1. Click the actor in the picture and press "Watch … think" in the Inspector. The steps it runs are green, and the side panel shows what it knows and why it did what it did.
2. Press "‹ Back" to pause and go through its last minute, moment by moment. The picture stays where it paused.
3. Change the brain and press Apply. The actor decides afresh and still knows what it knew. While play is being recorded, Apply asks first.

The View menu draws the five layers under [Watching actors](#watching-actors).

## Perception
- `ai.Perceiver` (sight range and cone, hearing range, memory length, eye height, factions noticed) and `ai.Faction`.
- Sight checks line of sight through physics. Raise `ai.Noise` on a noise's source and `ai.Damaged` on a victim. `ai.Memory` decays, and an actor forgets at once what despawns, so let the source of a frightening noise stay for a while.
- The strongest hostile fills `target` and `target_position` when the tree declares them.
- **Interests** let one actor track several things: `ai.Interests { by_name: { "ward": (notices: Sides(["town"]), pick: Nearest), "threat": (notices: OtherSides) } }`. Each fills `<name>` and `<name>_position`, where the tree declares them. `pick` is `Strongest` (default) or `Nearest` to where it was last sensed. `enabled: false` makes one let go.

## Watching actors
None of this changes the game, so a session plays the same with it on or off.
- **What it did and why:** `ai.history { entity, seconds }` tells what an actor chose lately, with every option's score, and how its tasks ended: "it can't get in range", "a branch before it took over". It reads a running game without stepping it. Something that repeats is counted, not listed again. `moments` leaves nothing out: from each tick on, which steps ran, what it did then and what it learned or forgot (positions aside). To see what it knew at a moment, start from `knows` and take back the `learned` of every later moment.
- **What it does now:** `ai.inspect`. `ai.trace` steps the game and lists each decision.
- **Drawings in the level:** the debug layers below. To play with them, run `concordia run --debug-layers ai_senses,ai_turns`; F3 hides and shows them. In the editor, use `viewport.overlays { debug: [...] }`. A shipped game never draws them.

| Layer | Shows |
|---|---|
| `ai_senses` | Sight cones (red while it senses someone) and hearing circles (first 8 actors) |
| `ai_memory` | A line to each thing it remembers, where it last sensed it; fades with the memory. Yellow: where it searches |
| `ai_turns` | Orange: it holds a turn on that entity. Pale yellow: it waits for one |
| `ai_places` | Shared circles, and each actor's place on them |
| `ai_queries` | The points its position query judges now: greener is better, red was dropped (first 8 actors) |

## LLM plans (opt-in)
- A `Plan { goal, deadline_ticks, options, key }` task asks an `LlmProvider` to pick one of `options`; the answer must match a schema generated from the reflected `ai.PlannerReply`. It lands in `key`, or the task fails (invalid, failed or late) and the tree's fallback runs.
- Requests never block the simulation: the provider works on its own threads and is polled.
- Every applied answer is recorded in the replay (`external`, replay format 2), so replays need no provider and give the same world.
- **The default build has no provider, no model runtime and no network client.** A shipped game brings a provider *the game developer* chose and bundled (`AiModule::with_provider`). The developer's Claude subscription is never available at runtime: agents build the game; they don't run inside it.
