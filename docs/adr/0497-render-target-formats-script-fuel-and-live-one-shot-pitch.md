# ADR-0497: Render-target formats, per-processor script fuel, and live pitch on one-shots
- Status: Proposed (M21 21.62, 2026-12-17)
- Date: 2026-12-17
- Builds on: ADR-0484 (script render targets), ADR-0492 (render targets drawn on the GPU), ADR-0062 (WASM scripting, fuel), ADR-0495 and ADR-0496 (per-play and live pitch)

## Context
Three small gaps the reference port's import left:
- **Render-target formats (PORTING.md gap 74).** `create_render_target` made sRGB RGBA8 targets only. The port's feedback fields decay a little each frame, and 8-bit texels round the decay away. Unreal's `UTextureRenderTarget2D` takes a format (`RTF_RGBA8_SRGB`, `RTF_RGBA16f`, `RTF_R32f`); Godot's `SubViewport` can be HDR.
- **Fuel reporting (gap 83).** Fuel caps a WASM run, but nothing reported what a run used, so a project couldn't see which processor was expensive or how close it was to the cap. Unreal shows per-tick cost in `stat game` and Insights.
- **Live pitch on one-shots (21.61's open item).** 21.61 retunes a playing emitter when `AudioEmitter.pitch` changes. A sound started by `PlayCue` (`play_sound_on`) kept its start pitch. Unreal's `UAudioComponent::SetPitchMultiplier` retunes whatever the component plays, and Godot's `pitch_scale` retunes a playing player.

## Decision
1. **Render targets take a format.** `RunCtx::create_render_target_with(width, height, format)` accepts `Rgba8Srgb` (the default, which `create_render_target` keeps), `Rgba8Linear` and `Rgba16Float` (`PixelFormat::is_render_target`). The 4096 size cap stays.
   - `check_drawable` lets a `Ui` material draw into RGBA16F. The GPU path uploads RGBA16F transient textures as render targets (`RenderTargets::extra_usage`), and its draw pipeline is already keyed by format. Readback sizes by the format's texel bytes.
   - The CPU painter writes linear half floats (`concordia-ui` `material::texel`).
   - A `Ui` material's colour is still clamped to [0, 1] on both paths. RGBA16F gives precision, not HDR range.
   - R32F is left out: it would add a texture format through every exhaustive match (upload, mips, sampling, script reads) for one channel.
2. **Each run reports its fuel.** `RunReport.fuel` is the fuel a WASM run used: its budget less what the store has left (`config::used`, for both the script and plugin components). Backends that don't meter report `None`.
   - The host keeps `ProcessorFuel { runs, last, peak, total }` per processor (`ScriptHost::fuel`).
   - `script.modules` lists it for each loaded module.
   - Fuel counts WASM instructions, so it is deterministic: the same run costs the same on every machine, unlike time.
3. **`SetCuePitch { cue, pitch }` retunes `PlayCue` sounds.** It is a signal on the entity, and its `cue` selects one cue (none selects all of them). Scripts raise it with `ctx.set_sound_pitch(entity, pitch)`.
   - `audio.collect` sends `AudioCore::set_pitch` to the voices `PlayCue` started on the entity. That is 21.61's path: the mixer's `Command::Rate`.
   - `audio.playback` retunes the tracked sound with 21.61's `retune`.
   - An emitter's own sound still follows `AudioEmitter.pitch`. The emitter's retune now applies only while the playback tracks the emitter's cue, so a `PlayCue` sound on an emitter entity isn't pulled back to the emitter's pitch.

## Consequences
- Feedback fields can run at half-float precision on the GPU and the CPU, with the two paths in parity.
- Agents and the editor see each processor's script cost.
- A one-shot can be retuned while it plays, as an emitter can.
- No interchange, WIT or codec change. The editor's generated `script.modules` schema gains `fuel`.
- Open:
  - No HDR range in `Ui`-material draws.
  - No R32F target.
  - Fuel is per processor, not per entity. It isn't in the tick trace.
  - Native and graph modules don't meter fuel.
  - `SetCuePitch` doesn't change the bus.

## References
Epic's public docs: `UTextureRenderTarget2D` and `ETextureRenderTargetFormat`, `UKismetRenderingLibrary::CreateRenderTarget2D`, `stat game` and Unreal Insights, and `UAudioComponent::SetPitchMultiplier`. Godot's class reference: `SubViewport` (`use_hdr_2d`) and `AudioStreamPlayer.pitch_scale`. wasmtime's `Store::get_fuel`/`set_fuel` docs. No engine source was read.
