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
To be completed by 12.10a, 12.10b and 12.11.
