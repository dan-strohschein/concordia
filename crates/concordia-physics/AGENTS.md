# concordia-physics: agent guide

## Purpose
Safe, deterministic rigid-body physics for Terra worlds over Jolt (via `jolt-sys`): authoring components, a per-play-session `PhysicsRuntime`, raycasts, characters, and the `physics` engine module with `physics.raycast`.

## Public entry points
- Components: `RigidBody` (`BodyKind`), `Collider` (`ColliderShape`, `PhysicsLayer`), `CharacterController`, `CharacterMotion`
- `PhysicsRuntime` (`new`, `snapshot`, `tick` → `TickReport`, `raycast` → `RayHit`, `bodies_in_box(min, max, layers)` → `NearbyBody { entity, collider, position, rotation }` (M8 8.9), `state_hash`, `save_state`/`restore_state`, `body_count`)
- `PhysicsCharacters`, `SavedCharacter`: one character's move and state, for prediction (M22)
- `PhysicsSettings` (gravity, `max_bodies`, `set_collides`), `LayerMask`
- `ContactBegan` / `ContactEnded { other, sensor }`: Terra signals raised on both entities by the physics step, delivered next tick in entity order (M2 phase 2.0b, ADR-0069); registered by the module so gameplay scripts receive them by name (2.10c.1)
- `PhysicsModule` (EngineModule) and `physics.raycast` (`RaycastParams` / `RaycastResult`)
- `static_solids(&World)` → `StaticSolid`s (entity, translation, rotation, collider): the static, non-sensor bodies the step accepts, by entity id, using the step's own validation; navigation builds navmeshes from them (M2 2.5a, ADR-0077)
- M21 21.37 (ADR-0452): `BodyQueue` (script impulses, forces × dt and ignores, drained before each step in order) and the `CollisionExceptions` component, synced to Jolt as ignored pairs (contact validation and character contacts).
- M21 21.41 (ADR-0456): `ColliderShape::HeightField` (`check_height_field`, `height_field_mesh`, `HEIGHT_FIELD_MAX`; centred, `heights[z * width + x]`), lowered to the Jolt mesh shape, static or kinematic only. Removing (or rebuilding) a body wakes bodies in its bounds.

- M21 21.43 (ADR-0458): teleports. `Teleport { reset_velocity }` (from `concordia-script-protocol::body`) and `runtime/teleport.rs`; shim `cj_body_teleport` / `cj_character_teleport`.

## Invariants
- Overlap events (M21 21.38): only sensors with `OverlapEvents` are tracked, after `raise_contacts`, in entity order; `OverlapEnded` before `OverlapBegan`; other sensors count only when `monitorable`. The list is world state (hashed).
- Determinism: entities are visited in `EntityId` order (`entity_ids_sorted`), bodies are created in that order, events are sorted, and nothing iterates a `HashMap`. Results are identical across runs, thread counts (1/2/8 tested) and scene entity order. A play world's Jolt steps on the engine's job threads (`EngineConfig::threads`, `Engine::threads`), at most 8 (`PhysicsQueries::threads`, `PhysicsRuntime::threads`; M8 8.11c), so a run at 1, 2 or 8 engine threads really steps physics on that many.
- Physics runs only in the play world and is never journaled (ADR-0032). The Jolt world is play-session state (`start_play`), not a `World` resource.
- Ownership per kind:
  - dynamic bodies own their `Transform` (rotation, translation) and `Velocity` after creation; Jolt writes them back each tick;
  - kinematic bodies follow their `Transform`;
  - static bodies are fixed, and changing their transform, body or collider rebuilds them.
- Dynamic bodies and characters are root entities (they simulate from their own `Transform`); a static or kinematic body with a `Parent` is posed at its world transform and follows its parent (M21 21.95), on the same step since 21.97. `Transform.scale` does not scale colliders.
- Characters (2.10a, ADR-0041 update): each has Jolt's kinematic inner body (its capsule, its moving layer, its own user id mapped to the entity), so sensors report `ContactBegan`/`ContactEnded` naming the character. The shim rejects every other pair with an inner body (`OnContactValidate`), and raycasts and character moves skip inner bodies, so solids, dynamics, rays and other characters see characters as before.
- `Velocity` is the M0 built-in. `integrate_velocity` runs after physics (`PostPhysics`), so each tick the runtime names its dynamic bodies in the scene's `Driven` resource and the integrator skips them: a dynamic body's `Transform` is exactly its Jolt pose, and a body made mid-play starts where its `Transform` says (before M8, the integrator moved them a tick ahead). Kinematic bodies and characters are still integrated.
- Invalid bodies are skipped and reported in `TickReport::rejected` (the module logs each once); public APIs never panic.
- Only `src/jolt.rs` contains `unsafe`; each block has a `// SAFETY:` comment.

