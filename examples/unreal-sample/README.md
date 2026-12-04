# Unreal sample: Courtyard

A small Unreal Engine 5.4+ level, our own MIT work, that Concordia's Unreal importer is checked
against on a machine with Unreal (M5, plan D11). CI never opens it: it imports the synthetic
bundle `tests/fixtures/unreal/sample.ixbundle`, which `tools/fixtures/unreal/make_bundle.py`
writes from **the same layout** (`concordia_exporter/sample.py` in the exporter plugin).

Only this README, the project file and the licence are committed; no `.uasset` (plan D15).
`just export-fixtures unreal [out]` (needs `UE_EDITOR`, the path to `UnrealEditor-Cmd`):
1. copies the exporter plugin into `Plugins/` and writes concordia-gen's meshes, textures and
   sound to `target/unreal-sample-assets`;
2. runs `build_sample.py build`: imports those assets, makes the materials (graphs and
   instances) and `PM_Wood`, lays out `/Game/Courtyard` from the layout and saves it, checking
   that the exporter reads every property back as the layout says;
3. exports the level with the exporter's commandlet (`just unreal-export`);
4. runs `build_sample.py trace` in the editor at a fixed 60 Hz (`-UseFixedTimeStep -FPS=60`):
   BP_Door's play-in-editor trace, added to the bundle as `oracle/BP_Door.trace.json`.

The plugin has a C++ module, so the first time Unreal asks to build it (or build it with
`RunUAT BuildPlugin`).

## Made by hand, once
Python can't add Blueprint graph nodes (plan D15) or sculpt a landscape, so these two are made in
the editor. Run `just export-fixtures unreal` once first: it imports the assets the door uses and
stops, asking for BP_Door.

### BP_Door (`/Game/BP_Door`, parent class `Actor`)
- **Components:** `DefaultSceneRoot` (Scene); under it `DoorMesh` (Static Mesh: `SM_Door`,
  material `MI_Door`, location (0, 100, 130), Movable) and `Trigger` (Box Collision: extent
  (150, 150, 100), location (0, 100, 100), collision preset `Trigger`).
- **Variable:** `OpenAngle`, Float (double), default 90, Instance Editable.
- **Timeline:** `OpenTimeline`, length 1.0 s, not looping, not auto-playing, one float track
  `Alpha` with keys (0, 0) and (1, 1), both Auto (cubic) with flat tangents.
- **Event Graph:** `On Component Begin Overlap (Trigger)` → `OpenTimeline`'s **Play**;
  `OpenTimeline`'s **Update** → `Set Relative Rotation` (Target `DoorMesh`, New Rotation
  `Make Rotator` with Yaw = `Lerp (float)` A 0, B `OpenAngle`, Alpha the timeline's `Alpha`).
- Tag the placed instance `door`; `build_sample.py` places it at (0, 800, 0) labelled `Door`.

### The landscape (`Landscape_1`)
`build_sample.py build` writes its maps to `Saved/Concordia/Landscape/`. In Landscape mode,
**Import from File**: `Landscape_1.height.r16` (65 × 65, 16-bit little-endian), at location
(2500, −3200, 0) and scale (100, 100, 100), material `M_Landscape`, layers `Grass`
(`Landscape_1.Grass.weight.r8`) and `Dirt` (`Landscape_1.Dirt.weight.r8`). Later runs keep it
and rebuild every other actor.

## What's in it
Ground, crates (one attached to another, a physics stack with `PM_Wood`, a row drawn by one
instanced static mesh), a pillar, an orb with a noise material, an engine cube, the door, a cine
camera, an ambient sound, height fog, directional, point, spot, rect and sky lights, and the
landscape. Materials: `M_Master` (a parameterised base colour, tint, roughness and normal map)
with instances `MI_Crate` and `MI_Door`, `M_Ground` (tiled UVs, a channel mask), `M_Noise` and
`M_Landscape` (a layer blend).

## Known differences from the synthetic bundle (checked on the pre-release list)
- Collision: the synthetic bundle's simple collision is authored (`make_bundle.py`'s body
  setups); a real import makes its own unless set by hand.
- Native actors' component names (for example a sky light's) may differ from the layout's; the
  builder finds roots as roots.
