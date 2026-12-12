# ADR-0448: Time dilation, script log levels, applied settings and run-time input-map edits
- Status: Proposed (M21 21.33, 2026-12-12)
- Date: 2026-12-12
- Builds on: ADR-0062 (the script protocol), ADR-0445 (save games and user settings), the 21.27 pause and the 21.28 input events

## Context
Gameplay code changes the game's speed (Unreal `SetGlobalTimeDilation`; Godot `Engine.time_scale`) and reads three clocks: game time, unpaused time and real time (Unreal `GetTimeSeconds`, `GetUnpausedTimeSeconds`, `GetRealTimeSeconds`; Godot `Time.get_ticks_msec`). Script errors must be visible at ERROR (Unreal `UE_LOG` verbosities, Godot `push_error`/`push_warning`). Saved user settings must take effect (Unreal `UGameUserSettings::ApplySettings`, `SetFrameRateLimit`, `SetResolutionScaleNormalized`). Input maps change at run time (Unreal `AddMappingContext`/`RemoveMappingContext` and player remapping through `UEnhancedInputUserSettings`; Godot `InputMap.*`). The sim is a deterministic fixed step and replays must match.

## Decision
1. **Dilation is the sim clock's `time_scale`.** A script's `set-time-dilation` is a command, clamped to 0..=20 as Unreal clamps it, and it applies from the next tick. Per-actor dilation (`CustomTimeDilation`) isn't built; Godot has none.
2. **Real time is the sum of unscaled fixed steps, not the wall clock.** `SimClock` counts `real_time` (every tick, at the unscaled step) and `game_time` (dilated, stopped while `GamePause` is on) next to the dilated `time`, which is the unpaused time. Wall-clock time would break replay and determinism; the steps match it whenever the loop keeps up. The new fields follow from hashed state, so the hash is unchanged.
3. **Log levels travel in-band.** A line may start with U+0001 and a level letter (`E`, `W`, `I`, `V`, `T`); the host strips it and emits the line to `tracing` at that level. No WIT or ABI change; old guests log at Info.
4. **Applied settings are a play-world resource.** `AppliedSettings` holds the settings in effect and a generation; loading saves and `apply-settings` change it. The app's settings module follows the generation and applies the frame-rate limit and resolution scale to the renderer; stopping play restores the defaults.
5. **The frame-rate limit paces presentation only**; the fixed sim rate is unchanged. **The resolution scale goes through the temporal upscaler**, which turns on for a scale below 1; supersampling above 1 renders natively for now.
6. **Input-map edits are signals.** `InputMapEdit` carries an `InputMapOp`; the input module applies it at the start of the next tick, before sampling. The map is layered: the project map with per-action edits, then mapping contexts by priority, then the player's bindings from `UserSettings.input_mappings`. An edit that leaves an invalid map changes nothing; unchanged actions keep their state.

## Consequences
- Slow motion, hit-stop and pause menus translate directly; replays stay bit-identical.
- Script errors reach the oracle harness's error counter.
- Window mode, resolution, vsync, quality levels and volume are still M19's to apply.
- Gameplay can't read the current input map back yet (`InputMap.has_action`, `action_get_events` are Partial).
