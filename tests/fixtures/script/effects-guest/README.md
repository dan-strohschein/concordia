# effects-guest

A gameplay module (`effects`) for M21 21.40's tests (`concordia-app`'s `tests/effects_guest.rs`).

- On an entity holding `effects.Look` it makes a material instance of `Look.parent`, sets its
  named parameters `glow` (a colour) and `speed` (a number) the way Unreal's Dynamic Material
  Instance and Godot's `set_shader_parameter` do, packs a two-layer texture array and binds it to
  the array parameter `tiles`.
- On an entity holding `effects.Show` it puts the effect `Show.effect` on the entity, spawns a copy
  attached to it that despawns when finished and one in the world that stops when finished, and
  then runs `Show.command` once: `off`, `on`, `restart`, `param` or `burst`.

Built by `just wasm` as `effects_guest.wasm`.
