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

To be completed by 12.2 and 12.7 (as built).

## Alternatives considered
- A pure topological order of all units: hides side-effect order in tie-breaks.
- Rigs inside `concordia-anim`: anim would carry IK and the compiler for every project.
- Hard-coding the resource in `concordia-mcp`: couples the MCP crate to rigs.
