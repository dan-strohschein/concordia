# concordia-reflect: agent guide

## Purpose
Every engine type describes itself: wire shape, doc comments, defaults and ranges. From that one description the crate builds the type registry, JSON Schema (2020-12), agent-friendly JSON validation and canonical hashes. Values travel through serde; reflection adds the shape and docs.

## Public entry points
- `Reflect` (trait + `#[derive(Reflect)]`), `TypeInfo`, `Shape`, `FieldInfo`, `VariantInfo`, `TypeRef`
- `TypeRegistry` (`register`, `get`, `get_by_name`, `from_json`, `schema_for`, `schema_index`) and `TypeRegistration` (type-data slots, `deserialize`, `json_builder` → `JsonBuilder`: a copyable JSON constructor, 2.4.4)
- `DynReflect` (`to_json`, `clone_dyn`, `eq_dyn`, downcasting)
- `schema_for(&TypeInfo)`, `canonical_hash(&dyn DynReflect, &mut blake3::Hasher)`
- `validate_json(&Value, &TypeInfo)` (JSON Pointer errors), `example_json(&TypeInfo)` (schema-valid examples), `find_non_finite(&dyn DynReflect)`
- `Primitive::Pattern` for regex-constrained strings (e.g. actors); `NonZeroU32`/`NonZeroU64` reflect as integers with minimum 1
- `ReflectError` (JSON Pointer errors; `path`, `problem` and `fix` give a located, one-line problem and its likely fix, shared by the Sparx and rig diagnostics), `RegistryError`
- Dynamic types (M2 2.6a, ADR-0062): `TypeDesc` (serializable mirror of `TypeInfo`: `TypeInfo::to_desc`, `TypeDesc::to_info`), `TypeRegistry::register_dynamic` (register or replace; registering a description it had before restores that exact version, 2.6d), `TypeRegistration::desc` (the current version's source description), `TypeRegistration::is_dynamic`, `DynamicValue` (`from_json`, `from_wire`, `bytes`), `migrate` → `MigrationReport`, `DefaultValue`, `TypeRef::to`
- `wire` (ADR-0062): `layout` → `Layout` (`stride`, `has_arena`), `encode`, `decode`, `validate`, `ColumnWriter` (`write`, `write_value`, `finish`), `WireColumn` (`from_bytes`, `read`, `value`, `serialize_row`), `WireError`
- M21 21.46 (ADR-0481): `dependency_order` (a batch of `TypeDesc`s, each after the batch types it names; cycles are `RegistryError::Cycle`), `TypeDesc::named_refs`, `TypeRegistry::dynamic_snapshot` / `restore_dynamic` (`DynamicSnapshot`: put a failed batch back).

## Invariants
- **serde shape == reflected shape.** The derive accepts only these serde attributes: container `transparent`, `deny_unknown_fields`, `default`, `bound`, `crate`, `expecting`; field `default`, `skip`, `skip_serializing_if`, `bound`; none on variants. Everything else (`rename`, `rename_all`, `tag`, `untagged`, `content`, `flatten`, `with`, `alias`, `other`, ...) is a compile error. `schema_matches_serde` proves the agreement.
- Every public reflected type and field has a doc comment: it becomes agent-facing schema text.
- Stable names (`TypeInfo.name`) are unique per registry; `rust_path` is diagnostics only and never stored.
- Schemas are a pure function of `TypeInfo`; structs and enums go in `$defs`, everything else is inlined.
- `from_json` validates shape and declared ranges before serde runs; serde deserialization from files (`deserialize`) does not enforce ranges.
- The canonical hash encoding is frozen by `canonical_hash_stable_snapshot`; changing it changes every world hash.
- M0 does not support generic user types.
- **Dynamic types behave like Rust types of the same shape:** same JSON, same canonical hash, same wire bytes, same schema. Their `TypeInfo`s are leaked (they live as long as the process); a reload registers a new version and keeps attached type data. A static type's name can't be taken by a dynamic one. Dynamic descriptions may always name the built-in scalars, `Any`, `EntityId` and the glam types.
- **Wire encoding is canonical:** one value has one byte sequence. Fixed little-endian layout per type (no padding; `Option` = `u8` tag + payload; enums = `u32` tag + largest payload, unused bytes zero; UUIDs 16 bytes); strings, lists, maps and `Any` (JSON text) are `(u32 offset, u32 len)` references into an arena after the fixed rows, laid out depth-first in declaration order, map keys ascending. `validate` enforces all of it; `decode` and `WireColumn::from_bytes` check bounds, tags, UTF-8, scalars and ranges but not canonical order. Like `validate_json`, wire validation does not run the Rust type's own checks (patterns, id versions).
- **Dynamic `from_json` fills missing struct fields from the declared defaults** (M21 21.32): the field's `#[reflect(default = ..)]`, else the field of the whole value's default; shallow, like `#[serde(default)]` on a Rust type. So `entity.spawn` with `{}` for a script component gives its defaults.
- Wire decoding never panics on any input; nesting is capped at 128 and zero-sized list counts at 2^20.
- Dynamic values serialize every field (they have no `skip_serializing_if`).
- **A dynamic type keeps every version it has had** (2.6d): re-registering a known description, while the named types it refers to are the versions it was built with, makes that version current again instead of building a new one. Reloads, rollbacks and undo therefore return the exact version stored values were made with.

## How to test
`cargo nextest run -p concordia-reflect` (includes trybuild compile-fail cases) and `cargo test --doc -p concordia-reflect`. Review snapshot changes with `cargo insta review`.

## Common tasks
- **Make a type reflectable:** derive `Clone, PartialEq, Serialize, Deserialize, Reflect`; doc-comment the type, every field and every variant; register it with `TypeRegistry::register::<T>()` (dependencies register automatically).
- **Add a default or range:** `#[reflect(default = 100.0, range(min = 0.0, max = 1000.0))]` on the field. Range bounds are numeric literals with `min <= max`.
- **Make a component presentation-only** (never hashed, off limits to simulation; ADR-0063): `#[reflect(presentation)]` on the type sets `TypeInfo::presentation`; every Terra world then treats it as `World::register_presentation` would, from the first time it stores it (2.4b.2, `Representation`).
- **Mark a signal** (M4 4.9: graphs get `raise.`/`on.` nodes for it): `#[reflect(signal)]` sets `TypeInfo::signal`; a dynamic type gets a `SignalMarker` in its registration; `is_signal` reads either.
- **Offer a function to graphs** (M4 4.9): `#[graph_node(category = "..", pure)]` keeps the function and adds `<fn>_graph_node() -> GraphFnInfo`.
- **Rename a type's stable name:** `#[reflect(name = "game.Health")]` (never `#[serde(rename)]`).
- **Make a component discoverable and addable:** `#[reflect(category = "Lighting", default)]` on the type (`default` uses `Default::default()`; `default = expr` gives a value). `TypeInfo::category`/`default` feed the schema (`default`, `x-concordia-category`), the index and `component.add`. Leave `default` off when no value makes sense alone (e.g. `Parent`, `Environment`).
- **Give a type a cross-field rule** (ADR-0548): `#[reflect(validate = Self::validate)]` on the type, with `fn(&Self) -> Result<(), E: Display>` naming the field. Every build from JSON (`component.set`/`patch`, script edits) runs it after the shape check and refuses with `ReflectError::Rejected`; scene loading doesn't.
- **Support a new foreign type:** add an impl under `src/impls/` and a case to `tests/schema_matches_serde.rs`.
- **Add a compile-fail case:** add `tests/ui/<case>.rs`, run the tests, review `wip/<case>.stderr`, then move it next to the case.

## Don'ts
- Don't hand-write JSON Schemas anywhere in the engine; generate them from `TypeInfo`.
- Don't add serde attributes to the allow-list without a proptest showing serde's JSON still matches the schema.
- Don't change `src/hash.rs` encoding without a deliberate snapshot update.

## References
- JSON Schema draft 2020-12 specification; RFC 6901 (JSON Pointer).
- serde data model documentation; `erased-serde` documentation.
- The Rust Reference on procedural macros and `#[doc]` attributes; `syn` 3 documentation.
- Bevy reflection *documentation* read for the problem space only; no code copied (design is our own).
- WebAssembly Component Model canonical ABI documentation (flat little-endian layouts, lists as pointer/length pairs) and Cap'n Proto / FlatBuffers encoding documentation, read for prior art on fixed layouts with out-of-line data (2.6a); the wire format is our own.
- M21 21.46: Clean room (ADR-0481): Epic's public docs on the Unreal Header Tool and reflection system (every reflected type gathered before references resolve) and the Navigation System's runtime generation (`Dynamic`, dirty areas, tile rebuilds, `UNavigationSystemV1::Build`); Godot's class reference (`NavigationRegion3D.bake_navigation_mesh`), behaviour only. No engine code read.
- M21 21.114 (ADR-0548): Epic's public docs on `UObject::IsDataValid` and `PostEditChangeProperty`; Godot's class reference (`Object._validate_property`), behaviour only. No engine code read.

## Status
M0 phase 0.2 complete; M2 phase 2.6a (dynamic types, wire codec) complete; 2.4.4 added `TypeRegistration::json_builder` (`JsonBuilder`, a copyable JSON constructor for one type).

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
