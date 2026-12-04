# ADR-0121: Deterministic ids for imported entities
- Status: Proposed (M5 refinement, 2026-12-03; completed by step 5.1)
- Date: 2026-12-03

## Context
Re-import must be stable and diff cleanly, but natively created entities use UUIDv7, which is time-based.

## Decision
An imported entity's id is a UUIDv5 of its source id (`IxId`, e.g. `godot:<scene uid>:<node path>`) in the project's import namespace. This reuses the name-based pattern sub-assets already use (`concordia-assets` `importer.rs`). The same source in the same project always gets the same id, and a different namespace gives different ids.

## Consequences
This is a documented exception to "UUIDv7 everywhere". Importing twice is byte-identical.
