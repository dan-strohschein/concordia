# concordia-playtest: agent guide

## Purpose
Multi-client play-tests (M22 22.3d): `net.playtest.start`, `.status`, `.link`, `.call` and `.stop`. The engine that is asked becomes the server; each client is a process of its own.

## Public entry points
- `PlaytestModule` (added by `concordia-app`'s `AppTools`), `Program` (which `concordia` to run: `$CONCORDIA_BIN`, this one, the one beside it, then an engine checkout's newest build)
- The methods and their types in `methods`

## Invariants
- A client lives no longer than the play world it shows: every way play ends drops it (`stop_play`), and closing its stdin ends it even when this process dies.
- The engine thread never waits for a client, except in `net.playtest.call` (5 s at most). `client`'s watcher thread asks for statistics and applies the connection asked for.
- Calls into a client act as their caller, and only pure queries and `PLAYING` (input, inspections, captures) work there: `mutates` alone lets `scene.save` and `sim.stop` through. The project is edited here.
- Only projects with `[net]` get the methods.
- The server listens on this machine only, on a free port, with its own certificate (`.concordia/net/playtest`), so it never disturbs another session.
- Clients play the scene as it is in the editor; unsaved edits go through a copy, never into the scene file.
- Only tool crates depend on it; the runtime and the player never do (`repo_hygiene`).

## How to test
`cargo nextest run -p concordia-playtest`, then the real thing: `cargo nextest run -p concordia-tests -E 'test(/^playtest::/)'` (needs `just wasm`) and `playtest.spec.ts` in the editor's e2e tests (opens windows, needs a display).

## Common tasks
- **Show something new about a client:** add it to `net.stats` in `concordia-net-engine`, then to `PlaytestClient`.

## Don'ts
- Don't write to the project from a client.
- Don't hold the play-test's lock across `Engine::call`: ending play takes it.

## References
- JSON-RPC 2.0; Unreal's public documentation on testing multiplayer (Play In Editor), for what the feature covers.

## Status
M22 22.3d.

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
