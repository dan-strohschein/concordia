# ADR-0546: Scripts' end of play, stamps into kept render targets, and importer leftovers
- Status: Proposed (M21 21.111, 2026-12-23)
- Date: 2026-12-23

## Context
Four gaps from the reference port:
1. Scripts make transient meshes and materials as a level is built. The live level still uses
   them when play stops, and scripts had no end-of-play hook to release them, so each
   playthrough session reported 60 to 210 leaks. The report also cut its list to the log
   line's length and named only the module (`script:sc`).
2. The port's ground tracks keep a 1024² footprint map across frames. A script runs fresh each
   frame, and `draw_material_to_render_target` replaces the whole target, so a print couldn't
   be blended over the prints before it.
3. Leftover Godot properties were dropped: a `DirectionalLight3D`'s `shadow_bias` and
   `shadow_normal_bias`, `volumetric_fog_ambient_inject`, a `NavigationAgent3D`'s
   `avoidance_enabled`, and `billboard_mode` / `billboard_keep_scale` on particle materials.
4. An exported text field naming a scene's sub-resource (`res://x.tscn::ShaderMaterial_id`) was
   left as that string, which `ctx.asset_ref` can't resolve.

## Decision
1. **End of play** (Unreal's `AActor::EndPlay`, then `UWorld::CleanupWorld`). A new script phase,
   `Phase::EndPlay` (WIT `end-play`), marks a processor to run once as play ends, never per
   tick. `EngineModule::end_play` runs for every module before any `stop_play`, on `sim.stop`,
   a restart and a level travel (`Engine::tear_down`). The scripts and plugins modules run their
   hosts' end-play processors in their own one-shot schedule (`concordia_script::run_end_play`).
   The assets module's `stop_play` applies the queued script asset commands first, so releases
   made at end of play count before the leak report.
2. **Readable leaks.** `QueuedAsset.processor` names the processor whose run issued a command.
   The registry keeps it as the asset's maker, and `TransientInfo.made_by` shows it. The leak
   report logs one line with the totals and the groups, then one line per kind and maker that
   names every asset and its tick.
3. **Stamps** (Unreal's `BeginDrawCanvasToRenderTarget` with `UCanvas::K2_DrawMaterial` and a
   translucent material). `AssetOp::StampMaterial { target, material, at: StampRect }` (codec tag
   12, WIT `stamp-material`; SDK `ctx.stamp_material_to_render_target`) draws a `Ui` material
   into a rectangle of a render target and blends it over the texels there (alpha over). The
   rectangle may run past the edges and is clipped there. On the GPU it is a
   premultiplied-alpha pass that loads the target and scissors to the rectangle
   (`draw_target.slang`'s `stamp` and `offset` push words). On the CPU the painter paints the
   stamp's size and `transient::draw` blends it in linear colour. Render targets already outlive
   runs, so stamps accumulate.
4. **Leftovers** (interchange 1.75):
   - `IxSunShadow.depth_bias_scale` / `normal_bias_scale`. Each engine's default bias is tuned
     to be free of acne for its own maps, so the source's ratio to its own default (Godot: 0.1
     and 2.0) scales the engine's.
   - `IxFog.ambient_scale` → `Fog.ambient_scale` (default 1; Unreal's Volumetric Fog Static
     Lighting Scattering Intensity). It scales the lighting-volume irradiance the froxel fog
     scatters. Godot's `volumetric_fog_ambient_inject` defaults to 0, so Godot fog now gets no
     ambient light unless the scene sets it.
   - `avoidance_enabled` is read and reported as Info. Godot's avoidance only hands a script that
     sets `velocity` a safe one (`velocity_computed`). The engine's twin, `CrowdAgent`, steers
     the agent itself, so the importer doesn't add one.
   - `billboard_mode = 3` (`BILLBOARD_PARTICLES`) is Info: it is the particles' own facing, which
     Sparx sprites draw. Modes 1 and 2 on a mesh stay Dropped.
5. **Sub-resource references** (Unreal's `FSoftObjectPath` to a subobject). A text field that
   names a sub-resource which became an asset or material is written as that asset's reference
   (`asset:<id>`), which `ctx.asset_ref` reads. Paths to whole files stay paths.

## Consequences
- Script end of play is per world, not per entity. Unloading a streamed scene runs no end-play
  processors, while Unreal runs `EndPlay` for the actors of a streamed-out level.
- Every Godot import with volumetric fog changes look: the fog loses its ambient light, as it
  does in Godot by default. Goldens with Godot volumetric fog need a re-bless.
- A GPU stamp, like a GPU draw, isn't read back: the CPU copy keeps its texels.
- The path tracer agrees: a fog point's light gathered from the scene (its phase-drawn onward
  ray) is scaled by `ambient_scale`, while its lights' direct in-scatter is not, on the CPU and the GPU.
