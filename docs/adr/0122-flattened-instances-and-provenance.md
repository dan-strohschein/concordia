# ADR-0122: Flattened instances and the provenance sidecar
- Status: Accepted (M5 done, 2026-12-04); was Proposed (M5 refinement, 2026-12-03; completed by steps 5.1 and 5.4)
- Date: 2026-12-03

## Context
Source engines instance scenes and prefabs with overrides. Concordia prefabs are flattened copies with no instance links (`concordia-scene` `prefab.rs`), and scene read rejects unknown components. M2 planned a `GodotProvenance` component that a scene couldn't load.

## Decision
- Lowering applies instance overrides in document order and writes flattened entities with deterministic ids (ADR-0121).
- Source ids, instance origins and unmapped raw properties go to `import-provenance.ron` beside the import report, never into scenes.
- Re-import is a deterministic overwrite.

### As built (step 5.1)
- `IxPrefab.variant_of` chains resolve base first; then the prefab's own overrides, removals and added nodes. An instance applies its own overrides (document order, later wins), removals and added nodes on top.
- With a single prefab root, the instance node *is* that root (its components merge; the instance's name and transform win); with several roots they become children of the instance node.
- Override paths: `name`, `active`, `tags`, `layer`, `transform`, `transform.translation|rotation|scale`, `components[i]`. Anything else is a `Dropped` entry, and the override itself goes to provenance.
- `import-provenance.ron` has one record per output entity: source id, output file, entity id, the prefab chain it came from, and its unmapped items (feature, report key, raw value).

## Consequences
Edits made after import are not preserved across re-import (as M5's non-goals already say). Instance links and unknown-component preservation in scenes are for later (M6 for preservation).
- Every dropped component's raw value is recoverable from provenance by its report key; `testing::assert_no_silent_drop` checks that for importer test suites.
- Instance cycles and missing prefabs are `Blocked` entries, never infinite loops or panics.

## Alternatives considered
- **An instance-link component in scenes.** Scenes would no longer load without the importer, and the engine has no instance links yet (M6).
- **Unknown components kept in scenes.** Scene read rejects unknown components by design; a lenient reader would hide real typos.
- **Provenance inside the report.** The report is a work list for agents; raw data would bloat it. They are separate files linked by report keys.
