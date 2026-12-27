# concordia-player

The Concordia player: a binary that plays a game and nothing else. It opens the game's window, plays its main scene and keeps saves, settings, logs and the engine's own state in the player's per-user folder, so the install folder stays read-only. It links no editor or agent crate, never watches files, and serves the Engine API only when built with the `dev` feature (localhost only).

See `AGENTS.md` for invariants, tests and references.