- Raycasts skip sensors (trigger volumes, not surfaces) and characters' inner bodies (M4 4.13a; the shim's query body filter).

- `ColliderShape::ConvexHull` and `::Compound` (M8 8.0a) are Jolt hulls with its default convex radius. Fewer than 4 finite points, or no volume, makes the body rejected (reported, never a panic). `hull_triangles` gives the same hull to anyone who needs its faces (navigation).
- `ColliderShape::TriMesh { vertices, triangles }` (M5 5.4b, for imported concave shapes) is a Jolt mesh shape: static and kinematic bodies only, since a mesh has no volume. `check_triangle_mesh` is the one validator (`MeshError::{Dynamic, Empty, NonFinite, IndexOutOfRange}`); a body that fails it is rejected with that message, and the shim only asserts. Importers give dynamic bodies the hull instead.
- `ContactImpact { other, strength, point, normal }` (M8 8.0b; `normal` 8.11c2) goes only to entities with `ContactReports { min_strength }`. Its strength is the closing speed along the normal times the pair's reduced mass (N·s), measured by the shim when the contact is added; never for sensors. `normal` is the unit direction the contact pushes the entity that hears it (from `other` towards it), so the two sides hear opposite normals. Other entities' signals, and so every existing hash, are unchanged.
- Bodies follow their entities every tick, in sorted id order: a spawned entity gets a body with its `Velocity`; a despawned one, or one whose collider changed, loses its body. M8's splits rely on this (8.0c's tests pin it).
- Pushing live bodies (M8 8.4b). The runtime reads `Velocity` only when it makes a body, so these exist:
  - `Impulse { linear, angular }` is applied to dynamic bodies at the start of the next step, then removed;
  - `Sleep {}` deactivates the body, then is removed;
  - `PhysicsDisabled {}` keeps the entity out of the Jolt world while present, and the body returns with its `Velocity` when it goes.

  They are handled in entity order after the body sync (`cj_body_add_impulse` and `cj_body_set_active` in the shim).
- `bodies_in_box` (M8 8.9, for cloth's world colliders) asks Jolt's broad phase (`cj_overlap_box`) for the solid bodies whose bounds overlap a box: sensors, characters' inner bodies and masked layers left out, sorted by entity, with each body's collider and its pose now. A box that isn't finite, or has min above max, is an error. It reads the world only; no state or hash changes.
- `SoftReference` and `SoftSheet` (M8 8.0d): Jolt's soft body in its own single-threaded world, the reference the cloth solver (8.8) is tested against. Not for gameplay.

- **Teleports** (M21 21.43): at each step's body sync, an existing dynamic body whose `Transform` differs from Jolt's live pose (the last write-back) or a character whose translation differs from its position was moved from outside (the Engine API, a script) and is teleported there, velocity kept (`TeleportPhysics`). A kinematic body teleports (and stands still) only with `Teleport`; otherwise it sweeps to its `Transform`. `Teleport.reset_velocity` zeroes the velocity (`ResetPhysics`); the step removes `Teleport`. Characters are in `Driven` too, so a `Velocity` on one never reads as a teleport.

- **Collision groups, character offsets, picking filters** (M21 21.95, ADR-0528): `CollisionGroups { member, mask }` on `Collider.groups`/`CharacterController.groups` (none: every group) filter pairs on top of the layer pairs by Godot's rule (either mask has a bit of the other's member); the shim's `MaskGroups` `GroupFilter` (group id = member, sub-group id = mask), also for character moves, inner bodies and overlap lists; the shim builds without RTTI like Jolt. `CharacterController.offset` puts the feet at `translation + offset` (turned by the body's rotation since 21.97). `physics.cursor_over` traces every hit, skips `NotPickable` objects and sees nothing while `ConsumedActions` says the UI took the pointer (after `ui.interact`). Tests: `tests/collision_groups.rs`, `tests/attached.rs`, `character.rs`, `pointer_sleep.rs`. References: Godot's class reference (`CollisionObject3D` `collision_layer`/`collision_mask`/`input_ray_pickable`, `CharacterBody3D`, `CollisionShape3D`, `Control.mouse_filter`), Epic's public docs (collision channels and responses, `USceneComponent` attachment, `ACharacter` capsule, hit-test-visible widgets), Jolt's public docs (`GroupFilter`, `CollisionGroup`, `Body::SetCollisionGroup`). Docs only.
- **Query groups, turning offsets, same-step attachment** (M21 21.97, ADR-0532): `QueryFilter.groups` (default all; script protocol and WIT `query-filter.groups`) sees an object with groups when one of its `member` bits is set (the shim's `QueryBodies` tests the body's group id; ungrouped bodies are in every group), so rays, shape casts, overlaps and the cursor honour Godot's 32-bit query masks and skip objects on no layer. `CharacterController.offset` is in the body's local axes (`translation + rotation * offset`). `PhysicsRuntime::carry_attached` teleports static and kinematic children to their parent's pose after the write-back, so they are in place on the step a dynamic or character parent moves. Tests: `collision_groups.rs::queries_see_every_layer_an_object_is_in`, `pointer_sleep.rs::the_cursor_picks_only_objects_with_a_collision_layer`, `character.rs::a_controllers_offset_turns_with_the_body`, `attached.rs::attached_bodies_follow_a_moving_parent_on_the_same_step`. References: Godot's class reference (`PhysicsRayQueryParameters3D.collision_mask`, `PhysicsShapeQueryParameters3D`, `CollisionObject3D.input_ray_pickable`, `CollisionShape3D`, `AnimatableBody3D.sync_to_physics`), Epic's public docs (`FCollisionObjectQueryParams`, component attachment), Jolt's public docs (`BodyFilter`, `CollisionGroup`). Docs only.

