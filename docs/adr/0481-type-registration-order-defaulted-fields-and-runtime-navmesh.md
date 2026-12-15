# ADR-0481: Script type registration order, serde field defaults, and runtime navmesh generation
- Status: Proposed (M21 21.46, 2026-12-13)
- Date: 2026-12-13
- Builds on: ADR-0062 (runtime-described types), ADR-0061 (script reload), ADR-0031 (API errors), ADR-0077 (Recast/Detour navmeshes), ADR-0452 (scripts reach navigation), M21 21.37 (script component patches)

## Context
Three gaps stopped the reference port.

1. **A module's types loaded only in declaration order.** A WASM module describes its types, and the host registered them one at a time. A type that named one described later failed the whole module (`... refers to "sc.LoomAction", which is not a registered type`). The types registered before the failing one stayed in the registry, so `concordia schema` printed a module that never loaded. The failure itself reached only the log. `scene.open`, play start, MCP and `concordia run` reported later symptoms (`unknown component "sc.Boot"`). Unreal's header tool gathers every reflected type before it resolves references, so order never matters.
2. **A merge patch of an imported `Environment` was refused.** The Godot import writes an `Environment` without `map`: a sky material lights it, and serde's `#[serde(default = "no_map")]` gives `builtin:texture/black`. A merge patch reads the component back as JSON (the field is skipped), merges, and builds the value through reflection (a script's `ctx.patch` builds a `DynamicValue`). The reflect derive marked the field optional but recorded no default. The wire encoder fills an absent optional field with zero, which here is `""`. So `{"skybox": false}` failed with `invalid asset reference ""`. In Unreal, setting one property never re-validates the others into failure.
3. **Navmeshes were built only when play started.** `NavModule` built each `NavMeshVolume` from static colliders in `start_play_in`. Ground a script raised at run time (generated levels) was never in a navmesh. Unreal's Navigation System has runtime generation `Dynamic`: changes to navigation-relevant geometry mark dirty areas, and the affected tiles rebuild. It also has an explicit `UNavigationSystemV1::Build`. Godot has `NavigationRegion3D.bake_navigation_mesh`.

## Decision
1. **Gather, then resolve.** `concordia_reflect::dependency_order` orders a batch of `TypeDesc`s so that each comes after the batch types it names. Ties keep declaration order, and names outside the batch are left for registration to resolve. `concordia-script`'s `register_types` registers a module's helper types, components and signals in that order, and both first load and reload use it. A genuinely missing type still fails and names the type. Dynamic types can't be recursive: a `TypeInfo` is built eagerly and leaked, and an inline `Option<Self>` would have infinite wire size. So a cycle is a clear `RegistryError::Cycle` naming the path (`a -> b -> a`), with the remedy (refer by `EntityId`, an index or `Any`).
2. **All or nothing.** `TypeRegistry::dynamic_snapshot` and `restore_dynamic` let `register_module` (and reload's registration) put a module's types back when any of them fails. A name the snapshot didn't know is unregistered. A known name gets its earlier version back. So no failed module leaves stale types for `schema.get` / `concordia schema`.
3. **Load failures are causes, in one place.** `EngineModule::load_errors` (default none) reports why parts of a module didn't load. The scripts module reports each failed module with its file. `Engine::call`, the single path for every Engine API request (MCP, the CLI's `run`, `schema` and headless, the editor), passes errors through `load_errors::explain`. When a module failed and the error could be its symptom (`ComponentNotRegistered`, `SceneParse`, `ScriptFailed`, or an unknown component or type in the message), the failure is appended to the message as its cause. The error also gets `data.load_errors` and a first suggestion to fix the module and call `script.reload`. Errors that already state the failure are left alone.
4. **A serde default is the field's default.** The reflect derive records `#[serde(default = "path")]` as the field's `DefaultValue` (`path()`), and a bare `#[serde(default)]` as `Default::default()`, except on `Option` fields, where absence is `None` already. An explicit `#[reflect(default = ...)]` still wins. A value built from JSON without the field then gets what serde would give: a merge patch, a script's dynamic value, a migration's added field, or a wire encode. Every component with a defaulted asset reference round-trips. Schemas and type descriptions now show these defaults (interchange 1.35, whose types are unchanged; the schema gains `default`s).
5. **Runtime navmesh generation, tile by tile.** `nav.rebuild` is an exclusive system in `PrePhysics`, before `nav.plan`, over the `NavRuntime` resource (not hashed: it is derived from hashed state). Each tick:
   - It narrows the world's `changes_since` to navigation-relevant entities: static colliders, `NavArea`, `NavAreaGrid` and `NavMeshVolume`. For each it compares a fingerprint (pose, plus the last change tick of those components) with the last one seen.
   - When anything relevant changed, appeared or went, or a volume was added or removed, each volume's input is gathered again. A digest of each tile's build input is computed: settings, bounds, the triangles and marks that reach it (with Recast's border), and the area costs.
   - Tiles whose digest differs from the one they were built with are dirty. A resized volume or new settings changes the tile grid, which starts the volume over.
   - At most `[nav] rebuild_tiles_per_tick` (default 4) dirty tiles rebuild per tick, volumes by id and tiles in (z, x) order. A volume's new navmesh, assembled exactly as `build_tiles` assembles it, replaces the old one only when none of its tiles are dirty. Queries (agents, scripts, `nav.path` on the play world) use the last navmesh meanwhile.
   - Explicit requests force every tile. Scripts raise the `RebuildNavigation` signal (`ctx.rebuild_navigation(volume)`; on a non-volume entity it means every volume), which is budgeted like any change. The Engine API's `nav.rebuild` rebuilds the play world's navmeshes at once.
   - Godot's `bake_navigation_mesh` maps onto the signal.
   - Runtime rebuilds don't write the DDC: play-start builds still read and write it.

## Consequences
- Script modules may declare types in any order. A failed module leaves no types behind, and its failure appears as the cause of the errors it causes, for every Engine API client, without per-caller code.
- Defaulted fields behave as serde says everywhere, so patching any one field never trips over another field's default. Fields with a bare `#[serde(default)]` now take `Default::default()` instead of zero bytes when built through reflection, as the static (serde) path always did.
- Navmeshes follow the world in play, deterministically. The cost is bounded:
  - change detection is linear in changed entities;
  - a gather per volume runs only on ticks with relevant changes;
  - tile builds are capped by the budget.
  A navmesh with N dirty tiles completes in ⌈N / budget⌉ ticks.
- Open:
  - Recursive dynamic types (through `Vec`/maps) would need late-bound type references.
  - A tick with relevant changes gathers every volume's input, not only the volumes the change touches.
  - Agents don't re-plan when a navmesh is replaced. Their next planned path uses it.
  - `RebuildNavigation` has no completion signal (Godot's `bake_finished`).
