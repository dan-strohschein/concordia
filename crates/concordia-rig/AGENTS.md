# concordia-rig: agent guide

## Purpose
Procedural rigs without a GPU (M12, ADR-0016): the `.rig.ron` format and its validation, rig units and the `RigUnit` trait, pure IK and orientation solvers, the compiler and allocation-free evaluator, setup and backward solves, baking, the pose library and the `rig` engine module. `concordia-anim` never depends on this crate (R1, R7).

## Public entry points
- `solve::ik` (12.3, ADR-0261): `two_bone(root, mid, tip, target, pole, max_stretch) -> Result<TwoBoneResult, IkError>`; `fabrik` and `ccd(chain: &mut [ChainJoint], target, tolerance, max_iterations: NonZeroU32, limits: &[JointLimit]) -> Result<ChainResult, IkError>`; `ccd_observed` (a callback after each joint step). Chains are world positions and rotations, solved in place; `MAX_CHAIN_JOINTS` (64) bounds the stack scratch space.
- `solve::orient` (12.4a), pure and allocation-free: `aim` → `Aimed { rotation, degenerate }`; `look_at(&mut chain, end_position, weights, target, aim_axis, up_axis, limit_deg)` → `LookAtReport { clamped, degenerate }`; `swing_twist(q, twist_axis)` → `(swing, twist)`; `limit_rotation(q, twist_axis, swing_deg, twist_deg)` → `Limited { rotation, clamped }`; `distribute_rotation(rotation, weights, &mut out)`; `constraint_offset` / `constrain` over `ConstraintKind::{Parent, Position, Rotation, Scale}`; `Degenerate`, `OrientError`.
- `format` (12.1): `Rig`, `Control`, `ControlValue` (a value's kind), `Value` (a literal), `Space`, `Shape`, `Input`, `Unit` (one struct variant per built-in, plus `Custom`); `read_rig` (shape plus structural checks), `read_rig_shape` (shape only), `write_rig` (canonical, through `concordia_scene::write_document`).
- `validate` (12.1): `validate`, `validate_with(rig, Option<&BoneSet>, &dyn UnitCatalog)`, `read_rig_with`; `RigDiagnostic { kind, path, message, suggestion }`, every problem at once, sorted by path.
- `unit` (12.1): `UnitDescriptor` (fields, outputs, `Purity`, `invertible`, docs from reflection), `builtin(name)`, `builtins()`, the `UnitCatalog` trait for custom units (12.7) and `BuiltinUnits`.
- `import` (12.1): `RigImporter` (`*.rig.ron` → `AssetKind::Rig`); the `rig` module registers it (12.6b).
- `program` (12.2): `compile(rig, &Skeleton, &dyn UnitCatalog) -> Result<RigProgram, RigError>`; `RigProgram` (`frame`, `evaluate(RigEvent, &mut RigFrame)`, `order`, `control`/`param` slots by name, `unit_name`, `skeleton`); `RigFrame` (boundary: `set_pose`, `set_world`, `set_control`, `set_param`, `pose`, `control`, `param`, `stats`; for units: `value`, `f32`, `vec3`, `rotation`, `transform`, `position`, `set_output`, `record_solver`); `RigEvent`, `Operand`, `Register`, `ControlSlot`, `ParamSlot`, `RigStats`, `SolverStats`, `RigError`.
- `unit::RigUnit` (12.2): `descriptor()` and `evaluate(&self, inputs, outputs, &mut RigFrame)`; every core and math unit implements it (`unit/core_units.rs`, `unit/math_units.rs`), built by `unit::instantiate` from its `Unit` variant; custom units come from `UnitCatalog::custom_unit`.

- Custom units (12.7, R5): `unit::CustomUnit::new(Arc<dyn RigUnit>, NonZeroU32 version)` checks the descriptor like the built-in table (a `<module>/<name>` name; docs on the unit, every argument and output; arguments are pins only; unique, valid names; finite, ordered ranges; a pure unit has outputs) and fingerprints it (`fingerprint()`: BLAKE3 of `concordia-rig/custom-unit/1\0`, the descriptor's JSON and the version, little-endian; hex). `unit::UnitRegistry` (`register`, `get`, `custom_units`) is the `UnitCatalog` for validation and `compile`; `UnitRegistryError::{Invalid, Duplicate}`. `unit::catalogue(&UnitRegistry)` → `{ "units": [descriptor + source, version, fingerprint] }`, sorted by name.
- `engine` (12.7): `RigModule::new()`, `with_units(units) -> Result<Self, UnitRegistryError>`, `units()` (the catalogue to compile with); as an `EngineModule` (`MODULE` = `"rig"`) it serves `UNIT_CATALOGUE_URI` (`concordia://rig/units`, JSON) through `resources()` and one `Fingerprint { module: "rig", name, kind: "linked", hash }` per custom unit. 12.6b adds types, processors, importers and rig fingerprints to it.
- Solver units (12.4b, ADR-0261 "Units and stats"): `TwoBoneIk`, `FabrikIk`, `CcdIk`, `Aim`, `LookAt`, the four constraints, `LimitRotation`, `DistributeRotation` and `GroundProbe` implement `RigUnit` in `unit/{ik_units,orient_units,constraint_units,world_units}.rs`, built by `unit/solver_build.rs` (chains checked: `RigError::BadUnit`); shared helpers in `unit/solver_support.rs`. Each records a `SolverReport` (`RigFrame::record_solver`) into `RigStats::solvers` (`SolverStats { unit, iterations, reach_error, converged, degenerate, clamped }`, `RigStats::solver(unit)`). `format::DEFAULT_MAX_ITERATIONS` (16).
- `world` (12.4b, R11): `RigWorld` (`raycast(from, dir, max) -> Option<Hit>`, world space), `Hit`; `PhysicsRigWorld` over `concordia_physics::PhysicsQueries` behind the default `physics` feature. A frame takes one with `RigFrame::set_rig_world(Option<Arc<dyn RigWorld>>)`.

Still to come: `engine` (12.6b, 12.9), `bake` (12.11), `pose_library` (12.12).

## Invariants
- Evaluation allocates nothing and iterates no hash maps; results never depend on thread count.
- Solvers never return NaN: degenerate inputs have defined fallbacks and are reported in `RigStats`.
- IK solvers are pure and allocation-free: no heap, no time-based exits; equal inputs give bit-equal outputs. They write rotations; positions follow from bone lengths (two-bone stretch is the one exception).
- One cone test and clamp (`solve/cone.rs`, crate-private) serves the IK joint limits and look-at; don't add another.
- Orientation (12.4a): inputs are validated (`OrientError`: non-finite, zero-length axes or quaternions, parallel aim and up axes, bad weights, limits outside [0, 180]°, weights outside [0, 1]); an error leaves `look_at`'s chain untouched. Rotations are renormalized without overflow. Weights are relative shares normalized by their sum, so the shares compose to the whole rotation. Fallbacks (`Degenerate`): a target at the bone keeps the rotation; an up target on the aim line takes the shortest arc from the current rotation. At a 180° swing the twist is the identity.
- Compiler and evaluator (12.2): `compile` validates first (bones against the skeleton); each event runs its list in order with pure dependencies pulled before first use, ties by name (units are indexed in name order), so a pure unit runs once per event evaluation. Unit wires carry spatial values in component space (the skeleton's model space); controls store theirs in their own space. Component matrices are cached per bone and recomputed lazily per dirty chain with `Skeleton::joint_matrix`; bones whose chain wasn't written keep their local transforms bit for bit. Values entering a frame are checked (`RigError`); writes during evaluation that aren't finite are refused and counted in `RigStats::rejected_writes`. `RigFrame` storage is sized at creation, and `RigStats::solvers` has room for one entry per unit.
- Custom units (12.7) are linked Rust: registered on `RigModule`, never loaded from native modules or Evolve plugins (M6), never WASM (OQ9). They follow the `RigUnit` contract: no allocation in `evaluate`, finite writes, and no state kept between evaluations (no mutable statics or interior mutability that changes results). The native tier's `check_module_source` doesn't apply: it scans a module's source folder, and a linked unit has none at run time (it is compiled into the binary with the engine's own lints and review). Bump a unit's declared version whenever its behaviour changes; that is what its replay fingerprint sees.
- Solver units (12.4b) call `solve::{ik, orient}`; never re-implement a solver in a unit. IK and orientation units write local rotations only (two-bone stretch also moves the mid and tip), through `RigFrame::write_chain`; weights blend local transforms with `concordia_anim::blend_transform`, and weight 0 writes nothing. Every solver unit records a report each run, even at weight 0 or on refused inputs (`degenerate`, nothing written); `reach_error` is never NaN. `maintain_offset` offsets are captured at bind by `RigProgram::frame` (a forward pass over a copy at rest). `GroundProbe` without a `RigWorld` never hits.
- Rig, clip and pose-library files are canonical RON; every edit goes through `concordia-command` document transactions.

## How to test
`cargo nextest run -p concordia-rig`. The compiler and evaluator: `cargo nextest run -p concordia-rig --test program --test program_alloc` (the second binary has a counting global allocator; keep it a binary of its own). Their skeleton and rig helpers are `tests/support/arm.rs`. The IK tests: `cargo nextest run -p concordia-rig --test ik`. Two-bone expected values come from `tests/reference/two_bone.py` (stdlib Python, sphere-intersection method); regenerate `two_bone.json` with `python3 two_bone.py > two_bone.json` from that folder after changing its cases. The units over the evaluator (12.4b): `cargo nextest run -p concordia-rig --test units --test ground_probe --test program_alloc`; `units` runs on the gate's mannequin, imported from `examples/m12-rig/assets/characters/mannequin.glb` by `tests/support/mannequin.rs`; `ground_probe` (feature `physics`, on by default) steps a play session with a floor. Benches: `cargo bench -p concordia-rig --bench solve` (record in `benches/BASELINE.md`; solo window only). The orientation tests: `cargo nextest run -p concordia-rig --test orient`; swing-twist reference values from `tests/orient_reference.py` (`python3 orient_reference.py`). Format and validation: snapshots in `tests/snapshots/` (canonical example rigs, the schema); fixtures in `tests/fixtures/*.rig.ron`, checked against the mannequin bones in `tests/support/mod.rs`.

## Common tasks
- **Add a built-in unit:** a struct variant on `format::Unit` (one-line docs on it and every field), a row in `unit::table()` (field types, outputs, purity, invertible), the name in `Unit::variant_name`, a struct implementing `RigUnit` (inputs are its pin fields in descriptor order) and its arm in `unit::rig_unit::instantiate`. `every_builtin_unit_variant_has_a_descriptor_matching_its_fields` keeps the two in step; re-accept `format__rig_schema.snap`.
- **Add a custom unit (a project):** implement `RigUnit` (a descriptor whose fields are all `FieldType::Pin`s), wrap it with `CustomUnit::new(unit, version)` and pass it to `RigModule::with_units`; rigs use `Custom(unit: "<module>/<name>", args: { … })`. No compiler or validation change. Test: `cargo nextest run -p concordia-rig --test custom_units` (the crane coupling is `tests/support/crane.rs`).
- **Add a rule:** a method on `validate::checks::Checker`, called from `validate_with`, pushing a `RigDiagnostic` with a JSON Pointer and a suggestion.

## Don'ts
- Don't read, port or paraphrase Unreal Engine source; Control Rig is known only from Epic's public docs and talks (`docs/clean-room.md`).
- Don't change `.animgraph.ron` or `concordia-anim`'s graph evaluator from here (R18: M13 owns them).
- Don't add an additive pose op (R17: M13 owns it); reuse `concordia-anim`'s pose math.

## References
- Epic Games, Control Rig public documentation and public talks: concepts and vocabulary only (units, controls, forward and backward solve, setup event, baking). No Unreal source.
- Andreas Aristidou and Joan Lasenby, "FABRIK: A fast, iterative solver for the Inverse Kinematics problem" (Graphical Models 73(5), 2011): `solve::ik::fabrik`.
- Li-Chun Tommy Wang and Chih Cheng Chen, "A combined optimization method for solving the inverse kinematics problem of mechanical manipulators" (IEEE Trans. Robotics and Automation, 1991): cyclic coordinate descent, `solve::ik::ccd`.
- Jeff Lander, "Making Kine More Flexible" and "Oh My God, I Inverted Kine!" (Game Developer, 1998): CCD with damping and analytic two-bone IK.
- The law of cosines for a two-link planar chain, as in standard robotics texts: `solve::ik::two_bone`.
- Each later step adds the papers it implements (see the M12 plan's References).
- Przemysław Dobrowolski, "Swing-twist decomposition in Clifford algebra" (arXiv:1506.05481, 2015): `swing_twist`, `limit_rotation` (12.4a).
- Ken Shoemake, "Animating rotation with quaternion curves" (SIGGRAPH 1985): the axis-angle shares of `distribute_rotation` and `look_at`; slerp through `concordia_anim::blend_transform` (12.4a).
- The 12.4b units use only the papers above, through `solve`; the bind-time offset of `maintain_offset` follows the common DCC meaning (the driven keeps its offset from the driver at bind), from public documentation only.
- glam 0.34 (MIT/Apache-2.0): `Quat::from_rotation_arc`, `Affine3A` decomposition.
- The swing-twist reference values come from `tests/orient_reference.py` (pure float64 Python, an independent derivation: the swing is the shortest arc from the axis to its image).

## Status
M12, scaffold (wave 0, 2026-12-02).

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
