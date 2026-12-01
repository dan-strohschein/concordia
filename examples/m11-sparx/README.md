# m11-sparx

Gate content for M11's particles (Sparx): seven scenes and seven effects, built by `just
sparx-build` (after `just wasm`) (`tests/tools/sparx_build.rs`) through the Engine API. The M11 gate
(`tests/gates/m11_sparx.rs`, `m11_sparx_perf.rs`) runs on them.

The effects in `vfx/` use only built-in modules and are written canonically by the builder, which
fills in their materials' asset ids. Generated files aren't in git: `gen.restore` (or any gate
test) makes the shard mesh and the smoke and glow textures from their sidecars' recipes, and
`concordia_tests::sparx::restore` draws the flame flipbook (4 × 4 frames of 64 px).

- **`campfire`**: logs on a stone floor. Flipbook flames (unlit, additive), embers in curl noise,
  and soft smoke sorted by view depth. The effect's `heat` is bound to the fire's
  `PointLight/intensity_lumens` through `game_params` (`VfxEffect.params`).
- **`spark_fountain`**: two fountains over a stepped floor, one colliding through `scene_depth`,
  the other through `scene_sdf`. The lowest step lies behind the camera, off screen: only the SDF
  fountain bounces off it.
- **`comet_trail`**: a comet orbiting the origin on an Event graph (`graphs/comet_orbit.graph.ron`),
  trailing a ribbon spawned per metre travelled, with a glowing head.
- **`shard_burst`**: mesh shards from a `VfxBurst` that a gameplay module raises every 1.5 s: the
  shard source's `shards.Timer` (`scripts/shard-timer`, built by `just wasm` into `build/`, which
  isn't in git).
- **`million_motes`**: 1,000,000 motes in one pool under gravity, drag and curl noise, refilled
  as they die (the throughput scene).
- **`brazier_hall`**: 128 campfires on bronze braziers, seen from an isometric orthographic camera
  (the many-instances scene).
- **`glass_and_fog`**: a lit smoke column between two glass panels in a fogged hall under Photon;
  the sun falls through a roof opening and a beam shades the column's upper half.

What each scene still waits for (sprites and meshes in 11.8, ribbons in 11.9, the `vfx.*` methods
in 11.11) is in the plan's 11.13 *As built* entry.

## Licence

Everything here is our own work: CC0-1.0.
