# ADR-0496: Widget materials drawn on the GPU, screen-reading overlays as post-process materials, and material parents
- Status: Proposed (M21 21.61, 2026-12-16)
- Date: 2026-12-16
- Builds on: ADR-0455 (the `Ui` material domain), ADR-0492 (render targets drawn on the GPU), ADR-0494 (canvas-item shaders as UI materials), ADR-0484 (material read-back)

## Context
21.59 left three things open, and the reference port's translators hit a fourth (PORTING.md gap 81).

- **Widget boxes were baked on the CPU.** A box filled by a `Ui` material ran the material's CPU stand-in. That stand-in can't follow loops, branches, calls, or array and volume reads, so a translated canvas shader on a widget showed a constant. Unreal draws UMG material brushes on the GPU through Slate.
- **Screen reads in canvas items stood in.** One port shader is a full-screen overlay that reads the screen (`hint_screen_texture`). In Unreal, a UI material can't read the scene. The scene-colour read lives in a post-process material (`SceneTexture:PostProcessInput0`), added as a blendable.
- **Gap 81:** a script couldn't tell whether a material asset is a shader material, or which shader it instances. Godot answers with `material is ShaderMaterial` and `material.shader.resource_path`. Unreal answers with `UMaterialInstance::Parent` and `UMaterialInterface::GetBaseMaterial`.

## Decision
1. **Widget materials are drawn on the GPU through the render-target path (21.57).**
   - The UI frame says the renderer draws materials (`UiFrame.gpu_materials`, set by the render module). The UI then emits each material-filled box as a `UiTexture` with no pixels and a `UiMaterialFill`: the material, tint, box, viewport and time.
   - The renderer's `UiTextures` makes that texture a render target, the box's size up to `MAX_DRAW_SIZE` on each side. Each frame it draws the material into the texture as a render-target draw (`draw_target.slang`), before anything else. The UI pass then samples it like any picture.
   - The draw's push constants gain the tint, the box's size and top-left, and the viewport. A render target's draw passes its whole size and no tint, so both draws see what the CPU's `ui_color` sees.
   - Textures of boxes gone from the frame are retired.
   - The CPU bake stays the headless fallback and oracle when there's no renderer. It also handles a box whose widget picture is swapped in as the material's `ui_texture`, which the GPU path doesn't do.
2. **A canvas item that reads the screen colour is a post-process material.**
   - The new `MaterialDomain::PostProcess` is run like `Ui` (the same graph domain and targets), over the whole screen. It reads the scene colour through the same `scene_color` path as 21.15's translated spatial shaders (`color_copy`), and its colour is mixed over the scene by its alpha (Godot's `blend_mix`). Its colour isn't capped at 1, so a pass that passes the scene through keeps its HDR range.
   - The translator lowers such a shader's screen reads as scene reads and picks `PostProcess`. It notes the move as Approximated, not NeedsAgent. Depth reads in canvas items still stand in. A `PostProcess` material passes the material checks' scene-read rules: its code may read the scene (`scene_domain_code_problem`) whatever its alpha mode, and the translator doesn't force a canvas item reading the screen to blend, as it does a spatial one. `IxSlang.post_process` (interchange 1.47) carries the choice to the lowering.
   - **The overlay rule:** whatever box a widget filled by a `PostProcess` material has, the widget only switches the pass on. The port sets such materials from scripts, so the importer can't see the overlay in a scene. The material decides instead: reading the screen makes it full-screen.
   - The UI lists these materials in `UiDrawList.post`. The renderer draws each in order as a pass over the HDR colour after motion blur and before bloom and tone mapping, so it sits under the UI. This is Unreal's Before Tonemapping blendable location.
   - The pass reuses `draw_target.slang` with the HDR format and a `scene` push word.
3. **A material's parent is readable.**
   - `Material.parent` holds the material or shader it instances, as a reference or a source path. `IxMaterial.parent` (1.47) carries it from importers:
     - Godot's `ShaderMaterial` names its shader's `res://` path.
     - Unreal's material instance names its parent's object path.
   - `MaterialService::info`, `WorldQuery::material_info`, `RunCtx::material_info` and WIT `queries.material-info` return `MaterialInfo { parent, base }`.
   - A script-made instance's parent is its `CreateMaterial` parent. `base` walks the chain to its end, at a source path or a material with no parent. That end is `GetBaseMaterial`.

4. **A playing emitter's pitch changes live (21.60's open item).**
   - Writing `AudioEmitter.pitch` while it plays retunes its voice. This is Unreal's `UAudioComponent::SetPitchMultiplier` and Godot's `pitch_scale` on a playing player.
   - The mixer takes `Command::Rate`, which scales the voice's step by the new rate over the old. The core keeps each voice's drawn pitch and multiplier.
   - `AudioPlayback` keeps the seconds already played (`played`) and the multiplier, and restarts its count at the new rate. Its position therefore integrates across the change.

## Consequences
- A widget filled by a looping canvas shader shows what the GPU computes; it matches a render-target draw of the same material.
- The port's screen "murk" overlay translates with no NeedsAgent entry and is drawn over the scene under the UI.
- Scripts can tell shader materials apart and name their shader (gap 81's two sites).
- Open:
  - A widget picture swapped in as `ui_texture` is still baked on the CPU.
  - The scene a post-process material reads is pre-tone-mapping HDR, not Godot's display-space screen.
  - There's no headless post-process path.
  - Post-process materials come only from widgets. There's no post-process volume or camera blendable list yet.
  - A `PlayCue` one-shot keeps the pitch it started with; only emitters follow live changes.
  - An imported material's parent is a source path. It isn't resolved to the shader's own material asset.

## References
Epic's public docs: UMG and Slate material brushes, the User Interface and Post Process material domains, post-process blendables and their locations, `UAudioComponent::SetPitchMultiplier`, `SceneTexture:PostProcessInput0`, `UMaterialInstance::Parent` and `UMaterialInterface::GetBaseMaterial`. Godot's class reference and shading-language docs: `ShaderMaterial.shader`, `Resource.resource_path`, and the canvas-item `hint_screen_texture` and `SCREEN_UV`. No engine source was read.
