# concordia-command: agent guide

## Purpose
The single path for mutating an edit world. Every change is an `EditOp` (data, not closures) applied inside an attributed, atomic transaction with linear undo/redo, and recorded in an append-only JSON Lines journal that can be replayed and resumed.

## Public entry points
- `CommandLog` (`begin`, `apply`, `commit`, `abort`, `apply_one`, `undo`, `undo_to`, `redo`, `record_save`, `history`, `resume`, `attach_journal`)
- `EditOp` (`Spawn`, `Despawn`, `SetComponent`, `RemoveComponent`, `MigrateType`, `Document`, `File`, `Opaque`) and `AppliedOp`
- Opaque components (M6 6.5a, ADR-0142): `EditOp::Opaque { id, component, value }` stores or clears a missing plugin's component in the world's `OpaqueTable` (re-exported from Terra); it is refused for a missing entity or a registered component, and `Despawn`'s inverse restores the entity's opaque entries.
- Applying, undoing, redoing and replaying take `&mut TypeRegistry` (2.6d): a `MigrateType` op registers the script type's new version, converts every stored value through reflect `migrate`, and its inverse (remove the component, return to the previous version, set every previous value) restores the exact previous version and values
- `Actor` (`<human|agent|system|tool|script|plugin|player>:<name>[#n]`, reflected as a string with `ACTOR_PATTERN`) and `Author` (actor + session). `plugin:<id>` names an Evolve plugin by its id (`plugin:acme.hello`); the grammar is the same for every kind (M6 6.2a, ADR-0011)
- `Journal` (`open`, `load`, `append`), `JournalEntry`, `Event`, `replay_journal`
- Play-session commands (M21 21.8, ADR-0440; `play.rs`): `PlayOp<T>` (data applied to state a play world owns, e.g. its transient assets; `apply(target, stamp)`, unchanged on error), `PlayLog<O>` (`apply(target, actor, tick, op)`: an applied op takes the next `seq` and is recorded as a `PlayEntry { stamp: PlayStamp { seq, tick, actor }, op }`; `set_recording(false)` keeps only the order, for content regenerated on replay; `entries`, `applied`, `replay(entries, target)` → `PlayReplayError`). Never the edit world or its journal.
- `Record` (`Yes`, `No`; `From<bool>`) and `PlayLog::apply_as(target, actor, tick, op, record)` (M21 21.9): one op recorded or only ordered; `apply` is `apply_as(.., Record::Yes)`.
- `CommandError`, `History`, `HistoryEntry`

## Invariants
- Nothing outside `CommandLog` mutates an edit world (the Engine API, CLI and editor all go through it).
- Ops apply immediately (reads inside a transaction see its writes); each op is atomic, and its inverse is computed at apply time.
- A failing op rolls back its whole transaction. In an explicit transaction this records an `abort` with reason `op_failed`; an implicit single-op transaction that fails records nothing.
- A commit, undo or redo is journaled before it counts: if the journal write fails, the world is rolled back.
- Empty commits are not recorded.
- `plugin:<id>` actors are recorded only by the plugin host (in-process `Engine::call` or `CommandLog`); the Engine API wire (`Engine::handle_jsonrpc`) and MCP refuse them from clients with `ActorMalformed`, so no client can impersonate a plugin.
- `player:<n>` actors (M22 22.2b) are recorded only by the server's RPC dispatch (`concordia-net-engine::rpc`, which applies a validated server RPC as a `PlayOp` through a `PlayLog` under `Actor::player(n)`); the Engine API wire and MCP refuse them from clients with `ActorMalformed` (`refuse_plugin_actor` covers both reserved kinds), and `concordia-mcp` refuses `--actor player:<n>` at start.
- Undo and redo are rejected while a transaction is open; any actor may undo, and the undo is attributed to that actor. `undo_to` is a run of ordinary undos (one journal entry each).
- `HistoryEntry` carries the journal time and the entities a commit touched (undo/redo rows copy their target's); nothing new is journaled for them.
- The journal is append-only JSONL with `v: 1`; `seq` increases by 1 across restarts; `ts_ms` is audit-only and never read by replay.

- The edit world never holds a transient asset reference (M21 21.8): `Spawn` and `SetComponent` values naming one (`concordia_core::transient::find_transient`) are refused with `EcsError::InvalidValue` naming the component, pointer and reference.

## Journal format
Path: `<project>/.concordia/journal/<scene-id>.cmdlog.jsonl`. One object per line:
- common: `v`, `seq`, `kind`, `session?`, `ts_ms`
- `commit`: `txn`, `actor`, `label`, `ops: [{op, inverse}]`, `hash_before`, `hash_after`
- `undo` / `redo`: `target`, `actor`, `hash_after`
- `abort`: `txn`, `actor`, `label`, `reason`
- `save`: `actor`, `path`, `hash`

A truncated last line (crash mid-write) is reported as `JournalWarning::TruncatedTail` and cut on the next `Journal::open`; any other bad line is an error. Several `Journal`s may hold one file (two engines with the same scene open, e.g. parallel test processes on one example project): the file is opened in append mode and `open`'s recovery and every write take an exclusive file lock, so lines from different writers never overwrite or split each other (they interleave whole). `CommandLog::resume` restores the undo/redo stacks only when the journal's last recorded hash equals the loaded scene's hash; otherwise history is `Stale` and only new changes can be undone.

## Documents (M4 4.10c)
`EditOp::Document { path, before, after }` changes a project text file with full texts (byte-exact undo; refused if the file no longer holds `before`). The log needs `attach_documents` (the engine attaches the project folder); replay skips document ops. `EditOp::File { path, before, after }` does the same for binary files by content hash (`bytes_hash`): the bytes live in the blob store (`Documents::put_blob`/`get_blob`; `ProjectDocuments` keeps them in `.concordia/ddc`), so imports can copy assets undoably (M5 5.1).
M12 12.8: undo, redo and abort are all or nothing (a refused op puts back what the run already applied; a refused undo/redo stays on its stack, a refused abort stays open and whole). A file that no longer holds `before` gives `CommandError::Document` with `conflict: Some(DocumentConflict { expected, found })` (BLAKE3 hex via `text_hash`; `None`: absent). `take_changed_documents` returns the paths each apply, undo, redo or abort wrote, with the actor, for the engine to re-import (ADR-0262 addendum). Document history survives reopening: each op checks its file when undone or redone.

## How to test
`cargo nextest run -p concordia-command`

## Common tasks
- **Add a new `EditOp`:** add the variant (doc-commented) in `src/op.rs`; implement it and its inverse in `src/apply.rs` so that a failure leaves the world unchanged; add a test that applies, undoes and redoes it, and extend the proptest in `tests/undo_redo.rs`; check `tests/replay.rs` still passes; update the journal snapshot if the format changes.
- **Record a new audit event:** add an `Event` variant, a `HistoryEntry` mapping in `summarize`, and its handling in `rebuild_stacks` and `replay_journal`.

## Don'ts
- Don't mutate a `World` directly from engine services; build an `EditOp`.
- Don't put closures or Rust-only types in ops; ops must round-trip through JSON.
- Don't read `ts_ms` in logic.

## References
- Gamma, Helm, Johnson & Vlissides, *Design Patterns*, "Command"; Robert Nystrom, *Game Programming Patterns*, "Command".
- Write-ahead logging concepts (database literature); JSON Lines (jsonlines.org).

## Status
M0 phase 0.4 complete; M2 phase 2.6d added `MigrateType` (ADR-0061). M5 5.1 added `EditOp::File` and the blob store (`tests/file.rs`).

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
