---
name: concordia-port-gdscript
description: "Ports a Godot game's GDScript to Rust (and an Unreal Blueprint to a gameplay graph) one translation unit at a time: inspect, map the API, scaffold failing tests or graph skeletons, translate, and verify against the source engine's own results and traces."
when_to_use: "Use when the project imported a Godot game (port/units/ exists) and a script's behaviour must be translated, or when translate_list shows units that are not yet verified."
user-invocable: false
---
# Porting GDScript

An imported Godot game has one **translation unit** per script at `port/units/<id>.unit.ron`, moving `Untranslated → Scaffolded → Translated → Verified`. The engine never translates for you: it parses, maps, scaffolds and checks; you write the Rust. Never needs an API key.

## Steps
1. Pick work: `mcp__concordia__translate_list {"source": "../godot-game", "ready": true}` lists units whose dependencies are all verified. Port leaves first (base classes, resources, autoloads).
2. Read the script's structure, never only its text: `mcp__concordia__translate_inspect {"source": "../godot-game", "script": "scripts/door.gd"}` gives classes, exports, signals, functions, `await`/`emit`/tween sites with idiom hints, and every Godot API call with its mapping status.
3. Map each call: `mcp__concordia__translate_map {"godot": "CharacterBody3D.move_and_slide"}` names the engine component, WIT function or Rust to use, with an example; `mcp__concordia__translate_map {"idiom": "await_timer"}` explains a pattern (signals become typed signals, `await` becomes state in a component, `@onready` becomes resolved entity ids). `Project` calls go into the project's own scripts (their `script` names the unit to translate first); `Unmapped` or `Unresolved` calls go in the task comment; don't invent an API.
4. Scaffold red: `mcp__concordia__translate_scaffold {"source": "../godot-game", "script": "scripts/door.gd", "suites": [{"path": "tests/test_door.gd", "name": "Door"}]}` returns a typed module skeleton and one failing `todo!` test per `test("label")` group. Write them under `src/` and `tests/`, run them, see them fail, then `mcp__concordia__translate_mark {"unit": "scripts/door.gd", "status": "Scaffolded", "oracle_suites": ["Door"]}`.
5. Translate behaviour, not syntax: keep exported field names so imported values bind; keep GDScript's 64-bit `int` and `float`; use `GodotRng` for seeded rolls so they match Godot bit for bit. Make the tests pass with the runner's assertions (`t.equal`, `t.check`, ...), then mark it `Translated` with its binding, so the game's next import (`import.run`) attaches it: `mcp__concordia__translate_mark {"unit": "scripts/door.gd", "status": "Translated", "binding": {"component": "game.Door", "nodes": {"hinge": "Hinge"}}}` (`nodes`: entity fields by node path from the scripted node, `/root/<Autoload>` for autoloads; `with`: engine components it needs beside it).
6. Verify: run the suites with `CONCORDIA_ORACLE_RESULTS=port/oracle/results cargo nextest run`, then `mcp__concordia__translate_verify {"unit": "scripts/door.gd"}`. A unit is `Verified` only when every linked suite is green with at least as many assertions as Godot's baseline: `mcp__concordia__translate_mark {"unit": "scripts/door.gd", "status": "Verified"}`.
7. For behaviour over time, check the trace: `mcp__concordia__translate_verify {"playtest": "port/oracle/walk.playtest.ron"}` reruns the converted Godot trace and reports each assertion's expected and actual value.

## Unreal Blueprints
A Blueprint (`blueprints/BP_Door.json` in an Unreal bundle) becomes a gameplay graph, not Rust; its unit verifies through playtests.
1. `mcp__concordia__translate_inspect {"source": "../sample.ixbundle", "script": "blueprints/BP_Door.json"}` gives the components, variables, events, timelines and every node by member reference.
2. `mcp__concordia__translate_map {"k2": "KismetMathLibrary::MakeRotator"}` gives the graph node, pins (with unit scales), semantics and coordinate note: Unreal is cm, Z up and left-handed.
3. `mcp__concordia__translate_scaffold {"source": "../sample.ixbundle", "script": "blueprints/BP_Door.json"}` returns `graphs/BP_Door.graph.ron` with mapped nodes transliterated, a `placeholders` list and a `review` list. Each `translate.placeholder` keeps its node's JSON and fails checking until you replace it with engine nodes (a timeline becomes variables advanced on `event.on_tick`).
4. Link the converted PIE trace and verify: `mcp__concordia__translate_mark {"unit": "blueprints/BP_Door.json", "playtests": ["port/oracle/bp_door.playtest.ron"]}`, then `mcp__concordia__translate_verify {"playtest": "port/oracle/bp_door.playtest.ron"}`, then mark it `Verified`.

## Rules
- The oracle is Godot's own result (`port/oracle/baseline.ron`, recorded with `mcp__concordia__translate_oracle`); never edit it, and never lower a suite's assertion count. A suite with no assertions fails.
- Moving a unit back needs a reason: `mcp__concordia__translate_mark {"unit": "scripts/door.gd", "status": "Translated", "reason": "door opens a frame late"}`.
- The clean-room rule applies: translate the game's own scripts; never copy engine source.
