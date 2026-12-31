# concordia-server: agent guide

## Purpose
The dedicated server (M22 22.4a, ADR-0463): a binary that hosts a packaged game for the clients that join it. It plays the package as the player does (`concordia_player::Launch`), as the network session's server and without a window.

## Public entry points
- Binary `concordia-server [--package <dir>] [--config <server.toml>] [--data <dir>] [--bind <addr>]`. It runs until Ctrl-C or SIGTERM.
- `run(GameCode) -> ExitCode`: the whole binary; a game with native code links it here, as with `concordia_player::run`.
- `ServerConfig` (`server.toml` beside the package): `bind`, `max_players`, `budget_bytes_per_tick`, `relevance_radius`, `reconnect_grace_secs`. What it leaves out is as the game's `[net]` says.

## Invariants
- **Links no renderer, GPU, window, audio device, editor or agent crate** (`repo_hygiene::server_links_no_renderer_or_editor_crates`). Its engine crates are path dependencies with `default-features = false`, because a workspace dependency can't switch default features off.
- **Writes only to its data folder** (`server-data` beside the package by default): the log (`logs/server.log`), the certificate clients pin (`server.cert.der`), saves and the engine's state.
- **The tick rate isn't a server setting.** Clients predict at the game's `[sim] rate_hz`, so a server at another rate would disagree with every one of them.

## How to test
`cargo nextest run -p concordia-server`; the binary hosting the co-op sample is `concordia-tests`' `server::` tests, which build it alone. In a workspace build the player's features are on for the shared crates, so that build of the server does link the renderer: check what it links with `cargo tree -p concordia-server -e normal`.

## Common tasks
- **Add a server setting:** add it to `ServerConfig` and `over`; `NetSection::check` validates the result.

## Don'ts
- Don't depend on an engine crate that draws; gate the drawing half behind a feature in that crate instead (`concordia-runtime`'s `render`).

## References
- ADR-0400 (the player and packages), ADR-0460 (networking), ADR-0463.

## Status
M22 22.4a (2026-12-30): the binary, its settings, log and certificate. 22.4b (2026-12-31): `concordia package --server` ships it.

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
