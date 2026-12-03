---
name: concordia-animation-graphs
description: "Builds animation graphs (.animgraph.ron: blend trees and state machines with Godot AnimationTree semantics) from imported clips, authors clip events in model sidecars, and checks states, transitions and events in a preview scene with sim_step, play-world steering, anim_inspect and skeleton screenshots. Also covers bone attachments and property tweens."
when_to_use: "Use when a task asks for a character's animation states or transitions, footstep or hit events on clips, an item held on a bone, a tweened property, or a check that a graph plays as gameplay expects."
user-invocable: false
---
# Animation graphs, previews and events

A model with a skin gives its mesh entity `Skinned`; its clips are sub-assets `asset:<id>#clip/<name>` (FBX names them `<armature>|<action>`, e.g. `Character|Walk`). A clip plays on any skeleton with the same bone names. A character plays a graph through `AnimGraphPlayer` on its `Skinned` entity. **Graphs, clips and events load when play starts**: after editing a graph or a sidecar, re-import it and `mcp__concordia__sim_stop {}` before stepping again.

Blender is not part of this yet: authoring new clips in Blender waits for the Blender bridge (M3 phase 3.7). Work with the clips the models already have.

Rigs, clips keyed on rig controls, baking and poses have their own skill, `concordia-rig-and-keyframe`; a rig runs after the graph, on top of its pose.

## 1. Find the clips
`mcp__concordia__asset_list {}` lists every imported file with its `sub_assets` (`clip/Idle`, `clip/Walk`, ...). After you change a sidecar, `mcp__concordia__asset_import {"path": "assets/models/guard.fbx"}` re-imports it and returns the same id.

