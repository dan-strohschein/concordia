# ADR-0121: Deterministic ids for imported entities
- Status: Accepted (M5 done, 2026-12-04); was Proposed (M5 refinement, 2026-12-03; completed by step 5.1)
- Date: 2026-12-03

## Context
Re-import must be stable and diff cleanly, but natively created entities use UUIDv7, which is time-based.

## Decision
An imported entity's id is a UUIDv5 of its source id (`IxId`, e.g. `godot:<scene uid>:<node path>`) in the project's import namespace. This reuses the name-based pattern sub-assets already use (`concordia-assets` `importer.rs`). The same source in the same project always gets the same id, and a different namespace gives different ids.

### As built (step 5.1)
- `concordia_core::id::name_based(namespace, name)` is the one UUIDv5 helper; asset sub-ids (`importer.rs`) and import-model prefab ids now call it instead of their own copies.
- `ImportNamespace::for_destination(dest)` is UUIDv5 of the destination folder in a fixed root namespace. Ids are `derive(kind, id)` = UUIDv5 of `"<kind>:<id>"`: kinds `entity`, `scene`, `prefab`, `asset`, `material`.
- Entity source ids are `<scene or prefab id>/<node id>`; instanced nodes are `<instance node>/<prefab node>` (nested instances nest), so two instances of one prefab get distinct ids.

## Consequences
This is a documented exception to "UUIDv7 everywhere". Importing twice is byte-identical.
- Two imports of one source into two destinations don't collide (different namespaces).
- Renaming the destination folder changes every id; importing into the same folder again keeps them.

## Alternatives considered
- **UUIDv7 with a source-id → id map file.** Another file to keep in sync, and losing it re-keys everything.
- **Hashing node paths without a namespace.** Importing the same source twice into one project would collide.
- **A random namespace stored in the project.** Equivalent stability, but one more file; the destination path already identifies the import.
