# ADR-0531: The UI's blend space: linear or sRGB-encoded
- Status: Proposed (M21 21.96, 2026-12-21)
- Date: 2026-12-21
- Builds on: ADR-0060 (the in-game UI), ADR-0530 (box blends), M21 21.86 (after-tonemapping materials)

## Context
The UI is drawn after tone mapping straight into the output, an sRGB target, so every blend (premultiplied over, add, subtract) happens on linear colour. Godot's 2D canvas with `use_hdr_2d` off (the project setting `rendering/viewport/hdr_2d`, default false) blends sRGB-encoded colour in an 8-bit canvas, and so does Unreal's Slate by default (it renders and blends widgets in gamma space; HDR output composites the UI separately, a renderer-wide choice). 21.93 measured the gap on the GPU: the reference port's inventory slot ring (a subtract of sRGB 0.1 at 0.6) over white, sRGB 0.5 and 0.2 gives 240, 112 and 36 in Godot and 254, 126 and 46 in the engine; 50% white over black is 128 in Godot and 188 in the engine. Every translucent box has the same gap.

## Decision
1. **`UiBlendSpace { Linear, Srgb }`**, `Linear` by default so existing content and goldens don't move. It is a field of `UiRoot` (`blend_space`), where the project-wide canvas settings (size, stretch, aspect) already live and which the importer fills from the project's settings for every root. As in Unreal and Godot it is one choice for the whole frame, not per widget: the draw list's `space` is `Srgb` when any root asks for it (`UiDrawList::append` keeps it). The interchange carries it as `IxUiScaling.blend_space` (1.65).
2. **Rendering.** In the sRGB space the tone mapper writes display-encoded colour into an 8-bit UNORM canvas (21.86's encoded path; the HDR-format canvas when after-tonemapping materials also run), the UI draws into it in a pass of its own with `UiPush.flags` bit 1 set, so `ui.slang` writes premultiplied sRGB-encoded colour (`encode(c)·a`) and the fixed-function blend (over, add, subtract) works on encoded values, clamped as an 8-bit canvas is. A plain pass decodes the canvas into the output under the editor overlays. Every UI paint goes through the one fragment exit, so solids, gradients, textures, glyphs, nine-patch pieces and triangles all honour it. The linear space is today's single pass. The render graph and shader are backend-neutral: Vulkan and Metal take the same path (Metal builds only on macOS; its code is unchanged and symmetric).
3. **Godot import.** `rendering/viewport/hdr_2d` off (or absent) maps to `Srgb`, on to `Linear`, with an Info `ui_blend_space` entry. A `CanvasItemMaterial`'s add and subtract are Info: they now blend in Godot's space.

## Consequences
- The slot ring measures 240, 112 and 36 and the mix 128, within 1 of 255 of Godot.
- A frame in the sRGB space costs one 8-bit canvas and one extra full-screen pass.
- Gradients still interpolate their stops in linear colour before encoding; Godot interpolates encoded colours, so a translucent gradient differs slightly between the two.
- Roots that disagree share the sRGB space; a per-root space would need one canvas per change of space and is not built.
