# ADR-0483: Per-material fog and shadow receiving, tick-disabled entities and run-time bus effects
- Status: Proposed (M21 21.48, 2026-12-15)
- Date: 2026-12-15
- Builds on: ADR-0442 (inactive state, 21.6), the pause modes (21.27), ADR-0459 (height fog, 21.44), the material render state (21.12), ADR-0066 (audio), ADR-0453 and ADR-0458 (bus volume from gameplay, 21.38/21.43)

## Context
Translating the reference port hit three groups of gaps.

- **Material render flags.** The Godot import report drops `render_mode fog_disabled` (249 entries), `depth_prepass_alpha` (24) and `shadows_disabled` (15). The engine's materials had no way to skip the fog or to ignore shadows.
- **Gap 54: ticks off while visible.** `Inactive` stops an entity and hides it. Godot's `PROCESS_MODE_DISABLED` and `set_process(false)`, like Unreal's `SetActorTickEnabled(false)`, stop only the ticks. The entity stays visible, and its physics bodies and sounds carry on. The importer mapped `PROCESS_MODE_DISABLED` to `Inactive`, so disabled nodes vanished.
- **Gap 55: bus effects.** Buses had gain and mute but no effects. The port changes a bus's low-pass, high-pass and pitch shift at run time (`AudioServer.add_bus_effect`, `set_bus_effect_enabled`, effect properties). In Unreal these are a submix effect chain: Submix Effect Filter presets with a filter type, cutoff and Q, and a pitch shifter.

## Decision
1. **Fog per material.**
   - `Material.fog` defaults to true. It is Unreal's translucent "Apply Fogging", and Godot's `fog_disabled` / `disable_fog` turns it off.
   - The material rows carry `FLAG_NO_FOG` (64). `forward.slang`'s `fogged`, the single place where the forward pass applies the froxel fog (fog volumes included) and the height fog, returns the colour unchanged for such a surface.
   - The CPU path tracer (the oracle) skips the camera segment's fog medium and the height fog when the first hit's material has fog off. The GPU path tracer skips the fog medium the same way.
   - Fog over the sky and over other surfaces is unchanged.
2. **Shadow receiving per material.**
   - `Material.receive_shadows` defaults to true. It is the per-material form of Unreal's primitive "Receives Shadows" setting. Godot's `shadows_disabled` / `disable_receive_shadows` turns it off.
   - The rows carry `FLAG_NO_SHADOWS` (128). With it, the forward pass takes the sun's shadow (CSM or VSM) as 1 and skips the transmittance layers. Local lights' shadow slots are ignored, on both the interpreter and the single-closure paths.
   - Both path tracers skip the shadow-ray transmittance for lights, the sky sample and emitters.
   - Casting stays the mesh's own setting. The material importer version is 8.
3. **The alpha depth pre-pass is not built in 21.48.** It is Godot's `depth_prepass_alpha`. The closest documented Unreal setting is a translucent material's "Output Depth and Velocity" with an opacity threshold.
   - Building it needs a cut-out draw of blended materials in the prepass and a blended pipeline that tests equal depth. It stays an open item, and `depth_prepass_alpha` stays reported as dropped.
4. **Ticks off is a pause mode.** `PauseTick::Disabled` extends the pause model of 21.27 rather than adding a parallel marker.
   - The nearest `PauseMode` decides, as for the other modes. `derive_pause` tags the subtree `TicksNever` (concordia-terra, derived).
   - Simulation processors skip an archetype holding `TicksNever`, paused or not, even under `TicksWhenPaused`. Presentation processors still see it, so rendering and `audio.collect` carry on.
   - Physics steps as before, because it is an exclusive system that only checks the global pause. `asleep` lists it, so tweens, timelines and velocity integration hold it too.
   - Scripts toggle it with the generic insert, remove and patch of `PauseMode`, and so does the Engine API's `component.patch`/`component.add`. Nothing new is needed.
   - The Godot importer maps `PROCESS_MODE_DISABLED` to `PauseMode { mode: Disabled }` (interchange `IxPauseMode::Disabled`), no longer to `Inactive`. The godot-api map's `set_process`/`set_physics_process`/`process_mode` rules use it. Godot's `set_process(false)` covers one node only, while `Disabled` covers the subtree until a descendant sets its own mode; the notes say so.