## 2. Write the graph
A graph is `version: 2`, `parameters`, named `nodes` and a `root`. `mcp__concordia__schema_get {"name": "AnimGraph"}` lists every field and its default. Always write `version: 2`: a file without it is read as version 1 (2.4.3's format, migrated on read) and refuses every field marked *v2* below. Where Godot and Unreal differ, graphs play Unreal's way (ADR-0282); Godot's node names and fields are kept. Nodes:
- `Clip(clip: "asset:<id>#clip/<name>", looping: true)`; `looping: false` holds the last pose.
- `Blend2(a, b, amount, filter)`: `amount` is a float parameter, clamped to 0..1; a non-empty `filter` lists the bones blended, the rest keep `a`.
- `BlendN(inputs, weights)`: one float parameter per input, each clamped to 0..1 and not renormalized (all 0 plays the first input).
- `OneShot(base, shot, request, ...)`: the trigger `request` plays `shot` once over `base`, with `fade_in`, `fade_out` (seconds, ending at the shot's end), `fade_in_curve`, `fade_out_curve` and `filter` (bones the shot drives). *v2:* `mix: Add` adds the shot's offset from the rest pose on top of `base` (a flinch or a breath over any state; `Blend`, the default, replaces it by the fade weight); `abort: Some("<trigger>")` stops the shot at once; `fade_out_request: Some("<trigger>")` fades it out from its current weight over `fade_out`; `autorestart: true` replays it `autorestart_delay` (default 1 s) plus up to `autorestart_random_delay` seconds after it ends (seeded by the play world, so replays repeat); `abort_on_reset: true` stops it when its parent restarts it; `break_loop_at_end` (default true) ends a looping shot at its loop's end, false plays it until stopped.
- `TimeScale(input, scale)`: a float parameter scales the rate (negative plays backward).
- *v2:* `TimeSeek(input, seek_request, explicit_elapse)`: set the float `seek_request` to a time and the clips `input` plays jump there once; the graph then writes -1 back (idle). `explicit_elapse` (default true) fires the events passed over; false teleports silently.
- `Transition(inputs: [(node: "<node>")], select, xfade, curve)`: an int parameter picks the input; each input has `reset` (default true: restart it when switched to). *v2:* an input with `auto_advance: true` moves on to the next input (after the last, the first) as it ends (the cross-fade finishing with it), writing the new index into `select`; `break_loop_at_end` (default true) lets a looping input end at its wrap. `allow_transition_to_self: true` with `request: Some("<trigger>")` restarts the current input.
- `StateMachine(states: {name: node}, start, transitions)`. Each transition has `from`, `to`, `switch` (`Immediate`, `Sync`: keep the position, or `AtEnd`: switch as the current state's clip ends), `advance` (`Disabled`, `Enabled`: travel only, the default, or `Auto`: whenever its bool or trigger `condition` holds, or always without one), `xfade` (seconds), `curve`, `reset` (default true: the destination starts at 0) and `priority` (lower wins). *v2:* `expression: Some("speed > 0.5 && !crouched")` must also hold for `Auto` (travel ignores it); `trigger_time: Some(0.1)` makes an `AtEnd` switch when that many seconds are left (default: `xfade`, so the cross-fade ends with the clip); `break_loop_at_end` (default true) lets a looping state end `AtEnd` at its wrap. The machine's `max_transitions_per_tick` (default 3) is how many `Auto` transitions or travel steps one tick may chain; a chain stops after one that cross-fades.
- Curves (`curve`, `fade_in_curve`, `fade_out_curve`): `Linear` (default), `Smooth` (= `HermiteCubic`), `Cubic`, `Sinusoidal`, `QuadraticInOut`, `CubicInOut`, `QuarticInOut`, `QuinticInOut`, `CircularIn`, `CircularOut`, `CircularInOut`, `ExpIn`, `ExpOut`, `ExpInOut`, or `Curve([(x: 0.0, y: 0.0, right: 2.0), (x: 1.0, y: 1.0)])`: points with x in 0..1, increasing, and slopes `left`/`right` (default 0).
- Expressions use the graph's parameters, numbers, `true`/`false`, `+ - * /`, `== != < <= > >=`, `&& || !` and parentheses (ADR-0280); no calls. A trigger reads true on the tick it fires. Ints and floats mix (the int becomes a float), bools only with `&& || ! == !=`. A parameter used in one needs a name without `-`. A bad expression is refused with the machine, the transition's index and the column.

Parameters: `Float(default)`, `Int(default)`, `Bool(default)`, `Trigger`. Nodes name each other; each node has one parent, and errors name the node. A character with idles that take turns, walking on its speed, an attack that can be restarted, hits and death gated on health, a flinch added over whatever plays, and a corpse that can be shown already fallen:

```ron
(
    version: 2,
    parameters: {
        "speed": Float(0.0),
        "health": Int(3),
        "hurt": Trigger,
        "idle_pick": Int(0),
        "attack_pick": Int(0),
        "attack_again": Trigger,
        "flinch": Trigger,
        "flinch_stop": Trigger,
        "death_seek": Float(-1.0),
    },
    nodes: {
        "idle_loop": Clip(clip: "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b#clip/Character|Idle"),
        "idle_look": Clip(clip: "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b#clip/Character|LookAround", looping: false),
        "idles": Transition(
            inputs: [(node: "idle_loop", auto_advance: true), (node: "idle_look", auto_advance: true)],
            select: "idle_pick",
            xfade: 0.3,
            curve: Sinusoidal,
        ),
        "walk": Clip(clip: "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b#clip/Character|Walk"),
        "swing": Clip(clip: "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b#clip/Character|Attack", looping: false),
        "attack": Transition(
            inputs: [(node: "swing")],
            select: "attack_pick",
            allow_transition_to_self: true,
            request: Some("attack_again"),
        ),
        "hit": Clip(clip: "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b#clip/Character|Hit", looping: false),
        "fall": Clip(clip: "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b#clip/Character|Death", looping: false),
        "death": TimeSeek(input: "fall", seek_request: "death_seek"),
        "moves": StateMachine(
            states: {"idle": "idles", "walk": "walk", "attack": "attack", "hit": "hit", "death": "death"},
            start: "idle",
            transitions: [
                (from: "idle", to: "walk", advance: Auto, expression: Some("speed > 0.1"), xfade: 0.15),
                (from: "walk", to: "idle", advance: Auto, expression: Some("speed <= 0.1"), xfade: 0.15),
                (from: "idle", to: "attack"),
                (from: "walk", to: "attack"),
                (from: "attack", to: "idle", switch: AtEnd, advance: Auto, xfade: 0.2, curve: HermiteCubic),
                (from: "idle", to: "hit", advance: Auto, condition: Some("hurt"), expression: Some("health > 0")),
                (from: "walk", to: "hit", advance: Auto, condition: Some("hurt"), expression: Some("health > 0")),
                (from: "attack", to: "hit", advance: Auto, condition: Some("hurt"), expression: Some("health > 0")),
                (from: "hit", to: "idle", switch: AtEnd, advance: Auto, xfade: 0.25, trigger_time: Some(0.1), curve: Curve([(x: 0.0, y: 0.0, right: 2.0), (x: 1.0, y: 1.0)])),
                (from: "idle", to: "death", advance: Auto, condition: Some("hurt"), expression: Some("health <= 0"), xfade: 0.1),
                (from: "walk", to: "death", advance: Auto, condition: Some("hurt"), expression: Some("health <= 0"), xfade: 0.1),
                (from: "attack", to: "death", advance: Auto, condition: Some("hurt"), expression: Some("health <= 0"), xfade: 0.1),
            ],
            max_transitions_per_tick: 3,
        ),
        "flinch_hit": Clip(clip: "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b#clip/Character|Hit", looping: false),
        "body": OneShot(
            base: "moves",
            shot: "flinch_hit",
            request: "flinch",
            mix: Add,
            fade_in: 0.05,
            fade_out: 0.2,
            fade_out_curve: ExpOut,
            fade_out_request: Some("flinch_stop"),
            filter: ["spine", "chest", "neck", "head"],
        ),
    },
    root: "body",
)
```

Here gameplay sets `speed` and `health`, and fires `hurt` (the state) and `flinch` (the additive layer). The idles take turns by themselves; `attack_again` restarts a swing in progress; setting `death_seek` to the clip's length shows the corpse already fallen.

Save it as `assets/anim/<character>.animgraph.ron` and import it: `mcp__concordia__asset_import {"path": "assets/anim/guard.animgraph.ron"}` returns its id. A malformed graph is refused with the node to fix (and the transition, input or expression column). Graphs you write are always version 2; if you open a version 1 file, add `version: 2` (and rename a one-shot's `curve` to `fade_in_curve` and `fade_out_curve`) before using a *v2* field.

## 3. Preview it
Previews are your own scenes under `assets/anim/previews/`; game scenes belong to the level designer.
1. `mcp__concordia__scene_new {"path": "assets/anim/previews/guard.scene.ron", "name": "Guard preview"}` (it refuses while the open scene has unsaved edits; never discard someone else's work), or `mcp__concordia__scene_open {"path": "assets/anim/previews/guard.scene.ron"}`.
2. `mcp__concordia__prefab_instantiate {"asset": "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b"}`, then `mcp__concordia__query_run {"with": ["Skinned"], "select": ["Name", "Parent"]}` for the entity that plays. A model with several materials has one `Skinned` entity per part: play the topmost one (its `Parent` is not another `Skinned` entity); the parts under it follow its pose.
3. `mcp__concordia__component_set {"entity": "0190a2b4-0000-7000-8000-00000000000a", "component": "AnimGraphPlayer", "value": {"graph": "asset:0190a2b4-0000-7000-8000-0000000000f1"}}`, then `mcp__concordia__scene_save {}`.

## 4. Play and steer
`mcp__concordia__sim_step {"ticks": 1}` starts play and runs one fixed tick (60 per second by default). Steer the running game with play-world patches; each is seen by the next tick, isn't journaled and never changes the scene:
- travel along the fewest enabled transitions (a jump when there is no path): `mcp__concordia__component_patch {"entity": "0190a2b4-0000-7000-8000-00000000000a", "component": "AnimGraphPlayer", "patch": {"travel": {"moves": "walk"}}, "world": "play"}`;
- fire triggers (a state's condition, a one-shot's `request`, `abort` or `fade_out_request`, a transition's `request`): `mcp__concordia__component_patch {"entity": "0190a2b4-0000-7000-8000-00000000000a", "component": "AnimGraphPlayer", "patch": {"triggers": ["hurt", "flinch"]}, "world": "play"}`;
- set parameters (`floats`, `ints`, `bools`): `mcp__concordia__component_patch {"entity": "0190a2b4-0000-7000-8000-00000000000a", "component": "AnimGraphPlayer", "patch": {"floats": {"speed": 0.5}, "ints": {"health": 2}}, "world": "play"}`;
- seek: `mcp__concordia__component_patch {"entity": "0190a2b4-0000-7000-8000-00000000000a", "component": "AnimGraphPlayer", "patch": {"floats": {"death_seek": 1.2}}, "world": "play"}` (the graph writes -1 back once it has seeked).

`"travel"` and `"triggers"` are one-tick requests, cleared after the tick that reads them. The graph itself writes two parameters back: a transition's `select` when an input auto-advances, and a `TimeSeek`'s request (-1) after a seek. `mcp__concordia__sim_stop {}` ends play; the next `sim_step` starts again from the scene.

## 5. Check it
- `mcp__concordia__anim_inspect {"entity": "0190a2b4-0000-7000-8000-00000000000a"}` (play world only): every bone's `local`, `model` and `world` transform; the graph's nodes (each clip's `time`, `frame`, `looping` and events; a machine's `current` and `previous` state, `fade`, `max_transitions_per_tick` and `expressions`: each `Auto` transition's `expression`, `result` and `expression_error` (an int ÷ 0 makes it false for that tick); a transition node's `current`, `previous` and `pending` (the input an auto-advance asked for, taken next tick); a one-shot's `active`, `mix`, `fires` (starts so far), `fading_out` (on request, `fade` seconds in) and `restart_in` (seconds to an autorestart); a `TimeSeek`'s `seek_request` and `explicit_elapse`); every parameter's effective value; and `pending_events`, the events raised by the last tick.
- `mcp__concordia__capture_screenshot {"world": "play", "skeleton": true, "view_mode": "normals", "width": 480, "height": 480, "view": {"eye": [3.0, 1.5, 3.0], "target": [0.0, 0.9, 0.0], "projection": {"Perspective": {"fov_y": 0.75, "near": 0.1, "far": 50.0}}}}` draws the posed character with its bones on top. Previews have no lights, so `normals` shows the shape.
- Count ticks: a state entered on tick T covers [0, 1/60) s of its clip on T, so a time t falls on tick T + floor(t × 60). An `AtEnd` transition happens the tick after one that left at most its `trigger_time` (default `xfade`) in the clip; with no cross-fade, that is the tick after the clip reaches its end. Godot starts a switched-in clip at exactly 0, one tick behind ours; ADR-0282 lists every such difference.
- `mcp__concordia__log_tail {"level": "warn"}`: graphs, clips or bones that failed to load (target `concordia::anim`). A character stuck in its rest pose usually has one.

## 6. Clip events
Events are authored in the model's import sidecar (`<model>.import.ron`, next to the model): the `settings` line, in seconds from the clip's start, by clip name. Then re-import the model; the import rewrites the sidecar in canonical form.

```ron
    settings: {"clip_events": {"Character|Walk": [{"time": 0.208333, "name": "step_left"}, {"time": 0.708333, "name": "step_right"}]}},
```

- Frames: time = frame / the clip's frame rate (FBX keeps its rate; `anim_inspect` shows `frame`). At 24 fps and 60 Hz, an odd frame lands half-way between ticks, so its tick is unambiguous.
- A step covers [from, to): an event fires on the tick that starts at it or passes it, once per lap of a looping clip; a clip held at its end also fires an event exactly at its end; time scale 0, speed 0 and jumps fire nothing (except a `TimeSeek`'s explicit elapse, below).
- In graphs, every clip with a share of the pose above 0 fires, and the event's `weight` is that share (a cross-fade's fading-out state fires with the rest of the weight; under a filtered or `mix: Add` one-shot the base keeps 1). A `TimeSeek` with `explicit_elapse` fires the events between the old and new times.
- Gameplay receives them as `AnimEvent` signals (`name`, `clip`, `node`, `time`, `weight`) on the character, the tick after they are raised. Agree event names with the gameplay programmer.
- Errors name the clip and event: unknown clips, times outside the clip, empty names.

## 7. Items on bones and tweens
- An item follows a bone through an entity whose `Parent` is the `Skinned` entity and which has `BoneAttachment`, Godot's `BoneAttachment3D`; the item is its child. To point an existing attachment at another bone: `mcp__concordia__component_set {"entity": "0190a2b4-0000-7000-8000-00000000000b", "component": "BoneAttachment", "value": {"bone": "hand.R"}}`. Check it with `anim_inspect`'s bone `world` transform. A missing bone leaves it in place, logged once.
- Tween any number field (Godot's `Tween` transitions and eases), here a lift on an entity: `mcp__concordia__component_set {"entity": "0190a2b4-0000-7000-8000-00000000000c", "component": "Tweens", "value": {"tweens": [{"component": "Transform", "field": "/translation", "to": [0.0, 2.0, 0.0], "duration": 0.5, "transition": "Quad", "ease": "Out"}]}}`. Tweens run at the fixed step, the last one on a field wins, a finished one lands exactly on `to`, and they die with their entity.

## Output contract
In the task comment: the graph and its asset id, each state's clip and each transition, the events with the tick each was raised in the preview, the captures, and who wires the graph into the game's scenes.
