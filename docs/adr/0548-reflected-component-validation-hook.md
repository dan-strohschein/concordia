# ADR-0548: A reflected type declares its own validation, run on every build from JSON
- Status: Proposed (M21 21.114, 2026-12-24)
- Date: 2026-12-24

## Context
A component patch or set checked only each field's reflect range (`validate_json`). Since 21.99 `Bloom.intensity`'s range is 0..8 for every blend, because only `BloomBlend::Mix` is limited to 0..1, and only `Bloom::validate` knows that. So `component.patch {"bloom": {"intensity": 2.0}}` on a Mix camera was accepted and stored, and the renderer then refused the camera at render time (`RenderError::InvalidCamera`). Other components the renderer checks (cull bounds, LOD bias, height fog and so on) were filtered out at extract when invalid, so an accepted edit could make them vanish with no error. `concordia-mcp role_scope::tech_artist_can_tune_post_over_mcp` had failed since 21.99 for this reason.

Unreal validates an object's whole state after an edit (`UObject::IsDataValid`, `PostEditChangeProperty`); Godot lets a type check its own properties (`_validate_property`). Both run the type's own rule, not just per-property limits.

## Decision
1. `Reflect` gains a provided method `check_valid(&self) -> Result<(), String>`, which is `Ok` by default. A type declares its rule with the type-level attribute `#[reflect(validate = path)]`, where `path` is `fn(&Self) -> Result<(), E>` and `E: Display`. The derive implements `check_valid` by calling it.
2. Building a static type from JSON (`TypeRegistration::from_json`, the path every `component.set`, `component.patch`, `component.add`, play-world write and script edit takes, after the merge) runs the shape check, then serde, then `check_valid`. A refusal is the new `ReflectError::Rejected { type_name, message }`, and the message names the field. Scene loading (`deserialize`) is unchanged.
3. Wired: `Camera` (new `Camera::validate`: projection, exposure, bloom, depth of field, motion blur, grading, lens, ambient occlusion), `DirectionalLight` (new: its cascade settings), `Environment`, `Fog`, `HeightFog`, `FogVolume`, `Billboard`, `TextRender`, `Decal`, `CullBounds`, `LodBias` and `Representation`. These are the components whose `validate()` the renderer filters or refuses on.

## Consequences
- An edit the renderer cannot draw is refused when it is made, with the validator's message, instead of being stored and dropped. The MCP post-tuning test passes unchanged.
- No schema, interchange or mirror change: the hook is code, not part of `TypeInfo`.
- The renderer's own checks stay in place for values that arrive by other routes (scene files, Rust code).
