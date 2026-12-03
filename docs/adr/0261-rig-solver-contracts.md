# ADR-0261: Rig solver contracts
- Status: Accepted (M12 done, 2026-12-03); was Proposed (M12; filled in by 12.3, 12.4a and 12.4b)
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
Tolerances, caps and fallbacks as built: 12.4a and 12.4b add theirs below.

### IK (12.3, `concordia-rig::solve::ik`)
- **Shapes.** `two_bone(root, mid, tip, target, pole, max_stretch)` takes three `ChainJoint`s (world position and rotation) and returns `TwoBoneResult` (three rotations, the mid and tip positions, `stretch`, `reach_error`, `degenerate`). `fabrik` and `ccd` solve a `&mut [ChainJoint]` in place and return `ChainResult { iterations, reach_error, converged, degenerate }`. Bone lengths never change, except under two-bone stretch, which scales both bones. Two-bone and CCD rotate joints and carry the positions with them; FABRIK writes its solved positions and, for each bone, the shortest-arc rotation that carries the input bone onto them, so its `reach_error` is exactly the distance its stopping test measured (12.3b).
- **Validation (errors, never panics):** every position and rotation finite; rotations of length 1 ± 1e-3; chains of 2..=64 joints (`MAX_CHAIN_JOINTS`, the stack scratch space, so solving never allocates); `tolerance` finite and > 0; `max_iterations` a `NonZeroU32`; limits empty or one per joint, `max_bend` in 0..=π and `damping` in 1e-6..=π; `max_stretch` finite and ≥ 1 (1 = no stretch). A refused call leaves the chain untouched.
- **Stopping.** The iterative solvers check the tip before each iteration: a tip already within `tolerance` returns 0 iterations and an unchanged chain. They stop when the tip is within `tolerance` or after `max_iterations`. A CCD iteration is one sweep from the joint nearest the tip to the root. FABRIK straightens the chain toward a target at or beyond its total length in a single pass, reported as 1 iteration.
- **Limits.** `JointLimit::max_bend` is a cone on bone `i` about its parent bone's direction; bone 0's cone is about its own input direction. FABRIK clamps in every backward pass, so its result meets the limits; CCD shortens a joint's step by bisection (20 halvings) to where it meets the cone, so a step never moves the tip away from the target. A bone outside its cone (an input pose past its limit, or rounding at the boundary) first turns back to its nearest point on the cone, then takes the shortened step (12.3b: projecting the step's end instead could jump across the cone and move the tip away). `damping` caps each CCD joint step's angle; FABRIK ignores it. The cone test allows 1e-5 rad for rounding.
- **Fallbacks (reported as `degenerate`, never NaN).** Lengths under 1e-6 count as zero.
  - Two-bone, target at the root: aim along the chain's current root-to-tip direction (then root-to-mid, then +Y).
  - Two-bone, pole on the root-target line: bend toward the chain's current bend; a straight chain bends toward a fixed perpendicular of the axis (`any_orthonormal_vector`).
  - Two-bone, a zero-length bone: the other bone aims straight at the target; both zero: nothing moves.
  - Two-bone, a target inside the inner radius |l1 − l2|: the chain folds as far as it can (not reported: a valid pose).
  - FABRIK, zero-length bones: they keep a zero length and take their parent's rotation change.
  - CCD, the tip or the target on a joint: that joint step is skipped.
- **Twist.** Two-bone's root rotation carries the old bend plane onto the new one, so the joint's bend axis follows the pole; the mid joint then bends about that plane's normal, and the tip keeps its rotation relative to the mid joint. FABRIK's rotations change by the shortest arc per bone, so it adds no twist. CCD rotates each joint about the axis between tip and target.
- **Convergence.** FABRIK converges linearly at a rate the pose sets, with no fixed bound: over 40,000 random reachable targets (3–11 bones of 0.3–1.2, tolerance 1e-3, a float64 reference), 99% took ≤ 16 iterations, 99.9% ≤ 66 and the worst 1,083, when the chain must fold back past its root. Its reach error has never increased between iterations in any test. A unit with a small cap leaves the rest in `reach_error`.
- **Determinism.** No time-based exits, no hashing, no threads: equal inputs give bit-equal outputs (`solvers_are_deterministic`).

