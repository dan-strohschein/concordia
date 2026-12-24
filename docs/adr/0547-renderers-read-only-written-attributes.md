# ADR-0547: Particle renderers read only the attributes some module writes
- Status: Proposed (M21 21.112, 2026-12-23)
- Date: 2026-12-23

## Context
The shard burst (`examples/m11-sparx`, the M11 gate's mesh particles) lost all its glass shards on every backend. The golden (#392, 2026-12-05) shows 21 shards at tick 240; Vulkan and Metal drew none, while `vfx.stats` counted 24 live particles. The vfx_overdraw view, which draws without a depth test, lit 0 pixels, so the shards were not hidden: they had no area.

In 21.47 (#550) `collide_plane` gained `size_reach` and so reads `size`, listed under `zeroed` (a reader's default of zero). An emitter that collides but never sizes its particles now has a `size` region that no module writes. The mesh vertex stage scales the mesh by `size.x`, and uses 1 only when the layout has no `size` region. It took the region's zero, so every shard collapsed to a point. Sprites have the same rule (`SPRITE_FALLBACK_SIZE` only without a region), and so does `color` (white only without a region).

## Decision
1. `AttributeRegion.written` records whether some use writes the attribute. Always-present built-ins count as written, because the simulation writes them.
2. The vertex stage reads a renderer's `size` and `color` only from a written region (`SpriteRow::written_word`). An attribute that is only read as zeroed is absent to the renderers, so they take their fallbacks: size 1 for meshes, the fallback size for sprites, white tint. This is Niagara's rule: a renderer binding an attribute the emitter never sets uses the binding's default.
3. Modules still read the zeroed region as before (`collide_plane` touches at the centre).

## Consequences
- The shard burst draws its 21 shards again on Vulkan, at the golden's pixels (21 blobs, 199 pixels changed by 24 levels or more, as in the golden). The Metal golden predates the bug, so it should match again without a re-bless.
- `assert_particles_drawn` (the M11 gate) now requires 200 pixels to change by 8 levels or more, not any single pixel. That is how the loss went unnoticed: 1 noise pixel passed.
- No interchange, schema or kernel change. Pools keep the same layout.
