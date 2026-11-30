# concordia-sparx: agent guide

## Purpose
Everything about Sparx particle effects that needs no GPU. Today: the `.vfx.ron` effect model (`format`) and its structural validation (`validate`). Later phases add `layout`, `module`, `codegen`, `interface`, `reference` and `engine` (plans/M11-sparx-particles.md). This crate never depends on `concordia-rhi` or `concordia-render`.

## Public entry points
- `format::Effect`, `Emitter`, `SpawnRule`, `ModuleUse`, `ParamValue`, `Value`, `RendererDesc`: the reflected effect model.
- `read_effect(text)`: `.vfx.ron` text to a valid `Effect`, or every `VfxDiagnostic` found.
- `validate(&Effect)`: structural checks on a model built in code (modules not looked at).
- `validate_with(&Effect, &dyn ModuleResolver)` and `read_effect_with(text, resolver)`: also each module use against its descriptor (reference, argument names, types, ranges) and `contract::check_stacks` per emitter. Built-ins resolve through `builtin_module`; `asset:` modules through the `ModuleResolver` (any `Fn(&str) -> Result<Option<ModuleDescriptor>, String>`; `NoAssetModules` resolves none).
- `validate::is_reserved_attribute`: `layout::Builtin::ALL` plus `INTERNAL_ATTRIBUTES` (`alive`); the one list of reserved names.
- `effect_import::EffectImporter`: `concordia-assets` importer `vfx` for `*.vfx.ron`, a `VfxEffect` artifact of the validated `Effect` (registered by the `vfx` engine module in 11.5).
- `write_effect(&Effect)`: canonical text through `concordia_scene::write_document` (ADR-0009).
- `layout::AttributeLayout::new(capacity, attributes, uses)`: the pruned structure-of-arrays layout, its byte counts and `slang_declarations()`; `AttributeUse` is the per-user read/write/default input.
- `module::ModuleDescriptor`, `read_module`, `write_module`, `BUILTIN_MODULES`, `builtin_module`: `.vfxmod.ron` descriptors and the built-ins in `modules/`.
- `contract::check_stacks`, `lint_module_source`: the module contract, as `Contract` diagnostics.

## Invariants
- `write_effect` output is canonical: `read_effect` then `write_effect` gives the same bytes.
- Validation collects every error, never just the first; each has a JSON Pointer `path` into the effect.
- Names (params, emitters, attributes, arguments) follow ADR-0068: `[A-Za-z0-9_-]+`.
- Emitter capacity is 1..=4,194,304; rates are finite and at least 0; bounds are non-empty.
- No GPU dependency.
- Reserved attribute names come from `layout::Builtin::ALL`; never keep a second list.

## How to test
`cargo nextest run -p concordia-sparx`

## Common tasks
Add a built-in module: `modules/<name>.vfxmod.ron` (canonical) and `modules/<name>.slang` with the generated signature, add the name to `BUILTIN_MODULES`, accept its snapshot.

Add a field to the format: add it with a one-line doc, `#[serde(default)]` if optional, a `#[reflect(range(..))]` if bounded; add its checks to `validate`; accept the `schema_snapshot_of_vfx_types` and round-trip snapshots after reviewing them.

## Don'ts
- Don't stop validation at the first error.
- Don't hand-format RON; use the scene document writer.
- Don't add GPU types here; they go in `concordia-render::sparx`.

## References
- Epic Games, public Niagara documentation (Unreal Engine 5 "Overview of Niagara", "Niagara Key Concepts"): vocabulary only (emitters, module stacks, spawn and update stages, renderers, data interfaces). No Unreal source consulted (docs/clean-room.md).
- RFC 6901 (JSON Pointer) for diagnostic paths.

## Status
M11 11.1a: effect format, canonical text and structural validation. 11.3a: module descriptors, contract checks, the source lint and five built-ins (CPU mirrors and the importer are 11.3b). 11.1b: module-argument checks, contract checks in `validate_with`, `EffectImporter`, reserved names from `layout::Builtin`.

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