5. **Bus effect chains.**
   - **The chain.** Each bus has 8 effect slots (`MAX_BUS_EFFECTS`), run in slot order before the bus gain. Each slot holds a `BusEffect` (`LowPass`/`HighPass { cutoff_hz, q }`: RBJ cookbook biquads, 12 dB/octave; `PitchShift { pitch_scale }`: a two-tap delay line with a 2048-frame window and complementary sin² windows) and a `bypass` flag (Unreal's chain entry `bBypass`).
   - **The audio thread never allocates.** Units are built on the engine thread and swapped in by a mixer command. A replaced unit goes back through the retired ring. A parameter or bypass change of the same kind (`Tune`) keeps the filter state.
   - **Where effects are set.** `.buses.ron` holds a layout chain (`BusDef.effects`). Gameplay raises `SetBusEffect { bus, set: BusEffectSet { slot, effect, bypass, remove } }`, through the SDK's `ctx.set_bus_effect`. The Engine API's `audio.buses` takes `effects` per bus change and reports each bus's slots.
   - **Changes last.** Like the bus gains, changes last until the engine closes and are re-sent to each new output. They live in `AudioShared`, never in the world.
   - **The Godot importer reads the effects.** It reads `default_bus_layout.tres` effects into interchange `IxAudioBus.effects` (`IxAudioBusEffect`, `IxBusEffect`):
     - low-pass, high-pass and pitch shift are kept and reported Approximated, with resonance r taken as Q = r·√2 (0.5 is flat) and `fft_size` and oversampling not applying;
     - other effects are reported Dropped;
     - `enabled = false` becomes `bypass`.
   - The godot-api map covers `AudioServer.add_bus_effect`/`remove_bus_effect`/`set_bus_effect_enabled` and the three effect classes.
6. **Interchange 1.37:** `IxPauseMode::Disabled`, `IxPbr.fog`, `IxPbr.receive_shadows`, `IxAudioBus.effects`. 21.46 holds 1.35 and 21.47 holds 1.36; the lead renumbers at integration.

## Consequences
- Imported materials with `fog_disabled` or `shadows_disabled` render as Godot draws them. Existing materials are unchanged: both flags default on and are omitted from written text at their defaults.
- Disabled nodes stay visible after import. Projects that relied on `PROCESS_MODE_DISABLED` hiding a node now need `visible = false`, which is Godot's own behaviour.
- Bus effects cost one biquad or one delay-line read per frame per active slot on the audio thread, with no allocation (`audio_callback_never_allocates` covers effects).
- Open: the alpha depth pre-pass (item 3); fog volumes in the path tracers (21.17's open item); Godot's 6/18/24 dB filter slopes (the engine has 12 dB only); `remove_bus_effect` doesn't shift later slots down as Godot's indices do.

## References
Epic's public docs: Material properties (Translucency: "Apply Fogging", "Compute Fog Per Pixel", "Output Depth and Velocity"); primitive component "Receives Shadows" / "Cast Shadow"; `AActor::SetActorTickEnabled`, `UActorComponent::SetComponentTickEnabled`; Submixes, Submix Effects (Submix Effect Filter preset: filter type, cutoff frequency, Q), submix effect chains and `bBypass`, `AddSubmixEffect`/`RemoveSubmixEffect`/`SetSubmixEffectChainOverride`; Sound Mix modifiers. Godot's class reference: `BaseMaterial3D` (`disable_fog`, `disable_receive_shadows`), spatial shader render modes (`fog_disabled`, `shadows_disabled`, `depth_prepass_alpha`); `Node.process_mode`, `set_process`, `set_physics_process`; `AudioServer`, `AudioBusLayout`, `AudioEffectFilter`, `AudioEffectLowPassFilter`, `AudioEffectHighPassFilter`, `AudioEffectPitchShift`. Robert Bristow-Johnson, "Cookbook formulae for audio EQ biquad filter coefficients" (public). The delay-line pitch shifter is the textbook two-tap crossfaded delay ("rotating tape head").
