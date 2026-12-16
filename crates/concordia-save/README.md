# concordia-save

Save games and user settings for Concordia games, after Unreal's `SaveGameToSlot` family and `UGameUserSettings` (ADR-0445): a per-user folder per game, slot files written atomically as versioned canonical RON, settings with defaults, and each play world's save cache: loaded once from the folder (or, in a replay, from the recording), read synchronously by scripts, and written back atomically.

See `AGENTS.md` for invariants, tests and references.
