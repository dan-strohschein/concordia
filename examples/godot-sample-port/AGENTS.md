# godot-sample-port

**Purpose:** the Godot sample's GDScripts translated with the 5.7 workflow (M5 5.8) into the
native module `grove` (`scripts/grove-port`), attached through the units' bindings on import.

**Invariants**
- Structure comes from the tools: `translate.scaffold` made the skeletons and suites, `translate.mark`
  set statuses and bindings, `translate.oracle` made the baseline and converted the trace. Never
  hand-edit `port/units/*.unit.ron` or `port/oracle/{baseline,walk.*}.ron`; rerun the tools.
- The module is stateless and deterministic: state lives in components, math goes through
  `concordia_script_guest::math` (libm), and every effect is a write, command or signal.
- Godot's `_physics_process` runs before its physics step and the step's `body_entered` arrives at
  the next one; the processors run in `PrePhysics` and read the next-tick `ContactBegan`.
- Translated GDScript names stay (exported fields bind imported values by name).

**How to test:** `cargo nextest run -p grove-port` (the oracle suites; with
`CONCORDIA_ORACLE_RESULTS=port/oracle/results` they record results for `translate.verify`), and the
gate: `just native-fixtures` then `cargo nextest run -p concordia-tests --test integration -E
'test(/^m5_godot_playable::/)'`.

**Clean-room references:** Godot's class reference (docs.godotengine.org, stable 4.7):
`@GlobalScope` (`deg_to_rad`, `move_toward`, `wrapf`), `Input.get_vector` (length limited to 1),
`Area3D.body_entered`, `CharacterBody3D`, `AudioStreamPlayer3D.play`, `Node3D.hide`. No Godot
source was read; values were checked against the prebuilt Godot 4.7.2 binary's oracle output.
