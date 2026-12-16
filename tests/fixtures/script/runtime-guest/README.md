# runtime-guest

A gameplay module (`runtime`) for M21 21.43's tests (`concordia-app`'s `tests/runtime_guest.rs`).

- On an entity holding `runtime.Warp` that isn't `done`, it teleports the entity to `Warp.to`
  (keeping its rotation) with `RunCtx::teleport`, or `teleport_and_stop` when `Warp.stop`, the
  way Godot's `global_position = …` moves a `CharacterBody3D` or `RigidBody3D`.
- On a widget holding `runtime.Measure` it copies its own `UiGeometry` (read in its batch) and
  the `UiGeometry` of `Measure.other` (read through a lookup, Unreal's `GetCachedGeometry`),
  counting the ticks it saw one.

Built by `just wasm` as `runtime_guest.wasm`.
