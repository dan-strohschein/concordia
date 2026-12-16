# Porting a Godot game

Concordia brings a Godot 4 project across in two halves. **Import** maps scenes, materials, animation, physics, navigation, UI, audio, particles, environment and project settings into Concordia files (`concordia import godot <folder>`). **Translation** turns each GDScript file into Rust, one **translation unit** at a time. Your agent (Claude Code on a regular subscription, or you) does the translating; the engine serves structure, maps and checks, and never calls an LLM. Nothing here needs an API key. The agent-facing version of this guide is the `concordia-port-gdscript` skill on the Gameplay Programmer role.

The examples use the MIT Godot sample `examples/godot-sample/` ("Grove", Godot 4.7): a small level with a player, a gem to collect, a door, a HUD and an autoload. The supported Godot version is 4.7 (format 3 and 4 text files; Godot 3 files are refused).

## 1. Set up a project
Import runs inside a Concordia project. The import methods register with the `[assets]` module. Particles (`.vfx.ron`) need `[vfx]`, and clips sampled from Godot `Animation` resources (`.clip.ron`) need `[anim]`. Without them the import refuses those files and names the module to turn on.

```toml
# concordia.toml
[assets]
[vfx]
[anim]
```

## 2. Look before you import
`import.scan` (MCP `import_scan`) maps the project without writing anything. It returns what the import would write, the report it would write, and `counts`: the source's node types, resources, scripts, shaders and files, each with how it maps.

```json
{"format": "godot", "source": "../godot-sample", "dest": "imported/grove"}
```

`import.licenses` (MCP `import_licenses`) shows the licence report the same way (section 8).

## 3. Import
From the command line (paths are relative to `--project`, default `.`):

```sh
concordia import godot ../godot-sample --dest imported/grove
```

Or `import.run` (MCP `import_run`) with the same parameters plus an `actor`. The CLI's actor is `tool:cli`. The whole import is **one transaction**: `txn.undo` removes everything it wrote, copied files included.

What lands under `dest` (here `imported/grove`):
- `scenes/grove.scene.ron` and `scenes/pickup.scene.ron`: one scene per `.tscn`. Instanced scenes are flattened, with their overrides applied (Concordia has no live instance links).
- materials, copied assets (glTF, textures, sounds) with their sidecars, and the generated files from sections 4 and 5;
- `project.input.ron`: the input map;
- `import-report.ron`: every feature that did not map exactly (below);
- `import-provenance.ron`: each entity's Godot source and every raw property no mapper read;
- `license-report.ron` and `license-report.md` (section 8).

Each script also gets a unit at `port/units/<script path>.unit.ron` (for the sample, `port/units/scripts/door.gd.unit.ron` and so on). Units are written only when absent, so translation progress survives a re-import.

**Ids are stable.** A node's id is its flattened node path; scenes and assets are `godot:res://<path>`. Importing again overwrites deterministically: the same source gives byte-identical files, and adding a node doesn't move other ids. Renaming a node gives it a new id, as in Godot.

**The report is a work list.** Each entry has a stable key, a category and a severity:
- `Info`: mapped; worth knowing.
- `Approximated`: mapped with a conversion or the nearest equivalent.
- `Dropped`: not imported; the value is kept in provenance.
- `NeedsAgent`: needs you (a script, a custom shader, a setting to wire).
- `Blocked`: that object could not be imported.

Nothing is dropped silently. An unmapped node type still becomes an entity with its transform and an `Unknown` component; its properties go to provenance. Read the report again any time with `import.report {"dest": "imported/grove"}` (MCP `import_report`).

### What maps
The node table is data: `crates/concordia-import-godot/mappings/nodes.ron` lists every Godot type with its target, status and notes. In short:
- **Scenes:** `Node`, `Node3D`, `MeshInstance3D` (meshes of instanced glTF and FBX models), the three lights, `Camera3D`. Groups become tags. Light energy has no physical unit in Godot, so it is converted with a fixed scale (`Approximated`).
- **Physics:** `StaticBody3D`, `RigidBody3D`, `CharacterBody3D` (a `CharacterController` sized from its capsule), `AnimatableBody3D`, `Area3D` (sensor shapes) and every `CollisionShape3D` shape. A concave shape on a moving body becomes its convex hull. Nested bodies are moved to the root at their world transform. The collision layer is the lowest set Godot bit; masks become layer pairs.
- **Materials:** `StandardMaterial3D` and `ORMMaterial3D` become a Substrate slab, with UV1/UV2 scale and offset as each texture slot's UV set and transform, and triplanar as the slab's projection. A `ShaderMaterial` becomes a stand-in slab guessed from its uniform names, reported `NeedsAgent` (`custom_shader`); `materials/toon.tres` in the sample shows it.
- **Model `.import` settings:** `nodes/root_scale` is baked in, `meshes/generate_lods` is kept, `meshes/light_baking = 2` (Static Lightmaps) becomes `uv1: generate` in the model's sidecar, and other non-default parameters are reported.
- **`project.godot`:** the input map (keys as layout positions, written as UI Events `code` names; every action is a button), autoloads (units marked `singleton`), display stretch (UI scaling), layer names and the physics tick.

