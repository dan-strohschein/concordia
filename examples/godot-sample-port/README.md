# The Godot sample's port (M5 5.8)

`examples/godot-sample` (an MIT Godot 4.7 mini-level) brought into Concordia the way an agent
ports a game: `import.run` lowers the scenes, and the four GDScripts are translated with the
`translate_*` tools into the native module `grove` (`scripts/grove-port`).

| Godot script | Component (`grove.*`) | Bound to |
|---|---|---|
| `pickup.gd` | `Pickup` | the pickup area; `Gem`, `Gem/mesh`, `Sound`, `/root/GameState` |
| `mover.gd` | `Mover` (+ `InputActions`, `CharacterMotion`) | the player |
| `door.gd` | `Door` | the door; its exported `hinge` and `trigger` |
| `game_state.gd` (autoload) | `GameState` | the `GameState` entity the import adds to each scene |

## Layout

- `scripts/grove-port/`: the translation; `tests/oracle_*.rs` are the oracle suites, translated
  from `oracle/godot/test_*.gd`.
- `oracle/godot/`: the GDScript oracle suites and their runner, run inside the unchanged sample:
  `godot --headless --path examples/godot-sample --script <abs>/oracle/godot/runner.gd`;
  `runner_output.txt` is its captured output.
- `port/units/`: one translation unit per script (status, history, oracle suites, binding).
- `port/oracle/`: `baseline.ron` (from the runner's output), `walk.bindings.ron`, and the trace
  converted by `translate.oracle` (`walk.replay.ron`, `walk.playtest.ron`, `walk.expected.ron`).

## Play it

1. `just native-fixtures`, then copy `target/native-fixtures/out/grove_port.<so|dylib|dll>` to
   `build/`.
2. `concordia import godot <abs>/examples/godot-sample --dest imported/sample --project .`
3. Set what the import report asks for: `[input] map = "imported/sample/project.input.ron"` and
   `[audio] buses = "imported/sample/audio/default_bus_layout.buses.ron"`, and the
   `[physics] layer_pairs` value the report gives (Godot's collision masks); import again (the
   mover's `InputActions` exists once the input map is loaded).
4. Open `imported/sample/scenes/grove.scene.ron`; `translate_verify {"playtest":
   "port/oracle/walk.playtest.ron"}` replays Godot's trace.

`imported/`, `build/` and `port/oracle/results/` are local (`.gitignore`). The gate is
`tests/gates/m5_godot_playable.rs`.
