# concordia-unwrap: agent guide

## Purpose
Automatic UV generation (M15). Today (15.0a) it holds the UV quality metrics every unwrapper is judged by and, behind the dev-only `corpus` feature, the reference meshes they are measured on. The unwrapper itself arrives in 15.1.

## Public entry points
- `measure(&UvMesh, &MetricSettings) -> Result<UvMetrics, MetricsError>`: stretch, flips, overlaps, charts, utilisation, seams, UVs outside [0,1]²
- `uv_hash(uvs, indices) -> [u8; 32]`: BLAKE3 for determinism pins
- `MetricSettings` (default 1024 texels, 2 texels padding; `MAX_RESOLUTION` 8192), `STRETCH_CAP`
- `corpus::{Corpus, CorpusMesh, CorpusError, NAMES, generate_obj}` (feature `corpus`)
- Spike 15.0c (branch only): `unwrap(&UnwrapInput, &UnwrapSettings, &JobSystem) -> Result<Unwrapped, UnwrapError>`; modules `topology` (weld, manifold adjacency), `chart` (growth by normal cone + compactness), `lscm` + `solve` (LSCM, Jacobi-PCG), `stretch`, `flatten` (validate, split, retry), `skyline` / `outline` / `pack` (packing), `unwrap` (orchestration, `xref` output)

## Invariants
- **Stretch** (Sander et al. 2001): per triangle the singular values Γ ≥ γ of the UV→3D Jacobian, after scaling the total UV area of solid triangles to their total 3D area. `l2 = √(Σ((Γ²+γ²)/2)·A / ΣA)`, `linf = max Γ`. Triangles with zero 3D area are skipped; collinear UVs with non-zero 3D area count `STRETCH_CAP` (1e6) for both and are flips. Never NaN; L2 ≥ 1 up to rounding.
- **Flips:** solid triangles whose exact UV winding opposes their chart's majority (count of windings, ties counter-clockwise), plus collinear ones. A whole mirrored chart is not flipped.
- **Overlaps:** pairs of non-collinear UV triangles whose interiors intersect, found over a uniform grid (each pair tested once, in the low corner cell of their shared range) with Shewchuk's exact `orient2d` (a filter, then an exact expansion sum; every product of two `f32` is exact in `f64`). Touching edges or vertices never count.
- **Charts and seams:** vertices are welded by exact position bits (−0 = +0); faces join across an edge when they have bit-identical UVs at both ends. An edge is a seam when any two of its faces disagree; seam length is its 3D length, once per edge. `seam_length_normalised = seam_length / √(total 3D area)`.
- **Utilisation:** a `resolution²` texel grid over [0,1]². A texel is touched when its closed square meets a triangle's UV interior; the touched set is dilated by a `(2p+1)²` square (`p = padding_texels`) and the used fraction reported. A perfectly packed atlas with the padding scores 1.0. UVs outside [0,1]² are clipped and counted in `out_of_unit_square`.
- Deterministic: `f64`, fixed operation order, sorted vectors instead of hash maps. `measure` validates every input and never panics.
- The corpus contains no content from the reference port. Generated entries use `concordia-gen` (libm maths) and `libm` trigonometry, so they are the same on every platform; Khronos entries return `CorpusError::Missing` when `just gltf-assets` hasn't run.

## How to test
`cargo nextest run -p concordia-unwrap --lib --test metrics --test corpus` (`PROPTEST_CASES=5000` for a deeper proptest run). Regenerate the corpus OBJs after changing their generator: `CONCORDIA_UNWRAP_WRITE_CORPUS=1 cargo nextest run -p concordia-unwrap --test corpus -E 'test(corpus_obj_files_match_their_generator)'`.

## Common tasks
- **Add a corpus entry:** add its name to `corpus::NAMES` and a loader in `corpus/`; extend `corpus_loads_every_mesh`.
- **Change a metric's definition:** update this file, the M15 plan's 15.0a As built and the spike tables that used it.

## Don'ts
- Don't iterate hash maps into results; don't use platform `sin`/`cos` on data that feeds a pinned hash (use `libm`).
- Don't put reference-port content in the corpus.
- Don't enable the `corpus` feature in non-dev dependencies.

## References
- Sander, Snyder, Gortler, Hoppe, *Texture Mapping Progressive Meshes* (SIGGRAPH 2001): the L2 and L∞ stretch metric.
- Shewchuk, *Adaptive Precision Floating-Point Arithmetic and Fast Robust Geometric Predicates* (1997): the orientation filter bound and Two-Sum / Grow-Expansion.
- The separating-axis property of convex polygons (e.g. Ericson, *Real-Time Collision Detection*, 2005, §5.2.1).
- Spike 15.0c: Lévy, Petitjean, Ray, Maillot, *Least Squares Conformal Maps for Automatic Texture Atlas Generation* (SIGGRAPH 2002): the conformal energy and pinning; Sander, Wood, Gortler, Snyder, Hoppe, *Multi-Chart Geometry Images* (SGP 2003) and Julius, Kraevoy, Sheffer, *D-Charts* (2005): chart growth by normal deviation and compactness; Jylänki, *A Thousand Ways to Pack the Bin* (2010): skyline bottom-left and waste-map ideas; Shewchuk, *An Introduction to the Conjugate Gradient Method Without the Agonizing Pain* (1994): (Jacobi-preconditioned) CG; Andrew's monotone chain and rotating calipers (Toussaint 1983) for the minimum-area box. xatlas was not read.
- No Unreal, Blender or other source-available engine code was consulted.

## Status
M15 15.0a: metrics and the reference corpus. The unwrapper is 15.1.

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
