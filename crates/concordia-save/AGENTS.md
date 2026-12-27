# concordia-save: agent guide

## Purpose
Save games and user settings (M21 21.26, ADR-0445), after Unreal's `USaveGame` / `UGameplayStatics::SaveGameToSlot` family and `UGameUserSettings`: the per-user folder, slot files written atomically, persisted settings, and each play world's save cache (seeded once) and the handler that writes script saves out.

## Public entry points
- `UserFolder` (`at`, `dev(project)` = `<project>/.concordia/user`, `for_game(game_id, &PlatformEnv)`, `root`, `saves(user)`), `PlatformEnv` (`current`), `Os`
- `SaveStore` (`apply` (a `SaveOp`: the one path script commands and the Engine API share), `write`, `read`, `exists`, `delete`, `list`, `users`, `snapshot`, `slot_path`, `read_settings`, `write_settings`, `settings_path`), `SLOT_EXTENSION` (`.sav.ron`), `SETTINGS_FILE` (`settings.ron`)
- `SaveDocument`, `encode_save`, `decode_save`, `SAVE_VERSION` (1)
- `PlaySaves` (`seed`; implements `concordia_script::SaveHandler`), `SNAPSHOT_SOURCE` (`save:snapshot`), `SavesModule` (`[saves]`; `register_types`: `SaveCache`, `UserSettings`), `SEED_SYSTEM` (`saves.seed`)
- Re-exported from `concordia-script-protocol::save`: `SaveCache`, `UserSlots`, `SaveData`, `SaveFormat`, `UserSettings`, `WindowMode`, `check_slot`
- `SaveError` (`Invalid`, `Io`, `Corrupt`, `NoUserFolder`)
- M19 19.6, the Engine API (`src/methods.rs`, served by `SavesModule`): `save.write` (`text` for Json/Ron/Text, `base64` for Bytes), `save.read`, `save.list`, `save.delete`, `settings.get` (saved and applied) and `settings.set` (`apply` default true). Writes need an actor (logged), are checked as `SaveOp`s, go through `SaveStore::apply`, and reach a live, seeded, non-replay play world's `PlaySaveCache`; `settings.set` applies through `concordia_script::apply_settings` (the play world's `AppliedSettings`). Engine API writes are not recorded in replays.
- M21 21.35: `carry_level` keeps the seeded `PlaySaveCache` across a level travel, so the folder isn't read again.

