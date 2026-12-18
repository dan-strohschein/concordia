# ADR-0503: Dictionary metadata and clip lengths readable from scripts
- Status: Proposed (M21 21.68, 2026-12-18)
- Date: 2026-12-18
- Builds on: ADR-0485 (node metadata), ADR-0454 (animation from scripts)

## Context
Two reads the reference port makes had no counterpart (port gaps 98 and 99):
- Godot scenes carry `Dictionary` metadata (`metadata/attack_strikes = {"clip": 0.4}`). The importer kept arrays of resources and plain values, but a Dictionary arrived as a raw Godot value that lowering dropped, so `get_meta` answered nothing. Unreal's equivalent is an instance-editable `TMap` variable on a Blueprint.
- Godot scripts read `AnimationPlayer.get_animation(name).length`. `RunCtx::named_clip` gave the clip's reference but not its length, and a guest cannot load assets. Unreal's answer is `UAnimSequenceBase::GetPlayLength`. Model clips are imported with no duration (the model holds it), so the length is only known once play loads the clip.

## Decision
1. **Interchange dictionary value (1.49).** A `field_values` / `Meta` value may be `{"map": {"<key>": <value>, ...}}` (`MAP_VALUE`, `IxScriptRef::map_value` / `map_entries`), with string keys and values in the same form. The marker keeps a dictionary apart from node and resource references and from raw source values.
2. **Godot import.** A metadata `Dictionary` (or typed one) with `String`/`StringName` keys becomes a dictionary value, each value converted the same way; an array of plain values becomes a JSON array. Other keys keep the raw form.
3. **Lowering.** A dictionary value lowers to a JSON object in `NodeMeta`, entry by entry. `NodeMeta` already holds JSON, so `RunCtx::get_meta` returns it unchanged.
4. **Clip lengths.** `ClipLibrary.lengths` (seconds by name; omitted when empty) is filled in play by the `anim.clip_lengths` processor (`PrePhysics`) from the clips `AnimLibrary` bound to the entity's skin. It fills any library that has no lengths, including one spawned later. `ClipLibrary::length(name)` and `RunCtx::clip_length(entity, name) -> Result<Option<f32>, String>` read it. `None` means the library does not name the clip or play has not loaded it; an entity with no `ClipLibrary` is an error, as for `named_clip`.

## Consequences
- A library's lengths are readable from the end of the first tick's `PrePhysics` (a `PrePhysics` script on tick 1 sees none).
- `ClipLibrary` gains a field (editor schema regenerated); scene files written before stay valid.
- Interchange 1.49; no WIT, codec or Engine API change.
