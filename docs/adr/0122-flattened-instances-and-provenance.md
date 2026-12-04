# ADR-0122: Flattened instances and the provenance sidecar
- Status: Proposed (M5 refinement, 2026-12-03; completed by steps 5.1 and 5.4)
- Date: 2026-12-03

## Context
Source engines instance scenes and prefabs with overrides. Concordia prefabs are flattened copies with no instance links (`concordia-scene` `prefab.rs`), and scene read rejects unknown components. M2 planned a `GodotProvenance` component that a scene couldn't load.

## Decision
- Lowering applies instance overrides in document order and writes flattened entities with deterministic ids (ADR-0121).
- Source ids, instance origins and unmapped raw properties go to `import-provenance.ron` beside the import report, never into scenes.
- Re-import is a deterministic overwrite.

## Consequences
Edits made after import are not preserved across re-import (as M5's non-goals already say). Instance links and unknown-component preservation in scenes are for later (M6 for preservation).
