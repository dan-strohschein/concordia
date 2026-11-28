# ADR-0183: Determinism contract for GPU cloth
- Status: Accepted (M8 8.8, 2026-11-28; plan question Q4, approved by the author 2026-11-27)
- Date: 2026-11-28
- Builds on: ADR-0182 (the cloth solver), ADR-0072 (replay and world hashes)

## Context
Gameplay must be deterministic and replayable. GPU float results differ across vendors and drivers, and parallel reductions or float atomics reorder sums. Garments are visual.

## Decision
1. **Cloth is cosmetic by default.** Garment state is presentation: it is never part of the world hash, never read by gameplay, and replays don't record it.
2. **The CPU solver is the reference.** It runs constraints in a fixed order and is bitwise repeatable on one platform (pinned by a test).
3. **The GPU solver has a deterministic mode:**
   - constraints grouped by a fixed graph colouring, run group by group;
   - no float atomics;
   - fixed dispatch sizes.

   On one machine and driver it repeats bit for bit. Across GPUs it matches the CPU reference within a tolerance, never bitwise.
4. **Tests:**
   - `gpu_matches_cpu_reference_within_tolerance` (skipped without a GPU unless `CONCORDIA_REQUIRE_GPU=1`);
   - the deterministic mode repeats bitwise on one device.
5. **Gameplay-relevant destruction stays on Jolt on the CPU** (8.3). GPU-only cosmetic debris is in the backlog.

## Consequences
- Goldens of cloth use the deterministic mode and a FLIP tolerance, like other GPU goldens.
- As built (8.8b): the CPU reference also runs colour by colour, so the CPU and GPU do the same operations in the same order and differ only by rounding. Moving cloth amplifies rounding, so the tolerance is 1 mm, or 4× the CPU's own drift from a one-ulp nudge when that is larger.
- Anything that wants cloth to affect gameplay (for example a cape caught on a hook) must run the CPU solver and opt into hashing. That is out of M8's scope.
