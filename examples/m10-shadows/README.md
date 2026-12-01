# m10-shadows

Gate scenes for M10's advanced shadows (`plans/M10-advanced-shadows.md`), compared against the path
tracer (`concordia-pathtrace`, direct light only). Built by `just shadows-build`
(`tests/tools/shadows_build.rs`) from built-in meshes, generated meshes (a rock, a column and a
capsule) and a generated leaf texture, whose sidecars hold their recipes (`gen.restore` remakes
them; the `.glb` and `.png` files are not in git).

- **`lantern_hall`**: a 48 × 28 m hall (open above) of 13 crate rows, 2,136 still casters, lit by
  20 shadowed lanterns; 32 walkers (`Movable` capsules) stand in the aisles.
- **`spell_arena`**: M4's arena (pillars, an arch, rubble and rocks) under 24 shadowed spot lights
  and 24 shadowed point lights, 16 of them `Moving …`, with 64 characters, from M4's isometric view.
- **`glass_hall`**: a 16 × 10 m hall in fog (0.05 per metre). The sun shines through red, amber and
  blue stained glass and one open window onto the floor; a lamp stands behind a translucent screen
  (alpha 0.35) at the east end; three alpha-cutout foliage panels stand under a spot light at the
  west end. A blue pane (`Moving glass`) hangs in the red beam and a crate (`Moving crate`) sits in
  the open one.
- **`rubble`**: M4's `spell_arena_soft` (the arena under its eight 0.4 m lights), the camera low
  over the rubble, where PCSS under-softens large lights (M4 4.7d).

The gate (`tests/gates/m10_*.rs`, `just gate M10`) moves every entity named `Walker`, `Character`
or `Moving` along a scripted sequence. Its references are `m10_<scene>_<view>` in
`tests/golden/m4_reference`.

## Licence

Everything here is our own work: CC0-1.0.
