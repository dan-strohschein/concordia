# ADR-0560: Advanced Capabilities milestone (M24)
- Status: Proposed (the author's decision, 2026-12-30)
- Date: 2026-12-30
- Builds on: ADR-0450 (level travel and streaming), ADR-0520 (cinematics architecture), ADR-0074 (animation runtime)

## Context
The README's comparison table marks features as planned that no milestone held. Gaussian splats were in no plan at all, and ragdolls had no entry of their own. World partition and terrain were backlog lines. Morph targets and lip sync were inside M25a, although games need them outside cutscenes.

## Decision
1. **A new milestone, M24**, holds morph targets, facial animation and lip sync, ragdolls, terrain, world partition and Gaussian splats.
2. **Morph targets and lip sync move out of M25a.** M25a's phases 25a.5 and 25a.6 become 24a.1 and 24a.2. M25a keeps dialogue lines, subtitles and the cinematic tracks that play them.
3. **M24 runs before M25**, which depends on its faces. M14 stays last.
4. **World partition extends level streaming** (ADR-0450). There is no second streaming path.
5. **Splats carry their captured light.** Game objects shade them and lamps brighten them roughly (ADR-0567), with no full relighting.
6. **M24 has three lettered parts** (the author, 2026-12-30), each with its own plan and gate: M24a characters, M24b worlds and M24c splats, in that order. They can overlap, and they share this ADR block.

## Consequences
- M25a gets shorter, and M25 waits for 24a.1 and 24a.2 but not for the rest of M24.
- Joints enter the physics crate, which has none today. Vehicles can build on them later.
- Merged far meshes (HLOD) come in with world partition (ADR-0566).
- Vehicles, motion matching, foliage, water, terrain brushes, ragdolls that affect play and large-world coordinates stay in the backlog.
