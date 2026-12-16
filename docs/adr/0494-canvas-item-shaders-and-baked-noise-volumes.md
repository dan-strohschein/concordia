# ADR-0494: Canvas-item shaders as UI materials, and noise textures baked to volumes
- Status: Proposed (M21 21.59, 2026-12-16)
- Date: 2026-12-16
- Builds on: ADR-0441 (Godot shaders to Slang materials), ADR-0455 (the `Ui` material domain), ADR-0484 and ADR-0492 (render targets drawn on the CPU and the GPU), ADR-0446 (Godot-parity noise), ADR-0455 and ADR-0459 (packed texture arrays)

## Context
The reference port's actors translator hit two gaps (PORTING.md 72, 73).

- **73:** the importer translated spatial, sky and fog shaders but refused `shader_type canvas_item`. Four port shaders are canvas items: a feedback-advect step drawn into a render target (an array uniform `sources[24]`, a loop with `break`/`continue`), a screen murk over the whole screen (a `hint_screen_texture` read), a boss bar and a realm map (`TEXTURE`). Unreal draws such a shader as a User Interface-domain material (`MD_UI`), into a render target (`DrawMaterialToRenderTarget`) or on a UMG brush.
- **72:** three port effects preload a `NoiseTexture3D` (a `FastNoiseLite` baked to a volume) and bind it to a `sampler3D`. Nothing was imported and `sampler3D` read zero. Unreal uses a volume texture asset (`UVolumeTexture`), or a pseudo volume texture (slices laid out in a 2D texture, read with the `PseudoVolumeTexture` material function) where real volumes aren't available.

## Decision
1. **A canvas item is a new kind in the same translator** (`ShaderKind::CanvasItem`, stage `Canvas`), lowered as sky and fog are. Nothing parallel.
   - It lowers in the `Ui` domain. Its one drive is the base slab's base colour, written from `COLOR` (straight alpha). The interchange's `IxSlang.ui` (1.46) makes the material lower in the `Ui` domain.
   - Built-ins: `UV` the box's UV, `COLOR` on entry the tint, `SCREEN_UV`/`SCREEN_PIXEL_SIZE`/`FRAGCOORD` from the pixel and viewport, `VERTEX` the box pixel, `TIME`.
   - `TEXTURE` is renamed in the tokens to the UI module's `ui_texture` parameter and declared as a white colour texture. When it is declared, `COLOR` on entry is the tint times the texture (Godot's rule).
   - `discard` makes the pixel transparent. Lighting outputs (`NORMAL`, `NORMAL_MAP`, `LIGHT_VERTEX`, `SHADOW_VERTEX`) are dropped: UI materials are unlit.
   - `vertex()` and `light()` aren't run (NeedsAgent). Blend modes other than mix and disabled are approximated.
   - On a widget, `CanvasItem.material` (`IxUiElement.material`, 1.46) fills the box as `Background::Material`, tinted by the box's colour. A `TextureRect`'s picture is the material's `ui_texture`, and the material draws it.
   - Array uniforms are one parameter per element (`sources_0` … `sources_23`), set from scripts through the existing material-parameter path.
2. **A screen read in a canvas item stands in** with the scene stand-in and a NeedsAgent note. A UI material draws over the finished frame or into a render target and has no scene copy behind it. Unreal would use a post-process material or a scene capture. The engine has neither for UI.
3. **The GPU runs the Slang; the CPU runs the stand-in.** A Slang material's texture parameters are among the textures its material loads (`material_textures`), even where the stand-in doesn't sample them. A render-target draw on the GPU (21.57) runs the translated Slang. The CPU painter (21.49) and UI bakes (every widget material, 21.40) evaluate the stand-in graph. It follows straight-line `fragment()` code exactly and falls back to constants for loops, branches, user-function calls and array or volume samples.
4. **`sampler3D` is a pseudo volume texture.** A volume is packed as square slices stacked in one 2D texture, each between one-row gutters, one mip (`TextureArray::pack_volume`). The layout is the texture array's (`<name>_layout`).
   - Translated `sampler3D` uniforms declare that layout and sample with `sample_volume` / `sample_volume_level` in `shader_lib.slang`. These blend the two slices around w, wrapping in depth.
   - `ArrayLayout::volume` reads the layout back from the packed image's size. `RunCtx::set_volume_texture_parameter` binds a volume and its layout in one call, as Unreal's `SetTextureParameterValue` takes a volume texture.
5. **Noise textures are baked at import.**
   - A `NoiseTexture2D` or `NoiseTexture3D` `.tres` is sampled with the engine's Godot-parity `FastNoiseLite` (21.29) at its size: invert, normalize (over the whole volume) and seamless (a cross-fade over the blend skirt near each far edge).
   - `FastNoiseLite` gains `get_image_3d`, `get_seamless_image` and `get_seamless_image_3d`.
   - The result travels as an `IxBakedTexture` (1.46). It lowers to a linear grey PNG under `textures/`, registered under the resource's path, so `asset_ref("res://….tres")` resolves it. Volumes get no mips.

## Consequences
- All four port canvas shaders translate. The murk's screen read stands in and needs an agent.
- The three `NoiseTexture3D` sites have an asset to bind.
- Open:
  - A canvas item's `vertex()` and `light()` aren't run.
  - Screen reads in UI materials have no scene behind them.
  - The CPU stand-in doesn't follow loops, branches or calls, and widget boxes are baked on the CPU. A widget filled by such a shader (the boss bar) shows its constant stand-in until UI material boxes are drawn on the GPU. Drawing the material into a render target and showing that works today.
  - Volumes are pseudo volume textures, not RHI 3D textures. They have one mip, and depth filtering is two bilinear taps.
  - Non-square volume slices are baked square.
  - A noise texture's `color_ramp` and `as_normal_map` aren't applied.
  - Seamless noise matches Godot's tiling, not its texels.
  - Noise textures that are sub-resources of a scene (bound in a material's `shader_parameter`) aren't baked; only `.tres` files are.

## References
Epic's public docs: the User Interface material domain, `UKismetRenderingLibrary::DrawMaterialToRenderTarget`, `UVolumeTexture` and the `PseudoVolumeTexture` material function, `UMaterialInstanceDynamic::SetTextureParameterValue`. Godot's class reference and shading-language docs: the canvas-item shader's built-ins and render modes, `NoiseTexture2D`, `NoiseTexture3D`, `Noise.get_image`, `get_image_3d` and `get_seamless_image`. No engine source was read.
