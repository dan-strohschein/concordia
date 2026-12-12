# ADR-0445: Save games and user settings
- Status: Accepted (M21 gate 21.23, 2026-12-12; proposed M21 21.26, 2026-12-12)
- Date: 2026-12-12
- Builds on: ADR-0062 (the script protocol), ADR-0072 (replays), ADR-0400 D9 (per-user folders and a small save API), M4 4.12d D8 (external inputs in replays)

## Context
Gameplay could not touch files, by rule: a script's run is deterministic and replayable, and the world hash must not depend on what is on disk. Games still need to keep the player's progress and preferences between runs. Godot does this with `FileAccess`, `DirAccess`, `ConfigFile` and `JSON` on `user://`. Unreal does it with `USaveGame` objects written to named slots (`UGameplayStatics::SaveGameToSlot`, `LoadGameFromSlot`, `DoesSaveGameExist`, `DeleteGameInSlot`, their async variants, and a user index) and with `UGameUserSettings` for settings. Reads in both are synchronous, and game code relies on that: it reads saves and settings in `_ready` or `BeginPlay` and uses them on the next line. M19's D9 settled per-user folders and a small `save.write/read/list/delete` API.

## Decision
1. **A per-play-world save cache, read synchronously.** Each play world holds a `PlaySaveCache` resource with every user's slots and the settings (`SaveCache`). A processor declares `SaveCache` as a read (or as a write, below), and its batch carries the cache as a one-row column next to its component columns. The guest SDK reads it in place, so `load_game_from_slot`, `load_json_from_slot`, `does_save_game_exist`, `list_save_games` and `load_user_settings` answer at once, as Unreal's `LoadGameFromSlot` and `DoesSaveGameExist` and Godot's `FileAccess` and `ConfigFile` do. This is the normal query path, with no host callback, so the WASM, native and in-process backends all carry it unchanged. Only processors that declare the cache receive it. Its wire bytes are re-encoded only when it changes.
2. **Writes are commands that are visible at once.** `save_game_to_slot`, `delete_game_in_slot` and `save_user_settings` are protocol commands (`Command::Save`, through the WIT `save` imports on WASM), checked in the run like any other command.
   - Each one changes the run's own copy of the cache immediately, so a read later in the same run sees it.
   - A processor that declared `SaveCache` as a write gets the scheduler's write access to the cache. Its commands change the world's cache as its run applies, so later processors in the same phase see them.
   - Every other processor's commands change the cache at the end of the phase, in plan order.
   - The files follow at the end of the phase, written atomically.
3. **Loaded once, recorded once.** The `[saves]` module's `saves.seed` system runs first in `PrePhysics` on a play world's first tick. It reads the whole folder (every user's slots and the settings) into the cache and logs that snapshot as one external input (`save:snapshot`, the cache as JSON) in `ExternalInputs`, the log that already holds LLM answers. A replay seeds the cache from that record and never opens the folder, and its writes do nothing. A replay therefore matches even when the save folder has changed or is gone. Unreadable saves are left out and logged, and a bad settings file reads as the defaults.
4. **The payload is the script's own serialization.** A save carries a format (`Json`, `Ron`, `Text` or `Bytes`) and bytes. The SDK's typed helpers serialize the module's struct as JSON with serde, which the guest has on every target, so no RON writer is needed on `wasm32`. On disk a slot is `saves/<user>/<slot>.sav.ron`, a canonical RON document (`version`, `format`, `data`). Text payloads are kept as a string, so the file stays readable; byte payloads are base64. Text must be UTF-8, JSON must parse, and a payload is at most 16 MiB.
5. **Atomic writes.** Slots and settings are written to a temp file beside the target and renamed over it (`concordia_core::fs::write_atomically`), so a crash keeps the old file whole. Listing skips temp files and foreign files.
6. **Safe names.** Slot names and game ids are 1 to 64 of `A-Z a-z 0-9 _ - .` and may not start with a dot, so a slot is always one file inside its user's folder.
7. **Settings are `UGameUserSettings`.** `UserSettings` holds the window mode, resolution, vsync, frame-rate limit, resolution scale, overall quality and master volume, each with a default. It also holds `custom` sections of game keys, which play the role of Godot's `ConfigFile`. Missing fields take their defaults, and out-of-range values are refused on write and on read. The file is canonical RON (`settings.ron`).
8. **Where the folder is.** `UserFolder::for_game` resolves the platform's per-user folder:
   - macOS: `~/Library/Application Support/<game id>`
   - Linux: `$XDG_DATA_HOME/<game id>`, or `~/.local/share/<game id>`
   - Windows: `%APPDATA%\<game id>`

   The project's `[saves]` section chooses `location = "project"` or `"user"`. `"project"` is the default while developing and uses `<project>/.concordia/user`. `game_id` defaults to the project name. M19's player uses `"user"`.
9. **One crate for files.** `concordia-save` holds the folder, the store, the slot document, the seeding and writing handler, and the `[saves]` engine module. `concordia-script` holds the cache resource and the `SaveHandler` trait it calls through, so the script host contains no file code.

## Consequences
- Godot's `FileAccess`, `DirAccess`, `ConfigFile` and `JSON` calls on `user://` translate one for one, with the same order of reads and writes. Code that reads in `_ready` keeps working.
- A play world holds every save in memory, and each declaring processor gets a copy of the encoded cache every run. That is fine for typical save sizes (kilobytes to a few megabytes). A game with huge or very many slots should keep its large data elsewhere.
- A replay file carries the whole save folder once. Byte payloads are recorded as JSON number arrays, which is large for big saves.
- If writing a file fails, the cache still holds the write (with a warning), as it would after a write-back failure in Unreal's async save.
- Engine API methods for saves, and applying the settings to the window, renderer and mixer, belong to M19 (19.6 and 19.1b).

## Alternatives considered
- **Reads as commands answered on an entity** (Unreal's `AsyncLoadGameFromSlot` and its delegate). This was this ADR's first draft. It needs no cache, but Godot code that reads in `_ready` would see the answer only one phase later, so every such call site would have to be restructured.
- **A host callback during a run.** The native ABI has none. A read during a parallel run would also see writes from earlier in the same phase only by timing.
- **Lazy per-slot loads.** These would be deterministic if each first load were recorded. But they would need a callback (or a phase of delay) at the first read, and they would scatter records through the replay. Save folders are small, so one snapshot is simpler.
- **Saves as entities.** Each processor would need a second query to see them, and every save would be hashed every tick.
- **Payloads as reflected values** (registered types written by the scene writer). This gives exact RON, but every saved struct would have to be registered, and save compatibility would be tied to type migration.

## References
- Epic's public documentation for `USaveGame`, `UGameplayStatics` (`SaveGameToSlot`, `LoadGameFromSlot`, `AsyncSaveGameToSlot`, `AsyncLoadGameFromSlot`, `DoesSaveGameExist`, `DeleteGameInSlot`) and `UGameUserSettings`.
- Godot's class reference for `FileAccess`, `DirAccess`, `ConfigFile`, `JSON`, `ResourceSaver` and `ResourceLoader`, and its "Data paths" page (`user://`).
- The XDG Base Directory Specification.

No engine source was read.
