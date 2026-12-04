# concordia-interchange

The interchange v1 model every importer targets: an engine-neutral `IxDocument` (JSON on the wire, validated against `schema/interchange-v1.schema.json`, which is generated from the Rust types), converted to engine coordinates, lowered to scenes, prefabs, Substrate materials and copied assets, and written as one undoable transaction together with `import-report.ron` (what didn't map exactly, with stable keys) and `import-provenance.ron` (source ids and unmapped raw data). Use it through `import.scan`, `import.run` and `import.report` (MCP tools `import_*`) or `concordia import <format> <dir>`.

See `AGENTS.md` for invariants, tests and references.
