# hello-native: agent guide

## Purpose
Evolve's example native plugin (M6 6.3): the smallest plugin that uses every native path. It registers the component `concordia.hello-native.Greeter { greeting, count }`, the system `concordia.hello-native.count` (`PostPhysics`, adds one to `count` per tick) and the mutating method `hello-native.greet`, which spawns a greeter in the edit world through `HostApi::invoke` (`entity.spawn`, recorded as `plugin:concordia.hello-native`).

## Public entry points
- `HelloNative` (the `Plugin`), `plugin()` and `PLUGIN_ID` (from `export_plugin!(HelloNative, "concordia.hello-native")`), `Greeter`, `GreetParams`, `GreetResult`, `COUNT`
- Feature `dylib`: the cdylib exports the native C ABI (`concordia_module_v2`); `v2`: counts by two and adds `hello-native.wave` (hot-reload tests)

## Invariants
- No state between runs and no mutable statics (the host's source check reads `src/`).
- Everything it adds is namespaced by its id (D5, D6).
- `evolve.toml`'s module `path` (`build/hello_native`, the platform's extension added) is where `concordia plugin build` puts the library; `build/` is git-ignored, and the content hash covers it, so a rebuild needs a new approval.

## How to test
`cargo nextest run -p hello-native` (its registration and method on a fake host). The host paths (dylib load, approval, reload, static link, the dynamic method tier) are `concordia-evolve`'s `tests/native_host.rs`, after `just native-fixtures` (which builds `hello_native` and `hello_native_v2`). `just hello-native-build` copies the library into `build/` for a project to load.

## Common tasks
- **Build the plugin:** `concordia_evolve::build_native_plugin` (the future `concordia plugin build`), or `cargo build -p hello-native --features dylib` and copy the library to `build/`.

## Don'ts
- Don't add statics or thread-locals (the source check refuses them).
- Don't use names outside `concordia.hello-native.` / `hello-native.`.

## References
- ADR-0011 (Evolve), ADR-0061 (native ABI), ADR-0140 (extension points), ADR-0141 (approval).

## Status
M6 6.3 (2026-12-06).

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
