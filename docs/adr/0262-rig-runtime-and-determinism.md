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
To be completed by 12.6a, 12.6b and 12.8.

## Alternatives considered
- A `PoseProcessor` trait in `concordia-anim`: a second ordering mechanism beside Terra's.
- Simulation rigs in `PostPhysics`: there is no sampled pose yet at that point.
- Making `AnimLibrary` exist in the edit world: puts play-time loading into edit views.
