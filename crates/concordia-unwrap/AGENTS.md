# concordia-unwrap: agent guide

## Purpose
Automatic UV generation (M15): our own unwrapper (ADR-0320), the UV quality metrics every unwrap is judged by (re-exported from `concordia-uv-metrics` as `metrics`) and, behind the dev-only `corpus` feature, the reference meshes they are measured on.

## Public entry points
- `unwrap(&UnwrapInput, &UnwrapSettings, &JobSystem) -> Result<Unwrapped, UnwrapError>`: charts, LSCM, packing into `[0, 1]²`; `Unwrapped { xref, indices, uvs, charts }` (`xref[new] = source vertex`, triangle `t` of the output is triangle `t` of the input); `unwrap_timed` also returns `StageTimes { charts, pack }` (wall time, for reports only)
- `remap(xref, stream) -> Result<Vec<T>, UnwrapError>`: carries any per-vertex stream through the split
- `UnwrapSettings { resolution (16..=16384, default 1024), padding_texels (≤ resolution / 8, default 2) }`; `ALGORITHM_VERSION` (bump on any output change; it keys the derived cache)
- `measure(&UvMesh, &MetricSettings) -> Result<UvMetrics, MetricsError>`: stretch, flips, overlaps, charts, utilisation, seams, UVs outside [0,1]²
- `uv_hash(uvs, indices) -> [u8; 32]`: BLAKE3 for determinism pins
- `MetricSettings` (default 1024 texels, 2 texels padding; `MAX_RESOLUTION` 8192), `STRETCH_CAP`
- `corpus::{Corpus, CorpusMesh, CorpusError, NAMES, generate_obj}` (feature `corpus`); `Corpus::sample_path(rel)` names a Khronos sample file (the M15 gate copies the Fox and Box from it)

