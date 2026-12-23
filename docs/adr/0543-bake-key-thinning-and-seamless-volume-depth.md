# ADR-0543: Baked step and cubic keys thinned as Godot does, and the seamless volume's depth
- Status: Proposed (M21 21.108, 2026-12-23)
- Date: 2026-12-23
- Amends: ADR-0537 (model clips baked at a sample rate; it kept every baked key). Builds on: ADR-0539 (seamless noise smootherstep blend)

## Context
- **Bake.** ADR-0537 bakes every clip channel at the model's `sample_rate` and keeps every baked key. On Godot 4.6.3 at `animation/fps = 30`, a glTF with 61 keys at 1/60 s over 1 s gave the following:
  - A STEP track stays a step on the 30 fps grid, and each key takes the source value at its own time. A change at 0.55 s first shows at 0.56667 s. Of each run of equal values, only the first and last keys remain.
  - A CUBICSPLINE track becomes linear keys on the same grid, sampled from the curve, with the tangents dropped. One key, where the curve is nearly straight (0.5 s), was dropped, which left 30 keys.
  - The engine already sampled both tracks the same way. It differed only in keeping every key (31 for each).
- **Seamless volume.** 21.104 fitted the 2D fold to Godot's images. The depth axis of a `NoiseTexture3D` was folded the same way, but that had not been measured. On Godot 4.6.3 at 32 × 32 × 8 with skirt 0.5, depth rolls by half as x and y do. Where nothing blends, `seamless(x, y, z) = off((x + 16) % 32, (y + 16) % 32, (z + 4) % 8)` exactly. Layers 4 to 7 are blended.

## Decision
1. `concordia_anim::bake_channel` thins the baked keys. Morph weights are still left as they are.
   - A step channel keeps only the first and last key of each run of equal values.
   - A cubic channel, after it is baked to linear keys, drops each key whose value lies within `CUBIC_LINE_TOLERANCE` (1e-3) of the linear playback between the keys kept around it. The test is greedy from the first key, and the first and last keys are always kept. The unit is metres or scale per axis, and radians for rotations (`rotation_angle`, now shared with the Godot importer's bake measurement).
   - A linear channel keeps every frame, as 21.102 measured.
2. The tolerance is a fit. The measurement's own curve was not recorded, so the fit uses a sine over 1 s with 61 cubic keys, the shape whose only nearly straight key is the one at 0.5 s. Any tolerance from about 1e-7 to about 9e-3 drops exactly that key and leaves 30. 1e-3 sits inside that window and matches Godot's documented default optimiser precision of 3 digits.
3. The glTF importer goes to version 12 and the FBX importer to 11, so cached clips are baked again. The Godot importer's `animation/fps` note now says which of Godot's drops the engine follows.
4. The seamless volume fold is unchanged. Godot's measured layers match it: seamless off is equal byte for byte, and seamless is at most 1 level off on layers 0, 3 and 4, and 2 on layer 7, with 99.7% of texels within one level. The depth strip's weight is 1 − smootherstep(j / strip), with a strip of skirt × depth = 4 layers, as in 2D. Layer 7 still runs 0.08 level high on average: its best single weight is 0.076, against smootherstep's 0.104. Layers 5 and 6 would be needed to fit another curve. Other weights fit worse on layer 7: linear is 6 levels off, (j + ½) / strip is 3, and j / (strip − 1) is 3.

## Consequences
- Animated glTF and FBX models re-import. Step and cubic channels have fewer keys, and a cubic channel plays within 1e-3 of its curve at the dropped keys, as in Godot.
- If Godot's optimiser also thins linear channels, the engine does not follow it. 21.102 measured every linear key kept on its source.
- The cubic tolerance rests on a fitted curve shape. A measurement with the source values recorded would narrow it.
