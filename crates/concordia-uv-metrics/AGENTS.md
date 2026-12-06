# concordia-uv-metrics: agent guide

## Purpose
The UV quality metrics (M15 15.0a) every unwrapper and every UV report is judged by: stretch, flips, overlaps, charts, utilisation, seams, UVs outside [0,1]², and a deterministic `uv_hash`. A leaf crate (only `blake3` and `thiserror`), so `concordia-assets` (`asset.uv_stats`) and `concordia-unwrap` can both use it; `concordia-unwrap` re-exports it as `concordia_unwrap::metrics`.

## Public entry points
- `measure(&UvMesh, &MetricSettings) -> Result<UvMetrics, MetricsError>`
- `utilisation_of(&UvMesh, &MetricSettings) -> Result<f64, MetricsError>`: utilisation alone, same validation (the unwrapper's utilisation floor, 15.1c)
- `touched_texels(&[[[f32; 2]; 3]], resolution) -> Result<Vec<bool>, MetricsError>`: the texels utilisation counts as touched, row-major (the packer's proptest oracle)
- `chart_layout(&UvMesh, &MetricSettings) -> Result<ChartLayout, MetricsError>`: each texel's chart (`1 + chart`, the lowest where charts overlap; 0 none), the padded texels, and per chart its 3D area, area-weighted centroid and owned texels (`ChartInfo`); `asset.uv_layout`'s PNG (M15 15.4d)
- `uv_hash(uvs, indices) -> [u8; 32]`: BLAKE3 for determinism pins
- `MetricSettings` (default 1024 texels, 2 texels padding; `MAX_RESOLUTION` 8192), `STRETCH_CAP`

## Invariants
- **Stretch** (Sander et al. 2001): per triangle the singular values Γ ≥ γ of the UV→3D Jacobian, after scaling the total UV area of solid triangles to their total 3D area. `l2 = √(Σ((Γ²+γ²)/2)·A / ΣA)`, `linf = max Γ`. Triangles with zero 3D area are skipped; collinear UVs with non-zero 3D area count `STRETCH_CAP` (1e6) for both and are flips. Never NaN; L2 ≥ 1 up to rounding.
- **Flips:** solid triangles whose exact UV winding opposes their chart's majority (count of windings, ties counter-clockwise), plus collinear ones. A whole mirrored chart is not flipped.
- **Overlaps:** pairs of non-collinear UV triangles whose interiors intersect, found over a uniform grid (each pair tested once, in the low corner cell of their shared range) with Shewchuk's exact `orient2d` (a filter, then an exact expansion sum; every product of two `f32` is exact in `f64`). Touching edges or vertices never count.
- **Charts and seams:** vertices are welded by exact position bits (−0 = +0); faces join across an edge when they have bit-identical UVs at both ends (again −0 = +0: they are equal numbers, tested by `negative_zero_is_the_same_vertex_and_uv`). An edge is a seam when any two of its faces disagree; seam length is its 3D length, once per edge. `seam_length_normalised = seam_length / √(total 3D area)`.
- **Utilisation:** a `resolution²` texel grid over [0,1]². A texel is touched when its closed square meets a triangle's UV interior; the touched set is dilated by a `(2p+1)²` square (`p = padding_texels`) and the used fraction reported. A perfectly packed atlas with the padding scores 1.0. UVs outside [0,1]² are clipped and counted in `out_of_unit_square`.
- **Chart layout:** the same rasteriser as utilisation (`coverage::for_each_touched`) and the same dilation (`coverage::dilate`); charts as `measure` numbers them; area and centroid sums run in face order.
- Deterministic: `f64`, fixed operation order, sorted vectors instead of hash maps. `measure` validates every input and never panics.
- **Versioning:** the unwrapper reads `utilisation_of` (its utilisation floor), so a change to utilisation or its coverage changes unwrap output: bump `concordia-unwrap`'s `ALGORITHM_VERSION` (it keys the import's derived cache) and re-pin `unwrap_output_hash_is_pinned` in the same change. Other metric changes move `asset.uv_stats` results and the bars the M15 gate checks (`tests/gates/m15_uvs.rs`), never cached data.

## How to test
`cargo nextest run -p concordia-uv-metrics` (unit tests, and `tests/public_api.rs`: the entry points agree with each other on one layout and share one validation; `uv_hash` is the documented bytes), and the metric and corpus tests in `concordia-unwrap`: `cargo nextest run -p concordia-unwrap --test metrics --test corpus`.

## Common tasks
- **Change a metric's definition:** update this file, the M15 plan's 15.0a As built and the spike tables that used it.

## Don'ts
- Don't iterate hash maps into results; don't use platform `sin`/`cos` where a result is pinned.
- Don't add dependencies that reach `concordia-assets` (it depends on this crate).

## References
- Sander, Snyder, Gortler, Hoppe, *Texture Mapping Progressive Meshes* (SIGGRAPH 2001): the L2 and L∞ stretch metric.
- Shewchuk, *Adaptive Precision Floating-Point Arithmetic and Fast Robust Geometric Predicates* (1997): the orientation filter bound and Two-Sum / Grow-Expansion.
- The separating-axis property of convex polygons (e.g. Ericson, *Real-Time Collision Detection*, 2005, §5.2.1).
- No Unreal, Blender or other source-available engine code was consulted.

## Status
M15 15.0a: written in `concordia-unwrap`; moved to its own crate in 15.4b (unchanged) to break the cycle `concordia-assets` → `concordia-unwrap` → (corpus) `concordia-gen` → `concordia-assets`.
