# concordia-player: agent guide

## Purpose
The player (M19 19.1b, ADR-0400 D1, D8 and D9): a run-time-only binary that plays a packaged game. It builds on `concordia-runtime` (the play-time modules and the shared game loop) and adds the per-user folder, the log file and the saved window settings. No MCP, importers, translation, Studio, generators, path tracer, OS clipboard or file watching; no Engine API unless built with `dev`.

## Public entry points
- Binary `concordia-player [--package <dir>] [--exit-after-ms <n>]`; `dev` builds add `--engine-api-port <port>` (default 0, a free port) and print the WebSocket URL and token on stderr.
- Binary `concordia-player-dev` (feature `dev` only): the same player under its own name, so building it never replaces the stock one. `--describe-build` (hidden) prints `concordia_package::PlayerInfo`: the packager refuses to ship an API-serving player in a normal build.
- `Launch::prepare(install, &PlatformEnv)`: opens the `Package` in `install` (`package.ron` and its packs), resolves the per-user folder (`[saves] game_id`, else the project name, as `location = "user"`), unpacks the project files (scenes, templates, game code) into its `GAME_DIR`, points `[saves]` (when the manifest has it) and the engine's state (`STATE_DIR`: scene journals, native module copies) there, and reads the saved `UserSettings`. `engine_config(Playback)`, `window()`, `log_file()` (`LOG_FILE`), `scene()` (the package's entry scene).
- `run(GameCode) -> ExitCode`: the whole binary; the stock `main` passes `GameCode::new()`, a game's generated `main` links its modules (`GameCode::module::<M>(path)`) and plugins (`plugin(id, make)`). `--describe-code` (hidden) prints the modules' descriptions for the packager. `dev` builds also take `--headless` (the Engine API on stdin and stdout) and `--deterministic-ids <n>`.
- `Launch::prepare_with(install, env, GameCode)`: as `prepare`, which links nothing; a package needing native code this player lacks is `PlayerError::Code` naming it.
- `--connect <addr>` and `--server-cert <file>` (default: `server.cert.der` beside the package) join a dedicated server; `Launch::join`.
- Feature `window` (default): the binary, the window and shader loading. `concordia-server` uses the crate without it, through `Launch::prepare_in(install, folder, code)`.
- `install_dir(exe)`: the package beside the binary, or a macOS bundle's `Contents/Resources`.
- `window_for(&WindowDesc, &UserSettings)`: the saved window mode (either fullscreen mode opens borderless fullscreen) and a non-zero resolution.
- `PlayerTools`: the player's `ProjectTools`: assets from the package's `PackSource` (`AssetsModule::with_pack`), shaders from a `PrecompiledCompiler` over its packs, WASM modules and plugins precompiled, native ones from `GameCode`. A missing asset or shader is an error naming it; nothing imports or compiles.
- `ENGINE_API` (whether this build serves the Engine API); `serve_engine_api(handle, port)` (`dev` only).
- `PlayerError`

## Invariants
- **Links no editor or agent crate**, nor `notify` (`repo_hygiene::player_links_no_editor_or_agent_crates`); `concordia-app` is a dev-dependency only, for the tests that compare with `concordia run`.
- **Writes only to the per-user folder** (saves, settings, `logs/player.log`, `engine/`). Generated shader sources go in `game/.concordia`, never the install folder.
- **The Engine API only with `dev`** (D8), on a loopback address, with a startup token (`concordia_api::transport::ws`).
- Settings applied at start: the window mode and resolution here; the frame-rate limit and resolution scale through `AppliedSettingsModule` when the manifest has `[saves]` and `[render]`.

## How to test
`cargo nextest run -p concordia-player` and `cargo nextest run -p concordia-player --features dev -E 'test(engine_api)'` (after `just wasm` and `just native-fixtures` for Lamplight); the dependency rule is `cargo nextest run -p concordia-tests -E 'test(player_links_no_editor_or_agent_crates)'`.

## Common tasks
- **Add something every player needs:** add it in `PlayerTools` (a `ProjectTools` hook) or `Launch`; play-time modules belong in `concordia-runtime`.

## Don'ts
- Don't depend on `concordia-app` or any tool crate (the hygiene test lists them).
- Don't write under the install folder; use the per-user folder.
- Don't serve the Engine API outside the `dev` feature.

## References
- ADR-0400 (D1, D8, D9). Platform per-user folder conventions: Apple's File System Programming Guide (Application Support), the XDG Base Directory specification, Microsoft's Known Folders (`APPDATA`), as `concordia-save` resolves them.

## Status
M19 19.1b: the player binary, `Launch`, the per-user folder, log and state, saved window settings, the dev Engine API. The integration pass (2026-12-27): it plays a package, with assets and shaders only from the pack. 19.5 (2026-12-27): its game's code, linked or precompiled (`tests/code.rs`). 19.9 (2026-12-27): `concordia-player-dev`, `--describe-build`, and packaging over MCP with the real player (`tests/package.rs`).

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
