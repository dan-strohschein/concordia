# ADR-0442: Entity active state and gamepad input
- Status: Accepted (M21 gate 21.23, 2026-12-12; proposed M21 21.0, 2026-12-09)
- Date: 2026-12-09
- Builds on: ADR-0030 (the ECS), `concordia-input`'s input map, M5's interchange

## Context
Games hide and disable objects all the time: Godot's `visible` and `process_mode`, Unreal's hidden and tick-disabled actors. Concordia has no such state, so imported hidden nodes show. Separately, `concordia-input` has no gamepads, so imported joypad bindings are dropped.

## Decision
1. **An inactive state.** A core component marks an entity as present but not simulated, drawn, colliding or heard.
   - Render extraction, system queries, physics and audio skip it.
   - Scripts and `component.patch` toggle it, and it replays like any component.
   - A hidden-only variant (drawn no, simulated yes) mirrors Godot's `visible` without `process_mode`.
2. **Gamepads, with Enhanced Input semantics.** A device-neutral standard layout of buttons and axes; bindings with dead zones; remapping in the input map. The backend is `gilrs`.
   - Injected and replayed input covers gamepads too.
   - Imported joypad bindings map onto it.

## Consequences
- Imported scenes match their source's visibility, and imported games are playable with a controller.
