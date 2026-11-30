# m9-photon

Gate scenes for M9's global illumination (Photon), compared against the path tracer
(`concordia-pathtrace`). Built by `just photon-build` (`tests/tools/photon_build.rs`) from built-in
meshes and the materials here; nothing is downloaded or generated outside the tool.

Every scene is a closed room, so no light leaks in or out. Each has an eye-level scene camera; the
references add a high three-quarter view from a corner (`m9_<scene>_eye`, `m9_<scene>_iso` in
`tests/golden/m4_reference`).

- **`atrium`**: a 12 × 8 × 12 m hall whose roof has a 4 m opening; the sun falls through it onto the
  floor and everything else is lit by its bounce (a red banner bleeds colour).
- **`dark_room`**: an 8 × 4 × 8 m room lit only by three glowing panels (150 nits).
- **`door`**: two rooms joined by a doorway in a 20 cm wall; the west room has a point light, the
  east one (the cameras') only what comes through. The `Door` stands open against the west room's
  wall; the dynamics gate (9.6) closes it, lets GI settle, and opens it.
- **`gallery`**: a tall mirror, a glossy ball and a clear-coated block under two spot lights and a
  ceiling fill.
- **`fog_hall`**: a 20 m hall with a sunbeam through two high windows and two glowing lamps, filled
  with fog (0.04 per metre), a translucent screen (alpha 0.35) standing across it before the lamps.

## Licence

Everything here is our own work: CC0-1.0.
