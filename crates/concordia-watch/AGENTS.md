# concordia-watch: agent guide

## Purpose
A debounced, glob-filtered file watcher (notify) behind engine-owned types. Split out of `concordia-platform` in M19 19.1b so the play-time crates (`concordia-runtime`, the player) link no `notify`: only tool builds watch files.

## Public entry points
- `FileWatcher` (`new(root, debounce, ignores)`, `recv_timeout`, `try_iter`), `FileChanged`, `ChangeKind`, `FileWatcher::DEFAULT_IGNORES`
- `WatchError`

## Invariants
- File changes are judged by modification time and size, not OS event kinds, so each OS gives the same result and replayed or spurious events produce nothing. Ignore globs like `target/**` also cover the directory itself.
- Only tool crates depend on it (`concordia-app`'s `AppTools`); the runtime and the player never do (`repo_hygiene::runtime_links_no_editor_or_agent_crates`, `player_links_no_editor_or_agent_crates`).

## How to test
`cargo nextest run -p concordia-watch` (real file-system events, generous timeouts).

## Common tasks
- **Watch a new folder type:** pass it to `FileWatcher::new`; add ignore globs rather than filtering downstream.

## Don'ts
- Don't trust `notify` event kinds for create/modify/remove decisions.
- Don't depend on it from a play-time crate.

## References
- notify / notify-debouncer-full documentation; globset documentation.

## Status
M1 phase 1.1 (in `concordia-platform`); its own crate since M19 19.1b.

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
