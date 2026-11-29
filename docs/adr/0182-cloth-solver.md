# ADR-0182: Cloth solver
- Status: Accepted (M8 8.8a, 2026-11-28; decided under the author's M8 autonomy grant)
- Date: 2026-11-28
- Builds on: ADR-0012 (M8's scope), ADR-0041 (Jolt), M8 8.0d (Jolt's soft body as the reference)

## Context
Garments need a solver that is stable with stiff cloth and fast motion, runs the same math on the CPU (the reference) and the GPU (8.8b), and has a deterministic mode. The plan asked for a two-week spike comparing XPBD with small steps against Vertex Block Descent (VBD; Chen et al., SIGGRAPH 2024) and its 2025 augmented variant.

## Decision
1. **XPBD with small steps** (Macklin et al., "Small Steps in Physics Simulation", SCA 2019): many substeps per tick, one constraint iteration each, the Lagrange multipliers starting at 0 every substep.
2. **Constraints, in a fixed order (Gauss–Seidel on the CPU):**
   - stretch: a distance constraint on every triangle edge;
   - bending: a distance constraint between the two vertices opposite each interior edge (cheap; isometric or dihedral bending later if needed);
   - long-range attachment tethers, one-sided, to the anchor's skinned position;
   - max distance, last, so a vertex never leaves its sphere around the skin.

   Skinned vertices (max distance 0) are moved to the skinned pose, interpolated across the substeps. Velocities are damped per second and clamped to a maximum speed.
3. **The spike was scoped down, deliberately.** XPBD was built and measured:
   - it tracks Jolt's soft body (also XPBD) within 5 cm on a swinging 1 m sheet;
   - more substeps are strictly stiffer;
   - energy doesn't grow at rest;
   - tethers bound stretch exactly.

   VBD was not built. From its papers, VBD wins on very stiff materials and large mass ratios, at the cost of a 3 × 3 solve per vertex and a vertex colouring. Neither is a stated need for cosmetic garments, so a second solver isn't worth two weeks now.
4. **VBD stays the fallback.** If 8.11's perf baseline (1.5 ms per character) or stiffness targets fail with XPBD, the spike is reopened and this ADR revisited.
5. **Settings** live in the garment (`.garment.ron`'s `solver`): substeps, gravity, stretch and bending compliance, damping, maximum speed.
6. **Painted stiffness stays XPBD (M8 8.16, 2026-11-29).** A link's stiffness s (0 to 1, the lower of its vertices') adds compliance rather than scaling corrections: α' = α + α_loose · (1 − s) / s, with one setting `loose_compliance`. It stays substep-independent, works for inextensible stretch (α = 0), is exactly the old solver at s = 1, and skips the link at s = 0. Scaling each correction by s, as plain PBD's k does, was rejected because it depends on the substep count. Damping became per vertex for garments (the map, per second); the backstop is a sphere behind each vertex's skinned place, projected after the tethers and before max distance.

## Consequences
- One simple solver; the GPU port (8.8b) maps each constraint group to a coloured compute pass.
- Stiffness is bought with substeps, so performance and stiffness trade directly (pinned by a test).
- Bending by opposite-vertex distance is anisotropic on irregular meshes; good enough for capes and skirts, revisited if folds look wrong.

## Alternatives considered
- **VBD, or augmented VBD:** better convergence on stiff, heavy-tailed problems, more complex per vertex and on the GPU. Deferred, not rejected (point 4).
- **XPBD with many iterations per step** (Jolt's default): converges worse than small steps for the same cost.
- **Projective Dynamics:** needs a global solve; awkward on the GPU and for changing constraints.
