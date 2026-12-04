# concordia-import-godot

Reads Godot 4 text formats (tscn, tres, `project.godot`, `.import` and `.uid` files, formats 3 and 4) into a typed document model with source spans: a lexer and recursive-descent parser over every `Variant` literal, the scene and resource sections, uid resolution, project settings (input map, autoloads, display, layers, physics, audio) and import settings, plus a pure function that flattens instanced scenes and their overrides. The Godot importer's mappings build on it.

See `AGENTS.md` for invariants, tests and references.
