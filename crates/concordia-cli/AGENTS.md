# concordia-cli: agent guide

## Purpose
The `concordia` command: `new` (project skeleton), `headless` (Engine API over stdio or localhost WebSocket), `mcp` (the MCP server), `schema` (print or export schemas) and `fmt` (canonical scene formatting). Every subcommand is a thin wrapper over `concordia-api`, `concordia-scene` or `concordia-mcp`.

## Public entry points
- The `concordia` binary (`src/main.rs`); subcommands in `src/cmd/`.
- `concordia plugin add|remove|list|check|approve|grant|revoke` (M6 6.6a), `build` (6.3; WASM modules too since 6.6b) and `new|package` (6.6b), `src/cmd/plugin.rs`: parses and prints over `concordia_evolve::PluginProject`, `check_project`, `build_plugin`, `new_plugin` and `package_plugin`; the guide is `docs/guides/plugins.md`.
- `concordia cluster stats [--project <dir>] [--json] <file | asset:<id>[#mesh/...]>` (M4 4.2): a file is imported first; prints each mesh's meshlet statistics or why it has none; `--json` is the `asset.meshlet_stats` result.

- `concordia package [--project <dir>] [--out <dir>] [--game-version <v>] [--dev] [--loose] [--player <file>] [--json]` (M19 19.9): `concordia_app::packager` for this machine's platform; prints the report and exits 1 when the build failed.

