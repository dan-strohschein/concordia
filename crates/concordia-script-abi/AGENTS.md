# concordia-script-abi: agent guide

## Purpose
The one definition of the native module ABI (ADR-0061), and the guest side of it. The guest SDK's `export_module!` uses `export_entry!` here; the host (`concordia-script-native`) reads the same table. All guest-side FFI `unsafe` lives in this crate; host-side `unsafe` lives in `concordia-script-native`.

## Public entry points
- `ABI_VERSION`, `VERSION_SYMBOL` (`concordia_module_abi_version`), `TABLE_SYMBOL` (`concordia_module_v1`)
- `ModuleV1` (`abi_version`, `describe`, `run`, `free`), `Buffer` (`EMPTY`, `from_vec`), `DescribeFn`, `RunFn`, `FreeFn`, `VersionFn`, `TableFn`, `STATUS_OK`, `STATUS_ERROR`
- `Entry` (what a module provides: `describe`, `run(&Call, log)`), `guest::table::<E>()`, `export_entry!(Type)`
- **V2 (M6 6.3, Evolve plugins):** `TABLE_V2_SYMBOL` (`concordia_module_v2`), `TABLE_V2_VERSION` (2), `ModuleV2` (V1's fields plus `call`), `CallFn`, `TableV2Fn`, `HostV1` (`ctx`, `invoke`, `log`, `free`: the host's callbacks, lent for one call), `InvokeFn`, `LogFn`, `PANICKED_KIND`, `EntryV2` (`describe` → plugin descriptor JSON, `run`, `call(method, params, &mut HostCalls)`), `guest::table_v2::<E>()`, `guest::HostCalls` (`invoke`, `log`), `export_entry_v2!(Type)`, `export_table_v2!(Type)` (only the table, beside a V1 export)

## Invariants
- The version symbol is read before the table: a host must refuse a module whose version differs from `ABI_VERSION` without touching its table.
- `describe` returns JSON of `ModuleDesc`; `run` takes one `codec` call and returns one `codec` reply. Data crosses only as byte buffers.
- **Nothing unwinds across the ABI:** panics in `describe` become `STATUS_ERROR` with the message; panics in `run` become a `Panicked` reply that keeps the log lines.
- A malformed call is a `BadCall` reply, never a crash; a null pointer with length 0 is the empty call.
- Buffers are freed by the module that allocated them (`free`), exactly once.
- Changing `ModuleV1`'s layout or meaning needs a new `ABI_VERSION` and table symbol.
- **V2 is a second table, not a new `ABI_VERSION`:** the version symbol stays 1 (buffers and codec); hosts read `concordia_module_v2` if present, else `concordia_module_v1`. `ModuleV2` starts with V1's fields; its `describe` returns a JSON object whose `module` key is the `ModuleDesc`.
- **`call`:** the result JSON with `STATUS_OK`, or an error JSON object with a `kind` with `STATUS_ERROR`; a panic is `{"kind": "panicked", "message"}`, a non-UTF-8 method or a null host table `bad_call`. The `HostV1` table is valid only during that call; buffers its `invoke` returns are freed with its `free`.

## How to test
`cargo nextest run -p concordia-script-abi` (`tests/abi.rs` for V1, `tests/abi_v2.rs` for V2 with a host callback table): the glue called exactly as a host calls it (through the exported symbols and table, freeing buffers with the module's `free`). End to end on real libraries: `concordia-script-native`'s tests (after `just native-fixtures`).

## Common tasks
- **Add a table function:** add a new table (`ModuleV3`, `concordia_module_v3`) that starts with the previous one's fields, keep the older tables loadable, and update the native loader's preference order (as V2 did in M6 6.3).

## Don'ts
- Don't let a panic or a Rust type cross the boundary; only bytes and `#[repr(C)]` types.
- Don't free a module's buffer with the host's allocator.

## References
- The Rustonomicon on FFI and unwinding; the Rust Reference on `extern "C"` functions and `#[unsafe(no_mangle)]`.
- `libloading` documentation (the host side).
- Bevy and Fyrox hot-reload write-ups (MIT/Apache-2.0), read for the problem space only; the design is our own.

## Status
M2 phase 2.6c complete (2026-11-20); M6 6.3 added the V2 table (2026-12-06).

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