## Modules (unwrapper)
`input` (API types, validation, the internal `TUNING`) → `topology` (exact-bit weld, manifold consistently-wound adjacency) → `chart` (growth by a 60° normal cone, largest face first) → `flatten` (per chart: `lscm` + `solve` (LSCM, Jacobi-PCG in `f64`), `stretch` (Γ and per-piece L2); split by `split` while a piece flips, self-overlaps, has Γ > 2 or hull fill < 0.7; depth cap 16) → `pack` (`orient` to the minimum-area box; `skyline` rectangles give the floor scale, then the occupancy grid above it, the grid's layout kept when it fits: `outline` rasterises a chart to a `Mask` of row runs (touched texels with 1/256-texel slack, square-dilated by the padding, its largest inscribed rectangle as `core`), `occupancy` places masks first-fit (rows bottom-up, then columns) on row bitsets, four quarter turns, lowest top kept) → `unwrap` (orchestration, parallel flatten, `merge` (bottom-up merging of neighbouring pieces, longest shared border first, in rounds), the utilisation floor over merge rounds, `assemble`, `remap`). `split` halves a piece by growing two regions from its far ends (a double sweep), where crossing a crease costs more, then smooths the border. `geom` holds the shared `f64` vector helpers. Seam: large-chart speed (15.1d) lives in `solve`/`lscm`.

## Invariants
- **Unwrap output:** UVs in `[0, 1]²`, 0 flips, 0 overlaps; each chart's touched texels (the utilisation metric's rule, on the final `f32` UVs) dilated by `padding_texels` are disjoint from every other chart's and stay inside the atlas (`packing_never_overlaps_with_padding`), so charts are at least `2 × padding_texels` apart; source triangle order kept; isolated vertices dropped (never in `xref`); an empty mesh gives an empty result. Bad input (partial triangles, out-of-range indices, NaN/inf positions, > `u32` vertices, settings out of range) is refused with `UnwrapError` naming the field; charts that can't fit are `DoesNotFit`. Never panics.
- **Merging (15.1c):** two pieces sharing an edge merge when their union, flattened afresh, is valid, within Γ ≤ 2 and the hull-fill rule (as for splits), has L2 stretch ≤ 1.05 and a hull fill no lower than the two parts' joint hull fill. Each round takes candidates by shared 3D border length (longest first, ties by piece ids), each piece at most once; the round's unions flatten in parallel and apply in candidate order. A pair that failed stays failed when either side later grows. Output order is each piece's first input piece. Only rounds that merge something are counted. If the fully merged layout packs below utilisation 0.60 (and the unmerged layout does not), earlier rounds are packed from the most merged down and the first that meets it is kept (the grid packer is not monotone in the rounds). `Tuning::merge_max_faces` 0 turns merging off (`packer_alone` measures the packer that way against 15.1a's floors).
- **Self-touching boundaries (15.1c):** a piece is invalid when a boundary vertex lies within 1e-4 of its UV extent of a boundary edge it isn't on (a T-junction), as when two boundary edges cross: packing's `f32` rounding can push such a corner through.
- **Collapsed triangles (15.1c):** a vertex no solid triangle of its piece uses takes the UV of the nearer corner it shares with a collapsed triangle (LSCM leaves it free), and triangles with a repeated corner never count toward a piece's boundary edges.
- **Split (15.1c):** seeds are the ends of a double sweep of centroid shortest paths; two fronts grow at once with step cost `distance × (1 + 10 (1 − cos dihedral))`, so cuts follow creases; up to 8 passes then move a face to the side holding most of its neighbours (shorter border). Seeds never move; each side is then split into connected parts.
- **Split cap:** a chart is split at most `TUNING.max_split_depth` (16) times deep. At the cap a valid piece (no flips, no boundary crossing) is kept whatever its stretch or hull fill; an invalid one becomes single triangles. A single triangle that LSCM leaves invalid is laid out exactly (`lay_out_triangle`).
- **Packer:** charts go largest (UV area) first; occupancy only grows, so each mask's search starts at the cached floor of its core rectangle's size (or any smaller size's); rows whose longest free run is narrower than every mask row are skipped. The scale search is 8 fixed bisection steps above the skyline's scale; single-threaded and identical at any thread count. Charts land inside other charts' holes (`small_chart_fills_a_ring_hole`).
- **Determinism contract (ADR-0320):** bit-identical at any thread count and platform: `f64`, fixed operation order, no `mul_add`, `libm` for transcendental functions (only the cone's cosine), sorted vectors / `BTreeMap` and `(cost bits, face)` heap keys (no hash-map iteration), parallel only across charts with results in chart order. Pinned by `unwrap_output_hash_is_pinned` (Linux x86-64). Any output change bumps `ALGORITHM_VERSION` and the pins.
- The metrics live in `concordia-uv-metrics` (see its `AGENTS.md`), re-exported here as `metrics`.
- The corpus contains no content from the reference port. Generated entries use `concordia-gen` (libm maths) and `libm` trigonometry, so they are the same on every platform; Khronos entries return `CorpusError::Missing` when `just gltf-assets` hasn't run.

## How to test
`cargo nextest run -p concordia-unwrap --all-features --lib --test unwrap --test robustness --test bars --test metrics --test corpus --test packing --test charts` (`PROPTEST_CASES=5000` for a deeper proptest run; `bars`, each `charts` test and the lib test `packer_alone::utilisation_does_not_regress` (the packer alone, merging off) unwrap the whole corpus, ~15–45 s each). Perf (report only, release, idle machine): `cargo run --release -p concordia-unwrap --example unwrap_report` (median of 5 at 1 thread and all threads, plus the packing stage's median at all threads; `--only a,b`, `--png` writes `target/m15-layout-<mesh>.png`, `--no-time`). The milestone gate (`just gate-tests M15`, `tests/gates/m15_uvs.rs`) runs the unwrapper end to end through import, `gen`, the `uv1` view and MCP, and runs `unwrap_is_identical_across_thread_counts`, `unwrap_output_hash_is_pinned`, `bars`, `packing_is_identical_across_thread_counts` and `chart_counts_are_within_one_and_a_half_xatlas` by name; it never pins unwrap output itself. Regenerate the corpus OBJs after changing their generator: `CONCORDIA_UNWRAP_WRITE_CORPUS=1 cargo nextest run -p concordia-unwrap --test corpus -E 'test(corpus_obj_files_match_their_generator)'`.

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
- Unwrapper: Lévy, Petitjean, Ray, Maillot, *Least Squares Conformal Maps for Automatic Texture Atlas Generation* (SIGGRAPH 2002): the conformal energy and pinning; Sander, Wood, Gortler, Snyder, Hoppe, *Multi-Chart Geometry Images* (SGP 2003) and Julius, Kraevoy, Sheffer, *D-Charts* (2005): chart growth by normal deviation, and (with Sander et al. 2003) bottom-up chart merging (15.1c); Lévy et al. 2002's feature-guided growth for crease-following splits (15.1c); Sander et al. 2001 (above): Γ for the stretch split; Jylänki, *A Thousand Ways to Pack the Bin* (2010): skyline bottom-left packing (the floor scale); Lévy et al. 2002 §5 (the Tetris-like packer) and the xatlas documentation's description of its bitmap packer (MIT; docs read, no code read or ported): the occupancy-grid packer that fills holes; the histogram-and-stack largest rectangle in a binary matrix (a standard technique) for the mask core; Shewchuk, *An Introduction to the Conjugate Gradient Method Without the Agonizing Pain* (1994): Jacobi-preconditioned CG; Andrew's monotone chain and rotating calipers (Toussaint 1983) for the minimum-area box. xatlas's code was not read.
- No Unreal, Blender or other source-available engine code was consulted.

## Status
M15 15.0a: metrics and the reference corpus. 15.1a: the unwrapper core (from spike 15.0c). 15.1b: the hole-filling occupancy-grid packer (`ALGORITHM_VERSION` 2). 15.1c: chart merging and crease-following splits (`ALGORITHM_VERSION` 3). Next: large-chart speed (15.1d).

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