- **One character's move** (M22 22.3-pre-b, ADR-0462; `runtime/character.rs`): `PhysicsRuntime::move_character` runs the step's own code for one character (teleport, launch, move, write-back); `save_character`/`restore_character` keep its simulation state (`SavedCharacter`: Jolt's `CharacterVirtual::SaveState` plus the launch flag, not its components: restore those too, or the next move teleports it to its `Transform`). Systems reach them through the `PhysicsCharacters` play resource.
- **Clients** never step: `physics.follow` (only when `SystemCtx::role` is `Client`) calls `follow_world`, which puts bodies and characters at their component poses and velocities and writes nothing to the world. A character moved without a step still gives the dynamic bodies it pushes velocity; the next `follow_world` puts it back.

## How to test
`cargo nextest run -p concordia-physics`

## Common tasks
- **Add a shape:** add a `ColliderShape` variant, extend the shim (`jolt-sys`) and `body_desc`/`validate` in `runtime.rs`, then add behaviour and determinism tests.
- **Add a query:** add it to the shim, wrap it in `jolt.rs`, expose it on `PhysicsRuntime`, and (if agents need it) add an Engine API method in `module.rs`.

## Don'ts
- Don't store Jolt handles in the ECS.
- Don't read wall-clock time or use thread-dependent ordering.
- Don't loosen the determinism tests; if a platform differs, record per-platform snapshots in ADR-0041.
- **Inactive entities have no body or character** (M21 21.6, ADR-0442): `in_physics` is `PhysicsDisabled` absent and `InactiveInHierarchy` absent, so an inactive entity (or one under an inactive parent) leaves the Jolt world like a disabled one and returns where it was. `PhysicsDisabled` stays the physics-only switch (destruction swaps pieces with it while they still draw and tick); `Inactive` implies it through the same path.

- **Axis locks, inertia and turned shapes** (M21 21.78, ADR-0509): `RigidBody.locks` (`AxisLocks`) become Jolt's allowed DOFs (a dynamic body locked on every axis is refused); `RigidBody.inertia` replaces the shape's principal moments on the axes given (> 0); `Collider.rotation` turns the shape about its offset (`Collider::local_point`, used by navigation and cloth). References: Jolt's public docs (`EAllowedDOFs`, `MassProperties`, `RotatedTranslatedShape`); Epic's BodyInstance docs.

## References
- M21 21.38 overlap events (ADR-0453): Epic's public docs: `UPrimitiveComponent::OnComponentBeginOverlap`/`OnComponentEndOverlap`, Generate Overlap Events, `GetOverlappingActors`; Godot's class reference: `Area3D`.
- Jolt Physics documentation and samples (MIT); Jorrit Rouwé, "Architecting Jolt Physics for Horizon Forbidden West" (GDC 2022); Glenn Fiedler, "Fix Your Timestep!".
- M21 21.6 (the inactive state, ADR-0442), public docs only: https://dev.epicgames.com/documentation/en-us/unreal-engine/actor-ticking-in-unreal-engine.
- M21 21.27, public docs only: https://dev.epicgames.com/documentation/en-us/unreal-engine/traces-with-raycasts-in-unreal-engine, https://dev.epicgames.com/documentation/en-us/unreal-engine/traces-in-unreal-engine---overview (`LineTraceSingleByChannel`, `SweepSingleByChannel`, `OverlapMultiByChannel`, ignored actors), https://dev.epicgames.com/documentation/en-us/unreal-engine/API/Runtime/Engine/GameFramework/UCharacterMovementComponent (`IsMovingOnGround`, `CurrentFloor`) and `ACharacter::LaunchCharacter`; Godot https://docs.godotengine.org/en/stable/classes/class_physicsdirectspacestate3d.html and https://docs.godotengine.org/en/stable/classes/class_characterbody3d.html; Jolt docs.
- M21 21.37 (ADR-0452): Epic's public UMG (`CreateWidget`, `AddToViewport`, `RemoveFromParent`), `UNavigationSystemV1` (`ProjectPointToNavigation`, `FindPathToLocationSynchronously`), `UPrimitiveComponent` (`AddImpulse`, `AddForce`, `IgnoreActorWhenMoving`), `UCameraComponent::SetFieldOfView`, `UMaterialInstanceDynamic::SetTextureParameterValue` and `FDateTime::UtcNow` docs; Godot's `Control`, `NavigationServer3D`, `RigidBody3D`, `PhysicsBody3D`, `Camera3D`, `BaseMaterial3D` and `Time` class reference, behaviour only. No engine code read.
- M21 21.41 (ADR-0456): Epic's public docs (`UWorld::SpawnActor`, `SpawnActorDeferred`/`FinishSpawning`, `FSoftClassPath`, `UProceduralMeshComponent` `bUseComplexAsSimpleCollision`, Landscape collision, Slate input) and Godot's class reference (`PackedScene`, `ResourceLoader`, `Node.add_child`, `StaticBody3D`, `CollisionShape3D`, `ConcavePolygonShape3D`, `HeightMapShape3D`, `ConvexPolygonShape3D`, `MeshInstance3D`).
- M21 21.43 (ADR-0458): Epic's public docs (`SetActorLocation` with `bTeleport`, `TeleportTo`, `ETeleportType`; `GetCachedGeometry`, `GetTickSpaceGeometry`, `FGeometry`; Sound Classes, `SetSoundMixClassOverride`; `URichTextBlock` decorators) and Godot's class reference (`PhysicsBody3D`, `CharacterBody3D`, `RigidBody3D`, `Control`, `AudioServer`, `RichTextLabel`, `RichTextEffect`, BBCode effect tags), behaviour only. No engine code read.
- M21 21.91 (ADR-0526): `physics.cursor_over` (`cursor.rs`, `cursor_over`) raises `CursorOver`/`CursorOut` for views with `CursorOverEvents`; the step raises `SleepChanged` from Jolt's `IsActive` (`runtime/sleep.rs`, `CjBodyState.active`). Tests: `tests/pointer_sleep.rs`. M21 21.92 (ADR-0527): `physics.cursor_over` is an input system in `PrePhysics` (after `input.actions`, before the phase's processors) raising with `World::signal_now`, so handlers run on the input tick; `OverlapBegan` carries `other_shape`/`shape`, the lowest touching compound parts (`cj_collide_body` returns `CjBodyOverlap` from Jolt's sub-shape ids; Jolt's public docs: `CompoundShape::GetSubShapeIndexFromID`, `DecoratedShape`). References: Epic's public docs (`APlayerController::bEnableMouseOverEvents`, `HitResultTraceDistance`, `UPrimitiveComponent::OnBeginCursorOver`/`OnEndCursorOver`, `OnComponentSleep`/`OnComponentWake`), Jolt's public docs (`BodyInterface::IsActive`) and Godot's class reference (`CollisionObject3D` `mouse_entered`/`mouse_exited`/`input_ray_pickable`, `RigidBody3D` `sleeping_state_changed`/`sleeping`/`can_sleep`). Docs only (clean room).

