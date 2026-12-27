# concordia-runtime

The play-time composition: loads a Concordia project's `concordia.toml`, builds the engine modules a game plays with, and plays it in a window through the Engine API, with the game loop `concordia run` and the player share. It links no editor or agent crate (no importers, translation, Agent Studio, generators, path tracer or OS clipboard); `concordia-app` adds those.

See `AGENTS.md` for invariants, tests and references.
