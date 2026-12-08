---
name: concordia-rig-and-keyframe
description: "Builds procedural rigs (.rig.ron: controls, parameters and units such as two-bone IK, FABRIK, CCD, aim and look-at, run by setup, forward and backward events) with rig_apply and rig_validate, keys their controls in .clip.ron clips with anim_key_set, previews and measures frames with anim_preview, capture_screenshot and rig_evaluate, bakes clips to bones or onto controls with rig_bake, tweaks copies of imported clips with additive bone layers (anim_clip_copy, anim_clip_get, anim_render, anim_clip_apply), and saves, blends and mirrors poses in .poselib.ron libraries."
when_to_use: "Use when a task asks for a character rig or IK (feet on the ground, a hand on a target, a head that looks), keyframed animation on rig controls, a clip from Blender or an imported model to edit on controls, a baked clip, or hand and face poses."
user-invocable: false
---
# Rigs and keyframes

A **rig** (`assets/anim/rigs/<character>.rig.ron`) binds to a model's skin and turns **controls** (values an animator keys and gameplay sets) into bone transforms through named **units**. A character runs it through `RigInstance` on its `Skinned` entity. **Clips** (`assets/anim/clips/<name>.clip.ron`) key the rig's controls over time; **pose libraries** (`assets/anim/poses/<name>.poselib.ron`) hold named sets of control values. Animation graphs stay in `concordia-animation-graphs`: a rig runs after the graph, on top of its pose.

Every edit below is one undo step journaled with your actor: `mcp__concordia__txn_undo {}` walks back the last one, file and all.

