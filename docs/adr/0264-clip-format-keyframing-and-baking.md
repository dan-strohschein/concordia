# ADR-0264: The clip format, keyframing, preview and baking
- Status: Proposed (M12; decisions approved by the author 2026-12-02; filled in by 12.10a, 12.10b and 12.11)
- Date: 2026-12-02
- Builds on: ADR-0016 (M12), ADR-0074 (clips bound by bone name), ADR-0260, ADR-0262; shared with M13 (ADR-0017) for curves

## Decision
1. **`.clip.ron`** (OQ3) in `concordia-anim`: `Clip { version, rate, frames, looping, rig, curves, bones, events }`; key times are integer frames (OQ6); control rotations are Euler degrees per axis in a declared order (OQ7); bones are baked as quaternions.
2. **One curve module (R16):** `concordia-anim::curve`, keyed Hermite curves with `Auto` (clamped), `Flat` and `User(in, out)` tangents, holding outside the keys. The glTF cubic sampler shares its basis, and M13's `FadeCurve::Curve` wraps it.
3. **Baking is import (R7):** `concordia-anim` owns the clip importer and a `ClipBaker` trait; the rig module supplies the baker. A project without `[rig]` gets a diagnostic for a clip that names a rig.
4. **Live control playback (R18)** is a rig-side `RigClipPlayer`; M12 changes nothing in `.animgraph.ron` or the graph evaluator (M13 owns version 2).
5. **Keyframe methods** (`anim.key_set`, `key_get`, `key_delete`) are document transactions; `anim.preview` is view state, never saved, journaled or hashed.

## Consequences
### As built: items 1–3 (12.10a, 2026-12-02)
1. **The format.** `concordia_anim::Clip` is read by `read_clip` and written by `write_clip` through `concordia-scene`'s document writer, as `.animgraph.ron` is. Canonical text sorts fields and map keys, so the written order is `bones, curves, events, frames, looping, rate, rig, version`; the plan's example (any order, with or without `interp`/`tangent`, which default to `Cubic`/`Auto`) reads and rewrites to that form.
   - `curves`: channel name → keys `(frame, value, interp, tangent)`. Channel names parse as `<control>.<field>[.<axis>]` (`ChannelName`). `translation`, `rotation` and `scale` need an axis, and `value` (number, flag or vector controls) takes one optionally. Rotation values are Euler degrees. The Euler order is the rig control's, so the clip stores none. Tangent slopes are in value units per frame.
   - `bones`: bone name → `BoneTrack { translation, rotation, scale }`, each list either empty (left at rest) or `frames + 1` samples (frames 0..=frames).
   - `events`: event name → the frames it fires at, strictly increasing. This shape makes repeated events (footsteps) one canonical entry.
   - Timing: duration = `frames / rate`. A looping clip's end is its frame 0 (`ClipCurves::frame_at` wraps with `rem_euclid`, as `advance` does), and a key at `frames` only shapes the approach to the end.
   - Validation collects every problem as a `ClipDiagnostic { kind, path (JSON Pointer), message, suggestion }`, sorted by path: the header (version 1, rate ≥ 1, frames ≥ 1, and a rig whenever there are curves), channel names (with the nearest field or axis as the fix), keys (order, range, finite), bone sample counts and values, and events. `validate_against(controls)` adds unknown controls, with the nearest control's channel as the fix (`concordia_core::suggest::did_you_mean`, the engine's shared Jaro–Winkler helper).
2. **Curves.** `concordia_anim::curve` provides `Curve` (validated `CurveKey { x, value, interp, tangent }`), `Interp { Constant, Linear, Cubic }`, `Tangent { Auto, Flat, User(in, out) }` and `Hermite` (the basis weights at `s` and `blend`).
   - A key's `interp` shapes the segment after it.
   - Cubic segments use the first key's out slope and the second key's in slope, scaled by the span.
   - `Auto` is flat at the curve's ends and at local extrema. Elsewhere it is the Catmull-Rom slope clamped to three times the smaller neighbouring secant (Fritsch–Carlson), so a curve of `Auto` keys is monotone between keys and never overshoots, which a property test checks.
   - Values hold outside the keys, and NaN holds the first key.
   - The glTF cubic sampler in `clip.rs` uses `Hermite` with the same arithmetic, so its results are bit-identical. M13's `FadeCurve::Curve` is to wrap `Curve` (points on 0..=1 with `User` tangents).
3. **Import.** `ClipImporter` (`*.clip.ron`) writes one `clip/<file stem>` `ClipData` artifact, so `AnimPlayer` plays `asset:<id>#clip/<stem>` unchanged.
   - A clip without a rig converts its bone tracks to linear channels bound by bone name, at times `frame / rate`, with events in seconds.
   - A clip with a rig goes to the injected `ClipBaker` (`version`, `dependencies`, `bake`). Without a baker, import fails with a `Bake` diagnostic at `/rig` that suggests `[rig]`.
   - The rig and the baker's dependencies are import dependencies, so editing them re-imports the clip, and the baker's version is part of the importer's.
   - Every result passes `validate_clip`.
   - `[anim]` registers the importer without a baker (`concordia_anim::importers()`, chained in `concordia-app`'s project modules like VFX's). The rig module supplies the baker in 12.11.

Items 4 and 5 are completed by 12.10b and 12.11.
