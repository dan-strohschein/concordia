# ADR-0452: Scripts reach widgets, navigation, bodies, the camera and the date
- Status: Proposed (M21 21.37, 2026-12-12)
- Date: 2026-12-12
- Builds on: ADR-0062 (the script protocol), ADR-0060 (UI), ADR-0446 (reads through `queries`), ADR-0448 (the input types in the protocol), ADR-0442 (script-made assets)

## Context
Gameplay scripts in the reference port build HUD widgets at run time (13 sites), query the navigation map (34 sites), push rigid bodies and exempt them from collisions, set a camera's field of view, put textures on script-made materials and read the date. None of this had a script call: translations dropped it or faked it. Unreal answers each with a gameplay call: UMG's `CreateWidget`/`AddToViewport`/`RemoveFromParent`, `UNavigationSystemV1::ProjectPointToNavigation` and `FindPathToLocationSynchronously`, `UPrimitiveComponent::AddImpulse`/`AddForce`/`IgnoreActorWhenMoving`, `UCameraComponent::SetFieldOfView`, a Dynamic Material Instance's `SetTextureParameterValue`, and `FDateTime::UtcNow`.

## Decision
1. **One set of UI types.** `concordia-ui`'s components (and `AssetRef`) move into the script protocol; `concordia-ui` and `concordia-assets` re-export them, so the guest SDK's `ui` module is the engine's own types, never a copy. A `UiComponent` trait checks a component before it is sent. A guest builds a typed `Widget` tree and `RunCtx::create_widget` spawns it depth-first and parents each child in the same run; `remove_widget` despawns the subtree.
2. **Structural edits are commands.** `Command::SetParent` (refuses cycles when applied), `DespawnTree` and `Patch` (a JSON merge patch, RFC 7396, on one component, through the reflection registry) join the protocol and go through the WIT `edits` interface, applied after the run's own spawns so they can name entities spawned that run. `merge_patch` moves to `concordia-core` so the Engine API and scripts share it. Terra's command buffer gains pair edits (`edit_pair`) for edits naming two entities.
3. **Navigation is a synchronous query.** `NavService` in `QueryServices` (served by the nav module from the play world's navmeshes) answers `queries.nav-project` and `nav-path`; meshes are visited in id order, so answers are the same at any thread count.
4. **Body pushes are queued, not components.** `Command::Body(BodyOp)` (impulse, force × dt, ignore) fills a `BodyQueue` resource the physics step drains before stepping, in the order made, so impulses add up. Ignores live in a `CollisionExceptions` component (sorted, at most 256) and reach Jolt as an ignored-pair set checked in contact validation and the character's body filter.
5. **The field of view is a patch.** `set_field_of_view` patches `Camera.projection` (vertical degrees, as Godot's default); no camera-specific command.
6. **Texture parameters are named slab fields** (`surface.normal_texture`, …) with SDK helpers and `set_texture_parameter`.
7. **The date is external input.** At play start the scripts module reads the wall clock once and logs it (`clock.wall`); a replay plays the logged value back. `queries.date-time` answers that origin plus the session's real time, so dates advance in whole fixed steps and replay exactly. UTC only.

## Consequences
- Translations of Godot `Control` trees, `NavigationServer3D` queries, `apply_impulse`, collision exceptions, `Camera3D.fov`, material textures and `Time.get_*_from_system` have real targets (mapped in `godot-api.map.ron`).
- Moving the UI types changes their Rust paths, not their names or reflection; interchange is unchanged.
- Codec tags 13–16 and the `edits` WIT interface are new (additive).
- Open: touch and pinch gestures (no touch input yet), local time zones, persistent (constant) forces, Unreal's horizontal field of view, navigation layers and query filters, and these calls on the native tier and in graph scripts (no world queries or edits there).
