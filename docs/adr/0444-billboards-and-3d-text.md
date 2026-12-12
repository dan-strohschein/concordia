# ADR-0444: Billboards and 3D text
- Status: Accepted (M21 gate 21.23, 2026-12-12; proposed M21 21.19, 2026-12-11)
- Date: 2026-12-11
- Builds on: ADR-0060 (the in-game UI and its glyph atlas), ADR-0386 (CPU/GPU material parity), ADR-0441 (render state), ADR-0101 (shared render vocabulary)

## Context
Games draw camera-facing sprites (Godot's `Sprite3D`, Unreal's Billboard and Material Billboard components) and world-space text (Godot's `Label3D`, Unreal's Text Render component). Both must hide behind nearer geometry, sort with other translucent surfaces, and look the same to the path tracer. The engine already had world-space UI roots (`UiRoot` with `RootSpace::World`), but those are projected to the screen and drawn in the UI pass after the scene, with no depth test.

## Decision
1. **Billboards and text are ordinary draws.** `Billboard` and `TextRender` (in `concordia-render-types`) become mesh draws each frame. Their world matrix faces that frame's camera, and they draw with a derived material. Culling, translucent sorting, shadows, fog, motion and the path tracer then treat them like any mesh; there is no dedicated sprite pass.
2. **Placement is shared.** `concordia_render_types::sprite` turns a component and the camera into a draw: the facing (camera, upright about Y, or fixed), the fixed screen size, the pivot and the offset. The GPU renderer and both tracers call the same code, so they see the same oriented quad.
3. **Derived materials and generated assets.** A billboard's material is its own material, or an unlit sprite material, changed by the component: tint, texture, region, blending, sides and depth test. Its reference is keyed by content. Text is drawn as glyph meshes with atlas pages as textures. Both are served by `GeneratedSource`, which sits in front of each renderer's asset source. The GPU forgets generated meshes and pages that no frame has drawn for 120 frames.
4. **Text reuses the UI's text path, not the world-root UI pass.** `TextRender` is shaped by `concordia-ui`'s `shape` and rasterized by its `GlyphAtlas`, through the `TextLayout` trait that `concordia_ui::WorldText` implements. The app injects it into the renderer and the path tracer. There is no second font path. We chose glyph quads in the forward pass over a depth-tested UI pass because UI quads would need the scene's depth buffer, would not sort with translucent surfaces, and would be invisible to the path tracer.
5. **No outline yet.** The atlas holds coverage masks only. An outline needs a second, dilated raster per glyph, so the importer reports Godot's outline as Approximated.

## Consequences
- Sprites and text are shadowed, fogged, depth-tested and traced with no new pass or shader.
- Text renders only where a text layout is injected. The app always injects one; bare renderers and tracers skip text and say so.
- Each glyph page is a texture at RGBA8. A cheaper path (an R8 coverage texture read as alpha) would need a material channel option.
