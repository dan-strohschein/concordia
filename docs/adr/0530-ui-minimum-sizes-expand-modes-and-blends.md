# ADR-0530: UI minimum sizes, picture expand modes and box blends
- Status: Proposed (M21 21.93, 2026-12-21)
- Date: 2026-12-21
- Builds on: ADR-0060 (the in-game UI), ADR-0386 (render), M21 21.77 and 21.82 (UI fidelity)

## Context
Review D left three UI groups of the reference port Approximated. An anchored box's `custom_minimum_size` was dropped: the interchange's `Anchored` placement had no minimum, though the engine's `anchored_rect` already clamps to `UiNode.min_width`/`min_height`. A `TextureRect`'s `expand_mode` was dropped: the engine measured every picture at its texture's size in flow (Godot's KEEP_SIZE) and ignored the texture for anchored boxes. And a `CanvasItemMaterial` subtract blend drew as black at the box's opacity times its colour's luminance (21.82), because neither the engine's UI nor UMG has a subtract blend.

Godot's class reference: a `Control` is never smaller than its combined minimum size (`custom_minimum_size` and what its content needs), anchored or not and as its parent resizes. A `TextureRect`'s minimum is, per `expand_mode`: KEEP_SIZE the texture's size, IGNORE_SIZE nothing, FIT_WIDTH a width equal to the current height, FIT_WIDTH_PROPORTIONAL that times the texture's aspect, FIT_HEIGHT and FIT_HEIGHT_PROPORTIONAL the same across. `BLEND_MODE_SUB` subtracts the item's colour.

## Decision
1. **Anchored minimums.** `IxUiPlacement::Anchored.min_size` (interchange 1.64) lowers to the node's `min_width`/`min_height`, which `anchored_rect` already holds at any parent size, growing as the grow directions say (UMG's `SizeBox` minimum desired size, applied to anchored slots too).
2. **`UiImage.expand: ImageExpand`** (`Keep` by default; `Ignore`, `FitWidth`, `FitWidthProportional`, `FitHeight`, `FitHeightProportional`; Unreal's brush image size as the desired size). `ImageExpand::min_size(texture, current)` is Godot's rule. In flow a picture leaf measures at it (the current size is what taffy knows, e.g. a row's stretched height). An anchored picture's box is never smaller than it, as Godot clamps a control to its combined minimum.
3. **`UiNode.blend: UiBlend`** (`Mix` by default, `Add`, `Subtract`; the node's own drawing, not inherited, like Godot's canvas item material). Each `UiQuad` carries the blend; the renderer draws each run of quads with one pipeline: premultiplied over, additive (`dst + c·a`) and the new RHI `BlendMode::Subtract` (`BlendOp::ReverseSubtract`, `dst − c·a`, the target's alpha kept), on Vulkan and Metal. The Godot importer maps blend modes 0–2; add and subtract stay Approximated for the blend space (below), multiply and premultiplied still draw as a mix (Approximated).

## Consequences
- An anchored KEEP_SIZE picture whose offsets are smaller than its texture now grows to the texture, as Godot's does. Scripts that build anchored pictures and want the old size set `expand: Ignore`.
- The UI blends in linear colour (an sRGB target). Godot's 2D canvas without `use_hdr_2d` blends in sRGB-encoded colour, so a subtract of a dark colour darkens less in the engine: Measured on this machine's GPU (Vulkan), Godot's default panel (sRGB 0.1 at 0.6) takes 15 of 255 off white, sRGB 0.5 and sRGB 0.2 backdrops in Godot and 1, 2 and 5 in the engine (a gap of 14, 14 and 10); a light colour (linear 0.5 at 0.5) matches `dst − c·a` in linear within 1 of 255. 21.82's black at a·L was off by 8, 12 and 14 on the same backdrops. This is the same blend-space difference every translucent UI box already has; closing it would mean blending the UI in encoded colour, a separate decision.
- `UiNode` and `UiImage` gain fields: guests' literals add them (Lamplight's `UiNode` mirror and `UiBlend` are updated); the interchange is 1.63.
