# ADR-0120: Interchange v1 schema, versioning and wire formats
- Status: Accepted (M5 done, 2026-12-04); was Proposed (M5 refinement, 2026-12-03; completed by step 5.1)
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

### As built (step 5.1)
- `IxDocument` and its parts (`crates/concordia-interchange/src/model/`) are reflected and serde, with `deny_unknown_fields`; engine-specific values travel as `IxComponent::Unknown { source_type, raw }`. `IxSource` has `Godot`, `Unreal`, `Unity` (kept for M17) and `Other`.
- A newer minor (`1.n`, n > 0) strips each unknown field into an `Info` entry (`feature: "unknown_field"`, `property_path` = its JSON pointer) before validation; at `1.0` unknown fields are errors; a major other than 1 is `UnsupportedVersion`.
- `normalize` builds one basis matrix B from the declared handedness, up and forward axes and the unit scale, and applies T' = B·T·B⁻¹ to transforms, B to positions and offsets, and |B| to sizes. Engine space comes back unchanged.
- Report keys are the first 16 hex digits of BLAKE3 over a versioned tag, the category, the source ref and the feature; entries sort by source ref, category, feature, severity and message. One key is pinned by a test.
- `import.scan` (dry run), `import.run` and `import.report` are engine methods in `ImportModule` (registered with `[assets]`), so MCP tools and the CLI (`concordia import <format> <dir>`) come for free. Formats register through the `IxFormat` trait; `interchange` is built in.

## Consequences
External exporters (the Unreal plugin, and M17's Unity package) code against the generated schema. Schema changes show up as snapshot diffs in review.
- Readers live in the crate: `from_json` validates against the reflected types before serde (so errors carry a JSON pointer), `from_ron` goes through `concordia_scene::document_json`, and `to_ron` is canonical.
- The schema test fails with a regenerate hint when the types change; review the diff, then regenerate.
- Binary assets in an import needed a new command op, `EditOp::File` (content hashes, bytes kept in the blob store under `.concordia/ddc`), so copies are undoable in the same transaction as the text files.

## Alternatives considered
- **A hand-written JSON Schema.** It drifts from the types; the reflected schema can't.
- **RON on the wire.** External exporters (a C++ Unreal plugin, a C# Unity package) have JSON libraries, not RON ones. RON stays for what lands in the project.
- **Per-engine document types.** Every importer would need its own lowering; one neutral model keeps a single lowering and one report format.
- **Ignoring unknown fields at every version.** Silent loss of newer exporters' data; a newer minor reports each field as `Info`, the current minor refuses them so typos are caught.
