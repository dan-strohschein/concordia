# ADR-0200: Photon's architecture
- Status: Accepted in part (M9 9.3a, 2026-11-29: where the code lives); the tracer chain, final gather and tiers are added as 9.5–9.9 decide them
- Date: 2026-11-29
- Builds on: ADR-0013 (M9), ADR-0104 (probe GI and the technique seam), ADR-0201 (mesh distance fields), ADR-0202 (the surface cache)

## Context
Photon is the second diffuse-GI technique behind `concordia-render`'s `gi::Technique` seam (9.0b2), after probes. It has GPU passes (clipmap composition, card capture and lighting, tracing, final gather) and CPU parts (distance-field builds, card placement, atlas allocation, update scheduling). The renderer can't depend on a crate that depends on it, and the CPU parts must be testable without a device.

## Decision
1. **Distance fields** are `concordia-sdf` (ADR-0201): renderer-free, used by Photon and anything else that traces.
2. **`concordia-photon` holds Photon's renderer-free parts**: card placement, the atlas, the capture budget, and later the other passes' CPU models and schedulers. It depends on `concordia-bvh` and `concordia-core`, never on the renderer or the RHI.
3. **The passes live in `concordia-render`** (a `gi::photon` module), which owns the frame graph, pipelines and shaders, and implements the crate-internal `Technique` with them, using `concordia-photon` and `concordia-sdf`. `technique_for` gains `photon` when it works (9.6).
4. The scene representation, tracer chain, final gather and tiers follow the M9 plan (P1–P12); this ADR is extended as each is built.

## Consequences
- No dependency cycle: `concordia-render` → `concordia-photon`, `concordia-sdf` → `concordia-bvh`.
- The CPU models are unit-tested in their crates; the passes are tested in the renderer's suites and the M9 gate.

## Alternatives considered
- **All of Photon in `concordia-photon`, depending on the renderer:** the renderer would then need the technique from a crate that depends on it, so the factory moves out or a plugin registry is added, for one technique. Rejected while the passes need the renderer's internals.
- **All of Photon in `concordia-render`:** the CPU models would then need a device to test; separate crates keep them fast and reusable.
