# ADR-0492: Render targets drawn on the GPU
- Status: Proposed (M21 21.57, 2026-12-16)
- Date: 2026-12-16
- Builds on: ADR-0484 (render targets a `Ui` material draws into, CPU-painted), ADR-0455 (the `Ui` material domain), ADR-0440 (transient assets), ADR-0386 (material shader graphs on the GPU)

## Context
21.49 made render targets: `ctx.create_render_target` and `ctx.draw_material_to_render_target` (Unreal's `UTextureRenderTarget2D` and `UKismetRenderingLibrary::DrawMaterialToRenderTarget`). The draw runs on the CPU through the UI module's `MaterialPainter` (the material graph's oracle), one texel at a time, and the texels replace the target's through the ordinary transient texture update. That caps targets at 512² (`MAX_DRAW_SIZE`). The reference port's soul field is a ping-pong feedback field at 2048² over 44 m (PORTING.md gap 56). At 512² it runs at quarter scale. At 2048² on the CPU it would take seconds a draw, and the texels would cross to the GPU every frame.

Unreal draws a material into a render target on the GPU at any size.

## Decision
1. **With a renderer, draws run on the GPU.** The render module gives every play world a `GpuDraws` queue at play start (`EngineModule::start_play`).
   - A `DrawMaterial` command is checked as before (the material is `Ui`-domain, the target RGBA8 and 1..=`MAX_DRAW_SIZE` a side) and queued as a `MaterialDraw { target, material, time }`. It leaves the transient registry unchanged.
   - Without `GpuDraws` (headless worlds, tests without a renderer) the `Painter` paints on the CPU as before. That path is the fallback and the oracle.
   - The queue holds at most `MAX_QUEUED_DRAWS` (256); past it the oldest draw is dropped with a warning (a world nobody renders).
2. **The renderer runs them before anything else in its next frame.** The module ships queued draws with the play world's transient changes (`TransientChanges.draws`), together with their materials and targets. The render thread queues them on the `Renderer` (`queue_material_draws`).
   - Each draw is a full-screen pass (`draw_target.slang`, `sky_vs`'s triangle) into the target's texture, first in the frame graph and in queue order. The fragment runs the material's shader graph with `sg_ui_in` (the CPU's `UiIn::shader_in`) and writes its root slab's driven base colour, clamped, exactly as `ui_color` does.
   - Each target is imported into the graph once. Each draw reads every other target, so a draw sees what the draws before it wrote: A reads B and writes A, then B reads A and writes B (ping-pong).
   - The frame's materials read the last draw through the target's bindless index in the same frame.
   - A frame that primes auto-exposure sets the draws aside, as it does particle steps.
3. **Targets are the play world's single-mip RGBA8 transient textures**, uploaded with render-target and copy-source usage. No new texture kind and no new command are added.
4. **The limit is 4096² (`MAX_RENDER_TARGET_SIZE` in the script protocol, `MAX_DRAW_SIZE` in assets).** `ctx.create_render_target` and the draw refuse larger targets with a descriptive error. 2048² RGBA8 is 16 MiB a target, so a ping-pong pair is 32 MiB.
5. **GPU draws stay on the GPU.** The CPU copy keeps the texels it had (transparent black for a new target). CPU readers (the path tracer, UI bakes) see the CPU copy. A whole-texture or region update from a script still replaces the GPU texels, as the latest write.

## Consequences
- The port's soul field can run at 2048² at frame rate.
- `Renderer::read_render_target` reads a target back, for tests and tools.
- Open:
  - Only RGBA8 targets. Unreal's float render targets (`RTF_RGBA16f`) would need an `Rgba16Float` target format through the script protocol. 2048² RGBA16F is 32 MiB a target.
  - The CPU copy is not refreshed by GPU draws, so the path tracer and CPU readers see stale texels.
  - A Slang (hand-written) `Ui` material draws its stand-in graph, as its UI bakes do.
  - Draws queued while no frame renders the play world wait (up to 256), and the oldest are dropped.

## References
Epic's public docs: `UTextureRenderTarget2D`, `UKismetRenderingLibrary::DrawMaterialToRenderTarget` and `CreateRenderTarget2D`, and the "Blueprint Render Targets" guide. No engine source was read.
