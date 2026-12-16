# ADR-0491: Particle collision events, sub-emitters, following the emitter, and custom vertex streams 1–3
- Status: Proposed (M21 21.56, 2026-12-16)
- Date: 2026-12-16
- Builds on: ADR-0486 (emitters spawning at another emitter's particles), ADR-0487 (death events), ADR-0488 (kill on contact), ADR-0485 (the `custom0` vertex stream)

## Context
21.51 and 21.52 left four items open:

1. **Collision events.** `FromParticles` spawns at another emitter's live particles (Niagara's location events) or its deaths (death events). Niagara also has collision events: a collide module generates one per contact, and an event handler spawns where it happened. The Sparx collide modules recorded no contact, and 21.53's kill on contact raised no event.
2. **Godot's sub-emitters.** A `GPUParticles3D` names another particle node in `sub_emitter`. Its process material's `sub_emitter_mode` fires that node's particles constantly, at the end of a particle's life, at a collision or at its start. The import dropped all of it.
3. **The particle addon's `follow_emitter` and `sub_emitter_event`.** `follow_emitter` pulls particles towards the emitter each step, so a world-space ribbon traces a projectile's path. `sub_emitter_event` spawns into another emitter of the system at a particle's death, on its first update, or continuously at a rate. Both were dropped.
4. **`CUSTOM1`–`CUSTOM3`.** Script meshes carried only `custom0`. A gdshader reading `CUSTOM1`–`3` read zero, and was noted. Unreal has up to eight UV channels (`TexCoord[n]`).

## Decision
1. **`SourceEvent::Collision`** spawns at each particle that touched a collider in the source's last step, whether it bounced or was killed.
   - **The collision flag.** `collided` is a per-tick flag kept in the Update kernel's locals, beside `alive`. It is not stored in the pool, and modules can't declare it as an attribute (`contract::TICK_FLAGS`).
     - `collide_plane`, `collide_depth` and `collide_sdf` write 1 on contact, before the kill or the bounce.
     - The Update glue returns `alive | collided << 1`.
   - **The collision list on the GPU.**
     - Only an emitter that another emitter spawns at by collision (`Effect::collision_source`) stores the flag. Its Update entry writes it to a per-pool `collide_flags` buffer.
     - Its records carry `SPARX_COLLISIONS` (record flag 8). For such a record, the frame runs a fourth scan (`collide_prefix`).
     - `sparx_compact` lists the contacts in list order, in the per-slice `collided` buffer. `sparx_finalize` keeps their count in counter word 8 (`SPARX_COLLIDED_NOW`, `COUNTER_WORDS` 9).
     - The sourced record's list word points at the `collided` buffer.
     - No atomics: the order is the reference's.
   - **Push constants and versions.** `SparxSimPush` gains `collide_flags`, `collide_prefix` and `collided` (23 words). `SparxInitPush` gains `collide_flags`, which init clears. The template is now version 9.
   - **The CPU reference.** It keeps the same list (`EmitterSim::collided`).
2. **Interchange 1.44: `IxSpawn::FromEmitter.on`** (`IxSpawnEvent`: `Location`, `Death` or `Collision`; Location is the default and isn't written). It lowers to `SourceEvent`.
3. **Godot's sub-emitters merge into their parent's effect.**
   - The parent becomes an `IxParticleSystem` of two emitters, named after the two nodes. The second spawns `FromEmitter` at the first by mode:
     - constant → `Location`, one each step; the frequency is Approximated;
     - at end → `Death`, `sub_emitter_amount_at_end`;
     - at collision → `Collision`, `sub_emitter_amount_at_collision`.
     - Counts are clamped to 1..=64.
   - `sub_emitter_keep_velocity` is Approximated.
   - The sub-emitter node maps to no effect of its own. An Info note names its parent. Its own parameters are still read and reported there.
   - `SUB_EMITTER_AT_START`, and a `sub_emitter` that names no `GPUParticles3D` with a `ParticleProcessMaterial`, are Dropped on `sub_emitter_mode`. The other node then plays on its own.
4. **The addon's events and following.**
   - **`sub_emitter_event`.** The target emitter's spawner is replaced by `FromEmitter` at the sender:
     - `ON_DEATH` → `Death` with `count`;
     - `CONTINUOUS` → `Location`, one each step, with `rate` Approximated.
   - **The target's pool.** It is `max_particles`, or else the addon's own estimate.
   - **What's dropped or approximated:**
     - `ON_SPAWN` is Dropped, because Sparx has no spawn events.
     - `inherit_velocity` and `inherit_color` are Approximated.
     - An unknown, self or second receiver is Dropped, because a Sparx emitter has one source.
   - **`follow_emitter`.** It becomes `IxParticles.follow` (`IxFollow`: `strength`, `offset`; interchange 1.44). That lowers to a new built-in module, `follow_emitter`: velocity ← lerp(velocity, (target − position) / dt, strength). The target is the offset through the emitter's transform for World emitters (`follow` = 1), and the offset itself for Local ones. It runs after every force, so it overrides them by its strength, as the addon does.
5. **`custom1`–`custom3`**, alongside `custom0`, on `MeshArrays` (protocol, codec, WIT `mesh-arrays`), the transient `MeshStreams` and `MeshData`.
   - `MeshData` holds them as `#[serde(skip)]`, so the artifact format doesn't change and no format version moves, as with 21.50.
   - The forward pass reads each as its own bindless stream. `DrawPush` grows `custom1`–`custom3` and is now 19 words.
   - The streams pass through `VsOut`, `UvPoint` and `ShaderIn`. The path tracer and the stand-ins read zero.
   - The translator maps `CUSTOM1`–`CUSTOM3` to `gd_cx.i.custom1`–`3` with no note.

## Consequences
- Every particle item that 21.51 and 21.52 left open is closed. The reference port uses none of them, so its import counts don't change. The import of other projects using sub-emitters or the addon's events does.
- Open:
  - A collision source writes a flag per listed particle and scans them every step. An emitter nobody spawns at by collision pays nothing, but its pool still holds the three buffers (3 words a slot).
  - Godot's `SUB_EMITTER_AT_START` and the addon's `ON_SPAWN` have no Sparx counterpart. Neither do the inherited velocity and colour.
  - A continuous event's rate isn't kept: Sparx spawns per step.
  - A sub-emitter's own sub-emitter isn't chained, because Sparx sourced emitters can't be sources.
  - Imported meshes still carry no custom streams. `.tres` `ARRAY_CUSTOM*` data is reported as before.
  - The meshlet, shadow and VSM paths read custom streams as zero.
