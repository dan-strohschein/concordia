# ADR-0120: Interchange v1 schema, versioning and wire formats
- Status: Proposed (M5 refinement, 2026-12-03; completed by step 5.1)
- Date: 2026-12-03
- Replaces: the reserved, never-written ADR-0064 (M2's interchange v0 was never built; ADR-0067)

## Context
Every importer (Godot now, Unreal now, Unity in M17) and the external exporters need one engine-neutral model to target, with a machine-readable report of everything that did not map.

## Decision
- `concordia-interchange` defines `IxDocument` v1 as reflected Rust types. External exporters send JSON validated against a JSON Schema generated from reflect (`schema/interchange-v1.schema.json`, never hand-written). Anything written into a project is canonical RON.
- **Versioning:** `schema_version` is `major.minor`. A minor version is additive: unknown fields load and produce an `Info` report entry. An unknown major version is refused with `UnsupportedVersion`. A major bump needs a migration and a fixture. There is no v0.
- **Coordinates:** a document declares its coordinate system, and `normalize` converts it to engine space (right-handed, +Y up, metres) with one basis change.
- **Materials:** `IxPbr` keeps glTF-style inputs on the wire and lowers to a Substrate slab (ADR-0068).
- **The import report** (`import-report.ron`) has stable keys, canonical order and severities `Info | Approximated | Dropped | NeedsAgent | Blocked`. No lowering branch drops data without an entry.
- `lower` is pure (document to `ImportPlan`), and `apply` writes the plan as one attributed transaction through `concordia-command`.

## Consequences
External exporters (the Unreal plugin, and M17's Unity package) code against the generated schema. Schema changes show up as snapshot diffs in review.
