# Porting a Godot game's scripts

Concordia imports a Godot 4 project's scenes, materials, input and settings (`concordia import godot <folder>`), and gives each GDScript file a **translation unit**. Your agent (Claude Code on a regular subscription, or you) translates the scripts to Rust one unit at a time; the engine serves structure, maps and checks, and never calls an LLM. Nothing here needs an API key. The agent-facing version of this guide is the `concordia-port-gdscript` skill on the Gameplay Programmer role.

## The pieces
- **Units** live at `port/units/<script path>.unit.ron`: the source script, its status (`Untranslated → Scaffolded → Translated → Verified`), the oracle suites that verify it, a `singleton` name for autoloads, and the history of every change with its actor. Moving forward is free; moving back needs a reason; `Verified` needs green oracles at parity.
- **The oracle** is Godot's own behaviour: the GDScript test runner's output, recorded as `port/oracle/baseline.ron`, and behaviour traces converted to a replay (`.replay.ron`) and playtest assertions (`.playtest.ron`).
- **Maps** say how Godot APIs and idioms land in Concordia (`crates/concordia-translate/maps/`): each entry names an engine component, a WIT function or Rust, with a status (`Mapped`, `Partial`, `Unmapped`) and, for many, a compiled example.

## The loop
| Step | Tool (MCP / CLI) | What you get |
|---|---|---|
| Pick a unit | `translate_list` / `concordia translate list '{"source": "../game", "ready": true}'` | Units whose dependencies are verified |
| Read it | `translate_inspect` | Classes, exports, signals, functions, `await`/`emit`/tween sites, API calls with mapping status, dependencies and dependents |
| Map calls | `translate_map` | The engine equivalent of `Class.member`, or an idiom's rule |
| Scaffold | `translate_scaffold` | A typed module skeleton and one failing `todo!` test per `test("label")` |
| Record the oracle | `translate_oracle` | `baseline.ron` from the runner's output (captured, or by running your Godot); traces → replay + assertions |
| Mark | `translate_mark` | Status, linked suites and the binding, with your actor in the history |
| Verify | `translate_verify` | Per-suite parity, or per-assertion expected/actual diffs for a trace |

Port leaves first: base classes, resources and autoloads, then what uses them. `translate.list` with `ready` shows the next frontier, and `translate.inspect` shows what a script depends on and what depends on it.

## Translating
- Translate behaviour, not syntax. A node script becomes components plus a system or script module; signals become typed signals; `await` becomes state in a component; `@onready` node paths become entity ids resolved at start; autoloads (units marked `singleton`) become an ECS resource or one named entity holding the state as components.
- Keep exported field names, even PascalCase ones (`#[allow(non_snake_case)]`): the importer bound the scenes' values to them.
- GDScript's `int` and `float` are 64-bit; keep them so.
- Seeded randomness: `concordia_translate_harness::GodotRng` reproduces `RandomNumberGenerator` (`randi`, `randf`, `randi_range`, `randf_range`) bit for bit for the same seed.

## Attaching translations
A unit's `binding` (set with `translate_mark`) names the component the script became, e.g. `{"component": "grove.Pickup", "nodes": {"gem": "Gem", "game_state": "/root/GameState"}, "with": {"InputActions": {"watch": ["move_forward"]}}}`. On the next `import_run` (with the module loaded) every node running the script gets that component: exported values by field name, exported `NodePath`s as entity ids, `nodes` paths resolved from the scripted node (`..`, names, `/root/<Autoload>`), and `with` components the translation needs beside its own over their defaults. A bound autoload becomes a root entity named after it in every scene. Anything that can't be set is a `NeedsAgent` report entry naming the field; unbound scripts stay translation work. `examples/godot-sample-port` is the worked example.

The first import also asks for project settings it can't write: `[input] map` and `[audio] buses` (restart and import again, so `InputActions` is registered for `with`), and `[physics] layer_pairs = [[a, b], …]`, Godot's per-object collision masks as the engine's colliding layer pairs. Copy that value from the report: without it every layer collides, so an `Area3D` that masks only the player also fires on the floor it rests on.

