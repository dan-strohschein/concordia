# ADR-0527: Input events reach handlers on the input tick
- Status: Proposed (M21 21.92, 2026-12-20)
- Date: 2026-12-20
- Builds on: ADR-0069 (signals), ADR-0526 (cursor-over, sleep and node-level UI signals)

## Context
ADR-0526 delivered every engine signal at the start of the next tick, so the cursor-over and UI signals reached handlers one tick (16.7 ms at 60 Hz) after Godot, which runs them in the frame of the input. The author's decision of 2026-12-20: keep the event model (queued signals, determinism, the same result on 1 and 8 threads), and fix *when* input-driven events are raised. Unreal processes input at the start of the frame, before gameplay ticks; Godot delivers input events and runs their handlers before the frame's `_process` and `_physics_process`.

The schedule had no stage before the tick's deliveries that could see this tick's input: `input.sample`, `ui.interact` and `input.actions` run in `PrePhysics`, after the signals raised last tick are delivered. Moving the input chain before the delivery would reorder everything that reads input or signals in `PrePhysics`.

ADR-0526 also left `gui_input` without keys, other buttons or press capture, `body_shape_entered` without shape indices, and `target_reached` Approximated by one tick against `body_entered` and `sleeping_state_changed` Info by reasoning.

## Decision
1. **Input systems.** An exclusive system marked `FnSystem::input()` runs before every processor of its phase that isn't explicitly ordered before it (a planning edge; exclusive systems keep their own order). `ui.interact` and `physics.cursor_over` are input systems in `PrePhysics`; the cursor now traces the last step's poses after `input.actions` publishes the view.
2. **`World::signal_now`.** An input system raises its events into the tick's deliveries (kept in entity order, dropped for a dead target). Every reader later in the tick sees them and the next tick's start clears them, as for any delivered signal. Signals raised anywhere else are still delivered next tick, pending signals are still hashed, and an exported (networked) type still leaves through the outbox.
3. **`gui_input`** (Unreal's `OnMouseButtonDown`/`Up` for every button, mouse capture, `OnKeyDown`/`OnKeyUp`): `UiPointerInput.button` names the button (left from the click action, others from the device events); a press captures the pointer until the last button is up, so the pressed node keeps the motion and the release wherever the pointer goes; `UiKeyInput { key, pressed }` goes to the node focused before the tick's keys.
4. **Shape indices** (Unreal's `OtherBodyIndex`, Godot's `body_shape_index`/`local_shape_index`): `OverlapBegan.other_shape` and `.shape` carry the lowest touching pair of top-level shape parts (a compound's part, else 0), from Jolt's sub-shape ids (`cj_collide_body` returns `CjBodyOverlap`).
5. **One rule for physics-step signals.** Godot emits them while flushing a physics frame's results, and their handlers run before the next physics frame's `_physics_process`; `target_reached` is raised by the next frame's `get_next_path_position`, before the script moves on. The engine raises them in step N and handles them on tick N + 1 before its scripts and step. Same place in the frame: Info for `body_entered`/`exited`, `body_shape_entered`, `area_entered`/`exited`, `sleeping_state_changed` and `target_reached`.

## Consequences
- Measured: pointer moves on ticks 10, 30 and 60 raise the cursor's enter, leave and enter on ticks 10, 30 and 60 (21.91: 11, 31, 61). UI hover, pointer, key, press and visibility signals are delivered on the tick that reads the input, with nothing left pending. A wake raised by step 150 is handled on tick 151 before its step.
- `visibility_changed` stays Approximated by one tick: Godot emits it inside the change, and `ui.interact` sees the change at the next tick's start.
- A key reaches the focused control only. Godot offers an unaccepted key to its parents, and engine signals have no accept.
- A processor that must run before an input system says so with `before`. Such a processor doesn't see that tick's input events, and none are delivered to it on the next tick either.
- Guests get the new fields and `UiKeyInput` through `concordia-script-protocol`. The interchange is unchanged.
