# ADR-0513: Negative fog volumes and post-process materials after tone mapping
- Status: Proposed (M21 21.86, 2026-12-20)
- Date: 2026-12-20
- Builds on: ADR-0441 (material domains), M21 21.17 (fog volumes), M21 21.61 (screen-reading canvas items as post-process materials)

## Context
Review D carried two Approximated gaps from the reference port. First, a Godot fog shader or `FogMaterial` can write a negative `DENSITY` to remove fog. The engine clamped each volume at zero, so a negative volume did nothing. Second, a `canvas_item` shader reading `hint_screen_texture` ran as a post-process material before tone mapping, over the HDR scene. Godot's 2D canvas (with `use_hdr_2d` off, its default) draws after the 3D view is tonemapped. It reads and writes sRGB-encoded display colour.

Fidelity checks (GPU readback):
- Fog: the sky seen through world fog of 0.1/m and a 4 m box of density -0.1. Godot's documented result removes the fog inside the box, which brightens the sky ×1.492. The engine measured ×1.000. A negative box alone must not brighten the sky.
- Screen: a frame cleared to linear (1.6, 0.3, 0.05) with Linear tone mapping, under a canvas shader that moves half way to Rec. 601 grey and then halves. Godot gives bytes (106, 80, 59). The engine gave (198, 134, 117), out by 92/255.

## Decision
1. **Signed fog density.** `FogVolume.density` is in -1000..=1000 (it was 0..=1000), and the fog material's `fog.density` drive is signed. Each volume adds its signed extinction and scattering to the froxel media. `fog_integrate` clamps the sum per froxel: extinction at 0, and scattering to between 0 and the extinction left. So a negative volume subtracts from the world's fog and from other volumes, never below zero. This follows Godot's documented behaviour (`FogMaterial.density`: "negative values can be used to subtract fog from other FogVolumes or global volumetric fog"). Unreal's Local Fog Volumes have no subtraction.
2. **Blendable location.** `Material.blendable_location: BlendableLocation { BeforeTonemapping (default), AfterTonemapping }` follows Unreal's Blendable Location for Post Process materials. Validation refuses a non-default value outside the `PostProcess` domain. With `AfterTonemapping`, the tone mapper writes sRGB-encoded display colour into an HDR intermediate (`tonemap.slang` `MODE_ENCODED`). The material passes read and write that intermediate, with their colour capped at 0..1. A plain pass (`MODE_DECODE`) then writes it to the output, and the UI and editor overlays draw over it.
3. **In its box.** A post-process material draws only inside its widget's box (`UiMaterialFill.rect`), as a Godot canvas item does. Elsewhere the scene shows through. A full-screen box covers the whole frame, as before.
4. **Import.** Interchange 1.59 adds `IxSlang.after_tonemapping`. The Godot importer sets it for every screen-reading canvas item, and its `hint_screen_texture` note becomes Info. Fog shaders' `DENSITY` and `FogMaterial.density` are kept signed, with no note.

## Consequences
- Measured after the change: fog ×1.506 against Godot's ×1.492 (0.9 %, froxel sampling), and a negative box alone leaves the sky at 0.896 of 0.9. Screen: (106, 80, 58) against (106, 80, 59).
- A frame with an after-tonemapping material costs one more full-screen pass and an HDR-sized intermediate. Frames without one are unchanged.
- Godot projects with `use_hdr_2d` on draw 2D in linear space. That case is not distinguished: such a canvas item still reads encoded colour.
- Screen-reading items on canvas layers above the UI still draw under the UI.
