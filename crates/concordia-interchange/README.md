# concordia-interchange

The interchange v1 model every importer targets: an engine-neutral `IxDocument` (JSON on the wire, validated against `schema/interchange-v1.schema.json`, which is generated from the Rust types), converted to engine coordinates, lowered to scenes, prefabs, Substrate materials and copied assets, and written as one undoable transaction together with `import-report.ron` (what didn't map exactly, with stable keys) and `import-provenance.ron` (source ids and unmapped raw data). Use it through `import.scan`, `import.run`, `import.report` and `import.licenses` (MCP tools `import_*`) or `concordia import <format> <dir>`. Each import also writes `license-report.ron` and `license-report.md`: where content probably came from, with evidence and neutral questions; it is not legal advice and never blocks the import (`--require-license-ack` asks first).

See `AGENTS.md` for invariants, tests and references.
