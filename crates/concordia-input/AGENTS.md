# concordia-input: agent guide

## Purpose
Turns device events into per-tick action states deterministically, and serves `input.inject` so agents and tests drive the play world exactly as a player would.

## Public entry points
- `InputMap` (`parse`, `to_ron`, `validate`, `starter`): actions, `ActionKind` (`Button`, `Axis1d`, `Axis2d`, `Ray`), `Binding`, from `.input.ron`
- `InputSampler` (`push(tick, event)`, `sample(tick)`, `check`) and `tick_for_time`
- `InputEvent`, `ActionValue`, `ActionState`, `ActionStates` (play-world resource), `InputFrame`
- `KeyCode`, `MouseButton`, `Modifier`
- Gamepads (M21 21.7): `GamepadButton`, `GamepadAxis`, `GamepadStick`, `AxisSide`; `Binding::{GamepadButton, GamepadAxis, GamepadStick}`; `InputEvent::{GamepadButton, GamepadAxis, GamepadDisconnected}`; `DEFAULT_DEAD_ZONE`, `apply_dead_zone`, `apply_radial_dead_zone`, `is_valid_dead_zone`
- `pointer_ray(cursor, viewport, inv_view_proj)` (a wrapper over `concordia_core::math::screen::deproject`)
- Input events (M21 21.28): `Trigger` (`ActionDef.trigger`), `TriggerEvent`, `ActionEvent`, `ActionTriggers` (resource); `DeviceEvents` (resource) and `InputSampler::{events, play_back_events}`; `InputListener` (component) with `ListenerStage`, `DeviceFilter`, `ConsumeRule`, `InputMessage`; `Binding::reads`, `InputMap::actions_reading`
- `InputDevices` and `GamepadState` (component, 21.28): polled keys, buttons, pointer, viewport and pads
- `ScreenView` (component, 21.28) with `project`, `deproject`, `pointer_ray`, `is_behind`; `ViewLens` and `InputModule::with_lens`
- `InputModule` (EngineModule) and the `input.inject` method types
- `InputActions` (component) and `mirror_action`: the watched actions mirrored for gameplay scripts by the `input.actions` system (`ACTIONS`), 2.10a
- `InputButton { action, pressed, just_pressed, just_released }` (component, M8 8.11b): one action mirrored as plain fields by the same system and rules, so Event graphs (which read numbers and bools) can read input; an unknown action reads released
- Replays (2.8, ADR-0072): `ActionStates::changed_since(earlier)` (the actions whose state differs) and `InputSampler::play_back(changes, until)` (recorded states replace sampling for ticks before `until`)

- The input types gameplay reads (events, action values, trigger events, listeners and their messages, `InputActions`, `InputButton`, `InputDevices`, `ScreenView`, the device vocabulary) live in `concordia_script_protocol::input` since M21 21.34 so the guest SDK exports the same types; this crate re-exports each where it was.
- M21 21.35: `carry_level` keeps the player's input across a level travel (sampler with queued and replayed input, action states, consumed actions, typed text, device events, triggers, `InputMapLayers`), as Unreal's local player outlives a level.
- M21 21.41 (ADR-0456): `InputMap::engine_ui_actions` (the in-game UI's `ui_*` actions, out of `starter`) and `with_engine_ui_actions` (adds the missing ones; the map's own win).

