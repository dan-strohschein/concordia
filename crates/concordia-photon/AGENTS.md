# concordia-photon: agent guide

## Purpose
Photon's renderer-free parts (M9, ADR-0200): CPU models and scheduling the GI passes rely on, tested without a GPU. 9.3a: the surface cache's cards (placed per mesh), its atlas and the per-frame capture budget (ADR-0202). The passes themselves live in `concordia-render`, which owns the frame graph and the `gi::Technique` seam.

## Public entry points
- `cards::place_cards(&[Triangle], &CardSettings { max_cards, layer_gap })` → `Vec<Card>`; `Card::{normal, resolution(texels_per_metre, lod), lod_for(screen_pixels, texels_per_metre)}`; `Facing`
- `cards::coverage(&[Triangle], &[Card], samples_per_m2)`: the share of the area some card sees (tests, and the GI report later)
- `atlas::Atlas::{new(size), alloc(w, h), free(rect), used_texels}`, `atlas::Rect`
- `atlas::schedule(&[CaptureRequest], budget)`: the cards captured this frame
- `clipmap::Clipmap::{new(ClipmapSettings), follow(camera), mark_changed(min, max), take_dirty(level, max), level_bounds, bricks_in, slot, voxel, brick_size, margin}` and `clipmap::union_distance(&[(&MeshSdf, Mat4)], p)` (9.2a)

## Invariants
- **Cards** are axis-aligned boxes in the mesh's space, each seeing the surfaces facing one of the six axes from its front face. Triangles group by their dominant axis; each group splits into depth layers wherever the gap exceeds `layer_gap` of the mesh's size (inner surfaces, holes); the two nearest layers of one facing merge until the count fits `max_cards` (≥ 6). Placement is deterministic.
- **Coverage:** a point counts when a card facing within 60° of its normal holds it and nothing lies between it and the card's front face. Test meshes reach ≥ 99%.
- **Atlas:** power-of-two square; a card gets the smallest power-of-two square holding it, the first free one depth-first (top-left, top-right, bottom-left, bottom-right); freed squares merge with free siblings. Deterministic.
- **Capture budget:** largest on screen first, ties by card id, smaller ones fill what remains; the first request is always captured (no starvation); a zero budget captures nothing.
- **Clipmap:** level k's voxel is `voxel · 2^k` (the last level is the far field); each level is `bricks³` bricks placed by whole bricks round the camera (origin = the camera's brick − bricks/2), so a move scrolls it: only bricks that entered are dirty, a jump by its width refills it, and slots are world bricks mod the count (toroidal). A change dirties the bricks overlapping its bounds grown by `MARGIN_VOXELS` voxels of each level. Rebuilds are taken nearest the camera first (ties by position) up to a budget. Deterministic.
- `union_distance` is the CPU reference for the GPU's composition: the minimum over instances of the field's distance in instance space times the smallest axis scale (conservative for non-uniform scale).
- No renderer or RHI dependency.

## How to test
`cargo nextest run -p concordia-photon` (CPU only).

## Common tasks
- **A new Photon CPU model** (scheduling, placement, a reference for a pass): a module here with its tests; the pass that uses it goes in `concordia-render`.

## Don'ts
- Don't depend on the renderer: models here must stay testable without a device.
- Don't make allocation or placement depend on hash-map order or threads: the surface cache must be reproducible.

## References
- Wright, Narkowicz & Kelly, "Lumen: Real-time Global Illumination in Unreal Engine 5" (SIGGRAPH 2022 Advances; the public talk only): cards as axis-aligned projections capturing the material, an atlas with a capture budget.
- Roberts, "The Unreasonable Effectiveness of Quasirandom Sequences" (2018; the R2 sequence for coverage samples).
- Buddy/quadtree allocation is textbook (Knuth, *TAOCP* vol. 1, 2.5).
- No Unreal or other source-available engine code was consulted.

## Status
M9 9.3a: cards, the atlas and the capture budget. 9.2a: the clipmap's placement, scrolling and rebuild scheduling, and the CPU union. Next: 9.2b and 9.3b, the GPU composition and capture passes in `concordia-render`.

## Engineering rules
These apply to every change, by humans and agents alike.
1. **TDD on every phase.** Write the tests first, see them fail, implement, then refactor.
2. **SOLID.** Depend on abstractions at crate boundaries; extend through traits rather than by editing callers.
3. **No duplicate functionality.** Before writing any implementation, search for existing functionality (grep, `cargo doc`, crate `AGENTS.md` files). Extend or refactor what exists; never write a parallel version.
4. **Single responsibility at every level:** function, type, module and crate.
5. **Small functions** that do one thing.
6. **Validate parameters.** Every function checks its inputs:
   - Rust: encode invariants in types (newtypes, enums, `NonZero*`); validate at boundaries and return `Result` with a descriptive error; use `debug_assert!` for internal invariants. Public APIs never panic on bad input.
   - TypeScript: strict types, plus runtime validation at API and IPC boundaries.
7. **Short comments.** One-line doc comments on public items; no essays, and no comments that restate the code.
8. **Idiomatic code.**
   - Rust: follow the Rust API Guidelines and keep it clippy-clean; `thiserror` in libraries, `anyhow` only in binaries and tests.
   - Editor UI: idiomatic React and TypeScript, with function components, hooks, strict mode, ESLint and Prettier.
