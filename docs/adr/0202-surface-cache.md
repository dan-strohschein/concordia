# ADR-0202: The surface cache
- Status: Accepted in part (M9 9.3a, 2026-11-29: cards, the atlas, the capture budget; 9.3b, 2026-11-29: capture; 9.4a, 2026-11-29: direct light; 9.4b, 2026-11-29: radiosity; 9.4c, 2026-11-29: the scheduler and recapture)
- Date: 2026-11-29
- Builds on: ADR-0200 (Photon's architecture), ADR-0068 (the material programs that capture will run)

## Context
A GI ray that hits a surface needs its lit colour without shading the full material at the hit. Photon keeps, per mesh, a few cards that capture the material (albedo, normal, emission, opacity) into a shared atlas, lit later in the cards themselves; a hit reads the card under it.

## Decision
1. **Cards** are axis-aligned boxes in the mesh's space, each seeing the surfaces that face one of the six axes from its front face. Triangles group by dominant axis, each group splits into depth layers at gaps over 5% of the mesh's size (so a torus's hole or a room's inside gets its own card), and the two nearest layers of one facing merge until the count fits (32 by default, at least 6). Placement is deterministic. Test meshes reach ≥ 99% coverage; without layers a torus falls under 90%.
2. **Resolution and LOD:** texels per metre across the card's two tangent axes, halved per LOD; a card's LOD follows its size on screen.
3. **Atlas:** one power-of-two square; a quadtree gives each card the smallest power-of-two square holding it, first free depth-first, with freed squares merging back. Deterministic for a given sequence of requests.
4. **Capture budget:** per frame, cards largest on screen first (ties by id) until the texel budget is spent, smaller ones filling what remains; the first is captured even over budget so a large card isn't starved.
5. **Capture (9.3b):** the renderer draws each scheduled card's instance with its own material program (`card_capture_fs`, specialized to the program's shape like the forward shader) under an orthographic view of the card's box from outside its face, into the card's whole atlas square (u along its first tangent axis, v along its second, so a long card is stretched to fill its square). Three atlas textures: albedo and opacity (`Rgba8Unorm`); octahedral shading normal, depth across the card (0 at its face) and coverage (`Rgba16Float`); emission in nits, unexposed (`Rgba16Float`). One render pass captures every card of a frame: each card's square is cleared and drawn under its viewport and scissor, against one atlas-sized depth target cleared once, since squares never overlap. A GI technique opts in through `Technique::surface_cache`. An instance's cards are captured once and kept until it leaves the frame; recapture on change is 9.4's.
6. **Direct light (9.4a):** a compute pass lights every captured card texel (world position from the card's clip → world and captured depth) with the sun and the punctual lights, shadowed by sphere tracing the global distance field rather than the camera's shadow maps, which don't cover off-screen cards; the result, albedo / π · irradiance + emission, goes to a fourth atlas texture (radiance, `Rgba16Float`, written as storage).
7. **Radiosity (9.4b):** each lit card texel traces a few cosine-weighted rays a frame through the global distance field; a hit finds its card by projecting into the cards of the instances whose bounds hold it (the best-facing one whose captured surface is within two voxels) and reads its radiance; a miss reads the sky's SH9. The estimate is blended over frames into indirect irradiance (a pair of textures swapped each frame, since the frame graph can't read last frame's value from a texture it writes this frame), which direct light adds the next frame. Light runs before radiosity, so radiosity sees this frame's radiance; bounces accumulate one per frame. A furnace (every surface emitting) settles at Le / (1 − ρ) without gaining energy.
8. **Scheduling (9.4c):** cards are lit within a texel budget a frame: dirty ones first (newly captured or recaptured; all of them when a light, the sun, the sky or an instance changes), largest on screen first, then round robin by how long since each was lit. An instance that moves or changes material is captured again.

## Consequences
- Axis-aligned cards can't see into deep cavities; coverage is measured per mesh and reported (the GI report, 9.9), and hits there fall back to the mesh's mean material (the plan's risk table).
- Power-of-two squares waste up to three quarters of a long card's square; a shelf packer can replace the quadtree later without changing the cards.

## Alternatives considered
- **Oriented cards from PCA of surface clusters:** fewer cards on rotated geometry, but less predictable and harder to test; the meshes are in their own space, mostly axis-aligned.
- **A card per triangle cluster with arbitrary planes:** better coverage of curved shapes at a much higher card count.
