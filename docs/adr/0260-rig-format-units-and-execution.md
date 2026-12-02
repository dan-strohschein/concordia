# ADR-0260: The rig format, units, events and the execution model
- Status: Proposed (M12; decisions approved by the author 2026-12-02; filled in by 12.1, 12.2 and 12.7)
- Date: 2026-12-02
- Builds on: ADR-0016 (M12), ADR-0068 (named flat node maps, `MaterialProgram`), ADR-0009 (canonical RON)

## Context
M12 needs procedural rigs that agents write as text and that run without allocating. The outline (plans/M12-rigging.md) proposes a flat map of named units in `.rig.ron`; open questions 1–4 settle the execution model, file names and the crate split.

## Decision
1. **Text first.** A rig is `.rig.ron`: `Rig { version, skeleton, params, controls, units, setup, forward, backward, symmetry }`, canonical RON written through `concordia-scene`'s document writer, with schemas from `concordia-reflect`. Units are a flat map keyed by name; `Input::Out(unit, output)` is the only edge (OQ1: a visual view comes later, over the same file).
2. **Ordered event lists** for mutating units, with pure units pulled on first use (OQ2). Two units writing one bone never depend on a sort's tie-break.
3. **One unit path.** Built-in units implement the same `RigUnit` trait as custom units (12.2); the compiler knows only descriptors (inputs, outputs, types, pure, invertible, doc).
4. **Custom units are Rust**, registered with `RigModule::with_units` (R5). Units from native modules and Evolve plugins move to M6; WASM units stay deferred (OQ9). A custom unit's replay fingerprint is BLAKE3 of its descriptor and a declared version.
5. **A separate crate**, `concordia-rig`, that depends on `concordia-anim`, never the reverse (OQ4).
6. **The unit catalogue** is an MCP resource, `concordia://rig/units`, served through a new `EngineModule::resources` hook (R6).

## Consequences
**The format, as built (12.1).**
- `Rig`, `Control`, `Limits`, `Shape`, `Symmetry` and `Unit` deny unknown fields; every field has a one-line doc, which the schema and the unit catalogue both use. Reading goes through `concordia_scene::document_json` and `validate_json_all`, so every shape problem (an unknown field with its nearest name, a missing field, a reflected range) is reported at once with its JSON Pointer; writing is `concordia_scene::write_document` (sorted fields and keys, ordered event lists).
- `ControlValue` is a value's *kind* (`Transform`, `Vec3`, `Rotation`, `F32`, `Bool`), as `Control.value` names it; literals are `Value`, which carries one (`Value::kind`). `Value::Transform` reuses `concordia_scene::builtin::Transform`. A runtime `RigInstance` holding control values (12.6b) holds `Value`s.
- `Unit` has one struct variant per built-in unit of 12.2–12.4 (33) plus `Custom { unit, args }`. Fields are either inputs (`Input`: `Lit`, `Param`, `Control`, `Bone`, `Out(unit, output)`) or fixed settings (bone names, chains, weights, axes, spaces, iteration counts).
- **Descriptors are data** (`unit::UnitDescriptor`): each field's type, the outputs, `Purity` (pure units are pulled, mutating ones listed in events) and `invertible`. Pin types are an exact kind, a set of kinds (`OneOf`), or the unit's one type variable (`Var`), so `Add`, `Lerp`, `GetControl` and `SetControl` are generic without per-unit code. Docs come from the reflected variants. Custom units resolve through the `UnitCatalog` trait; 12.7's `RigUnit::descriptor()` returns the same type.
- **Validation is driven by descriptors, not per-unit code:** a unit's fields are read from its serialized form by name, so a new built-in needs a variant and a table row, and custom units are checked the same way. Diagnostics have a kind (`Schema`, `InvalidName`, `UnknownName`, `MissingBone`, `TypeMismatch`, `WrongControlKind`, `PureInEvent`, `DuplicateInEvent`, `Cycle`, `Range`), a JSON Pointer, a message and a suggestion, and all of them are reported, sorted by path. Data cycles are found among pure units only and reported once each, named from their smallest unit; controls in each other's space are cycles too.
- **Bones are checked when the skeleton is known.** `RigImporter` lists the rig's skin as a dependency; when that skin is imported, every bone is checked against its joint names, and when it isn't, the bones wait for the compiler's bind (12.2). The DDC key includes the dependency, so both cases are deterministic.
- `ReflectError::{path, problem, fix}` (in `concordia-reflect`) now turn a shape error into a located problem with its fix; Sparx's diagnostics use them too, so the two formats word shape errors identically.