## Invariants
- Input acts only on the play world and is never journaled (ADR-0032); each injection is logged as `input injected` with the actor.
- Every event belongs to a tick: OS events at time t in (N, N+1] tick times apply at tick N+1; injected events at their `tick` or the next one. Events within a tick apply in push order. A press and release inside one tick still sets `just_pressed`.
- `input.inject` validates every event before queuing any (all or nothing).
- During playback each tick's states are the previous tick's plus that tick's recorded changes; device events queued for playback ticks are dropped. `play_back` checks every action name and value kind first.
- Action names match `[a-z][a-z0-9_]*` (≤ 64); bindings must fit the action kind. Action ids are sorted-name indices.
- Pointer rays assume reverse-Z, Y-up NDC (Metal); they work for orthographic and perspective cameras.
- Rays as input (2.5b.2a, ADR-0078): `InputEvent::PointerRay` and `Binding::PointerRay` (only on `Ray` actions); directions are normalized when they arrive, and non-finite or zero rays are refused (`InputError::Pointer`), as events and as action values. A ray action is idle until its first ray, then pressed. The simulation never sees pixels for clicks: the lens is `concordia-render`'s `camera_ray`.
- `InputActions` (2.10a, ADR-0062 update): `input.actions` runs in `PrePhysics` after `input.sample` and `ui.interact`, before `nav.click` (each when scheduled), and fills each entity's watched states. Unknown names are absent. Consumed actions read as released with the kind's zero value; edges come from the mirror's own previous state (`mirror_action`), so a consumed press reports `just_released` and an action seen again while held reports `just_pressed`. It is hashed play state, so replays reproduce it.
- Gamepads (21.7, Enhanced Input semantics): a device-neutral standard layout (face buttons by position, shoulders, stick clicks, d-pad, Start/Select/Guide; sticks -1..1 with up and right positive, triggers 0..1). Bindings read every connected pad as one: buttons if any pad holds them, axes and sticks from the pad pushing furthest (lowest id on ties). `GamepadAxis` fits Button (pushed past the dead zone) and Axis1d; `AxisSide::{Positive, Negative}` read one half as 0..1; `GamepadStick` fits Axis2d. Dead zones are per binding (default 0.2), axial for axes, radial for sticks, and rescale the live range to 0..1 (the Dead Zone modifier with upper threshold 1); the map refuses any outside 0..1 (`InputError::DeadZone`). Axis events outside their range or non-finite are refused (`InputError::Gamepad`). `GamepadDisconnected` releases that pad's buttons and rests its axes. The backend (gilrs) lives in `concordia-platform`; this crate sees only `InputEvent`s, so injected, replayed and OS gamepad input are one path.
- Triggers (21.28, Enhanced Input): a trigger turns the action's state into None, Ongoing or Triggered each tick (`Down` every actuated tick, `Pressed` once, `Released` on release, `Hold` from its `ticks`-th held tick, once per hold when `one_shot`, `Tap` on a release within `ticks`); trigger events follow Enhanced Input's transition table. Durations are ticks (at least 1). `ActionTriggers` reads only action states, so playback reproduces trigger events.
- Input events (21.28): a tick's device events (no text, rays or forced action values) are delivered by `input.actions` as `InputMessage`s, device events in order then trigger events by action name, to `BeforeUi` listeners by priority, then the UI's `ConsumedActions` is applied, then `Gameplay` listeners by priority (ties: lowest entity id). A listener hears what is left and its `consume` rules take what they match from later listeners. Consumption is declared, never decided per event, so delivery stays one deterministic pass. Pointer moves, mouse motion and one pad axis's moves merge within a tick (Godot's accumulated input). Replays record the device events (`InputChange.events`) and play them back into devices and listeners.
- `ScreenView` (21.28) is refreshed by `input.actions` through the injected `ViewLens` (the app's is `concordia_render::world_ui_lens`, the UI's camera); without a lens or a viewport it has no matrix, and projection returns `None`.
- `InputMap::starter()` is the map `concordia new` writes: `move` (left click) and `pointer_ray`, `ClickToMove`'s defaults.

## How to test
`cargo nextest run -p concordia-input`

## Common tasks
- **Add a key:** add it to `KeyCode`, map it in `concordia-platform/src/keys.rs`, and extend the key test.
- **Add a gamepad button or axis:** add it to `GamepadButton` / `GamepadAxis` (axes: bump `GamepadAxis::COUNT`), map it in `concordia-platform/src/gamepad.rs` and in `concordia-interchange`'s `lower/input.rs` if Godot has it.
- **Add a binding type:** add a `Binding` variant, say which kinds it fits in `Binding::fits`, compute it in `sampler.rs`, and test it in `tests/sample.rs`.

## Don'ts
- Don't read wall-clock time in sampling; ticks are the only clock.
- Don't depend on winit here (the platform crate converts its events).

