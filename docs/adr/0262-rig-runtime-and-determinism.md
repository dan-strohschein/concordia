# ADR-0262: Rig runtime integration and determinism
- Status: Proposed (M12; decisions R1–R4 approved by the author 2026-12-02; filled in by 12.6a, 12.6b and 12.8)
- Date: 2026-12-02
- Builds on: ADR-0016 (M12), ADR-0074 (one pose per character, sampled in `FrameEnd`), ADR-0063 (presentation state), ADR-0072 (replay fingerprints), ADR-0062 (named access)

## Context
The outline asked M2 2.4 for a `PoseProcessor` seam and a render pose, and planned Simulation rigs in `PostPhysics`. As built, `anim.sample` writes the hashed `Pose` in `FrameEnd`, the renderer skins that `Pose`, and the edit world has no poses.

## Decision
1. **The seam is schedule order (R1).** Simulation rigs run as `rig.solve` in `FrameEnd`, after `anim.sample` and before `anim.attach`, and write `Pose`. No `PoseProcessor` trait: Terra's ordering is the abstraction, and `concordia-anim` never depends on `concordia-rig`.
2. **`PresentedPose` (R2)**, a presentation-only component in `concordia-anim`. Presentation rigs write it in `Presentation`; the renderer skins it in place of `Pose` when present. ADR-0063's schedule check stops simulation processors from reading it, and it is never hashed.
3. **Edit-world poses through a `PoseSource` trait (R3)** in `concordia-anim`, which the renderer asks for edit views and the rig module implements. Nothing is journaled or hashed.
4. **Document edits reuse M4's `EditOp::Document` (R4)**: no second mechanism and no ADR-0263. M12 adds re-import on undo and redo, all-or-nothing revert of mixed transactions, and both hashes in `TxnConflict`'s data.
5. **Replay:** the `rig` module's `fingerprints` report BLAKE3 of each Simulation rig definition and each custom unit (ADR-0260 item 4).
6. **Default mode is Presentation** (OQ5); Simulation is opt-in for rigs gameplay reads.

## Consequences
To be completed by 12.6b. 12.8's consequences are in the addendum below: modules that derive state from project documents implement `documents_changed` instead of special-casing undo.

## Addendum: document edits as built (12.8, item 4)
M12 reuses M4 4.10c's `EditOp::Document { path, before, after }` (full texts, byte-exact undo). 12.8 fixed three gaps:
- **All or nothing.** Undo, redo and abort apply their ops through one run that, when an op is refused, applies the inverses of the ops it already applied and returns the error. A refused undo or redo leaves the transaction on its stack; a refused abort leaves it open and whole, still held by its session (the timeout retries it a timeout later). Only a failure while putting things back is reported as inconsistent.
- **Undo and redo re-import.** `CommandLog` records which documents each apply, undo, redo or abort wrote, and by whom (`take_changed_documents`). The engine hands them to every module's new `EngineModule::documents_changed` hook: after `Engine::write_text` (so `graph.apply` reports its reload) and after every call, poll and session close. The assets module re-imports them and their dependents (`AssetDb::on_files_changed`, as the watcher does); the scripts module reloads a changed graph file's module when it checks clean. So a commit, undo, redo or abort all follow the same path, for every document kind, without a module special-casing undo.
- **Conflicts name both hashes.** A file that no longer holds the text an op expects is `TxnConflict` (−32005) with `error.data` `{path, expected, found}`: BLAKE3 hex of the expected text and of what is on disk (`null`: absent). No new error code.

History survives reopening: the journal carries both texts, `CommandLog::resume` restores the stacks when the scene hash matches, and each document op checks its file's text when it is undone or redone, so a file changed while the engine was closed refuses that step with the conflict above instead of being overwritten. Replay (`replay_journal`) still skips document ops: it rebuilds the world, and the files already hold their final text.

## Addendum: items 1–3 as built (12.6a, 2026-12-02)
- **Item 1, the order:** `concordia-anim` exports `SAMPLE` (`anim.sample`) and `ATTACH` (`anim.attach`), and its `AGENTS.md` states the contract: a pose processor runs in `FrameEnd`, `.after(SAMPLE).before(ATTACH)`, and writes `Pose`. A test-only processor ordered that way moves bone attachments the same tick; ordered after `anim.attach`, attachments see the pose before it. Nothing else was added.
- **Item 2, `PresentedPose`:** a component in `concordia-anim` shaped like `Pose` (`bones`), presentation-only twice over: by its type (`#[reflect(presentation)]`, so any world that holds one leaves it out of the hash) and by `AnimModule`, which declares it in every play world (`register_presentation`), so a simulation processor that reads it is refused even before one exists. The renderer skins an entity's `PresentedPose` in place of its `Pose` and interpolates it between ticks the same way (it rides in the same `PoseView`). Attachments and `anim.inspect` keep reading `Pose`: an attachment on a bone a presentation rig moves follows that move only on screen.
- **Item 3, `PoseSource`:** a trait in `concordia-anim`, `pose(&World, EntityId) -> Option<SourcedPose { skeleton, pose }>` plus `generation()`. The source carries the skeleton because the edit world has no `AnimLibrary`. A module provides one through `RenderModule::with_pose_source` (`PoseSources`: first answer wins), the same constructor injection as `with_vfx_telemetry`; the app wires the rig module's source in 12.6b. The renderer asks only for edit-world views (`capture.screenshot` and the viewport, with their selection boxes and skeleton overlays; `viewport.pick` and `viewport.drop` test bind-mesh bounds, so poses never reach them), and only for characters the world doesn't pose itself. A new `generation` re-extracts the whole edit world, for answers that change without a world change (a skeleton finishing loading). Without a source, edit views are byte-identical to before (tested against the same meshes without `Skinned`).
- An edit-world resource was rejected for item 3: play worlds are clones of the edit world (the resource would leak into play), and `scene.new`/`scene.open` replace the edit world (it would be lost). An `EngineModule` hook was rejected because `concordia-api` can't name an anim trait.

## Alternatives considered
- A `PoseProcessor` trait in `concordia-anim`: a second ordering mechanism beside Terra's.
- Simulation rigs in `PostPhysics`: there is no sampled pose yet at that point.
- Making `AnimLibrary` exist in the edit world: puts play-time loading into edit views.
