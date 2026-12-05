# ADR-0344: Motion blur
- Status: Proposed (M16 16.0, approved by the author 2026-12-04; completed by step 16.5)
- Date: 2026-12-04
- Builds on and amends: ADR-0018 (M16's stack order)

## Context
Motion vectors exist (`Rg16Float`, internal size, camera, objects and skinning). Particles and the grid write zero motion. ADR-0018 grouped motion blur with bloom and DoF without fixing its place against the resolve.

## Decision
1. Motion blur follows McGuire et al. 2012: tile max velocity, neighbour max, and a reconstruction filter.
2. It runs **after the temporal resolve and before bloom**, at output size, reading internal-size motion and depth. Bloom then reads the blurred image, so the two agree.
3. Settings: `motion_blur` on `Camera`, with a shutter angle (Unreal's Amount 0.5 = 180°) and a maximum blur as a percentage of the screen width.
4. Particles are not blurred (they write zero motion): by design. Particle motion vectors go to the backlog.

## Consequences
- A still frame, and motion blur off, are bit for bit.
- Blur is tested against the flicker bound while the camera strafes.

## Alternatives considered
- **Before the resolve:** TAA's history would smear the blur again and the jitter would show in it.
- **After bloom:** blur and bloom would disagree on bright moving edges.
