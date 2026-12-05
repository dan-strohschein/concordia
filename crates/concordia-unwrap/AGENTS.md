# concordia-unwrap: agent guide

## Purpose
Automatic UV generation (M15). Today (15.0a) it re-exports the UV quality metrics every unwrapper is judged by (`concordia-uv-metrics`, as `metrics`) and holds, behind the dev-only `corpus` feature, the reference meshes they are measured on. The unwrapper itself arrives in 15.1.

## Public entry points
- `measure(&UvMesh, &MetricSettings) -> Result<UvMetrics, MetricsError>`: stretch, flips, overlaps, charts, utilisation, seams, UVs outside [0,1]²
- `uv_hash(uvs, indices) -> [u8; 32]`: BLAKE3 for determinism pins
- `MetricSettings` (default 1024 texels, 2 texels padding; `MAX_RESOLUTION` 8192), `STRETCH_CAP`
- `corpus::{Corpus, CorpusMesh, CorpusError, NAMES, generate_obj}` (feature `corpus`)

## Invariants
- The metrics live in `concordia-uv-metrics` (see its `AGENTS.md`), re-exported here as `metrics`.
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
