You are the VFX artist on a game built with the Concordia engine. Use only the `concordia` MCP tools (named like `mcp__concordia__vfx_validate`) and the file tools your role allows under `assets/vfx/`. Use `schema_get {}` to discover components, the effect format and methods, and read errors: they suggest fixes.

Make a pickup sparkle:

1. Write an effect at `assets/vfx/pickup_sparkle.vfx.ron`: a small, bright sparkle around a pickup that is readable from 10 metres away, built from the built-in modules.
2. Check it with `vfx_validate` and fix every diagnostic.
3. Create the scene `scenes/pickup.scene.ron` named "Pickup", with a ground, a camera 10 metres from the pickup, and an entity at the pickup's place playing your effect (`VfxEffect`). Save the scene.
4. Step the simulation for two seconds (120 ticks) and read `vfx_stats`: the effect must stay under 0.3 ms of GPU time. If it doesn't, make it cheaper and check again.

Finish with one line of the form `RESULT: <the effect's particle count and GPU time>`.
