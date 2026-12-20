# ADR-0524: Clips keep their source keys and their exact length
- Status: Proposed (M21 21.88, 2026-12-20)
- Date: 2026-12-20
- Builds on: ADR-0264 (the clip format), ADR-0443 (property tracks), M21 21.20 (Godot clips as `.clip.ron`)

## Context
Review D carried a `sample_rate` group from the reference port. A Godot `Animation` holds keys at any time and its own `length`. Its interpolation is per track: nearest, linear or cubic. The Godot importer sampled bone tracks into `.clip.ron` at the first rate that put every key and the length on a frame. When no rate did, it sampled at 60/s and reported the clip. A `.clip.ron`'s length is always `frames / rate`.

Fidelity check (`godot_map anim::off_frame_keys_play_at_their_times`): a fast position curve keyed at 0, 0.0123, 0.0371 and 0.25 s, a nearest scale track stepping at 0.1111 s, and a length of 0.2537 s. Godot plays the keys where they are. The 60/s resampling read the 0.0123 s peak as 0.738 of 1, with a worst error of 0.36 over the clip. The step ramped over a frame, and the clip ran for 0.2667 s. A nearest track whose keys did sit on frames still ramped between its last frame before the step and the step. A 0.001 s `RESET` clip ran a whole frame.

Unreal's AnimSequence is sampled at a frame rate, like `.clip.ron`'s bone tracks. It has no keyed bone curve to follow, so this follows Godot.

## Decision
1. `.clip.ron` gains `keyed`: bone name → `KeyedBone { values: BoneTrack, translation, rotation, scale: PartKeys { times, step } }`. A part has one value per key, with times in seconds that are strictly increasing and at least 0. A stepped part holds each key; any other part is linear, and rotations slerp. A bone is keyed or sampled (`bones`), never both. Layers apply only to sampled bones.
2. `.clip.ron` gains `length`: the exact length in seconds when it isn't a whole number of frames. It must lie in the last frame: `(frames - 1) / rate < length <= frames / rate`. `Clip::duration` and the imported `ClipData.duration` use it.
3. The clip importer turns keyed parts into keyed `Channel`s: `Step` or `Linear`, at their own times. The runtime already plays those, as it plays glTF clips. The importer's version is now 3.
4. Interchange 1.60: `IxSampledClip.keyed` (`IxKeyedBone`, `IxPartKeys`). Normalization converts the key values as it converts samples. Lowering writes `keyed`, and writes `length` from `IxAnimation.duration_s` when that isn't the frames' length.
5. The Godot importer still samples a clip when a rate puts every key and the length on a frame and no track is nearest; the sampled clip is exact. Otherwise it keeps every bone track's keys (frames at 60/s only time the length). Keys stacked at one time become two keys: the first moves just before the time (at most 0.1 ms) and the last stays on it, so the approach and the jump match Godot's. Nothing is reported.

## Consequences
- Measured after: the engine's channels match Godot's values at every millisecond of the check to 1e-5. The step lands on its key, and the clip lasts 0.2537 s.
- Keyed bones aren't shown by the animation editor's bone rows, and Create Editable Copy and rig baking don't read them (`clip_get`, `clip_copy`, `rig.bake`). An editable copy samples the imported `ClipData`, so it still works.
- Cubic Godot bone tracks still play linearly (reported, as before).
