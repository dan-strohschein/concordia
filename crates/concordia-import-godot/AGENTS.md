# concordia-import-godot: agent guide

## Purpose
Reads Godot 4 text formats into a typed document model: tscn and tres (`ResourceDocument`), `project.godot` (`ProjectSettings`), `.import` sidecars (`ImportFile`) and `uid://` references (`UidIndex`). M5 5.2 built the readers only; mapping onto the engine (nodes, materials, animation, world systems) builds on this model in 5.4–5.6.

## Public entry points
- `text::parse_variant`, `text::emit_variant`, `text::GodotVariant`: one value literal, both ways.
- `text::parse_document` → `TextDocument`: the shared `[tag attr=...]` + `key = value` layer every file uses.
- `ResourceDocument::parse`: header, `ext_resource`, `sub_resource`, `node`, `connection`, `editable`, `resource`.
- `instance::flatten(path, scene, &SceneLibrary)`: expands instances and merges overrides (pure; 5.4 reuses it).
- `UidIndex::scan(root)` and `UidIndex::resolve(uid, path)`.
- `ProjectSettings::parse` with `input_actions`, `autoloads`, `display`, `layer_names`, `physics`, `audio`, `get("section/key")`.
- `ImportFile::parse`: `[remap]`, `[deps]`, `[params]`.

## Invariants
- Readers never panic: every failure is a `ParseError { kind, span }` whose span lies inside the input. Nesting is capped at `MAX_DEPTH` (128), so hostile input cannot overflow the stack.
- `emit_variant(parse_variant(t))` is `t` for text in Godot 4.7's own layout (`canonical_literals_reemit_identically`), and `parse_variant(emit_variant(v)) == v` for every variant (proptest). Floats use the shortest round-trip digits; exponents below 1e-5 and from 1e17 (`1e+20`, `1.5e-07`), as Godot writes them.
- `PackedByteArray` reads both spellings in any file; `emit_variant` writes inline for `Format::V3` and base64 for `Format::V4`.
- Sub-resources must be declared above their users and ext-resources before theirs; ids are unique per kind. A scene has exactly one root, first.
- Attributes and keys the model does not name are kept verbatim in `extra`; nothing is dropped.
- A known uid wins over a written `path`; an unknown uid falls back to the path (`ResolvedBy::UnknownUid`), as Godot does.
- `flatten`: properties merge in document order (base scene first, each override after; a key keeps its first position). Every `FlatProperty` carries the `SourceId` of the file whose `ExtResource`/`SubResource` ids it uses. Overrides of missing nodes go to `unresolved`, never an error.
- Format 2 (Godot 3) is rejected with `UnsupportedFormat`.

## How to test
`cargo nextest run -p concordia-import-godot` (one binary, `godot_text`; fixtures in `tests/fixtures/`, hand-written in Godot 4.7's layout). `just corpus` parses the private reference port (needs `CONCORDIA_PORT_SRC`; fails without it).

## Common tasks
- **A new variant literal:** add the `GodotVariant` case, its parse arm in `text/parser.rs`, its emit arm in `text/emit.rs`, a line in `CANONICAL` and a case in the proptest strategy.
- **A new typed project setting:** add the field to its settings struct and read it with a `typed::*` helper so wrong types become spanned errors.

## Don'ts
- Don't map to engine types here: this crate is the Godot document model only.
- Don't copy Godot files into fixtures: write them by hand (you may check them with the prebuilt binary).
- Don't put the reference port's names or paths in tests or fixtures.

## References
- Godot docs (MIT, stable 4.7): "TSCN file format" and the class reference (`ProjectSettings`, `InputEventKey`, `ResourceUID`, `ResourceLoader`).
- Measured output of the prebuilt Godot 4.7.2 binary on a scratch project (float, string, dictionary, `Object(...)` and `binds=` layouts; format 4 base64 byte arrays; `.uid` and `.import` files). No Godot source was read.

## Status
M5 5.2 (readers). Mapping: 5.4 (scenes, nodes, materials), 5.5 (animation), 5.6 (world systems).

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
