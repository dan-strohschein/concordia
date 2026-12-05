# ADR-0320: Automatic UV generation: the method and the determinism contract
- Status: Proposed (M15 15.1a, 2026-12-05; accepted at the M15 gate)
- Date: 2026-12-05
- Builds on: M5 5.0 (UV sets), M4 4.2 (meshlets and the build cache), ADR-0180 (native libraries without threads)

## Context
Meshes reach the engine with `uv0` and `uv1`, but nothing generated UVs for a mesh that has none or whose UVs overlap. M15 adds an unwrapper (charts, flattening, packing). The 15.0 spike measured xatlas (MIT, behind a `-sys` crate; 15.0b) against our own implementation in safe Rust (15.0c) on the reference corpus with 15.0a's `concordia-unwrap::metrics` (plan R4's bars).

Spike numbers at 1024², padding 2 (ours / xatlas):

| mesh | L2 | L∞ | charts | utilisation | 1 thread ms (release) |
|---|---|---|---|---|---|
| obj_rock | 1.009 / 1.006 | 1.52 / 2.28 | 26 / 14 | 0.641 / 0.620 | 46 / 33 |
| obj_torus | 1.002 / 1.011 | 1.09 / 1.21 | 22 / 14 | 0.604 / 0.601 | 111 / 52 |
| gen_sdf_rock (151k) | 1.020 / 1.042 | 1.93 / 83.9 | 848 / 904 | 0.703 / 0.766 | 9767 / 31842 |
| canyon_tile (77k) | 1.002 / 1.037 | 1.53 / 3.78 | 107 / 28 | 0.792 / 0.688 | 1680 / 22531 |
| fox | 1.001 / 1.002 | 1.80 / 1.24 | 97 / 70 | 0.657 / 0.605 | 358 / 53 |
| flight_helmet (95k) | 1.002 / 1.006 | 1.85 / 27.6 | 2861 / 3536 | 0.684 / 0.894 | 1712 / 2263 |
| boom_box | 1.010 / 1.011 | 1.97 / 1.30 | 152 / 117 | 0.786 / 0.666 | 198 / 115 |
| lamplighter | 1.000 / 1.000 | 1.00 / 1.01 | 120 / 120 | 0.925 / 0.803 | 410 / 20 |
| one_triangle | 1.000 / 1.000 | 1.00 / 1.00 | 1 / 1 | 0.254 / 0.504 | 3 / 23 |

Both had 0 flips and 0 overlaps everywhere and were bit-identical at 1, 2 and 8 threads. Ours met every bar (L∞ ≤ 1.97, even on the surface-nets rock, where xatlas reached 83.9); xatlas missed L∞ on four meshes (2.28, 3.78, 83.9, 27.6), changed its output with mesh scale, and needed its maths and its `qsort` redirected to stay deterministic. Ours makes more charts on low-poly assets (fox 1.4×, obj_rock 1.9×, canyon_tile 3.8×), packs worse where charts have holes (flight_helmet 0.68 against 0.89), and misses the time bar on large charts (gen_sdf_rock about 6.4 s per 100k triangles, against ≤ 1 s), though xatlas was 3–29× slower still on the large generated meshes. Neither side met R3's rule cleanly; the author chose ours ("start with ours… gaps worked on, optimized and filled later").

## Decision
1. **Our own unwrapper** (`concordia-unwrap`, safe Rust), the author's decision on 2026-12-05. xatlas is not vendored (ADR-0322 withdrawn). Why: it meets the stretch bars xatlas misses, is faster on the large meshes, needs no C++ toolchain, libm redirect or per-platform pin of a foreign library, and every stage can be tuned and tested in-tree. Its gaps against xatlas are closed in 15.1b–d.
2. **The method:**
   - **Weld and adjacency:** vertices weld by exact position bits (−0 = +0); faces link only across manifold, consistently wound edges, so non-manifold and flipped edges are cuts.
   - **Charts:** greedy growth from seeds (largest face first) over neighbours whose normal is within 60° of the chart's area-weighted average normal, cheapest deviation first (Sander et al. 2003; Lévy et al. 2002). Zero-area faces join a neighbouring chart.
   - **Flattening:** LSCM (Lévy et al. 2002) in `f64`, two pinned boundary vertices far apart, the normal equations solved by sequential Jacobi-preconditioned conjugate gradient (tolerance 1e-9, at most 2000 iterations), charts flattened in parallel.
   - **Splits:** a flattened piece that flips, whose boundary crosses itself, whose worst triangle stretch Γ (Sander et al. 2001) exceeds 2.0, or (when larger than 0.2% of the mesh's area) whose UV area is under 0.7 of its convex hull's, is split in two and each connected part flattened again. The split (updated in 15.1c; 15.1a halved at the median face centroid, which left jagged borders) grows two regions at once from the piece's far ends (a double sweep of centroid shortest paths), each step costing its centroid distance × (1 + 10 (1 − cos dihedral)), so the cut follows creases (Lévy et al. 2002's feature-guided growth); then up to 8 passes move a face to the side holding most of its neighbours, shortening the border. ABF++ is not needed for the bars: LSCM's area distortion is absorbed by more charts. **Depth cap:** below 16 splits a valid piece is kept whatever its stretch or hull fill, and an invalid one becomes single triangles, so a pathological chart costs at most 16 levels of solves and is still valid.
   - **Merging (15.1c):** after flattening, neighbouring pieces merge bottom-up (Sander et al. 2003; Julius et al. 2005). In each round the candidate pairs are ordered by shared 3D border length (longest first, ties by piece ids) and taken greedily, each piece at most once; the round's unions are flattened afresh in parallel and applied in that order. A union is kept when it passes the split's own test (valid, Γ ≤ 2, hull fill) and also has L2 stretch ≤ 1.05 and a hull fill no lower than its two parts' joint hull fill (their area over the sum of their hull areas), so merging never makes the pieces pack worse by that measure. A pair that failed stays failed when either side later grows, which bounds the solves to about the number of neighbouring pairs. If the fully merged layout packs below utilisation 0.60 while the unmerged one does not, the rounds are bisected for the last that still meets it (the packer is sensitive to chart shapes).
   - **Packing:** every piece scaled to its 3D area (uniform texel density), turned to its minimum-area box (rotating calipers), then packed twice: padded rectangles on a skyline (Jylänki 2010) at the largest fitting scale by bisection, and rasterised padded outlines dropped onto a column height map (4 turns, least waste) by bisection above that scale; the larger scale wins.
   - **Output:** one new vertex per (piece, source vertex) pair in first-use order, `xref` back to the source vertex, triangles in the source order; `remap` carries any other stream.
