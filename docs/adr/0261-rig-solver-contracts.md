# ADR-0261: Rig solver contracts
- Status: Proposed (M12; filled in by 12.3, 12.4a and 12.4b)
- Date: 2026-12-02
- Builds on: ADR-0016 (M12), ADR-0063 (determinism), ADR-0260

## Context
Rig units call pure solvers: two-bone, FABRIK and CCD IK, aim, look-at and swing-twist limits. Agents read their results as numbers, and Simulation rigs are hashed, so each solver needs a fixed contract.

## Decision
1. **Pure functions** in `concordia-rig::solve`, deterministic for equal inputs, with no time-based exits.
2. **Iterative solvers** stop at `tolerance` or `max_iterations`, whichever comes first, and report the iteration count and reach error in `RigStats`.
3. **Degenerate inputs** (a target at the root, a pole on the chain's line, zero lengths) have defined fallbacks and never produce NaN; they are reported, never hidden.
4. **References:** Aristidou and Lasenby (FABRIK, 2011); Wang and Chen (CCD, 1991); Lander (Game Developer, 1998); Dobrowolski (swing-twist, 2015). No Unreal source.

## Consequences
Tolerances, caps and fallbacks as built: to be completed by 12.3, 12.4a and 12.4b.
