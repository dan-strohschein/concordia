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
To be completed by 12.1, 12.2 and 12.7 (as built).

## Alternatives considered
- A pure topological order of all units: hides side-effect order in tie-breaks.
- Rigs inside `concordia-anim`: anim would carry IK and the compiler for every project.
- Hard-coding the resource in `concordia-mcp`: couples the MCP crate to rigs.