## Status
M2 phase 2.10a: characters' inner bodies for sensors; `tests/sensors.rs` (static and kinematic sensors with moving kinematic bodies and characters; no solid contacts) and `raycasts_ignore_a_characters_inner_body`; characters still pass through each other. M2 phase 2.5a: `static_solids` for navigation. M2 phase 2.5b.2a: `PhysicsQueries`, a play resource processors raycast through (bodies as of the last step; nothing on tick 0; not hashed). M1 phase 1.7b. M5 5.4b: `ColliderShape::TriMesh`. M8 8.11c2: `ContactImpact.normal`, from the shim's event normal (which points from its `a` to its `b`), flipped per side and when entity order differs from Jolt's body order. M5 5.4b: `ColliderShape::TriMesh` and `check_triangle_mesh` (`tests/shapes.rs`).

M21 21.27: gameplay traces. `PhysicsRuntime::trace(&Trace)` (line, sphere, capsule or box from `start` to `end`, turned by `rotation`; single or multi, one hit per entity by distance then entity) and `overlap` (entities in entity order); `QueryFilter` (layers, ignore list, solids, sensors, characters; default: all layers, solids and characters). `raycast` is a line trace without sensors or characters. `PhysicsQueries::trace`/`overlap`, also the script `TraceService` (`src/script.rs`, put in `QueryServices` at play). Each body has one shape, so simple and complex traces agree; no face or material index. `CharacterState` (ground state, `on_floor`, floor normal and entity, wall, ceiling, velocity; written each step, hashed) and the one-shot `CharacterLaunch { speed }` (jumps). The step does nothing while `GamePause` is paused. Tests: `tests/traces.rs`, `tests/grounded.rs`.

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
