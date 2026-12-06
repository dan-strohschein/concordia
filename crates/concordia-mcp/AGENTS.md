# concordia-mcp: agent guide

## Purpose
The MCP server (`concordia-mcp`, also `concordia mcp`): a thin rmcp adapter that exposes every Engine API method except `session.open` as a tool with its generated schemas, plus schema, doc and scene resources and the resources engine modules serve (ADR-0033; M12 R6). It needs no API key.

## Public entry points
- `run(Args)`: logging to stderr, then serve MCP on stdio (shared by both binaries)
- `ConcordiaServer::start(Options)` (attaches to the project's live engine or hosts and publishes one, ADR-0082) and its rmcp `ServerHandler` impl (in-process tests serve it over a duplex pipe)
- `Options` (incl. `modules`, `plugins` (the project has `[plugins]`: advertise `tools.listChanged`, ADR-0143), and `base`: the project's `EngineConfig` from `Project::engine_config`, which the other fields refine), `Args`, `StartError`

## Invariants
- No hand-written schemas: tool `inputSchema`/`outputSchema` equal `params_schema`/`result_schema` byte for byte.
- Tools map 1:1 to the engine's methods (`.` → `_`), minus `session.open`, including methods from `Options::modules` (ADR-0046) and the connected engine's dynamic (plugin) methods (ADR-0143); `tools/list` and `tools/call` read the connection's registry.
- `tools.listChanged` and `notifications/tools/list_changed` only with `Options::plugins`: `lib.rs` relays the registry generation (`MethodRegistry::subscribe`) into a server counter, `tools.rs` forwards it to each initialized client. Without `[plugins]` the `initialize` result and `tools/list` are pinned byte for byte (`plugin_tools::core_tool_list_is_unchanged_without_plugins`). An attached (remote) engine's dynamic tier is not seen yet (6.5b).
- stdout is protocol-only; logs go to stderr.
- rmcp is used only in `src/tools.rs` and `src/resources.rs`.
- Engine errors are tool errors; unknown tools are protocol errors.
- `human:*` actors are rejected (startup and per call).
- **Studio mode** (`Options::studio`, from `[studio]`; `src/studio.rs`, ADR-0080):
  - each call's `_studio` stamp (added by the PreToolUse hook) and any `actor` argument are stripped;
  - the role's scope is re-checked with the same `concordia_studio::Policy` the hook uses;
  - each agent key gets its own engine session as `agent:<role>#n`, with slots shared with the hooks in `.concordia/studio/slots.json`;
  - scene, asset, material and rendered-audio writes (`scene_new`, `scene_save`, `asset_import`, `material_set`, and `audio_render` with a `path`, M2 2.7a.2) are checked against the role's paths; `asset_import` passes if the role may write the file or its sidecar (`<path>.import.ron`, all an import writes; M2 2.4.5);
  - calls without a stamp are read-only;
  - per-task budgets block the task for a human when exceeded.
- **Shared engine** (ADR-0082): the server never starts a private engine. After the host exits, the failing call returns `EngineExited` and the next call attaches or hosts again (agent sessions are reopened; slots are kept). `--scene` opens only if the engine has no scene open. `deterministic_ids`, `threads` and `log_ring` apply only when this server hosts.
- No API key or environment variable is required (tested with a cleared environment).

## How to test
`cargo nextest run -p concordia-mcp` (in-process tools and resources, plus binary stdout and empty-environment tests). End to end: `just gate M0`.

## Common tasks
- **A new API method:** nothing to do here; it appears as a tool automatically. Update the M0 gate's expected tool count if it is part of M0.
- **Upgrade rmcp:** bump the exact pin in the root `Cargo.toml`; fix compile errors in `src/tools.rs`, `src/resources.rs` and `tests/src/mcp_client.rs`; run `cargo nextest run -p concordia-mcp` and `just gate M0`; record notable protocol changes in ADR-0033; run `cargo tree -i chrono` and remove the RUSTSEC-2026-0543 ignore in `deny.toml` if chrono is gone.
- **Add a resource:** a module's own resource goes through `EngineModule::resources` (no change here: it is listed after the fixed list and read through `resource.read`, M12 R6); an engine-wide one goes in `resources::list` (or `templates`) and `resources::read`. Add a test in `tests/resources.rs`. Fixed URIs win: a module resource that a fixed resource or template already serves is not listed.

## Don'ts
- Don't use rmcp's `#[tool]` macros or schemars derives.
- Don't print to stdout.
- Don't add engine logic here; put it in `concordia-api`.

## References
- Model Context Protocol specification (2025-11-25 and 2026-07-28), including `notifications/tools/list_changed`; `rmcp` 3.11 documentation and source.

## Status
M0 phase 0.7 complete; M3 phases 3.5 (Studio) and 3.5b (shared engine); M2 phase 2.8 (project `[sim]` settings reach the engine). M2 phase 2.7b.1: the role tests' manifests gain `[ui]`; `ui_ux_is_enabled_with_ui_tools_under_budget` and `server_holds_the_ui_designer_to_its_paths`. 2.7b.2: no change here; `ui.hit_test` is generated like every method and the agent guide names it. M3 phase 3.7a: `gen.run`'s `path` is held to the calling role's write paths (`server_rejects_generated_files_outside_the_role_paths`). 3.7c: a Blender `request.script` must be inside the role's write paths too (`check_script`), and the budget and shared-engine test projects enable `[gen]`. M5 5.1, 5.4b, 5.7, 5.13: `tests/import_tools.rs` (`import_*`, `import_licenses`) and `tests/translate_tools.rs` (`translate_*`); the tools come from `concordia-interchange` and `concordia-translate`. M6 6.2b: plugin methods as live tools and `tools/list_changed` (`tests/plugin_tools.rs`).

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
