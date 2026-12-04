# concordia-translate

Logic translation tools for porting a Godot game's GDScript (ADR-0123): a versioned structure of each script, the project's dependency graph and slice closure, Godot API and idiom maps checked against the engine, failing scaffolds, Godot's oracle (test runner baseline and traces converted to replays and assertions), and translation units in `port/units/`; and, for Unreal, Blueprints transliterated through a K2 map into gameplay graph skeletons whose untranslated nodes are placeholders. Served as `translate.*` methods, MCP `translate_*` tools and `concordia translate`. No API key needed.

See `AGENTS.md` for invariants, tests and references.
