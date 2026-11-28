# ADR-0181: Destruction caches
- Status: Accepted (M8 8.6, 2026-11-28; plan question Q3, approved by the author 2026-11-27; details decided under the author's M8 autonomy grant)
- Date: 2026-11-28
- Builds on: ADR-0072 (replay format), ADR-0032 (edit and play worlds), ADR-0180 (fracture), M4 4.12d (replay format 2)

## Context
A heavy set piece (a wall collapsing in a cinematic) should be simulated once while authoring, then played back cheaply and identically, optionally handing over to live simulation part-way. Text formats are the engine's source of truth and binary data lives only in `.concordia/ddc` (CLAUDE.md), so a cache can't be a committed blob by default. Replay format 2 already records a play session as text (inputs, external outputs, per-tick hashes) and keeps the world's values at each checkpoint in the DDC ("stills"); Q3 asked caches to reuse that rather than build a second recording system.

## Decision
1. **A cache is one breakable's collapse:** for each tick of a range, the transform of every part descended from it. Parts are named by their deterministic ids (UUIDv5 of parent and lowest piece, 8.3), so a recording and its playback agree on identity.
2. **Compression:** positions quantized to a step (default 1 mm) in the breakable's space, rotations as smallest-three quaternions in 16 bits per component. A sample is kept only when linear interpolation between the samples kept around it would miss it by more than the step (or 0.1° in rotation). Resting and steady parts shrink to their keyframes; a free fall at 1 mm keeps most of its ticks, so there the saving is the sample's size (19 bytes against about 40 for a raw transform). **Keyframes** every `checkpoint_every` ticks (replay format 2's interval, default 60; a `destruction.record` parameter) and on each part's first tick also keep the part's velocity and its `Fragment` (pieces, damage, broken bonds): the state a checkpoint still would hold for it. The encoding is postcard, versioned (`CACHE_VERSION`).
3. **Where it lives:** the encoded cache is in the DDC. The `.breakable.ron` recipe gains `caches: { name: (key, recipe, ticks, rate_hz, checkpoint_every, replay) }` (text): the DDC key, the blake3 of the recipe it was recorded with, its length and rate, and the replay recorded alongside it, if any.
4. **The recipe hash and the pieces key leave `caches` out,** so recording a cache never invalidates the pieces or itself.
5. **Invalidation:** playback refuses a cache whose recipe hash differs from the recipe's now (error kind `CacheStale`, with the suggestion to record again), and one missing from the DDC (`CacheMissing`). Nothing plays a stale cache silently.
6. **Recording:** `destruction.record { action: start | stop, entity, name, checkpoint_every }`, play only. Start arms a recorder for the breakable (a play-world resource, never hashed); after every `destruction.break` tick it samples the breakable's parts, following splits by the parts' derived ids. `fracture.generate` keeps a recipe's caches, so changing a recipe makes them stale, never lost. Stop encodes and stores the cache and writes its entry into the recipe as a document edit (undoable, like `fracture.generate`).
7. **Playback:** `destruction.play { entity, name, live_at? }`, play only. The breakable gives up its body and fragment; parts are spawned as recorded with no body, carrying a `Played { cache, tick }` marker, and their `Transform` is set from the cache each tick; no breaking or simulation runs for them. Past the end, they hold the last pose. At `live_at` they switch to live simulation: bodies enabled with the velocity of the latest keyframe at or before it, and `Fragment` state restored from it, so breaking continues. At a keyframe the switch continues the recording to within the quantization step (a test pins 2 mm five ticks on).
8. **Rebuilding from text (8.6b):** recording with `replay: <path>` (while `replay.record` runs) names the replay, the breakable and the play clock's tick at the first sample in the entry. `destruction.rebuild` leaves a recorder armed at that tick for the next play session, runs the replay (`replay.run`), and keeps the result only when its key equals the entry's: deterministic simulation gives the same bytes. A missing cache whose entry names a replay suggests `destruction.rebuild`.
9. **Committed copies (8.6b):** `destruction.export` writes the cache's bytes to a project `.dcache` file and names it in the entry (`file`); playback reads it when the DDC lacks the cache, and only if its content key matches (Q3: binary in git only when asked).

## Consequences
- Playback costs a decode and a transform write per part per tick: no contacts, no breaking.
- A cache is exact to its quantization step, not bit-exact. A live switch at a keyframe continues the recorded simulation closely; between keyframes it continues from the keyframe's velocities, close but not identical.
- Building this found an older bug: `integrate_velocity` moved dynamic bodies a tick ahead of physics, so bodies made mid-play started a tick of motion off. It was fixed first (the scene's `Driven` resource).
- Text keeps the source of truth: a fresh clone without the DDC has the entry and the replay, and gets the binary back by rebuilding (8.6b), or by recording again.
- Recording changes the recipe's file (a new `caches` entry), but not its pieces' key.

## Alternatives considered
- **Committed binary caches by default:** simple to ship, but binary in git against the text-first rule, and silent drift when the recipe changes. Kept behind an explicit `destruction.export`.
- **Replaying the whole simulation as the cache:** exact, but costs the full simulation, which is what a cache avoids.
- **Storing full stills every tick:** reuses stills verbatim, but JSON of every component per tick is far too big. Keyframes keep the still's content only for the breakable's parts, at the checkpoint interval.
- **Alembic-style per-vertex caches:** pieces are rigid, so a transform per part is enough.
