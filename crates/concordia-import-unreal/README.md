# concordia-import-unreal

Concordia's Unreal Engine importer: reads the `.ixbundle` folder the exporter plugin (`tools/unreal-exporter`) writes, validates it against the bundle's JSON Schema and file hashes, and maps its levels, components, materials, physics and landscapes onto interchange v1 as the `unreal` import format (`concordia import unreal <bundle>`). Blueprint dumps are parsed into a graph model for translation (M5 5.12).

See `AGENTS.md` for invariants, tests and references.