## References
- M21 21.38 `engine_action_name`: the engine's own action-name rule applied to imported names (no outside source).
- Input-only replays recorded after binding: GGPO's public documentation; Glenn Fiedler, "Deterministic Lockstep".
- Enhanced Input semantics (21.7): Epic's public docs, https://dev.epicgames.com/documentation/en-us/unreal-engine/enhanced-input-in-unreal-engine (actions and value types, mapping contexts, modifiers including the Dead Zone modifier, player-mappable configs) and https://dev.epicgames.com/documentation/en-us/unreal-engine/API/Plugins/EnhancedInput/UInputModifierDeadZone (lower and upper thresholds, axial and radial types). Standard gamepad layout by position: the W3C Gamepad API "standard" mapping (https://www.w3.org/TR/gamepad/#remapping) and SDL's game-controller button and axis order (zlib-licensed public headers), which Godot's `JOY_BUTTON_*`/`JOY_AXIS_*` follow.
- Input events and projection (21.28): Epic's public docs: "Enhanced Input" (mapping contexts and priority, `bConsumeInput`), the `UInputTrigger` classes (Down, Pressed, Released, Hold with `HoldTimeThreshold` and `bIsOneShot`, Tap with `TapReleaseTimeThreshold`), `ETriggerEvent` and `ETriggerState` with their transition table, UMG's input routing (widgets handle input before the player controller), and `APlayerController::ProjectWorldLocationToScreen`, `DeprojectScreenPositionToWorld`, `GetViewportSize`, `GetMousePosition`; Godot's class reference for the mapping only (`Node._input` / `_unhandled_input`, `Viewport.set_input_as_handled`, `InputEvent*`, `Camera3D.unproject_position` / `project_ray_*` / `is_position_behind`, `Input.use_accumulated_input`). No engine source read.
- Fixed-step input sampling practice (Glenn Fiedler, "Fix Your Timestep!", gafferongames.com); reverse-Z unprojection (standard projective geometry).
- Run-time map edits (21.33, ADR-0448): Epic's public docs: Enhanced Input's `AddMappingContext` / `RemoveMappingContext` with priorities and player remapping through `UEnhancedInputUserSettings`; Godot's `InputMap` class reference for the mapping only. No engine source read.
- M21 21.35 (ADR-0450): Epic's public docs on `UGameplayStatics::OpenLevel` and travel URLs (`ParseOption`, `HasOption`, `GetIntOption`), `UGameInstance` and `UGameInstanceSubsystem` lifetime, Level Streaming (`LoadStreamLevel`, `UnloadStreamLevel`) and the `PreLoadMap`/`PostLoadMapWithWorld` delegates; Godot's `SceneTree` class reference. No engine source was read.
- M21 21.41 (ADR-0456): Epic's public docs (`UWorld::SpawnActor`, `SpawnActorDeferred`/`FinishSpawning`, `FSoftClassPath`, `UProceduralMeshComponent` `bUseComplexAsSimpleCollision`, Landscape collision, Slate input) and Godot's class reference (`PackedScene`, `ResourceLoader`, `Node.add_child`, `StaticBody3D`, `CollisionShape3D`, `ConcavePolygonShape3D`, `HeightMapShape3D`, `ConvexPolygonShape3D`, `MeshInstance3D`).
- M21 21.49 (ADR-0484): default gamepad UI navigation (d-pad, left stick, face buttons on the `ui_*` actions; `InputMap::with_engine_ui_gamepad`) from Epic's public docs (Slate navigation config and the default analog and key navigation) and Godot's class reference (`ui_*` default input actions); no engine source was read.
- M21 21.60 (ADR-0495): `InputEvent::Magnify` checked (finite, positive) and multiplied within a tick, heard by listeners, read by no binding; test `tests/input_events.rs` `a_pinch_reaches_listeners_and_a_bad_factor_is_refused`. Epic's public docs (`EKeys::Gesture_Pinch`, `UInputComponent::BindGesture`) and Godot's class reference (`InputEventMagnifyGesture`, input accumulation); no engine source was read.
- M21 21.109 (ADR-0544): `InputEvent::Key.echo` (key repeats change no state; `InputMessage::is_echo`, `is_action_pressed` skips them, `is_action_pressed_or_echo`), the `CursorMode` resource (carried across levels) and `input.cursor_mode`. Test: `tests/input_events.rs` `key_repeats_reach_listeners_as_echoes_and_change_no_state`. Epic's public docs (`EInputEvent::IE_Repeat`, `APlayerController::SetShowMouseCursor`, `SetInputMode` and `FInputModeUIOnly`, viewport mouse lock and capture, UMG `UPanelWidget::InsertChildAt`/`ShiftChild`, `IsValid`, `UWidget::SetToolTip`) and Godot's class reference (`InputEvent.is_echo`, `is_action_pressed` `allow_echo`, `Input.mouse_mode`, `Popup`, `AcceptDialog.dialog_close_on_escape`, `Window.exclusive`, `Node.move_child`, `is_instance_valid`, `Control._make_custom_tooltip`); no engine source was read.

