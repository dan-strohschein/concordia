# ADR-0142: Opaque components for missing plugins
- Status: Accepted (M6 gate, 6.8, 2026-12-06; written as a 6.0 stub 2026-12-05, completed by 6.5a; 6.5b added inactive plugins)
- Date: 2026-12-05
- Builds on: ADR-0011 (Evolve), ADR-0009 (scene text format)

## Context
Today the scene reader refuses unknown components (`SceneError::UnknownComponent`). It keeps no byte spans and no schema hash. Scenes must survive a disabled or missing plugin (decision D6; M0 open question 2).

## Decision
- Plugin components are always namespaced `"<plugin-id>.<Type>"`, matching Unreal's module-scoped class paths.
- An unknown name whose prefix is a plugin id the project knows becomes an opaque component. It is kept, read-only and re-emitted byte for byte. Any other unknown name is still an error with did-you-mean.
- **No scene-format change** and no version bump. Spike S2 chose the **generic canonical re-emit** (method 1): it reproduced 29/29 canonical repo files and 5,000 proptest scenes byte for byte, with no parser change. The value is kept as `OpaqueValue`, an owned mirror of the syntax tree (source field order and number tokens verbatim), and printed by a generic printer in the canonical layout.
- **Known plugins** come from the project: the ids in `[plugins]` (enabled or not) and in `evolve.lock`. The reader takes them as `ReadOptions`; the default is none, which is the old reader exactly.
- **The open scene keeps opaque values in `OpaqueTable`,** a Terra world resource (entity → name → the component as JSON). It changes only through `EditOp::Opaque`, and `EditOp::Despawn` takes an entity's entries into its inverse. So undo, redo, despawn and journal replay restore them, as they do typed components.
- **The state hash includes opaque values when there are any** (sorted by entity, then name; an `@opaque` digest part). An absent or empty table adds nothing, so every world without plugins hashes as before.
- **Read-only:** `component.set|patch|add|remove` on an opaque name return `NotPermitted` (−32016) with `data.plugin` and the suggestions `concordia plugin add <id>` and `plugin.enable`; `component.get` returns `{opaque: true, plugin, ron}`. Play writes are refused too.
- **Copies:** `entity.duplicate` and `instantiate_prefab` copy opaque entries through `OpaqueValue::remap`, which mirrors `remap` on JSON (values equal to an old id are replaced; map keys are not).
- **Re-enable:** once the plugin registers the type, the next `scene.open` reads the name through the registry like any component, so the value is validated before it becomes typed.
- **Re-enable is live (review fix C2, 2026-12-06):** a plugin's types stay registered after a live disable, so after a reopen its values are opaque while the type is registered. When the plugin loads again (`plugin.enable`, or an undo or redo of the `concordia.toml` edit), `Engine::set_inactive_plugins` turns the open scene's opaque values of every loaded plugin into typed components through the reader's own validation (`rehydrate_opaque`). This is not an edit, like loading a scene, so it is not journaled; undo stays consistent because the history is linear (anything recorded while opaque is undone only after the enable is). Chosen over "opaque until reopen" because D7 makes enable live.
  - A value that doesn't fit the loaded type stays opaque: `component.get` shows it as `{opaque: true, ...}` whatever the plugin's state, `component.add` and `component.set` on that entity are refused with `NotPermitted` saying to fix the file and reopen, and the failure is logged.
  - An opaque value may have a registered type: `EditOp::Opaque` is refused only when the entity holds the component typed (review fix C1), so duplicate, prefab instantiate and despawn's undo work after a live disable.
  - Saving an entity that holds one name both typed and opaque is an `InvalidOpaque` error, never a panic or a silent pick.

## Verified at the M6 gate (6.8)
- `m6_disable_keeps_scene`: a scene holding both example plugins' components, saved, then both plugins disabled over MCP: saving changes no byte, the scene reopens with them opaque and saves byte for byte, a fresh server opens it too, and `plugin.check` lists both missing plugins with their components and entity counts.
- `m6_no_plugins_unchanged`: without `[plugins]`, all 37 example scenes' canonical text matches pins captured before M6 (b92b5296).
- `just gate-tests M6` also runs 6.5a's `scene_with_missing_plugin_components_roundtrips_byte_identical`.

## Consequences
- Scenes survive a missing or disabled plugin, and saving them changes no byte (the only non-canonical inputs that change are those `concordia fmt` would change anyway, such as comments).
- `concordia-scene` depends on `concordia-evolve-api` for `PluginId` (6.5b moved it there, since `concordia-evolve` now depends on `concordia-api`).
- `EditOp` gains a variant. Journals without plugins are byte-identical.
- An opaque value is trusted only after it reads back as itself (`OpaqueComponent::new` and JSON deserialization print and re-parse it), so a forged journal entry cannot inject scene text.
- Processors never see opaque components, so they cannot change a simulation; the play world carries a copy only so that reads and the state hash match.

## Alternatives considered
- Dropping unknown components with a warning: rejected, because it loses data.
- Namespacing only on collision: rejected, because the namespace is what identifies the missing plugin.
