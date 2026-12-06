# concordia-plugin-sfx: agent guide

## Purpose
The first-party `concordia.sfx` Evolve plugin (M6 6.7b, decision D4): `concordia-gen`'s `SfxProvider`, registered through `Registrar::gen_provider` and linked into the engine (`NativeHost::link`, `ModuleSource::Linked`). It holds no synthesis code of its own.

## Public entry points
- `SfxPlugin` (a `concordia_evolve_api::Plugin`) and `plugin()`/`PLUGIN_ID` from `export_plugin!(SfxPlugin, "concordia.sfx")`.
- `linked()`: the plugin as `concordia-app`'s `first_party_plugins()` links it, a `LinkedPlugin` whose `providers` is a fresh `SfxProvider` (6.7a's in-process path).
- `MANIFEST`: this crate's `evolve.toml` (`include_str!`), which `concordia new` writes to `plugins/concordia.sfx/`.

## Invariants
- The `GenDesc` is read from `SfxProvider` itself (id `sfx`, kind, extensions, request schema, `procedural: true`), so `gen.list` shows the same provider with or without the plugin.
- The engine runs the provider in-process (linked plugins hand over `Arc<dyn ContentProvider>`, not bytes through `PluginCalls`), so `gen.run`'s bytes, `info`, seed, provider version and provenance (`inputs_hash`) are the built-in's. Projects without `[plugins]` use the built-in `sfx` exactly as before.
- Linked, never a dylib: there is no `cdylib` crate type and no `dylib` feature. The lock pins the hash of `plugins/concordia.sfx/` as `concordia new` writes it (this `evolve.toml` alone).
- No components, systems, methods or Studio files: enabling it adds no tools.

## How to test
`cargo nextest run -p concordia-plugin-sfx` (the descriptor and the manifest); end to end, `cargo nextest run -p concordia-app --test integration -E 'test(sfx_suite_passes_unchanged_with_the_sfx_plugin_enabled)'` and `-p concordia-cli --test cli_new -E 'test(concordia_new_enables_sfx_with_a_pinned_hash)'`.

## Common tasks
- **Change the synthesizer:** edit `concordia-gen`'s `sfx.rs` (bump `SfxProvider::version` if bytes change); this crate follows.
- **Change the manifest:** edit `evolve.toml`; new projects then pin the new hash, and existing projects keep theirs until re-added.

## Don'ts
- Don't copy or wrap synthesis logic here: extend `concordia-gen`.
- Don't add a `dylib` build: first-party plugins are linked (D4).

## References
- Epic's public plugin documentation (`.uplugin` descriptors, per-project enablement) for the plugin model; concepts only, no engine code consulted.
- sfxr's public design notes, through `concordia-gen`'s references.

## Status
M6 6.7b: the Sfx provider as the first-party `concordia.sfx` plugin.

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
