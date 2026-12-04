# concordia-translate-harness: agent guide

## Purpose
The oracle harness translated test suites run on (M5 5.7, ADR-0123): the Godot test runner's assertions and message format, the zero-assertion and error-log rules, per-label results for `translate.verify`, and `GodotRng`, Godot's `RandomNumberGenerator` bit for bit.

## Public entry points
- `oracle(suite, label, |t| ..)` in a `#[test]`; `run` returns the `LabelResult`; `Suite` by hand.
- `Suite::{check, equal, not_equal, is_true, is_false, not_null, greater, in_range, allow_error, finish}`.
- `write_result(dir, &LabelResult)` → `<dir>/<suite>/<label>.json`; `oracle` writes there when `CONCORDIA_ORACLE_RESULTS` is set.
- `GodotRng::{new, from_state, randi, randf, randi_range, randf_range}`.

## Invariants
- Failure lines read `[Suite] label: message — expected X, got Y`, as the GDScript runner prints them.
- A label with no assertions fails; an `error`-level tracing event fails it unless an earlier `allow_error` substring matches.
- `GodotRng` matches the 4.7.2 binary's sequences in `tests/fixtures/godot/oracle/probe.json` exactly.

## How to test
`cargo nextest run -p concordia-translate-harness` (binaries `harness`, `godot_rng`). Regenerate the probe with `GODOT_BIN=… tools/godot-oracle/run.sh sample probe`.

## Common tasks
- **A new runner assertion:** add the method to `Suite` with the runner's message format, and a case to `oracle_harness_messages_match_godot_runner_format`.

## Don'ts
- Don't depend on engine crates: translated games' tests link this.

## References
- M. E. O'Neill, "PCG: A Family of Simple Fast Space-Efficient Statistically Good Algorithms for Random Number Generation" (2014), and pcg-random.org's minimal C implementation (Apache-2.0): PCG32, XSH-RR.
- Godot class reference (stable 4.7), `RandomNumberGenerator`; the float and range mappings were fitted to the 4.7.2 binary's measured output. No Godot source was read.

## Status
M5 5.7.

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
