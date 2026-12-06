# concordia-plugin-obj: agent guide

## Purpose
The first-party `concordia.obj` Evolve plugin (M6 6.7a, decision D4): `concordia-import-obj`'s `ObjImporter`, registered through `Registrar::importer` and linked into the engine (`NativeHost::link`, `ModuleSource::Linked`). It holds no importer code of its own.

## Public entry points
- `ObjPlugin` (a `concordia_evolve_api::Plugin`) and `plugin()`/`PLUGIN_ID` from `export_plugin!(ObjPlugin, "concordia.obj")`.
- `linked()`: the `LinkedPlugin` the engine links, with a fresh `Arc<ObjImporter>` as its in-process importer.
- `MANIFEST`: this crate's `evolve.toml` (`include_str!`), which `concordia new` writes to `plugins/concordia.obj/`.
- Listed in `concordia_app::first_party_plugins()`.

## Invariants
- The `ImporterDesc` is read from `ObjImporter` itself (name `obj`, its version, its extensions), so sidecars, import keys and provenance (ADR-0122) are identical with or without the plugin.
- Each `linked()` call makes a new importer instance: the engine removes a disabled plugin's importer by `Arc::ptr_eq`, so the built-in OBJ importer (`model_importers()`) stays and takes over.
- Linked, never a dylib: there is no `cdylib` crate type and no `dylib` feature. The lock pins the hash of `plugins/concordia.obj/` as `concordia new` writes it (this `evolve.toml` alone), approved by `engine:first-party`.
- No components, systems, methods or Studio files: enabling it adds no tools.

## How to test
`cargo nextest run -p concordia-plugin-obj` (linking, the descriptor, the manifest). The end-to-end import with the plugin enabled and disabled: `cargo nextest run -p concordia-app --test integration -E 'test(/^obj_plugin::/)'`. `concordia new`: `cargo nextest run -p concordia-cli --test cli_new -E 'test(/obj_plugin|first_party/)'`.

## Common tasks
- **Change the OBJ importer**: edit `concordia-import-obj`; this crate follows (bump the importer's version there).
- **Change the manifest**: edit `evolve.toml`; every new project then pins the new hash, and existing projects keep theirs until re-added.

## Don'ts
- Don't copy or wrap importer logic here: extend `concordia-import-obj`.
- Don't add a `dylib` build: first-party plugins are linked (D4).

## References
- Epic's public plugin documentation (`.uplugin` descriptors, per-project enablement) for the plugin model; Unreal's OBJ import is itself a plugin (Interchange), which this mirrors. No engine code was consulted.
- The Wavefront OBJ/MTL specifications through `concordia-import-obj`'s references.

## Status
M6 6.7a: the OBJ importer as the first-party `concordia.obj` plugin, enabled by `concordia new`.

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