## Status
M1 phase 1.1; M2 phase 2.8 (playback for replays); M2 phase 2.5b.2a (the `Ray` kind, `PointerRay`, the starter map); M2 phase 2.7b.2 (`InputEvent::Viewport` and `Binding::Viewport`, so the window size replays like any action; `ConsumedActions` with `ActionStates::unconsumed`, cleared by `input.sample`; the starter map gains the UI's `ui_*` actions; `KeyCode` gains `PageUp`, `PageDown`, `Home`, `End`; `tests/ui_input.rs`); M2 phase 2.7b.3 (`InputEvent::Text` with `TextInput::{Insert, Edit}` and `EditKey`, checked (1..=4096 bytes, no control characters but newline and tab); `InputSampler::typed` and `play_back_text`; the `TypedText` resource published by `input.sample`; `ConsumedActions::consume_keys`; `ui_shift` and `ui_ctrl` in the starter map; `tests/text_input.rs`); M2 phase 2.10a (`InputActions` and `input.actions` for scripts, `tests/input_actions.rs`; the module registers its component). M21 21.7: gamepads (`gamepad.rs` vocabulary and dead zones, `pads.rs` merged pad state, the three bindings and three events; `tests/gamepad.rs`). M21 21.28: triggers and trigger events (`trigger.rs`), input listeners with ordered delivery and consumption (`listener.rs`), polled devices (`devices.rs`), the player's view and projection (`screen.rs`), device events recorded for replays; `tests/input_events.rs`, `tests/screen_view.rs`. M21 21.34: the gameplay-facing types moved to the script protocol and are re-exported here; `GamepadAxis::check` and `TextInput::check` return their reason as a `String`, wrapped by the sampler in the same `InputError` variants. M3 phase 3.1a: `InputModule::fingerprints` reports the map (`input/map`, BLAKE3 of its canonical text), so a replay recorded with other bindings is a mismatch.

## Engineering rules
These apply to every change, by humans and agents alike.
1. **TDD on every phase.** Write the tests first, see them fail, implement, then refactor.
2. **SOLID.** Depend on abstractions at crate boundaries; extend through traits rather than by editing callers.
3. **No duplicate functionality.** Before writing any implementation, search for existing functionality (grep, `cargo doc`, crate `AGENTS.md` files). Extend or refactor what exists; never write a parallel version.
4. **Single responsibility at every level:** function, type, module and crate.
5. **Small functions** that do one thing.
6. **Validate parameters.** Every function checks its inputs:
   - Rust: encode invariants in types (newtypes, enums, `NonZero*`); validate at boundaries and return `Result` with a descriptive error; use `debug_assert!` for internal invariants. Public APIs never panic on bad input.
   - TypeScript: strict types, plus runtime validation at API and IPC boundaries.
7. **Short comments.** One-line doc comments on public items; no essays, and no comments that restate the code.
8. **Idiomatic code.**
   - Rust: follow the Rust API Guidelines and keep it clippy-clean; `thiserror` in libraries, `anyhow` only in binaries and tests.
   - Editor UI: idiomatic React and TypeScript, with function components, hooks, strict mode, ESLint and Prettier.
