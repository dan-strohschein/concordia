# ADR-0421: Clip format additions for the animation editors
- Status: Accepted (M20 20.9, 2026-12-08; proposed at 20.0)
- Date: 2026-12-08
- Builds on: ADR-0420 (the animation editors); the `.clip.ron` format (M12)

## Context
The Sequence editor needs four things in a text clip that the format can't hold:
- notify tracks;
- a preview mesh;
- a link back to the imported clip a copy came from;
- bone tweaks that leave the copied motion untouched.

Notifies on imported clips need their track placement too.

## Decision
1. **The version stays 1.** Every new field is defaulted and left out of the text when empty, so existing clips read and write byte for byte.
2. **`notifies: NotifyLayout { tracks: Vec<String>, placed: BTreeMap<String, Vec<String>> }`.**
   - Text clips store events as name → frames, so `placed[name]` runs parallel to `events[name]` and gives each instance its track. A missing entry means the first track.
   - It is cosmetic: playback ignores it.
   - Moving, removing or renaming an event keeps the two in step.
3. **`preview_mesh: Option<AssetRef>`** and **`source: Option<AssetRef>`**. `source` is the imported clip that Create Editable Copy sampled.
4. **`layers: BTreeMap<String, Vec<Key>>`: additive bone channels.**
   - Channels are named `<bone>.<translation|rotation|scale>.<x|y|z>`. Rotation is in Euler degrees, applied after the track's rotation, and scale multiplies.
   - They are sampled with the shared Hermite keys, and added in `Clip::bone_clip` and at import, so the runtime sees one baked motion.
   - `ApplyLayers` bakes them into the bone tracks and clears them.
5. **Imported clips.**
   - Their notifies stay in `ModelSettings.clip_events` (times in seconds).
   - Track placement goes in one new defaulted field, `clip_notify_tracks: BTreeMap<clip, NotifyLayout>`.
6. **Shared sampling.** `sampled_clip`, `bone_tracks` and `reduce_keys` move from `concordia-rig` into `concordia-anim`, so the copy and the rig bake share one sampler.

## Consequences
- A copy's bone tracks can make a large file, and every write keeps the whole file twice in undo. 20.3 measures this. If it is too large, a new ADR will choose diffs or a sample sidecar.
- Layers apply only to text clips. Imported clips get them through Create Editable Copy.

## As built (20.3–20.8)
- `reduce_keys` stayed in `concordia-rig`: only the rig bake uses it. `sampled_clip` and `bone_tracks` moved as decided.
- Layers fold in `Clip::layered_bones` (`clip_text/layers.rs`), which `bone_clip` and `anim.clip_get`'s samples use. A layer on a part the clip doesn't animate is refused, since it would silently do nothing.
- `anim.render` previews layer values through `layers` (the clip with those values keyed at the shown frame), so a preview is exactly what Key writes.