### Orientation (12.4a, `concordia-rig::solve::orient`)
Closed form, no iteration.
- The cone limit uses the clamp shared with the IK joint limits (`solve/cone.rs`). It measures from the end bone's current aim with 1e-5 rad slack, and a target straight behind turns about the end bone's up.
- `swing_twist` returns canonical parts (w ≥ 0).
- Bad configuration is an `OrientError`, never a fallback: non-finite inputs, zero-length axes or quaternions (≤ 1e-6), aim and up axes parallel (sine < 1e-4), weights negative, non-finite, mis-counted or summing to zero, limits outside [0, 180]°, a constraint weight outside [0, 1], a zero driver scale. An error leaves `look_at`'s chain untouched.
- Degenerate geometry has a fallback, reported as `Degenerate`: a target at the bone (≤ 1e-6) keeps the rotation (`TargetAtBone`); an up target on the aim line takes the shortest arc from the current rotation (`UpAlongAim`); a 180° swing has an identity twist.
- Accuracy: aim error ≤ 1e-5 rad; swing-twist and limits match the float64 Python reference within 1e-5 rad; shares compose to the whole rotation.
- No NaN: quaternions and directions are rescaled by their largest component before normalizing, so finite inputs never overflow (proptest over NaN, ±∞, 0, 1e30, `f32::MAX` and subnormals).

### Units and stats (12.4b, `concordia-rig::unit`)
Every IK, orientation, constraint and ground-probe unit is a plain `RigUnit`, built by `unit::instantiate` like the core and math units; each calls the solver above and never re-implements it.
- **Spaces.** Units read and write component space, like every wire (ADR-0260). `GroundProbe` casts its component-space ray through the frame's world transform and returns the hit in component space.
- **Writes.** IK and orientation units write local rotations only: each chain bone is turned to its solved component rotation, root first, and children follow. Two-bone stretch alone also moves the mid and tip bones. Constraints write their own channels through `SetBone`'s component path. A weight between 0 and 1 blends each bone's local transform from the input to the solved one with `concordia_anim::blend_transform`; weight 0 writes nothing, so the pose stays bit-identical.
- **Chains** are checked at compile (`RigError::BadUnit`): each bone below the one before, at most 64 bones, weights summing above zero, and aim and up axes that aren't parallel.
- **Defaults.** `max_iterations` defaults to 16 for FABRIK and CCD (99% of 12.3b's random reachable targets converged within 16); what remains shows in `reach_error`. Closed-form units report 0 iterations. "Converged" means within the unit's tolerance: the FABRIK and CCD `tolerance`, 1e-4 m for two-bone, and 1e-4 rad for aim and look-at, measured after the write.
- **Stats.** Each solver unit records one `SolverStats { unit, iterations, reach_error, converged, degenerate, clamped }` per run, even at weight 0 and even when the solver refuses its inputs. A refusal writes nothing and is reported as `degenerate`. `reach_error` is metres for IK, radians for aim and look-at (the aim axis against the target, after the write), and 0 for limits, distribution and constraints. It is never NaN: a non-finite value is recorded as `f32::MAX`. `ik_iterations` sums the iterations.
- **Offsets.** `maintain_offset` captures the offset at bind. `RigProgram::frame` runs one forward pass over a copy of the new frame (rest pose, initial controls) and keeps only the offsets that pass captured, so at bind each constraint leaves the pose as it is. A constraint that the pass doesn't reach captures its offset on its first run.
- **LimitRotation** limits the bone's local rotation relative to its rest rotation. The twist axis is the direction to the bone's first child at rest, or +Y for a leaf.
- **DistributeRotation and LookAt** turn bone `i` by the shares of bones `0..=i` in component space, so the tip takes the whole rotation.
- **GroundProbe (R11)** queries a `world::RigWorld` (`raycast(from, dir, max) -> Option<Hit>`), which the frame holds as `Option<Arc<dyn RigWorld>>` (`RigFrame::set_rig_world`). With no world, there is no hit, and the position and normal are zero. `world::PhysicsRigWorld` adapts `concordia_physics::PhysicsQueries` behind the default `physics` feature.
