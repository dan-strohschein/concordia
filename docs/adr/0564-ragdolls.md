# ADR-0564: Ragdolls, hit reactions and lost limbs
- Status: Proposed (M24 24.4, the author's decisions 2026-12-30)
- Date: 2026-12-30
- Builds on: ADR-0183 (garments are presentation), ADR-0262 (`PresentedPose`), ADR-0462 (prediction), ADR-0563 (joints)

## Context
Characters should collapse, be knocked down and get up, flinch where they are hit, and lose limbs. The author wants fallen bodies to look right without affecting play. Gameplay physics is hashed, replayed and owned by the server, and clients never step it.

## Decision
1. **State is simulated; motion is presentation.** Whether a character is dead, down or rising, and which limbs it lost, is hashed and replicated. How its body falls is not.
2. **Ragdolls live in a second Jolt world**, the effects world, which borrows nearby solids from the game's physics and never writes back.
3. **Only props marked `cosmetic` move** when a ragdoll touches them.
4. **The server's capsule decides where a character gets up.** The ragdoll is pulled toward it.
5. **Bodies settle, freeze and are capped.** The corpse limit is simulation state, so every machine fades the same bodies.
6. **Flinches are motors toward the animation** on the parts near the hit.
7. **Limbs are split ahead of time**, by a tool, and can be turned off.

## Alternatives
- **Ragdolls in the game's physics:** consistent, but every limb would be hashed and sent. Kept as a backlog item for ragdolls a game marks as real.
- **Cutting meshes during play:** any cut anywhere, but slow, and it fails on open meshes at the worst moment.

## Consequences
- Bodies may lie slightly differently on each player's screen.
- Attachments and garments must follow `PresentedPose`.
- Game props that should tumble under bodies must be marked cosmetic, and then can't affect play.
