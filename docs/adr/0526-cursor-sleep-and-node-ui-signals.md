# ADR-0526: The engine raises cursor-over, sleep and node-level UI signals
- Status: Proposed (M21 21.91, 2026-12-20)
- Date: 2026-12-20
- Builds on: ADR-0069 (contact signals), ADR-0453 (overlap events)

## Context
Review D kept the 37 `connection` entries of the reference port Approximated. Each Godot `[connection]` is a `SignalLinks` entry on its emitter, and the translated handler binds to the engine signal the source signal became. For `mouse_entered`/`mouse_exited` (physics objects and controls), `gui_input`, `visibility_changed` and `sleeping_state_changed`, the engine raised nothing, so "the translation emits" them: the port traces the pointer itself to hover enemies, diffs overlap lists, and treats a still body as asleep.

Fidelity check, from Godot's class reference: `CollisionObject3D.mouse_entered` fires when the pointer enters any of the object's shapes (needs `input_ray_pickable`, on by default, and a collision layer), and an overlapping object can hide it; `mouse_exited` when it leaves them all. `Control.mouse_entered` fires when the pointer enters the control's or any child's visible area that isn't covered, if its `mouse_filter` lets it through; `MOUSE_FILTER_IGNORE` controls never get it. `gui_input` delivers each input event to the control; with `MOUSE_FILTER_PASS` an unhandled event goes on to the parent, and `STOP` ends it. `CanvasItem.visibility_changed` fires when the item's own `visible` or its visibility in the tree changes. `RigidBody3D.sleeping_state_changed` fires when the physics engine changes the body's sleeping state, not when a script sets `sleeping`. Godot runs these handlers in the frame of the change.

Unreal has each of them: the player controller's `bEnableMouseOverEvents` traces under the cursor and calls a primitive's `OnBeginCursorOver`/`OnEndCursorOver`; UMG widgets get `OnMouseEnter`/`OnMouseLeave`, `OnMouseButtonDown`/`Up`, `OnMouseMove` and `OnMouseWheel` routed along the widget path; `UWidget` has `OnVisibilityChanged`; primitives have `OnComponentSleep`/`OnComponentWake`.

## Decision
1. **Cursor over** (`concordia-script-protocol` `cursor.rs`): `CursorOverEvents { layers, sensors, max_distance, over }` on a view entity with `ScreenView`. `physics.cursor_over` runs after `physics.step` and traces the pointer ray (solids, characters and, by default, sensors on `layers`, 1000 m like Unreal's 100000 cm). When the nearest hit changes, it raises `CursorOut { view }` on the old object, then `CursorOver { view }` on the new one. It is opt-in, as in Unreal.
2. **Sleep** (`body.rs`): `SleepChanged { sleeping }`. The physics step reads Jolt's `IsActive` per dynamic body (`CjBodyState.active`) and raises it when the state differs from the previous step. A body's first step only records its state.
3. **UI** (`ui/controls.rs`, raised by `ui.interact`): `UiHoverChanged { hovered }` on every node entering or leaving the hit path, excluding nodes whose pointer filter is `Ignore`. `UiPointerInput { kind, position, delta }` (motion, click button down and up, and wheel) goes to the topmost node, then to its ancestors up to and including the first `Stop`, skipping `Ignore`. The imported `MOUSE_FILTER_PASS` is `Auto`. `UiVisibilityChanged { visible }` fires on every node whose visibility in the tree flipped since the last tick (`UiSeen`, a play resource).
4. All of these are signals, delivered at the start of the next tick, like every engine signal. The event model is unchanged.
5. The Godot importer maps each signal to its engine signal. The report is Info when the measured timing and payload match Godot's. That covers `timeout`, `body_entered`/`exited`, `area_entered`/`exited` and `sleeping_state_changed`: each is raised by the step that sees it and handled before the next physics frame's scripts. The report stays Approximated with the measured bound otherwise: one tick for input-driven and UI signals and for `target_reached`, and the missing shape indices of `body_shape_entered`.

## Consequences
- Measured: the cursor enters on tick 1, leaves on 31 and re-enters on 61 when the pointer moves on ticks 0, 30 and 60 (Godot: 0, 30, 60). A resting ball sleeps once after Jolt's and Godot's 0.5 s rest, and an impulse on tick 150 wakes it on tick 151. A UI press reaches only the stopping child, or a pass-through button and then its parent. Hiding a panel raises false on it and on its 3 children.
- `gui_input` carries only the click button's mouse events, not keyboard events or other buttons, and no grab: Godot keeps sending to the pressed control.
- A view must add `CursorOverEvents` itself. The importer can't, because the game creates the view entity.
- Guests get the new types through `concordia-script-protocol`. No mirrors were added, and the interchange is unchanged.