3. **The determinism contract:** the same mesh and settings give bit-identical output at any thread count and on every platform. By construction: `f64` throughout with a fixed operation order and no `mul_add` (Rust never contracts to FMA on its own); `libm` for the only transcendental function (the cone's cosine); sorted vectors and `(cost bits, face)` heap keys, never hash-map iteration; parallelism only across charts (`JobSystem::par_chunks_mut`, one chart per chunk) with results gathered in chart order. Tested at 1, 2 and 8 threads with BLAKE3 pins of five corpus meshes on Linux x86-64; the Mac run is on the pre-release list. Any change to the output bumps `ALGORITHM_VERSION`, which the derived-cache key (15.2b) includes.
4. **Settings:** only `resolution` (16..=16384, default 1024) and `padding_texels` (at most resolution / 8, default 2) are public. The tuning above is a constant tied to `ALGORITHM_VERSION`, so the cache key needs only those two and the version.
5. **Validation:** indices that aren't whole triangles or are out of range, NaN or infinite positions, more vertices than `u32` addresses, and settings out of range are refused with `UnwrapError` naming the field; charts that can't fit the atlas at the padding are `DoesNotFit`. Nothing panics on bad input (a proptest of random soups). Isolated vertices are dropped (they appear in no `xref`).
6. **Quality bars** (plan R4) are measured by `concordia-unwrap::metrics` (Sander et al. 2001 stretch; exact predicates for flips and overlaps) on every corpus mesh (`reference_meshes_meet_the_stretch_bars`).
7. **The existing packers are not reused.** The UI glyph atlas shelf-packs integer glyph rectangles online into pages, and Photon's surface-cache atlas allocates power-of-two squares from a quadtree that frees and merges at runtime. The unwrapper packs a fixed set offline into one square, searches the scale, turns charts, and packs padded chart *outlines*, not boxes: neither allocator does any of that, and bending them to would mix online allocation with offline layout.

## Consequences
- Known weaker points, each with its step: chart counts on low-poly assets and jagged median-plane split borders (more seam length) went to **15.1c** (chart merging, crease splits: obj_rock 26 → 8, obj_torus 22 → 8, canyon_tile 107 → 42 charts, seams down on every mesh; all within 1.5× of xatlas); a packer that can't fill holes (rings and frames waste their inside: flight_helmet 0.68 against xatlas's 0.89) to **15.1b** (a hole-filling bitmap packer); large charts' solve time (gen_sdf_rock about 6.4 s per 100k triangles, against ≤ 1 s) to **15.1d**. Bars still missed at the gate become known gaps in M7. Pins use a double sweep, not the exact farthest pair.
- One triangle alone packs at 0.25 utilisation (its padded box): exempt from the utilisation bar.
- f32 rounding of the final UVs is the one step outside `f64`; a triangle smaller than f32's resolution in the unit square could collapse. The corpus and the proptests show none.
- Unwrapping splits vertices along seams, so every stream is remapped (15.2b), and MikkTSpace runs again.

## Alternatives considered
- **xatlas (15.0b):** fewer charts and better hole packing on some meshes, but L∞ up to 83.9 on surface-nets meshes, output that changes with mesh scale, 3–29× slower on the large generated meshes, and a C++ dependency whose maths and `qsort` needed redirecting to stay deterministic.
- **ABF++ (Sheffer et al. 2005):** lower angle distortion per chart, but not needed to meet the bars and much more code; revisit if an asset needs lower L∞ at fewer charts.
- **Exposing the tuning as settings:** more knobs for users and a larger cache key, with no consumer asking for them.