**The execution model and the unit path, as built (12.2; items 2 and 3).**
- `program::compile(rig, skeleton, units)` validates first (`validate_with` with the skeleton's bone names), so an unbound bone is `RigError::Invalid` with the 12.1 `MissingBone` diagnostic and its nearest name. It then resolves every name once: bones to indices, controls and parameters to slots (`ControlSlot`, `ParamSlot`), each unit output to a register, and each input to an `Operand` (literal, parameter, control, bone or register).
- **Order:** each event's list runs in order, and before each listed unit come the pure units it reads that haven't run yet in that event, dependencies first, taken in name order (units are indexed in name order, so the tie-break never depends on map or file order). A pure unit therefore runs once per evaluation of an event however many units read it; its result is the value at its first use. A unit's output read before the unit ran (an `Out` of a mutating unit) is its register's last value, starting at its kind's identity or zero.
- **One unit path:** every unit, built-in or custom, is a `unit::RigUnit` with `descriptor()` (the 12.1 descriptor; built-ins return their table row) and `evaluate(&self, inputs, outputs, &mut RigFrame)`. The compiler resolves the descriptor's pin fields to `inputs` and its outputs to registers, both in descriptor order; settings (bone names, spaces, flags, Euler order) are resolved when the unit is built. Built-ins are built from their `Unit` variant; custom units come from `UnitCatalog::custom_unit` (12.7 registers them). IK, orientation, constraint and ground-probe units compile to `RigError::NoEvaluator` until 12.4b implements the trait for them.
- **Evaluation** (`RigProgram::evaluate(event, &mut RigFrame)`) walks a flat instruction list with no allocation (a counting-allocator test checks it) and no map lookups; frames are made once by `RigProgram::frame` and refuse programs they weren't made for.
- **Spaces:** a bone is read and written in local, component (the skeleton's model space, `concordia_anim::Skeleton`'s) or world space (`RigFrame::set_world`). Component matrices are cached per bone and recomputed lazily from the root of each dirty chain with the skeleton's own per-joint matrix (`Skeleton::joint_matrix`), so a bone whose chain wasn't written keeps its exact matrix and its local transform is never touched. `SetBone` at weight 0 writes nothing, at weight 1 writes the value itself, and between blends with `concordia_anim::blend_transform` in the unit's space; without `propagate`, children are re-expressed so their component transforms stay put.
- **Wires carry component space.** `Input::Bone`, `Input::Control` and `GetControl` give spatial values in component space; controls store theirs in their own space (`World`, `Root`, `Bone`, `Control`) and `SetControl`/`SetControlFromBone` convert on the way in, clamp to the control's limits and refuse non-finite values (counted in `RigStats::rejected_writes`).
- **Boundary:** `RigFrame::set_control`, `set_param`, `set_pose` and `set_world` refuse NaN or infinite values, the wrong kind, zero rotations, a pose of the wrong size and a singular world with a descriptive `RigError`; rotations are normalized as they enter.
- `RigStats` per evaluation: units run, IK iterations, each solver's iterations and reach error (`RigFrame::record_solver`, for 12.4b) and rejected writes, in storage sized at frame creation.

To be completed by 12.7 (as built).

## Alternatives considered
- A pure topological order of all units: hides side-effect order in tie-breaks.
- Rigs inside `concordia-anim`: anim would carry IK and the compiler for every project.
- Hard-coding the resource in `concordia-mcp`: couples the MCP crate to rigs.
