# M12 rigging gate content

Original fixture characters and scenes for Milestone 12's gate (`just gate-tests M12`), our own
work under CC0-1.0. Nothing here resembles any existing game's characters.

- `assets/characters/*.glb`: capsule and box segments skinned rigidly to bones, coloured from a
  procedural palette, drawn by `tests/src/rig_fixtures.rs`:
  - `mannequin`: a 22-bone biped (root, pelvis, two spine bones, neck, head; per side thigh, shin,
    foot, upper arm, forearm, hand, index finger and thumb, suffixed `_l`/`_r`), with a looping
    48-frame walk at 30 fps (`clip/walk`) and a rest-pose idle (`clip/idle`);
  - `strider`: a body on four three-bone legs (`leg_<fl|fr|bl|br>_<upper|lower|foot>`);
  - `reed`: a 12-segment stalk (`seg_00` to `seg_11`);
  - `crane`: a base and a four-joint arm (`joint_1` to `joint_4`).
- `scenes/`: `mannequin`, `strider` (a stepped floor of static colliders), `reed`, `crane` and
  `crowd` (1,000 walking mannequins, each one skinned entity). Each has a camera and a sun; the
  rigs come with M12's later steps.
- `assets/anim/rigs/mannequin.rig.ron` (12.5): the mannequin's FK arms and pelvis and two-bone IK
  legs. `assets/anim/clips/wave.clip.ron` (12.11): a looping 48-frame wave at 30 fps keyed on the
  rig's right-arm controls, which import bakes into a skeleton clip (`clip/wave`) that plays with
  no rig. Both have committed sidecars, so their asset ids are fixed.

Rebuild everything with `just rig-build`. `rig_fixtures_are_deterministic` fails if the committed
characters differ from what the builder makes.