## Invariants
- No engine logic here; subcommands call library crates.
- `concordia new` writes `concordia.toml`, `scenes/main.scene.ron` (canonical), `.gitignore` (`.concordia/`, `/dist/`) and `.mcp.json` registering the server as `concordia` (`<abs concordia> mcp --project .`). It refuses a non-empty directory without `--force` and never deletes files. Unless `--minimal`, it enables the first-party plugins (`concordia_app::enable_first_party`: `plugins/<id>/evolve.toml`, `[plugins]`, `evolve.lock` approved by `engine:first-party`; M6 6.7a). `concordia plugin list|check` see projects through `concordia_app::first_party()`.
- `concordia replay record <path> --ticks N [--scene] [--inputs events.json] [--checkpoint-every]` and `concordia replay run <path> [--mode] [--force] [--threads]` run in process; `run` opens the replay's scene, prints the result JSON and exits 1 on a mismatch or divergence (2.8); `concordia replay migrate <path>` rewrites a version 0 replay as version 1 in place (M3 3.1a); `replay diff <a> <b>` and `run --update` (3.1b); `run --mode ab --other <dir>` (3.1c); `concordia assert eval <text>… [--replay|--scenario <file>] [--json]` (exit 0 pass, 1 fail or undecided, 2 parse or type error) and `concordia test playtests` (every `tests/playtests/**/*.playtest.ron`) (3.2b).
- `concordia import --project <dir> <paths…>` writes or updates each file's sidecar with the importers every project registers (`concordia_app::asset_importers()`: models, images, materials, anim graphs, sounds, cues, fonts and themes; 2.10b).
- `concordia import <format> <dir> [--dest <folder>]` (M5 5.1; formats `interchange` and `concordia_app::import_formats()`: `godot`, `unreal`) imports a whole source project through `import.run` (actor `tool:cli`, on an unsaved scratch scene that only carries the transaction) and prints the report summary, one `  blocked: <where>: <why>` line per Blocked entry (read back through `import.report`; M21 cleanup of 21.3) and a licence line. `--require-license-ack` shows the licence report (`import.licenses`) and imports only after "yes" on stdin; anything else, EOF included, exits 1 with nothing written. `--scan-fab-cache [--fab-cache <dir>]` opts in to the Fab cache scan; `--fab-cache` alone is an error (M5 5.13).
- `concordia translate <verb> [json]` (M5 5.7): the `translate.*` methods (`list`, `inspect`, `map`, `scaffold`, `verify`, `mark`, `oracle`), params and results as JSON. Mutations open a throwaway scene, as `import` does, with actor `tool:cli`; `verify` exits 1 when not ok.
- `concordia plugin approve|grant|revoke` are human-only and CLI-only: no Engine API method or MCP tool exists for them (`approve_is_refused_over_mcp`). Each needs a human at a terminal (stdin and stderr both terminals, `src/cmd/confirm.rs`): it shows the id, source, hash and what changes, and saves only when the human types the plugin id. Without a terminal it refuses and writes nothing; tests confirm through `concordia_evolve::confirm_for_tests` (review fix S2, ADR-0141). The refusal never names that stand-in. The approver is `human:<git config user.name, slugged>`, else `human:<$USER>`; no flag sets it. `add` never approves or grants. `check` exits 1 on errors; its extra checks come from `extra_checks()` (6.5b adds the D5 tool-size warning there). `plugin new` writes into `--dir` (default `<project>/plugins/<id>`) only when it is absent or empty, refuses a bad id with a valid one to try, and points the plugin's path dependencies at `--engine`, else `$CONCORDIA_ENGINE_SRC`, else the checkout the binary was built from. `plugin package` refuses an `--out` inside the hashed content and defaults to `<dir>/target/package/<id>-<version>.tar`.
- Exit codes: 0 success; 1 usage errors, missing items and `fmt --check` failures; 2 files that cannot be parsed.
- `concordia gpu-probe [--require-m1 | --record] [--backend auto|metal|vulkan]`: the caps as JSON (with `backend`), or (`--record`) the backend's raw `ProbeRecord`, the fixture format of `concordia-rhi-{metal,vulkan}/tests/fixtures/probes/` (M4 4.1a; `--backend` M4 4.1v(b), default `CONCORDIA_BACKEND`, else auto).
- `concordia perf run <scene.perf.ron> [--out target/perf] [--warmup N] [--frames N] [--require-reference]` (M4 4.1a, ADR-0089, over `concordia-perf`): prints the status and each pass's median and p95, writes the report, and exits 0 on a pass or a report-only run (`not_reference`, `no_budget`), 1 over budget on the reference machine, 2 off the reference with `--require-reference`.
- `headless --ws` binds to 127.0.0.1 only and writes `.concordia/headless.json` (mode 0600).
- `fmt` skips hidden directories (such as `.concordia`) and `target`, and knows only the built-in components in M0. `fmt --pin-post-off` (M16 16.8, ADR-0345) writes every camera pinned post-off (`Camera::post_off`: bloom intensity 0, Manual exposure, compensation 0) through the canonical writer; it is idempotent, and with `--check` it reports scenes not yet pinned.
- `new` writes a `Camera` entity into the main scene when modules are on, with `Camera::default()` (bloom and auto-exposure since M16's gate).

## How to test
`cargo nextest run -p concordia-cli` (runs the real binary; `.mcp.json` snapshot with the binary path redacted). Plugins: `cargo nextest run -p concordia-cli --test plugin_cli` (fixtures in temp folders, an isolated `GIT_CONFIG_GLOBAL`, a local git repository for git sources). The templates really build: `cargo nextest run -p concordia-cli --test plugin_templates` (slow: it compiles the plugin SDK natively and for `wasm32-wasip2` into the shared `target/plugin-templates`; run it alone). Imports: `tests/cli_import.rs` (the Godot sample, the Unreal sample bundle, licence acknowledgement with stdin piped); `tests/cli_translate.rs`.

## Common tasks
- **Add a subcommand:** add a variant to `Command` in `src/main.rs`, implement it in `src/cmd/<name>.rs` over a library crate, test it through the binary in `tests/cli_<name>.rs`.
- **Change the project template:** edit `src/cmd/new.rs`; update `tests/cli_new.rs` and accept the snapshot.

## Don'ts
- Don't print anything but results to stdout (`headless` stdio and `mcp` own it).
- Don't write absolute local paths into tracked repository files (only into generated user projects).

## References
- clap documentation.
- Unreal Engine's public plugin documentation (concepts only, clean room) for `concordia plugin`; by design we differ with the human approval and grants (ADR-0141).

## Status
M0 phase 0.7 complete; M2 phase 2.8 (`concordia replay`); M2 phase 2.4.5 (`concordia new` writes `[anim]`; `studio init` adds `[assets]` and `[anim]` when missing, for the animator); M2 phase 2.5a (`concordia new` writes `[nav]`; `studio init` adds it when missing, for the level designer); M2 phase 2.5b.2a (`concordia new` writes the starter input map `input/default.input.ron` and `[input] map`; `studio init` adds them when missing, for QA); M2 phase 2.5b.2b (`concordia run` plays the main scene through `concordia_app::Player`; `--edit` and `--bench-latency` keep the editor view); M2 phase 2.7a.2 (`concordia run` builds its engine with `Playback::Windowed`, so `[audio]` plays on the default device, and a missing device is a warning; `concordia new` writes `[audio]`; `studio init` adds it when missing, for the sound designer and composer). M2 phase 2.7b.1 (`concordia new` writes `[ui]`; `studio init` adds it when missing, for the UI/UX designer). M3 phase 3.0b: `concordia run --bench-latency` waits (up to 30 s) for the window's first frame, asking for one every 50 ms, before measuring, then waits for the last frames to reach the display and closes the window itself (`RunOptions::stop`); `run_bench_latency_measures_the_engine_window_alone` passes again by hand. M3 3.7c: `concordia new` writes `[gen]`; `studio init` adds it when missing. M3 3.9b: `studio init` also adds `[render]` and `[physics]` when missing (several roles take screenshots; the level designer casts rays), so `studio sync` resolves every default role in a project made without them. M4 4.1a: `gpu-probe --record` and `perf run`. M4 4.1v(b): `gpu-probe --backend`; `concordia run` draws into X11 and Wayland windows on Vulkan (the crate's one `unsafe` block outside macOS, approved by the author) and detaches the surface on `WindowEvent::Closing`, before the window is destroyed. M11 11.12: `studio init` adds `[vfx]` when missing, for the VFX artist. M12 12.6b: `concordia new` writes `[rig]` and the folders `assets/anim/{rigs,clips,poses}/`; `studio init` adds both when missing. M12 12.9: `concordia rig validate <path>` (`rig.validate`; `file:pointer: message (fix)`, exit 0/1/2; test `tests/cli_rig.rs`). M5 5.1: `concordia import <format> <dir>`; 5.7: `concordia translate`; 5.13: the licence line and flags. M6 6.6a: `concordia plugin`. M6 6.3: `concordia plugin build` (test `plugin_build_runs_cargo_with_dylib_and_places_the_library_at_the_module_path`, with a stand-in cargo through `CARGO`).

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
