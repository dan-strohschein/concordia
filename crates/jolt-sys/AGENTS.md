# jolt-sys: agent guide

## Purpose
Raw FFI to Jolt Physics through Concordia's C++ shim (`shim/concordia_jolt_ext.{h,cpp}`), built with CMake from the vendored sources. No safe API here; that is `concordia-physics`.

## Public entry points
- `init()` (idempotent; counted allocations), `jolt_version()`, `live_allocations()`
- The shim's C API (generated `src/bindings.rs`): `cj_world_*` (create, step, drain events, save/restore), `cj_body_*`, `cj_raycast`, `cj_overlap_box`, `cj_character_*`, and the `Cj*` descriptor and state structs

## Invariants
- Jolt is pinned at v5.7.0 (`third_party/JoltPhysics/VENDOR.md`) and unmodified; the build never downloads.
- Build flags (`cmake/CMakeLists.txt`): `CROSS_PLATFORM_DETERMINISTIC=ON` (which implies `-ffp-contract=off`), single precision, `OBJECT_LAYER_BITS=16`, no GPU compute, ObjectStream, debug renderer or profiler, always CMake `Release`.
- Object layer = user layer × 2 + moving bit; 16 user layers with a symmetric collide matrix; static never collides with static.
- Contact events are recorded under a lock as one begin/end per body pair and drained after the step; callers sort them. Nothing calls back into Rust.
- Every shim entry point validates its input and returns null, `CJ_NO_BODY` or `false` instead of crashing. Exception: a `CJ_SHAPE_MESH` body's contents (motion, triangle count, finite vertices, indices in range) are validated once, by `concordia_physics::check_triangle_mesh`; the shim only `assert`s them (debug builds), so callers of the raw FFI must uphold them.
- `src/bindings.rs` is generated and committed. A test checks it against a blake3 of the shim header; regenerate with `just jolt-bindgen` (needs libclang, e.g. Xcode's).

## How to test
`cargo nextest run -p jolt-sys`

## Common tasks
- **Add a shim function:** declare it in the header, implement and validate it in the `.cpp`, run `just jolt-bindgen`, then test it in `tests/smoke.rs` and wrap it in `concordia-physics`.
- **Upgrade Jolt:** replace `third_party/JoltPhysics`, update `VENDOR.md`, run the physics determinism tests on macOS and Linux, and record it in ADR-0041.

- `CjBodyDesc.offset_rotation` (all zero: none), `inertia` (axes > 0 override the shape's) and `locked_dofs` (bits: translation x, y, z, rotation x, y, z) (M21 21.78).

## Don'ts
- Don't edit `src/bindings.rs` by hand.
- Don't add callbacks from Jolt worker threads into Rust; batch in the shim instead.
- Don't enable Jolt's GPU compute options.

## References
- M21 21.38 `cj_collide_body` (ADR-0453): Jolt's public `NarrowPhaseQuery::CollideShape` docs (MIT).
- Jolt Physics (MIT), vendored; Jolt documentation and samples (jrouwe.github.io/JoltPhysics); Jorrit Rouwé, "Architecting Jolt Physics for Horizon Forbidden West" (GDC 2022).
- M21 21.27: Jolt docs for `NarrowPhaseQuery::CastRay`/`CastShape`/`CollideShape` (`RShapeCast`, `ShapeCastSettings`, collectors) and `CharacterVirtual::GetGroundState`/`GetActiveContacts`.

## Status
M1 phase 1.7a (world, bodies, events, raycasts, state, characters exposed for 1.7b). M2 phase 2.10a: `CjCharacterDesc::user`; characters get an inner body for sensors, which the contact listener's `OnContactValidate` keeps away from non-sensors and raycasts and character moves skip (`NotInner`); bindings regenerated. M8 8.0a:
- Two new shapes: `CJ_SHAPE_CONVEX_HULL` and `CJ_SHAPE_COMPOUND` (static compound of hulls, `points` split by `part_ends`). Hulls with no volume are rejected.
- `cj_convex_hull_triangles` returns a hull's faces, placed at its centre of mass, since Jolt keeps hulls around it.

M5 5.4b: `CJ_SHAPE_MESH` (a `MeshShape`: `points` are the vertices, `part_ends` three indices a triangle; its contents are asserted, not checked, since `concordia-physics` validates them); bindings regenerated.

M8 8.0d: `cj_soft_body_add` (vertices, inverse masses, triangles, compliances; constraints from Jolt's `CreateConstraints`; degenerate faces rejected) and `cj_soft_body_positions`.

M8 8.4b: `cj_body_add_impulse` (dynamic bodies only; non-finite input ignored) and `cj_body_set_active`; bindings regenerated.

M8 8.9: `cj_overlap_box` (Jolt's broad-phase `CollideAABox` over a layer mask, without sensors or characters' inner bodies; returns user ids, counting with a null buffer); bindings regenerated.

M8 8.0b: a started `CjContactEvent` carries `strength` (closing speed along the normal times the reduced mass) and the first contact `point`.

M8 8.11c2: and the unit contact `normal` from `a` towards `b` (Jolt's manifold normal points from body 1 to body 2; flipped when body 1 is `b`); bindings regenerated.

M21 21.27: `cj_raycast` is replaced by `cj_cast_ray` (closest or all hits through a `CjQueryFilter`: layer mask, solids, sensors, characters' inner bodies, a sorted ignore list of user ids); new `cj_cast_shape` (sphere, capsule or box sweeps, `mReturnDeepestPoint` so a start inside a body hits at 0) and `cj_collide_shape` (overlaps, user ids). Hits are one per body, sorted by fraction then user. `cj_character_move` takes a `launch` speed (while launched the character isn't held down and stick-to-floor is off, until it falls again); `cj_character_state` returns the ground state, normal and user, the velocity, and wall/ceiling from active contacts (`mHadCollision && !mWasDiscarded`, the surface normal against the max slope). Bindings regenerated.

M22 22.3-pre-b: `cj_character_save`/`cj_character_restore` (Jolt's character state and the launch flag; malformed bytes are refused and change nothing), `cj_body_set_velocity` and `cj_world_optimize` (for a world that follows poses and never steps); bindings regenerated.

M22 22.3a: `cj_character_correct` (position, velocity, and the ground its next move goes by; contacts are refreshed there; non-finite input changes nothing). The saved flags byte also holds that ground. `CharacterFilters` is shared with `cj_character_move`; bindings regenerated.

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
