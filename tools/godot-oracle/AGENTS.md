# tools/godot-oracle: agent notes

## Purpose
A headless Godot 4.7 project (our own GDScript, MIT-safe) that plays the animation-graph cases in
`tests/fixtures/anim/oracle/` and writes what Godot measured, so `concordia-anim` can be checked
against Godot's `AnimationTree` within 1e-4 (M13 13.0). The format and how each node maps are in
`README.md`.

It also captures the Godot sample (`examples/godot-sample`, M5 5.3): `run.sh sample` runs
`oracle.gd --sample <kind>` from outside the sample's project for `scene_bounds`, `probe`,
`trace` and `anim_tree` (`sample_capture.gd`), writing `tests/fixtures/godot/oracle/<kind>.json`.
The probe records seeded `RandomNumberGenerator` draws (`randi`, `randf`, `randi_range`,
`randf_range`; checked by `concordia-translate-harness`'s `GodotRng`) and a navigation path.
`anim_tree` (M5 5.5) plays the sample's `AnimationTree` from the script in `anim_tree.spec.json`
(Godot parameter paths); `concordia-tests`' `godot_anim` plays the import against it.

`noise_oracle.gd` (M21 21.29, `just godot-noise-oracle`) samples `FastNoiseLite` over a fixed set
of settings and points (1D, 2D and 3D), makes small `Noise.get_image` images, and records
`Image.set_pixel`/`get_pixel` per format, writing
`crates/concordia-script-guest/tests/fixtures/godot_noise.json` for the SDK's bit-exact parity
tests (`noise`, `image`).

## Invariants
- Only the official prebuilt Godot binary runs it (`GODOT_BIN`, default
  `target/toolchain/godot/4.7/godot`). Never build Godot from source; never clone, download or
  vendor its source onto the machine (author's rule, 2026-12-03).
- CI never runs Godot. The committed `<case>.json` is the truth; `just godot-oracle` regenerates it.
- Deterministic output: fixed dt, sorted keys, full-precision floats, no randomness. Reruns give the
  same bytes.
- The GDScript is written from the class reference and measured behaviour, never translated from
  Godot's source. No Unreal or other source-available engine code.
- A difference from the engine is explained and recorded (`known_differences.ron`), never loosened.
- Helpers load relative to `oracle.gd` (never `res://`), so it runs as a `--script` from outside a
  project. Sample captures fail on any Godot error line (bar the exit-time leak report).
- Sample captures disable the scene's processing, so bounds are the authored pose; `anim_tree`
  drives only the tree with manual `advance` (a zero advance first).

## How to test
- `just godot-oracle` (needs the binary), then `cargo nextest run -p concordia-tests --test
  integration -E 'test(/anim_oracle/)'`.
- `just godot-sample`, then `-E 'test(/godot_sample::/)'` (the probe and trace tests run Godot
  themselves when the binary is present). The captures are checked by `godot_import::`
  (`scene_bounds`), `godot_anim::` (`anim_tree`) and `concordia-translate-harness`'s `godot_rng`.
- `git diff tests/fixtures/anim/oracle` after a rerun shows any change in Godot's answers.

## References (Godot 4.7 class reference, docs.godotengine.org/en/stable)
- `AnimationMixer` (`callback_mode_process`, `advance`, `root_node`, `deterministic`,
  `add_animation_library`), `AnimationTree` (`tree_root`, parameters).
- `Animation` (`add_track`, `TYPE_POSITION_3D`/`ROTATION_3D`/`SCALE_3D`, `*_track_insert_key`,
  `track_set_interpolation_type`, `track_set_interpolation_loop_wrap`, `loop_mode`),
  `AnimationLibrary`.
- `Skeleton3D` (`add_bone`, `set_bone_parent`, `set_bone_rest`, `reset_bone_poses`,
  `get_bone_pose_position/rotation/scale`).
- `AnimationNodeBlendTree`, `AnimationNodeAnimation`, `AnimationNodeBlend2` (`sync`),
  `AnimationNodeOneShot` (`request`, fades and curves, `break_loop_at_end`, `mix_mode`),
  `AnimationNodeTimeScale`, `AnimationNodeTimeSeek` (13.7: `seek_request`, `explicit_elapse`),
  `AnimationNodeTransition` (`transition_request`, `xfade_time`,
  `xfade_curve`, input reset), `AnimationNodeStateMachine`,
  `AnimationNodeStateMachineTransition` (switch and advance modes, `advance_condition`,
  `priority`, `reset`), `AnimationNodeStateMachinePlayback` (`travel`), `AnimationNode`
  (filters).
- `Curve` (`add_point`, tangents, `sample`), `JSON` (`stringify` with `full_precision`),
  `Engine.get_version_info`, `SceneTree` scripts (`-s`).
- `Basis` (`from_scale`, `*`), for rests with non-uniform scale (13.3b).
- M5 5.3 (sample captures and the sample): `SceneTree` (`physics_frame`, `process_frame`),
  `Node` (`process_physics_priority`, `find_children`), `Node3D`, `VisualInstance3D.get_aabb`,
  `PackedScene`/`SceneState`, `ProjectSettings` (`get_global_class_list`), `InputMap`,
  `InputEvent.as_text`, `RandomNumberGenerator`, `NavigationServer3D` (`map_get_path`,
  `map_get_iteration_id`), `NavigationMesh`, `CharacterBody3D.move_and_slide`, `Input.action_press`,
  `Area3D.body_entered`, `AnimationTree`/`AnimationNodeBlendTree`/`AnimationNodeStateMachine`,
  `GPUParticles3D`, `AudioBusLayout`, `StandardMaterial3D`, `ShaderMaterial`, and the "TSCN file
  format" page (sections, `node_paths`, `editable`, instances). Command line: `--headless`,
  `--script`, `--import`, `--fixed-fps`.
- No Godot source file was read for 13.0, 13.3b or M5 5.3, 5.5 and 5.7.
- M21 21.29, a breach recorded: while working out the noise and image rounding, the builder downloaded
  a few Godot engine source files (noise, FastNoiseLite wrapper, image, math) to a scratch folder and
  read them, against the rule above. They were deleted the same day. Nothing from them was committed:
  the noise is Auburn's MIT FastNoise Lite (`third_party/fastnoise-lite`), and Godot's rounding is
  pinned by measuring the official 4.7 binary (`noise_oracle.gd`).