## Oracle suites
Scaffolded suites use `concordia-translate-harness`: `oracle("Weapon", "crits double the damage", |t| { t.equal(dmg, 10, "crit"); })`. Failures read exactly like the GDScript runner's (`[Weapon] crits double the damage: crit — expected 10, got 5`), a label with no assertions fails, and an error log fails it unless `t.allow_error("…")` allowed it first. Run them with `CONCORDIA_ORACLE_RESULTS=port/oracle/results cargo nextest run` so `translate.verify` can count them against the baseline.

## Traces
`tools/godot-oracle` records a scene's sampled values every few physics frames under scripted inputs. `translate.oracle {"trace": {"trace": …, "inputs": …, "bindings": …, "name": "walk"}}` converts it: inputs become replay input changes (Godot physics tick n is engine tick n − 1), and each bound sample becomes `at <frame> ticks: <field> >= v − tol and <field> <= v + tol`; events become `after f − w ticks, within 2w ticks: event("Signal")`. The `.bindings.ron` says which entity field each trace key is, and what to ignore; keys with no assertion form (strings) are listed as unconverted. `translate.verify {"playtest": "port/oracle/walk.playtest.ron"}` runs it on the open scene and reports each assertion's expected and actual value.

## The private port gate
A port whose sources can't be published is checked by a private gate, `just gate-port M5` (M5 5.9). It runs only where the port is, never in public CI, and reads the game through two variables:
- `CONCORDIA_PORT_SRC`: the Godot project (with `project.godot`).
- `CONCORDIA_PORT_PROJECT`: the port project (with `concordia.toml` enabling the import, translate, replay and render modules, and `port/gate.ron`).

If either is unset, or a folder lacks its file, the gate fails with the fix; it never skips. Keep the game's names in the git-ignored `private/markers.txt`, one per line: `repo_hygiene::no_private_markers_in_tracked_files` then fails if any reaches a tracked file.

The expectations live in the port project, so nothing of the game is in this repository. `port/gate.ron` (version 1; paths relative to the port project):

```ron
(
    version: 1,
    scene: "scenes/level.scene.ron",          // opened before every replay
    slice: "port/slice.ron",                  // its closure's scripts must all be verified
    import: (format: "godot", dest: "imported"),
    oracle: (runs: [                          // each: cargo nextest run --manifest-path <port>/Cargo.toml <args>
        (name: "native", args: ["--workspace"]),
        (name: "wasm", args: ["--workspace", "--features", "wasm"]),
    ]),
    playthrough: (
        playtest: "tests/playtests/level.playtest.ron",   // its `replay` names the replay below
        replay: "tests/replays/level.replay.ron",
        threads: [1, 8],                                  // 1 and at least one more
    ),
    goldens: (suite: "level", shots: [                    // tests/golden/<suite>/<name>.png
        (name: "start", tick: 1, width: 1280, height: 720),
        (name: "combat", tick: 900, camera: Some("Camera"), width: 1280, height: 720),
    ]),
)
```

The gate works on a temporary copy of the port project (without `.concordia`, `target` or `.git`), drives the engine over MCP with no API key in its environment, and reports every check:
1. **import:** `import_run` from `CONCORDIA_PORT_SRC` into `dest` changes no committed file there, and the report has no blocked entries.
2. **oracle:** every run is green; results go to the copy's `port/oracle/results`.
3. **units:** every script in the slice's closure has a `Verified` unit, and `translate_verify` finds each linked suite green with at least the Godot baseline's assertions.
4. **playthrough files:** the playtest has assertions, runs over the replay, and both are on `scene`; every golden's tick is within the replay.
5. **playthrough:** at each thread count, `replay_run` matches the recording's checkpoints, `assert_eval` passes every assertion of the playtest, and all counts end in the same world hash.
6. **goldens:** for each shot, the replay's first `tick` ticks run, then `capture_screenshot` of the play world is compared (FLIP) with the port project's golden and its `tolerances.ron`. Failures go to `target/golden-failures/port`. `just gate-port` refuses to run with `CONCORDIA_BLESS` set, because it would write the goldens instead of comparing them. To bless them on purpose, after reviewing, run the gate test directly: `CONCORDIA_BLESS=1 cargo nextest run -p concordia-tests --run-ignored only -E 'test(/^port_m5::/)'`.
