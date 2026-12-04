# Godot sample: Grove

A tiny Godot 4.7 level, our own MIT work, that Concordia's M5 importer is tested on (ADR-0126).
**Generated:** don't edit it by hand. `just godot-sample` rewrites it with
`tools/fixtures/godot/make_sample.py` (binary assets from `concordia-gen`), lets Godot import it,
captures the oracle (`tests/fixtures/godot/oracle`) and updates `tests/fixtures/fixtures.lock.ron`.
`GENERATED.ron` lists every file and what made it; the rest are Godot's `.import`/`.uid` sidecars.

Open it in Godot 4.7 and run it: the player walks a scripted path (`input/walk.inputs`), collects
the gem (score 1) and opens the door.

## What's in it
- `scenes/grove.tscn`: ground, wall, pillar and boulder (glTF), a sun and a lantern, two cameras,
  `WorldEnvironment` (fog, glow), a static floor and wall, the player (`CharacterBody3D`, M12's
  mannequin with an `AnimationTree`: an idle/walk state machine, a `OneShot` and a `Blend2`), a
  falling crate (`RigidBody3D`), the door and its trigger, a `NavigationRegion3D` with a baked
  mesh and a `NavigationAgent3D`, and a `Control` HUD.
- `scenes/pickup.tscn`: the gem (`Area3D`, `pickup.gd`), its particles (`GPUParticles3D`) and its
  sound (`AudioStreamPlayer3D` on the `SFX` bus), instanced in the grove with overrides.
- `materials/`: `StandardMaterial3D` with `uv1_scale` (ground), triplanar (boulder), an offset UV
  (crate), an emissive gem, and a `ShaderMaterial` (`shaders/toon.gdshader`, the stand-in case).
- `data/loot.tres`: a `script_class` resource (`LootTable`).
- `scripts/`: typed GDScript: `game_state.gd` (the `GameState` autoload), `pickup.gd`,
  `mover.gd`, `door.gd`, `loot_table.gd`.
- `project.godot`: an input map, the autoload, layer names, Jolt physics at a fixed 60 Hz.
- `addons/grove_tools/`: an editor plugin of our own (not enabled) with its own MIT `LICENSE` and
  a `plugin.cfg`, the licence report's addon evidence (M5 5.13).

## Godot defaults that differ from Unreal's (by design; the importer writes them explicitly)
- Axes and units: Godot is +Y up, right-handed, forward is −Z, 1 unit = 1 m. Unreal is +Z up,
  left-handed, forward is +X, 1 unit = 1 cm.
- Rotations: Godot's Euler order is YXZ, in radians in scripts.
- `AnimationNodeOneShot` and transitions default `break_loop_at_end` to false; Concordia's format
  (following Unreal) defaults it to true (ADR-0282).
- State machines have no per-tick transition limit in Godot; Unreal's state machines have one
  (`max_transitions_per_tick`, ADR-0282 point 11).
- Cross-fade curves shape the outgoing weight in Godot and the incoming one in Concordia
  (ADR-0282 point 4).
- Lights use Godot's arbitrary energy units, not Unreal's physical units (lux, candela).
- `StandardMaterial3D` has an explicit UV1 scale/offset and triplanar switch; Unreal does the same
  in the material graph.
- Physics ticks are fixed per project (60 here); Unreal substeps a variable frame by default.