## 1. The rig format
```ron
Rig(
    version: 1,
    skeleton: "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b#skin/0",
    params: {"ik_weight": F32(1.0)},
    controls: {
        "foot_l_ik": (value: Transform, space: Bone("root"), shape: Some((kind: Box, size: 0.12, color: (0.1, 0.6, 1.0)))),
        "knee_l_pole": (value: Vec3, space: Bone("root"), shape: Some((kind: Sphere, size: 0.05, color: (0.1, 0.6, 1.0)))),
        "upper_arm_l_fk": (value: Transform, space: Bone("spine_2"), shape: Some((kind: Circle, size: 0.08, color: (0.1, 0.6, 1.0)))),
    },
    units: {
        "leg_l": TwoBoneIk(root: "thigh_l", mid: "shin_l", tip: "foot_l", target: Control("foot_l_ik"), pole: Control("knee_l_pole"), max_stretch: Lit(F32(1.0)), weight: Param("ik_weight")),
        "upper_arm_l": SetBone(bone: "upper_arm_l", space: Component, value: Control("upper_arm_l_fk"), weight: Lit(F32(1.0)), propagate: true),
        "foot_l_from_bone": SetControlFromBone(control: "foot_l_ik", bone: "foot_l"),
        "knee_l_from_bone": SetControlFromBone(control: "knee_l_pole", bone: "shin_l"),
        "upper_arm_l_from_bone": SetControlFromBone(control: "upper_arm_l_fk", bone: "upper_arm_l"),
    },
    setup: ["foot_l_from_bone", "knee_l_from_bone", "upper_arm_l_from_bone"],
    forward: ["upper_arm_l", "leg_l"],
    backward: ["foot_l_from_bone", "knee_l_from_bone", "upper_arm_l_from_bone"],
    symmetry: Some((left: "_l", right: "_r", axis: X)),
)
```
- `skeleton` is the skin (`asset:<model id>#skin/<n>`; `mcp__concordia__asset_list {}` lists a model's `skin/0`).
- **Controls**: `value` is `Transform`, `Vec3`, `Rotation`, `F32` or `Bool`; `space` is `World`, `Root` (default), `Bone("<bone>")` or `Control("<control>")`; `initial`, `limits` (numbers and vectors), `shape` (how the viewport draws it: `Circle`, `Box`, `Sphere`, `Diamond`, `Arrow`) and `animatable` (default true) are optional.
- **Units** read inputs: `Lit(<value>)`, `Param("<name>")`, `Control("<name>")`, `Bone("<name>")` or `Out("<unit>", "<output>")`, the only edge between units. Pure units (math, `GetBone`, `GetControl`) run when another unit uses their output; mutating units (`SetBone`, the solvers, `SetControlFromBone`) run only when an event lists them.
- **Events**: `setup` runs once when the rig binds (above: controls start where the bones are); `forward` runs every evaluation (controls to bones); `backward` turns a pose back into control values (baking onto controls and saving poses need it).
- `symmetry` pairs `_l`/`_r` names for mirrored poses.

## 2. The unit catalogue
Read the resource `concordia://rig/units` (an MCP resource, not a tool) before writing units: it lists every unit with its inputs, outputs, their types, whether it is pure, and its docs, including any custom units the project registers. The main ones: `GetBone`, `SetBone`, `GetControl`, `SetControl`, `SetControlFromBone`, `GetParam`, math (`Add`, `Sub`, `Mul`, `Lerp`, `Clamp`, `Remap`, `QuatFromEuler`, `BlendTransforms`, `Compose`, `Inverse`, ...), IK (`TwoBoneIk`, `FabrikIk`, `CcdIk`), orientation (`Aim`, `LookAt`) and constraints (`ParentConstraint`, `PositionConstraint`, ...).

## 3. Build and check a rig
Build in small edits with `rig_apply` (all or nothing; refused edits change nothing and say why). A new file needs `skeleton`:

`mcp__concordia__rig_apply {"path": "assets/anim/rigs/hero.rig.ron", "skeleton": "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b#skin/0", "edits": [{"AddControl": {"name": "foot_l_ik", "control": {"value": "Vec3", "space": "Root", "initial": {"Vec3": [0.1, 0.08, 0.0]}}}}, {"AddControl": {"name": "knee_l_pole", "control": {"value": "Vec3", "initial": {"Vec3": [0.1, 0.5, 0.6]}}}}, {"AddUnit": {"name": "leg_l", "unit": {"TwoBoneIk": {"root": "thigh_l", "mid": "shin_l", "tip": "foot_l", "target": {"Control": "foot_l_ik"}, "pole": {"Control": "knee_l_pole"}, "max_stretch": {"Lit": {"F32": 1.0}}, "weight": {"Lit": {"F32": 1.0}}}}}}, {"SetEvent": {"event": "Forward", "units": ["leg_l"]}}]}`

The other edits: `RemoveUnit`, `ReplaceUnit`, `SetInput` (one pin, e.g. `{"SetInput": {"unit": "leg_l", "input": "weight", "value": {"Param": "ik_weight"}}}`), `RemoveControl`, `ReplaceControl`, `SetParam`, `RemoveParam`. You may also write the whole file with your editor; then check it:

`mcp__concordia__rig_validate {"path": "assets/anim/rigs/hero.rig.ron"}` returns `ok`, `diagnostics` (each with a path into the file and often a suggestion), `warnings` (never fatal) and the units and controls it found.

Import it (`mcp__concordia__asset_import {"path": "assets/anim/rigs/hero.rig.ron"}`) for its `asset:<id>`, and put it on the topmost `Skinned` entity of your preview scene (`concordia-animation-graphs` shows how to make one):

`mcp__concordia__component_set {"entity": "0190a2b4-0000-7000-8000-00000000000a", "component": "RigInstance", "value": {"rig": "asset:0190a2b4-0000-7000-8000-0000000000f2", "mode": "Presentation"}}`

`Presentation` (the default) is drawn only; `Simulation` writes the pose gameplay reads (and the replay hashes): use it when gameplay depends on where the bones are. Set a control by hand with `mcp__concordia__component_patch {"entity": "0190a2b4-0000-7000-8000-00000000000a", "component": "RigInstance", "patch": {"controls": {"foot_l_ik": {"Vec3": [0.1, 0.3, 0.2]}}}}`. Edits to a rig reach a running game at once; a broken rig keeps the last good one running and logs why (`mcp__concordia__log_tail {"level": "warn"}`).

## 4. The loop: key, look, measure
1. **Edit** the rig (above), then `rig_validate` until `ok`.
2. **Key** controls. Channels are `"<control>.<field>[.<axis>]"`: `translation`, `rotation` (Euler degrees, X then Y then Z) and `scale` need an axis; `value` is a number, a flag or, with an axis, a vector. A new clip needs `rig`:
   `mcp__concordia__anim_key_set {"path": "assets/anim/clips/step.clip.ron", "rig": "asset:0190a2b4-0000-7000-8000-0000000000f2", "keys": [{"channel": "foot_l_ik.value.y", "frame": 0, "value": 0.08}, {"channel": "foot_l_ik.value.y", "frame": 12, "value": 0.25, "interp": "Cubic", "tangent": "Flat"}, {"channel": "foot_l_ik.value.y", "frame": 24, "value": 0.08}], "rate": 30, "looping": true}`
   Interpolation is `Constant`, `Linear` or `Cubic` (default); tangents `Auto` (default, never overshoots), `Flat` or `{"User": [in, out]}`. A key on a keyed frame replaces it. Remove keys with `mcp__concordia__anim_key_delete {"path": "assets/anim/clips/step.clip.ron", "channel": "foot_l_ik.value.y", "from": 10, "to": 14}`.
3. **Preview** a frame on an edit-world character (view state only: never saved or journaled; editing the clip refreshes it): `mcp__concordia__anim_preview {"entity": "0190a2b4-0000-7000-8000-00000000000a", "path": "assets/anim/clips/step.clip.ron", "frame": 12}`; `"path": null` clears it.
4. **Look** with the rig drawn on top (controls, and chains with their poles and targets; a chain is red with a line to its target when out of reach):
   `mcp__concordia__capture_screenshot {"rig": {"entities": ["0190a2b4-0000-7000-8000-00000000000a"], "show": ["controls", "chains", "targets"]}, "view_mode": "normals", "width": 480, "height": 480, "view": {"eye": [2.5, 1.2, 2.5], "target": [0.0, 0.8, 0.0], "projection": {"Perspective": {"fov_y": 0.75, "near": 0.1, "far": 50.0}}}}`
5. **Measure**, numbers not pixels: sample the clip, then evaluate the rig with those values.
   `mcp__concordia__anim_key_get {"path": "assets/anim/clips/step.clip.ron", "frames": [0.0, 12.0, 24.0]}` gives each channel's keys and its values at those frames, exactly as playback samples them.
   `mcp__concordia__rig_evaluate {"entity": "0190a2b4-0000-7000-8000-00000000000a", "controls": {"foot_l_ik": {"Vec3": [0.1, 0.25, 0.0]}}}` returns every bone's `local`, `model` and `world` transform and `stats`: per solver `reach_error` (metres, or radians for aim), `converged`, `iterations`, `degenerate` and `clamped`, plus `rejected_writes`. Unreachable targets show as a `reach_error`, never as NaN.

A loop is clean when its first and last frames give the same pose (key frame 0 and the last frame alike, then compare `rig_evaluate` at both). To play a control clip in the game, give the character `mcp__concordia__component_set {"entity": "0190a2b4-0000-7000-8000-00000000000a", "component": "RigClipPlayer", "value": {"clip": "assets/anim/clips/step.clip.ron", "speed": 1.0, "looping": true, "weight": 1.0}}`; it is read when play starts and layers over the graph.

A clip file looks like this (keys sorted by frame):
```ron
Clip(
    version: 1,
    rate: 30,
    frames: 24,
    looping: true,
    rig: Some("asset:0190a2b4-0000-7000-8000-0000000000f2"),
    curves: {
        "foot_l_ik.value.y": [
            (frame: 0, value: 0.08, interp: Cubic, tangent: Auto),
            (frame: 12, value: 0.25, interp: Cubic, tangent: Flat),
            (frame: 24, value: 0.08, interp: Cubic, tangent: Auto),
        ],
    },
)
```

## When to bake
- **Shipping:** nothing to do. Importing a clip that names a rig bakes it to bone tracks (`clip/<name>` of the clip's asset), which plays through `AnimPlayer` or a graph on characters with no `RigInstance`.
- **Freezing a rig layer** (foot IK over a walk, say) into a clip of its own: `mcp__concordia__rig_bake {"clip": "assets/anim/clips/step.clip.ron", "to": "Bones", "path": "assets/anim/clips/step_baked.clip.ron"}`.
- **Editing a clip made elsewhere on controls** (from Blender through `gen_run`, or a model's imported clip): bake it onto controls, which runs the rig's `backward` event at every frame and keeps only the keys a curve needs within `tolerance`: `mcp__concordia__rig_bake {"clip": "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b#clip/walk", "to": "Controls", "path": "assets/anim/clips/walk.clip.ron", "rig": "asset:0190a2b4-0000-7000-8000-0000000000f2", "tolerance": 0.0001}`. Then key it like any clip. The rig needs a `backward` unit for each control it should recover (`rig_validate` warns when one is missing).

## Tweak an imported clip's bones (layers)
To adjust a model's clip without a rig, work on an editable copy with additive bone layers (what the Sequence editor's Tracks group does):
1. **Copy** the imported clip to a text clip (its bone motion, sampled): `mcp__concordia__anim_clip_copy {"clip": "asset:0190a2b4-5c6d-7e8f-9a0b-1c2d3e4f5a6b#clip/walk", "path": "assets/anim/clips/walk_edit.clip.ron"}`.
2. **Read** what it animates (bones and parts, keys, events, layers), and samples per frame when asked: `mcp__concordia__anim_clip_get {"clip": "assets/anim/clips/walk_edit.clip.ron", "samples": true, "bones": ["upper_arm_r"], "from": 10, "to": 10}`.
3. **Look** before keying: `mcp__concordia__anim_render {"clip": "assets/anim/clips/walk_edit.clip.ron", "frame": 10, "layers": {"upper_arm_r.rotation.z": 20.0}}` draws the character with that layer value as if keyed (an image, plus each joint's place in it); it never saves.
4. **Key** the layer: `anim_key_set` with `"target": "layers"` and channel `"<bone>.<translation|rotation|scale>.<x|y|z>"` (rotation in degrees, after the track's; scale multiplies). Only parts the clip animates take layers.
5. **Bake or drop** them, and edit notifies, in one undo step: `mcp__concordia__anim_clip_apply {"clip": "assets/anim/clips/walk_edit.clip.ron", "edits": [{"ApplyLayers": {}}, {"AddEvent": {"name": "footstep", "frame": 12}}]}` (`RemoveLayers` drops them instead). On an imported clip, `anim_clip_apply` takes notify edits only, written to the model's `.import.ron`.

## When to use a pose
Use a pose for a shape you will reuse (a fist, an open hand, a guard stance), a key pose to block a clip with, or the other side of the body:
- save a character's current controls (all, or `controls`): `mcp__concordia__rig_pose_save {"entity": "0190a2b4-0000-7000-8000-00000000000a", "library": "assets/anim/poses/hand.poselib.ron", "pose": "fist", "controls": ["index_l", "thumb_l"]}`;
- apply one to the character, blended by `weight` (0 keeps the current values, 1 is the pose; rotations slerp, flags switch at half): `mcp__concordia__rig_pose_apply {"entity": "0190a2b4-0000-7000-8000-00000000000a", "library": "assets/anim/poses/hand.poselib.ron", "pose": "fist", "weight": 0.5}`;
- mirror it onto the other side by the rig's `symmetry`, or key it into a frame of a clip (one undo step): `mcp__concordia__rig_pose_apply {"clip": {"path": "assets/anim/clips/wave.clip.ron", "frame": 24}, "library": "assets/anim/poses/hand.poselib.ron", "pose": "fist", "mirror": true}`.

A library names its rig and holds any subset of its controls per pose:
```ron
PoseLibrary(
    version: 1,
    rig: "asset:0190a2b4-0000-7000-8000-0000000000f2",
    poses: {
        "fist": {
            "index_l": Transform((translation: (0.0, -0.07, 0.015), rotation: (0.0, 0.0, -0.70710677, 0.70710677), scale: (1.0, 1.0, 1.0))),
        },
    },
)
```