## 4. Animation (M5 5.5)
- `AnimationPlayer` libraries become clips. Clips inside a glTF or FBX stay in the model; `Animation` resources are sampled to `anim/<name>.clip.ron`.
- An `AnimationTree` becomes an `anim/<name>.animgraph.ron` (version 2) graph and an `Animator` that names it. State machines, one-shots, blends and transitions map. Graph nodes and parameters are named after Godot's parameter paths joined with `-` (`locomotion-idle`, `lean-blend_amount`), so a script's `AnimationTree.set("parameters/…")` call is easy to find.
- A one-shot's `request` becomes three triggers: `<name>-request`, `<name>-abort` and `<name>-fade_out`.
- Advance expressions are kept when they fit the engine's expression grammar. Otherwise the transition gets a stand-in bool parameter, `<machine>-expression-<from>-<to>`, for the game to set (`NeedsAgent`).
- `SkeletonIK3D` becomes a `TwoBoneIk` (three bones) or `FabrikIk` rig unit; `LookAtModifier3D` becomes a `LookAt` unit (`anim/<name>.rig.ron`). Other skeleton modifiers are reported.
- Blend spaces, Add2/Add3/Sub2/Blend3, sync, End and nested machines are reported, naming what plays in their place.

**Godot's defaults are written explicitly** where Concordia's follow Unreal (ADR-0282): one-shots and transitions get `break_loop_at_end: false`, and each machine gets `max_transitions_per_tick` equal to its state count.

The import is checked against Godot 4.7.2 itself: the sample's tree is played in Godot (`tests/fixtures/godot/oracle/anim_tree.json`) and in Concordia, and the poses must match within 1e-4. Known differences are listed in `tests/fixtures/godot/anim_tree_known_differences.ron`.

