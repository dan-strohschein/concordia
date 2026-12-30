# concordia-scene: agent guide

## Purpose
The text source of truth: canonical RON scenes and prefabs (ADR-0009) with stable ids, byte-stable round trips, agent-actionable read errors, built-in components, and conversion between documents and worlds.

## Public entry points
- `read_scene`, `read_prefab`, `write_scene`, `write_prefab`, `format`, `format_with` (canonical formatting with an edit applied to every scene or prefab entity first; templates are written unedited; M16 16.8's `concordia fmt --pin-post-off`)
- `read_document::<T>` / `write_document` for other typed RON files (input maps, later materials and sidecars): schema-validated, canonical (sorted fields, root named after the type); `write_document_with(value, edit)` lets the caller edit the JSON before it is written (materials prune default UV settings, M5 5.0)
- `write_document_over(was, value)` (M23b 23b.3, `over.rs`): writes a changed document over its own text, one difference at a time, keeping comments, order and layout; falls back to `write_document`. For files people write by hand. Scenes and prefabs stay canonical.
- `SceneDoc`, `PrefabDoc`, `EntityDoc`, `SceneMeta`, `FORMAT_VERSION`
- `load_into_world`, `snapshot_world`, `instantiate_prefab` (returns `EditOp`s for `concordia-command`)
- `builtin::{Name, Transform, Parent, Velocity, Driven, register, integrate_velocity, headless_schedule, lod_position}` (`integrate_velocity` skips the entities in the `Driven` resource, which physics fills with its dynamic bodies); `world_transforms` / `world_transform` (from a `World`) and `world_matrix_with` (the same rules from `Transform` and `Parent` lookups, for processors that read only their declared columns; `world_transform` delegates to it; M2 2.7a.2); `headless_schedule` puts `terra.lod` (from `lod_position`, the world translation) first in `PrePhysics` (2.4b.1, ADR-0076)
- Opaque components (M6 6.5a, ADR-0142): `ReadOptions` (known plugin ids, default none), `read_scene_with`, `read_prefab_with`; `EntityDoc.opaque`, `EntityDoc::new`; `OpaqueComponent` (`new`, `name`, `plugin`, `value`, `remapped`, `store_op`, `to_json`, `from_json`), `OpaqueValue` (`remap`, `to_ron`), `OpaqueBody`; `opaque_components(world, id)` `PluginId` comes from `concordia-evolve-api`, its home (not `concordia-evolve`, which depends on `concordia-api` since M6 6.3).
- `SceneError`
- The inactive state (M21 21.6, ADR-0442): `builtin::{Hidden, Inactive}` (authored tags, `{}`), `Activity::of(world)` (`is_drawn`, `is_simulated`, `inactive`; one pass, no index when nothing is marked), `is_drawn` / `is_simulated` (one entity, walking up), `propagate_activity` (`scene.activity`, first in `PrePhysics` of `headless_schedule`), `ACTIVITY`.
- Transient references (M21 21.8): writing a scene, prefab or document (`write_scene`, `write_prefab`, `write_document`, document values) refuses any value naming a transient asset with `SceneError::TransientReference { document, pointer, reference }` (the Engine API maps it to `ValueInvalid` at the pointer).
- M21 21.41 (ADR-0456): `ComponentTypes` (the registry, or a `ComponentCatalog` snapshot usable on the sim thread) for `read_scene_with`/`read_prefab_with`; `PrefabSource`/`PrefabLibrary`; `PrefabDoc::from_scene` (drops `AUTOLOAD_TAG` entities, hoisted `HOISTED_TAG` roots stay top level) and `entity_at`; `instantiate_prefab_mapped` (ids handed in, root first).
- M22 22.3-pre-d: `fill_prefab` (fills live entities from a prefab in a play world, for scripts and network clients); `SpawnOrigins`, `SpawnOrigin`, `PrefabPart` (where play spawns came from; recorded only in a world with the resource); `PrefabDoc::instance_order`; `builtin::set_parent` (refuses cycles). `Transform`'s fields replicate, but `Transform` alone doesn't network an entity.

## Invariants
- Canonical rules (ADR-0009): entities sorted by id; component keys and struct fields sorted; 4-space indent; trailing commas; final newline; floats shortest round-trip for their type with a `.`; `-0.0` kept; non-finite rejected on save; minimal string escaping; `Some(x)`/`None`; enums `V`, `V(x)`, `V(a, b)`, `V(field: x)`; tuples inline when every item fits on one line; a regenerated header comment and no other comments.
- Every canonical file survives read → write byte for byte, and `format` is idempotent.
- Reading never panics; nesting depth is capped at 128.
- Every component value is validated by the registry before it reaches a world; errors carry line, column, JSON Pointer and the expected shape.
- Loading a scene builds a world directly and is not journaled; every later edit goes through `concordia-command`.
- **The opaque contract (ADR-0142):** with known plugin ids, an unregistered component named `<id>.<Type>` is kept as an `OpaqueValue` (source field order and number tokens verbatim) and written back by the generic printer, byte for byte for canonical input; any other unknown name is `UnknownComponent`. A registered type always wins, so a re-enabled plugin's values are validated. With no known ids the reader is unchanged. In a world they live in Terra's `OpaqueTable`, changed only by `EditOp::Opaque` (`load_into_world` fills it directly, like the rest of loading). An `OpaqueComponent` from JSON must name its plugin and read back as itself.
- Prefabs instantiate as flattened copies with fresh ids; any string equal to a prefab entity id is remapped (so `Parent` and other id references follow).
- **Hidden and inactive go down the hierarchy:** a marked entity's whole subtree is hidden (not drawn) or inactive (not drawn, not simulated); inactive implies hidden. `scene.activity` derives terra's `InactiveInHierarchy` each tick, walking the hierarchy only when the inactive roots or the `Parent` links changed (a world-resource cache, never hashed). Neither import nor `scene.activity` copies the authored tags down to children.
- **Between two places** (M22 22.3c, `builtin/glide.rs`): `Transform::toward` (interpolates, or goes on past 1) and `jumps_to` (faster than `TELEPORT_SPEED`: put there, not moved). Clients' interpolation and servers' rewound queries share them.
- **Drawn elsewhere** (M22 22.3a, `builtin/presented.rs`): `PresentedOffset` (presentation-only, registered by the network module) draws an entity and its children away from their `Transform`; `drawn_transform`, `drawn_world_transform(s)` apply it. The renderer uses these; the simulation, picking, UI and audio use `world_transform(s)`.
- **Following** (M22 22.3b, `builtin/follow.rs`): `Follow { target, offset }` keeps a root entity (a camera) at an offset from the target's simulated world place, set by `scene.follow` in `FrameEnd`. `drawn_transform` adds the target's own fading offset, which no hash sees. A target that follows another isn't looked through.
- **Network sides** (M22 22.3-pre-a): `integrate_velocity` is `server_only`; `scene.owned`, `scene.activity` and `terra.lod` run on both sides, since each derives local state from what the world holds.

## How to test
`cargo nextest run -p concordia-scene` (round trips, canonical snapshots, errors, prefabs, property tests). Review snapshot changes with `cargo insta review`.

## Common tasks
- **Add a fixture:** write it by hand in canonical form under `tests/fixtures/<name>.scene.ron` (components must be registered in `tests/common/mod.rs`); `load_then_save_is_byte_identical_for_canonical_fixtures` picks it up. Non-canonical inputs go in files named `noncanonical*`.
- **Add a built-in component:** define it in `src/builtin.rs` with doc comments, register it in `builtin::register`, and cover it in `tests/fixtures/builtins.scene.ron`.
- **Bump the format version:** change `FORMAT_VERSION`, write an upgrade path from the old version (never silently reinterpret old files), update ADR-0009, the fixtures and the snapshots.

## Don'ts
- Don't hand-format scene text in code; always go through `write_scene`/`write_prefab`.
- Don't add serde attributes to built-ins that change their shape (the reflect derive rejects most).
- Don't mutate an edit world with `load_into_world` after it is open; use commands.

## References
- RON specification (ron-rs repository documentation); serde data model; RFC 6901 (JSON Pointer); RFC 9562 (UUIDv7).
- Spike S2 (M6 6.0b): the generic re-emit, measured byte-identical on every canonical repo scene and 5,000 proptest scenes.
- Ryū float formatting via the `ryu` crate (Ulf Adams, "Ryū: fast float-to-string conversion", PLDI 2018).
- M21 21.6 (the inactive state, ADR-0442), public docs only: https://dev.epicgames.com/documentation/en-us/unreal-engine/BlueprintAPI/Rendering/SetActorHiddenInGame, https://dev.epicgames.com/documentation/en-us/unreal-engine/actor-ticking-in-unreal-engine, https://docs.godotengine.org/en/stable/classes/class_node.html#enum-node-processmode, https://docs.godotengine.org/en/stable/classes/class_node3d.html#class-node3d-property-visible, https://docs.unity3d.com/ScriptReference/GameObject-activeInHierarchy.html.
- M21 21.27: Godot https://docs.godotengine.org/en/stable/classes/class_node.html#enum-node-processmode (inherited process modes); Unreal `bTickEvenWhenPaused` (https://dev.epicgames.com/documentation/en-us/unreal-engine/actor-ticking-in-unreal-engine).
- M21 21.41 (ADR-0456): Epic's public docs (`UWorld::SpawnActor`, `SpawnActorDeferred`/`FinishSpawning`, `FSoftClassPath`, `UProceduralMeshComponent` `bUseComplexAsSimpleCollision`, Landscape collision, Slate input) and Godot's class reference (`PackedScene`, `ResourceLoader`, `Node.add_child`, `StaticBody3D`, `CollisionShape3D`, `ConcavePolygonShape3D`, `HeightMapShape3D`, `ConvexPolygonShape3D`, `MeshInstance3D`).
- M21 21.48 ticks off while visible (ADR-0483): `PauseTick::Disabled` derives `TicksNever` for the subtree; `asleep` lists it. Epic's public docs: `AActor::SetActorTickEnabled`, `UActorComponent::SetComponentTickEnabled`; Godot's `Node.process_mode` (`PROCESS_MODE_DISABLED`), `set_process`, `set_physics_process`.
- M21 21.50 (ADR-0485): `NodeMeta` after Epic's public `UAssetUserData` docs and Godot's `Object.set_meta`/`get_meta` class reference. Docs only (clean room).

## Status
M0 phase 0.5 complete. M2 phase 2.4b.1: `lod_position` and `terra.lod` in the core schedule. M3 phase 3.2a: the built-in `Tags` component (a list of words; `Tags::has`), which the playtest assertions' `tag(…)` selects on.

M21 21.27: `PauseMode { mode: PauseTick }` (Pausable, Always, WhenPaused), inherited by the subtree from the nearest ancestor that has one; `derive_pause` (run first by `scene.activity`) sets terra's pause tags; `asleep(world)` lists what doesn't tick now, and `integrate_velocity` skips it. Tests: `tests/pause.rs`.
- M21 21.45 (ADR-0480): `OwnedBy` (registered core component; despawned with the entity it names), `owned_by` (what a plain despawn takes), `orphaned`/`despawn_orphaned` and the `scene.owned` system (first in `PrePhysics` of `headless_schedule`); `subtree` follows ownership; `PrefabDoc::from_scene` owns hoisted bodies that name no owner by the root. Invariant: ownership never carries `Hidden`/`Inactive`. References: Epic's public docs (`AActor::Destroy` and actor components, soft object references and cooking, `FGeometry` and widget hit testing, decal materials, `CreateDynamicMaterialInstance`, `SetTextureParameterValue`) and Godot's class reference (`Node.queue_free`, `PhysicsBody3D`, `ShaderMaterial`, `Shader`, `ResourceLoader`, `Control` anchors and offsets, `Decal`); no engine source was read.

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
