---
name: concordia-port-gdscript
description: "Ports a Godot game's GDScript to Rust one translation unit at a time: inspect, map the Godot API, scaffold failing tests, translate, and verify against Godot's own test results and traces."
when_to_use: "Use when the project imported a Godot game (port/units/ exists) and a script's behaviour must be translated, or when translate_list shows units that are not yet verified."
user-invocable: false
---
# Porting GDScript

An imported Godot game has one **translation unit** per script at `port/units/<id>.unit.ron`, moving `Untranslated → Scaffolded → Translated → Verified`. The engine never translates for you: it parses, maps, scaffolds and checks; you write the Rust. Never needs an API key.

## Steps
1. Pick work: `mcp__concordia__translate_list {"source": "../godot-game", "ready": true}` lists units whose dependencies are all verified. Port leaves first (base classes, resources, autoloads).
2. Read the script's structure, never only its text: `mcp__concordia__translate_inspect {"source": "../godot-game", "script": "scripts/door.gd"}` gives classes, exports, signals, functions, `await`/`emit`/tween sites with idiom hints, and every Godot API call with its mapping status.
3. Map each call: `mcp__concordia__translate_map {"godot": "CharacterBody3D.move_and_slide"}` names the engine component, WIT function or Rust to use, with an example; `mcp__concordia__translate_map {"idiom": "await_timer"}` explains a pattern (signals become typed signals, `await` becomes state in a component, `@onready` becomes resolved entity ids). `Unmapped` or `Unresolved` calls go in the task comment; don't invent an API.
4. Scaffold red: `mcp__concordia__translate_scaffold {"source": "../godot-game", "script": "scripts/door.gd", "suites": [{"path": "tests/test_door.gd", "name": "Door"}]}` returns a typed module skeleton and one failing `todo!` test per `test("label")` group. Write them under `src/` and `tests/`, run them, see them fail, then `mcp__concordia__translate_mark {"unit": "scripts/door.gd", "status": "Scaffolded", "oracle_suites": ["Door"]}`.
5. Translate behaviour, not syntax: keep exported field names so imported values bind; keep GDScript's 64-bit `int` and `float`; use `GodotRng` for seeded rolls so they match Godot bit for bit. Make the tests pass with the runner's assertions (`t.equal`, `t.check`, ...), then mark it `Translated` with its binding, so the next `mcp__concordia__import_run` attaches it: `mcp__concordia__translate_mark {"unit": "scripts/door.gd", "status": "Translated", "binding": {"component": "game.Door", "nodes": {"hinge": "Hinge"}}}` (`nodes`: entity fields by node path from the scripted node, `/root/<Autoload>` for autoloads; `with`: engine components it needs beside it).
6. Verify: run the suites with `CONCORDIA_ORACLE_RESULTS=port/oracle/results cargo nextest run`, then `mcp__concordia__translate_verify {"unit": "scripts/door.gd"}`. A unit is `Verified` only when every linked suite is green with at least as many assertions as Godot's baseline: `mcp__concordia__translate_mark {"unit": "scripts/door.gd", "status": "Verified"}`.
7. For behaviour over time, check the trace: `mcp__concordia__translate_verify {"playtest": "port/oracle/walk.playtest.ron"}` reruns the converted Godot trace and reports each assertion's expected and actual value.

## Rules
- The oracle is Godot's own result (`port/oracle/baseline.ron`, recorded with `mcp__concordia__translate_oracle`); never edit it, and never lower a suite's assertion count. A suite with no assertions fails.
- Moving a unit back needs a reason: `mcp__concordia__translate_mark {"unit": "scripts/door.gd", "status": "Translated", "reason": "door opens a frame late"}`.
- The clean-room rule applies: translate the game's own scripts; never copy engine source.