## Invariants
- Every write (slot or settings) goes through `concordia_core::fs::write_atomically`: a crash keeps the old file whole. `list` skips temp files and anything that isn't `<valid slot>.sav.ron`.
- Slot names and game ids pass `check_name` (1 to 64 of `A-Z a-z 0-9 _ - .`, no leading dot), so nothing escapes the folder. Payloads pass `SaveData::check` (16 MiB, UTF-8 text, JSON parses); settings pass `UserSettings::check` on write and on read.
- A slot file is canonical RON `(data, format, version)`; text payloads are kept as a string, bytes as base64. A newer version is refused, not guessed.
- Missing settings fields take their defaults; no settings file reads as `UserSettings::default()` and writes nothing.
- In a play world, `saves.seed` (first in `PrePhysics`) seeds `concordia_script::PlaySaveCache` on the first tick: live from `SaveStore::snapshot` (unreadable saves left out and logged; a bad settings file reads as the defaults), logged once in `ExternalInputs` as `save:snapshot` (the cache's JSON); in playback from that record, never from the folder. Scripts read the cache synchronously; their writes change it in `concordia-script`, then `PlaySaves::apply` writes the files (nothing in playback). A failed file write is logged; the cache keeps the write.

## How to test
`cargo nextest run -p concordia-save` (`tests/store.rs`: formats, atomic writes, listing, names, settings, folders; `tests/play.rs`: seeding live and played back, writes, unreadable saves; `tests/methods.rs`: the Engine API methods). The script path end to end: `cargo nextest run -p concordia-app -E 'test(/save_guest/)'` (needs `just wasm` for `save_guest.wasm`).

## Common tasks
- **A new setting:** add the field to `UserSettings` (protocol crate) with its default and range in `check`; old files read it as the default.
- **A new save op:** add it to `SaveOp` (protocol: `check`, `name`, `SaveCache::apply`, the codec's tag), the WIT `save` interface, the guest's `ctx/save.rs` and `wasm_save.rs`, the WASM host's `save.rs`, then write it in `PlaySaves::write`. A new read needs only a `SaveCache` method and a `RunCtx` call.

## Don'ts
- Don't read or write the folder from a replay; answers come from `ExternalInputs`.
- Don't write without `write_atomically`.
- Don't accept a path from a script except a checked user-folder path (`check_user_path`; writes only under `reports/`, `check_report_path`); otherwise only slot names.

## References
- Epic's public documentation: `USaveGame`; `UGameplayStatics::SaveGameToSlot`, `LoadGameFromSlot`, `AsyncSaveGameToSlot`, `AsyncLoadGameFromSlot`, `DoesSaveGameExist`, `DeleteGameInSlot` (slots and user index); `UGameUserSettings` (`SaveSettings`, `LoadSettings`, `ValidateSettings`, window mode, resolution, vsync, frame-rate limit, resolution scale, overall scalability). Concepts only; no engine source.
- Godot's class reference: `FileAccess`, `DirAccess`, `ConfigFile`, `JSON`, `ResourceSaver`, `ResourceLoader`, and "Data paths" (`user://`). No Godot source.
- The XDG Base Directory Specification (`XDG_DATA_HOME`); Apple's and Microsoft's public notes on Application Support and `%APPDATA%`.
- M21 21.35 (ADR-0450): Epic's public docs on `UGameplayStatics::OpenLevel` and travel URLs (`ParseOption`, `HasOption`, `GetIntOption`), `UGameInstance` and `UGameInstanceSubsystem` lifetime, Level Streaming (`LoadStreamLevel`, `UnloadStreamLevel`) and the `PreLoadMap`/`PostLoadMapWithWorld` delegates; Godot's `SceneTree` class reference. No engine source was read.
- M21 21.58 (ADR-0493): Epic's public docs on `FPaths::ProjectSavedDir`, `FPlatformProcess::UserDir`, `IPlatformFile` (`CreateDirectoryTree`, `CopyFile`, `IterateDirectory`) and `FFileHelper::SaveStringToFile`; Godot's `DirAccess`/`FileAccess` class reference. Report writes (`SaveStore::apply_report`, `write_report`, `user_path`, `files`) go only under `reports/` by checked relative paths, never through links; the snapshot lists the folder (`SaveCache.files`); captures are queued as `PendingCaptures` for the app's `ReportsModule`. Tests: `tests/reports.rs`.

## Status
M21 21.26 (2026-12-12): built. M19 19.6 (2026-12-26): the Engine API methods. Settings applied to the window (19.1b) and renderer (21.33); vsync and the mixer's volume are not applied yet.

## Engineering rules
These apply to every change, by humans and agents alike.
1. **TDD on every phase.** Write the tests first, see them fail, implement, then refactor.
2. **SOLID.** Depend on abstractions at crate boundaries; extend through traits rather than by editing callers.
3. **No duplicate functionality.** Before writing any implementation, search for existing functionality (grep, `cargo doc`, crate `AGENTS.md` files). Extend or refactor what exists; never write a parallel version.
4. **Single responsibility at every level:** function, type, module and crate.
5. **Small functions** that do one thing.
6. **Validate parameters.** Every function checks its inputs:
   - Rust: encode invariants in types (newtypes, enums, `NonZero*`); validate at boundaries and return `Result` with a descriptive error; use `debug_assert!` for internal invariants. Public APIs never panic on bad input.
   - TypeScript: strict types, plus runtime validation at API and IPC boundaries.
7. **Short comments.** One-line doc comments on public items; no essays, and no comments that restate the code.
8. **Idiomatic code.**
   - Rust: follow the Rust API Guidelines and keep it clippy-clean; `thiserror` in libraries, `anyhow` only in binaries and tests.
   - Editor UI: idiomatic React and TypeScript, with function components, hooks, strict mode, ESLint and Prettier.
