# concordia-unwrap: agent guide

## Purpose
Automatic UV generation (M15): our own unwrapper (ADR-0320), the UV quality metrics every unwrap is judged by (re-exported from `concordia-uv-metrics` as `metrics`) and, behind the dev-only `corpus` feature, the reference meshes they are measured on.

## Public entry points
- `unwrap(&UnwrapInput, &UnwrapSettings, &JobSystem) -> Result<Unwrapped, UnwrapError>`: charts, LSCM, packing into `[0, 1]²`; `Unwrapped { xref, indices, uvs, charts }` (`xref[new] = source vertex`, triangle `t` of the output is triangle `t` of the input)
- `remap(xref, stream) -> Result<Vec<T>, UnwrapError>`: carries any per-vertex stream through the split
- `UnwrapSettings { resolution (16..=16384, default 1024), padding_texels (≤ resolution / 8, default 2) }`; `ALGORITHM_VERSION` (bump on any output change; it keys the derived cache)
- `measure(&UvMesh, &MetricSettings) -> Result<UvMetrics, MetricsError>`: stretch, flips, overlaps, charts, utilisation, seams, UVs outside [0,1]²
- `uv_hash(uvs, indices) -> [u8; 32]`: BLAKE3 for determinism pins
- `MetricSettings` (default 1024 texels, 2 texels padding; `MAX_RESOLUTION` 8192), `STRETCH_CAP`
- `corpus::{Corpus, CorpusMesh, CorpusError, NAMES, generate_obj}` (feature `corpus`)

## Modules (unwrapper)
`input` (API types, validation, the internal `TUNING`) → `topology` (exact-bit weld, manifold consistently-wound adjacency) → `chart` (growth by a 60° normal cone, largest face first) → `flatten` (per chart: `lscm` (LSCM normal equations built from their 2×2 vertex-block pattern, solved exactly by `cholesky` (up-looking sparse Cholesky along the elimination tree) in the `order` (geometric nested dissection on the planar projection), falling back to `solve`'s Jacobi-PCG in `f64` when the system is singular or the factor would exceed 32× the matrix's entries), `stretch` (Γ); split at the median centroid while a piece flips, self-overlaps, has Γ > 2 or hull fill < 0.7; depth cap 16) → `pack` (`orient` to the minimum-area box; `skyline` rectangles vs `outline` height-map drops, larger scale wins; both scale searches run through `bisect`, which tests the midpoints of the next 1–4 steps in parallel and follows the sequential path) → `unwrap` (orchestration, parallel flatten, `assemble`, `remap`). `geom` holds the shared `f64` vector helpers. Seams for later steps: hole-filling packer (15.1b) replaces/joins `outline`; chart merging (15.1c) sits between `chart`/`flatten` and `pack`; large-chart speed (15.1d): `lscm`/`cholesky`/`order`/`bisect`.

## Invariants
- **Unwrap output:** UVs in `[0, 1]²`, 0 flips, 0 overlaps, charts at least `padding_texels` apart at `resolution`; source triangle order kept; isolated vertices dropped (never in `xref`); an empty mesh gives an empty result. Bad input (partial triangles, out-of-range indices, NaN/inf positions, > `u32` vertices, settings out of range) is refused with `UnwrapError` naming the field; charts that can't fit are `DoesNotFit`. Never panics.
- **Split cap:** a chart is split at most `TUNING.max_split_depth` (16) times deep. At the cap a valid piece (no flips, no boundary crossing) is kept whatever its stretch or hull fill; an invalid one becomes single triangles. A single triangle that LSCM leaves invalid is laid out exactly (`lay_out_triangle`).
- **Determinism contract (ADR-0320):** bit-identical at any thread count and platform: `f64`, fixed operation order, no `mul_add`, `libm` for transcendental functions (only the cone's cosine), sorted vectors / `BTreeMap` and `(cost bits, face)` heap keys (no hash-map iteration), parallel only across charts with results in chart order, and across the candidate scales of a packing bisection (`bisect`: how many midpoints a round tests depends on the thread count, the midpoints and the path taken never do). The sparse Cholesky is sequential with a fixed order and `sqrt` (correctly rounded); its ordering sorts by `(coordinate, index)` with `total_cmp`. Pinned by `unwrap_output_hash_is_pinned` (Linux x86-64). Any output change bumps `ALGORITHM_VERSION` and the pins.
- The metrics live in `concordia-uv-metrics` (see its `AGENTS.md`), re-exported here as `metrics`.
- The corpus contains no content from the reference port. Generated entries use `concordia-gen` (libm maths) and `libm` trigonometry, so they are the same on every platform; Khronos entries return `CorpusError::Missing` when `just gltf-assets` hasn't run.

## How to test
`cargo nextest run -p concordia-unwrap --all-features --lib --test unwrap --test robustness --test bars --test metrics --test corpus` (`PROPTEST_CASES=5000` for a deeper proptest run; `bars` unwraps the whole corpus, ~15 s). Perf (report only, release, idle machine): `cargo nextest run -p concordia-unwrap --release --test perf --run-ignored only --no-capture` (`unwrap_time_per_100k_triangles_report`: median of 5 on all threads against the ≤ 1 s per 100k triangles bar, plus fox and one_triangle for the fixed cost per call) and `cargo run --release -p concordia-unwrap --example unwrap_report` (median of 5 at 1 thread and all threads; `--only a,b`, `--png` writes `target/m15-15.1a-layout-<mesh>.png`, `--no-time`). Regenerate the corpus OBJs after changing their generator: `CONCORDIA_UNWRAP_WRITE_CORPUS=1 cargo nextest run -p concordia-unwrap --test corpus -E 'test(corpus_obj_files_match_their_generator)'`.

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
- Unwrapper: Lévy, Petitjean, Ray, Maillot, *Least Squares Conformal Maps for Automatic Texture Atlas Generation* (SIGGRAPH 2002): the conformal energy and pinning; Sander, Wood, Gortler, Snyder, Hoppe, *Multi-Chart Geometry Images* (SGP 2003) and Julius, Kraevoy, Sheffer, *D-Charts* (2005): chart growth by normal deviation; Sander et al. 2001 (above): Γ for the stretch split; Jylänki, *A Thousand Ways to Pack the Bin* (2010): skyline bottom-left and waste-map packing; Shewchuk, *An Introduction to the Conjugate Gradient Method Without the Agonizing Pain* (1994): Jacobi-preconditioned CG; Saad, *Iterative Methods for Sparse Linear Systems* (2003): preconditioned CG; Davis, *Direct Methods for Sparse Linear Systems* (SIAM 2006), ch. 4: the up-looking Cholesky, the elimination tree with path compression and the row pattern as an elimination-tree reach (from the book's description; CSparse's code was not read); Liu, *The Role of Elimination Trees in Sparse Factorization* (1990); George, *Nested Dissection of a Regular Finite Element Mesh* (1973), and George & Liu, *Computer Solution of Large Sparse Positive Definite Systems* (1981): the ordering and the symbolic factorisation. `cholesky` and `order` are clean-room: written from these texts' algorithm descriptions; no CSparse (LGPL), CHOLMOD, METIS or other library code was read, copied or translated; Andrew's monotone chain and rotating calipers (Toussaint 1983) for the minimum-area box. xatlas's code was not read.
- No Unreal, Blender or other source-available engine code was consulted.

## Status
M15 15.0a: metrics and the reference corpus. 15.1a: the unwrapper core (from spike 15.0c). 15.1d: exact sparse-Cholesky LSCM solve, pattern-first assembly, parallel packing bisection. Next: hole-filling packer (15.1b), chart merging (15.1c).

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