## 5. World systems (M5 5.6)
- **Navigation:** `NavigationRegion3D` → a `NavVolume` (Recast rebuilds the mesh; the baked polygons aren't imported). `NavigationObstacle3D` → a blocked `NavArea`. `NavigationAgent3D` → a `NavAgent` on its `CharacterBody3D` parent. Its `target_position` is for your translated script to set.
- **UI:** `Control`, `Label`, `Button`, `TextureRect`, `ColorRect`, `Panel`, `ProgressBar` and the box, grid, margin, panel and center containers → UI widgets. A top `Control` becomes a `UiRoot` scaled by `[display]`. `Theme` resources → `ui/<name>.theme.ron`.
- **Audio:** the bus layout → `audio/default_bus_layout.buses.ron`. Each `AudioStreamPlayer(3D)` → an `AudioEmitter` and a generated `audio/<clip>.cue.ron`. `autoplay` becomes the emitter's `playing`.
- **Particles:** `GPUParticles3D` and `CPUParticles3D` → a `VfxEffect` and a generated `vfx/<node>.vfx.ron`. Parameters with no module (turbulence, collision, sub-emitters) are reported.
- **Environment:** `WorldEnvironment` fog, sky and ambient → `Fog` and `Environment`. Glow, tonemap, adjustments and screen-space effects are `NeedsAgent` until M16.
- **Data:** a `.tres` resource with a `script_class` (the sample's `data/loot.tres`, a `LootTable`) → `data/<name>.data.ron`, recording its `source` (`godot:res://data/loot.tres`). Scripts read it at run time with `ctx.load_data_as::<T>("res://data/loot.tres")?` (or by the `.data.ron` path), answered by the assets module: translate `load`/`preload` of a data resource that way (idiom `data_resource`), never as a build-time embed.

After the import, the report asks you to wire settings it can't write itself: `[input] map` (the written `project.input.ron`) and `[audio] buses` (the bus layout). An import never edits `concordia.toml`.

## 6. Translating scripts (M5 5.7)
Scripts don't import as code. Each one is a unit of translation work, done with the `translate.*` methods (MCP `translate_*`, CLI `concordia translate <verb> [json]`).

### The pieces
- **Units** live at `port/units/<script path>.unit.ron`: the source script, its status (`Untranslated → Scaffolded → Translated → Verified`), the oracle suites that verify it, a `singleton` name for autoloads, and the history of every change with its actor. Moving forward is free; moving back needs a reason; `Verified` needs green oracles at parity.
- **The oracle** is Godot's own behaviour: the GDScript test runner's output, recorded as `port/oracle/baseline.ron`, and behaviour traces converted to a replay (`.replay.ron`) and playtest assertions (`.playtest.ron`).
- **Maps** say how Godot APIs and idioms land in Concordia (`crates/concordia-translate/maps/`): each entry names an engine component, a WIT function or Rust, with a status (`Mapped`, `Partial`, `Unmapped`) and, for many, a compiled example.

### The loop
| Step | Tool (MCP / CLI) | What you get |
|---|---|---|
| Pick a unit | `translate_list` / `concordia translate list '{"source": "../game", "ready": true}'` | Units whose dependencies are verified |
| Read it | `translate_inspect` | Classes, exports, signals, functions, `await`/`emit`/tween sites, API calls with mapping status, dependencies and dependents |
| Map calls | `translate_map` | The engine equivalent of `Class.member`, or an idiom's rule |
| Scaffold | `translate_scaffold` | A typed module skeleton and one failing `todo!` test per `test("label")` |
| Record the oracle | `translate_oracle` | `baseline.ron` from the runner's output (captured, or by running your Godot); traces → replay + assertions |
| Mark | `translate_mark` | Status, linked suites, the binding and a `note` on why a unit stops short of its next status (shown by `translate_list`), with your actor in the history |
| Verify | `translate_verify` | Per-suite parity, or per-assertion expected/actual diffs for a trace |

Port leaves first: base classes, resources and autoloads, then what uses them. `translate.list` with `ready` shows the next frontier, and `translate.inspect` shows what a script depends on and what depends on it.

### Translating
- Translate behaviour, not syntax. A node script becomes components plus a system or script module; signals become typed signals; `await` becomes state in a component; `@onready` node paths become entity ids resolved at start; autoloads (units marked `singleton`) become an ECS resource or one named entity holding the state as components.
- Keep exported field names, even PascalCase ones (`#[allow(non_snake_case)]`): the importer bound the scenes' values to them.
- GDScript's `int` and `float` are 64-bit; keep them so.
- Seeded randomness: `concordia_translate_harness::GodotRng` reproduces `RandomNumberGenerator` (`randi`, `randf`, `randi_range`, `randf_range`) bit for bit for the same seed.

### Oracle suites
Scaffolded suites use `concordia-translate-harness`: `oracle("Weapon", "crits double the damage", |t| { t.equal(dmg, 10, "crit"); })`. Failures read exactly like the GDScript runner's (`[Weapon] crits double the damage: crit — expected 10, got 5`), a label with no assertions fails, and an error log fails it unless `t.allow_error("…")` allowed it first. Run them with `CONCORDIA_ORACLE_RESULTS=port/oracle/results cargo nextest run` so `translate.verify` can count them against the baseline.

### Traces
`tools/godot-oracle` records a scene's sampled values every few physics frames under scripted inputs. `translate.oracle {"trace": {"trace": …, "inputs": …, "bindings": …, "name": "walk"}}` converts it: inputs become replay input changes (Godot physics tick n is engine tick n − 1), and each bound sample becomes `at <frame> ticks: <field> >= v − tol and <field> <= v + tol`; events become `after f − w ticks, within 2w ticks: event("Signal")`. The `.bindings.ron` says which entity field each trace key is, and what to ignore; keys with no assertion form (strings) are listed as unconverted. `translate.verify {"playtest": "port/oracle/walk.playtest.ron"}` runs it on the open scene and reports each assertion's expected and actual value.

## 7. Making the sample playable (M5 5.8)
The worked example is `examples/godot-sample-port/`: the Grove's four scripts translated with the tools above, as the native `GameModule` crate `scripts/grove-port` (components `grove.GameState`, `grove.Pickup`, `grove.Mover` and `grove.Door`, with oracle suites in `tests/oracle_*.rs`). Each unit there went `Untranslated → Scaffolded → Translated → Verified`.

**Attaching a translation.** `translate.mark` sets a unit's `binding`: the component the script became, node paths to resolve, and engine components the translation needs beside its own.

```json
{"unit": "scripts/pickup.gd",
 "binding": {"component": "grove.Pickup",
             "nodes": {"gem": "Gem", "gem_mesh": "Gem/mesh", "sound": "Sound",
                       "game_state": "/root/GameState"}}}
```

The mover's binding adds engine components: `"with": {"CharacterMotion": {}, "InputActions": {"watch": ["move_back", "move_forward", "move_left", "move_right"]}}`.

On the next `import.run`, with the module loaded, every node running the script gets that component. Exported values map by field name, and exported `NodePath`s become entity ids. `nodes` paths are resolved from the scripted node (`..`, names and `/root/<Autoload>`). `with` adds engine components the translation needs beside its own, over their defaults. A bound autoload becomes a root entity named after it in every scene. Anything that can't be set is a `NeedsAgent` entry naming the field; unbound scripts stay translation work. The importer stays the scene's only writer, so a re-import keeps the attachment.

**Two imports.** The first import writes the input map and the bus layout and asks you to set `[input] map`, `[audio] buses` and `[physics] layer_pairs = [[a, b], …]` (Godot's per-object collision masks as the engine's colliding layer pairs; copy the value from the report). Without `layer_pairs` every layer collides, so an `Area3D` that masks only the player also fires on the floor it rests on: the door's trigger opened the door on tick 1. Restart, then import again, so `InputActions` is registered for `with`.

**Cross-entity calls become signals.** The pickup's `add_score` and the sound's `play()` became `AddScore` and `Play` signals handled by the target's processor. That keeps the module deterministic, at the cost of one tick.

**Checked by the gate** (`tests/gates/m5_godot_playable.rs`): the level runs 600 ticks with zero error logs; Godot's walk trace (`port/oracle/walk.playtest.ron`, 259 assertions) replays within tolerance; hashes match at 1 and 8 threads; and two camera goldens pass.

## 8. Licences (M5 5.13)
Every import writes `license-report.ron` and `license-report.md` beside the import report. The report **informs and never decides**: it lists each asset's likely origin with the evidence and its confidence, and links to the terms to read. It never says whether you may ship something. It is not legal advice.

For Godot, the evidence is:
- a licence file in `addons/<name>/` (Medium; quoted, never interpreted);
- an addon folder alone (Low);
- an addon's `plugin.cfg` name, author and version (Low, `GodotAssetLibrary`);
- `project.godot` settings whose names mention credits, licence, copyright, attribution or third party (Low).

The sample's `addons/grove_tools/` (our own MIT addon, not enabled) shows the addon evidence. Every imported asset with no evidence is listed `Unknown`, so the report accounts for everything.

**Declare what you know** in `<project>/import/licenses.toml`. Declarations are shown as `UserDeclared` and never checked; the evidence stays in the report:

```toml
[[declare]]
path = "res://addons/trees/"   # a file, or a folder ending with /
license = "CC0-1.0"
note = "from my own drive"
```

Preview the report without importing with `import.licenses {"format": "godot", "source": "../godot-sample"}`. `concordia import` prints a one-line licence summary; add `--require-license-ack` to show the report and wait for "yes" before writing anything. Import itself never waits on licences.

## 9. Known differences and gaps
**By design.** Godot and Concordia differ where Concordia follows Unreal (ADR-0282). The importer writes Godot's choice explicitly, so the game behaves as it did:
- Axes and units: Godot and Concordia are both +Y up, right-handed, −Z forward, metres. Rotations are radians, Euler order YXZ.
- `break_loop_at_end` defaults to false in Godot, true in Concordia; the importer writes false.
- Godot has no per-tick transition limit; the importer writes the state count.
- Transition cross-fade curves shape the outgoing weight in Godot and the incoming one in Concordia; the importer mirrors them.
- Light energy is unitless in Godot; Concordia uses lux and lumens (`Approximated`).
- Rigid body damping follows Godot's damp mode: added to the project default (`DAMP_MODE_COMBINE`) or replacing it.

**Gaps** (reported, never silent; values kept in provenance):
- Gamepad bindings beyond the standard layout (paddles, touchpad, misc buttons) are `Dropped`. Joypad buttons and axes on it import as `GamepadButton` and `GamepadAxis` bindings, with the action's `deadzone` as their dead zone.
- `BaseMaterial3D` detail, rim, anisotropy, subsurface, refraction and heightmap are `Dropped`. Custom shaders are a stand-in (`NeedsAgent`): there is no gdshader translator.
- Binary `.res` resources aren't read.
- `WorldBoundaryShape3D` becomes a 2 km box and `SeparationRayShape3D` a small capsule, without the plane's normal or the ray's direction.
- `NavigationLink3D`, avoidance obstacles and `enter_cost` have no engine form. Baked navigation polygons are rebuilt by Recast.
- `RichTextLabel` and other unlisted controls, progress bar styles and per-side borders.
- Particle trails, collision, sub-emitters, turbulence and curves beyond their start and end.
- Bus effects and generated audio streams (playlists, randomizers).
- Glow, tonemap, adjustments and screen-space effects wait for M16.
- Skinned meshes are not yet drawn as skinned, so the imported `Animator` doesn't drive a visible character yet.
- Calls on untyped values (`var x = get_node(...)`) resolve as `Unresolved` in `translate.inspect`; you resolve them.
- The sample's animation tree differs from Godot after a state switch, because the engines switch with different lags (ADR-0282 point 3); see `anim_tree_known_differences.ron`.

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
