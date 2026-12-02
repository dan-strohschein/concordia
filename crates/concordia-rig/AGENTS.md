# concordia-rig: agent guide

## Purpose
Procedural rigs without a GPU (M12, ADR-0016): the `.rig.ron` format and its validation, rig units and the `RigUnit` trait, pure IK and orientation solvers, the compiler and allocation-free evaluator, setup and backward solves, baking, the pose library and the `rig` engine module. `concordia-anim` never depends on this crate (R1, R7).

## Public entry points
Scaffold only (M12 wave 0). Each step adds its entry points here: `format` (12.1), `program` (12.2), `solve::ik` (12.3), `solve::orient` (12.4a), `unit` (12.2, 12.4b, 12.7), `engine` (12.6b, 12.9), `bake` (12.11), `pose_library` (12.12).

## Invariants
- Evaluation allocates nothing and iterates no hash maps; results never depend on thread count.
- Solvers never return NaN: degenerate inputs have defined fallbacks and are reported in `RigStats`.
- Rig, clip and pose-library files are canonical RON; every edit goes through `concordia-command` document transactions.

## How to test
`cargo nextest run -p concordia-rig`

## Common tasks
Filled in as the M12 steps land (see `plans/M12-rigging.md`).

## Don'ts
- Don't read, port or paraphrase Unreal Engine source; Control Rig is known only from Epic's public docs and talks (`docs/clean-room.md`).
- Don't change `.animgraph.ron` or `concordia-anim`'s graph evaluator from here (R18: M13 owns them).
- Don't add an additive pose op (R17: M13 owns it); reuse `concordia-anim`'s pose math.

## References
- Epic Games, Control Rig public documentation and public talks: concepts and vocabulary only (units, controls, forward and backward solve, setup event, baking). No Unreal source.
- Each step adds the papers it implements (see the M12 plan's References).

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
