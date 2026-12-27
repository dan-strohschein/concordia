# concordia-gen-api: agent guide

## Purpose
The content-provider interface, split from `concordia-gen` (M19 19.1a) so the plugin hosts (`concordia-evolve`) and the play-time crates link no generator: what providers implement, the registry that holds them, the one out-of-process runner, `[gen]`'s settings and wearers' skins.

## Public entry points
- `ContentProvider` (`id`, `kind`, `version`, `extensions`, `request_schema`, `procedural`, `skins(request)`, `generate(request, seed, &GenContext) -> Generated`), `GenContext { project, skins }`, `GenKind`, `Generated`, `inputs_hash`, `GenError`
- `ProviderRegistry` (`with`, `without`, `without_instance`, `get`, `iter`); the procedural providers are `concordia_gen::procedural()`
- `PluginProvider`: runs a `[[gen.plugin]]` program or an Evolve `process` module
- `GenConfig { blender, plugin }`, `BlenderConfig`, `PluginConfig`
- `skin::{Skins, WearerSkin, SkinJoint, wearer_skin, NO_SKINS}`; `process::{run, tail}` (an external tool with a time limit)

## Invariants
- No generator lives here: only the interface the hosts and `concordia-gen` share. `concordia-gen` re-exports every item at its old path.
- A later provider with the same id replaces the earlier one.

## How to test
`cargo nextest run -p concordia-gen-api`; the providers and the runner are tested in `concordia-gen`.

## Common tasks
- **Add a provider:** implement `ContentProvider` in `concordia-gen` (or a plugin), not here.

## Don'ts
- Don't depend on `concordia-gen` or any editor or agent crate.

## References
- See `concordia-gen/AGENTS.md` (the interface was designed there, M3 3.7, ADR-0085).

## Status
M19 19.1a: split from `concordia-gen`.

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
