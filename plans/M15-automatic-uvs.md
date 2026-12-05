# M15: Automatic UV generation
Status: **In progress (wave 1)**. 15.0 approved 2026-12-05; the spike is done and the author chose our own Rust unwrapper (R3). 15.0a, 15.2a and 15.4a are merged · Depends on: M5 (5.0's UV sets and the `uv` and `texel_density` view modes; the importers), M3 (`concordia-gen`) · Runs before M14, which stays the last milestone · Detail level: **Refined; the [Refinement](#refinement-150-approved-2026-12-05) section wins over the outline below** · Estimated effort: about 4 weeks (3–6) with xatlas, about 6 (5–8) with our own; the spike decides

> Added on 2026-11-28 by the author's decision, while placing UV work across the plans: materials use UVs fully in M5 5.0, fractured pieces keep their source's UVs in M8 8.15, and generating UVs for meshes that have none (or need unique ones) is this milestone.

## Goal & context
Meshes reach the engine with two UV sets (`uv0`, `uv1`), but nothing makes UVs for a mesh that has none or whose UVs can't serve. That happens:
- **On import:** OBJ files often have no UVs; some FBX and glTF files have none, or have overlapping, tiled UVs (fine for tiling textures, useless for anything that needs one texel per surface point).
- **For generated content:** `concordia-gen`'s SDF meshes (surface nets) and other procedural shapes get only simple projections.
- **For anything that needs unique, non-overlapping UVs on a second set:** baking ambient occlusion or other detail into textures, texture painting, and agents generating a texture for a specific model.

Baked lightmaps are **not** a reason: M9 rejected them (Photon GI replaces them), so lightmap-grade packing isn't a goal.

## Scope (to be refined)
- **Unwrapping:** split a mesh into charts, flatten each with low stretch, and pack them into the unit square with a margin, deterministically (the same mesh gives the same UVs on every thread count and platform).
- **Where it runs:** import settings (`uvs: keep | generate_if_missing | regenerate`, and `uv1: generate` for a unique second set), `concordia-gen` mesh requests, and an Engine API method for an existing mesh asset. Results are derived data in the DDC, keyed by the mesh's content and the settings.
- **Seeing the result:** M5 5.0's `uv` and `texel_density` views, and statistics an agent can act on (stretch, chart count, packing utilisation, seams' total length).

**Non-goals (to be refined):** a UV editor (manual seam marking, chart moving) and baked lightmaps.

## Options to weigh at refinement
- **xatlas** (MIT): mature chart segmentation, parameterisation and packing in C++. It would be vendored behind a checked wrapper like `manifold-sys` and `meshopt-sys`. Its determinism across platforms needs checking.
- **An own implementation** from the public literature (chart segmentation, LSCM or ABF++ flattening, a skyline or shelf packer): more work, full control over determinism.
- The refinement starts with a spike measuring both on the reference meshes (stretch, seams, utilisation, time, bit-identical output across platforms).

## Phases (outline)
- **15.0 Refinement and spike:** the option above, quality metrics and their thresholds, the reference meshes (an OBJ without UVs, a generated SDF rock, a character, the canyon's meshes).
- **15.1 The unwrapper** (`concordia-unwrap`, plus its `-sys` crate if xatlas): charts, flattening, packing; deterministic; tested against the metrics.
- **15.2 Import integration:** the import settings, DDC caching, reports naming what was generated.
- **15.3 Generated content:** `concordia-gen` mesh requests ask for generated UVs; the canyon's meshes measured with them.
- **15.4 Engine API, agents and the editor:** a method to unwrap a mesh asset (undoable, with an actor), the statistics in its result, the views in the editor.
- **15.5 Gate assembly and docs.**

## Milestone gate (to be refined)
`just gate M15`:
- an OBJ without UVs imports with generated UVs that don't overlap, stay under the stretch bound and are bit-identical across thread counts and platforms;
- a generated mesh asks for, and gets, a unique second set;
- the `uv` view's golden shows the checker without visible distortion;
- an agent, over MCP, unwraps a mesh and reads its statistics.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Cross-platform float differences break determinism | Fixed operation order, no fused multiply-add where it changes results; the spike measures it first |
| Unwrapping large meshes is slow | Cached in the DDC; runs at import, never per frame |
| Packing wastes texture space | Utilisation reported; thresholds set in 15.0 |

## Open questions
- Which consumer needs unique UVs first: texture baking, texture painting, or agent-generated textures? It decides 15.4's order.
- Should generated UVs replace `uv0`, or always go to `uv1` unless asked?
- xatlas or an own implementation (15.0's spike decides, with the author)?

## ADRs to write
- Automatic UV generation: the method, determinism, where it runs and how it's cached (numbered at refinement).

## Refinement (15.0, approved 2026-12-05)
Checked against main b0cc86f0 and approved by the author on 2026-12-05. Where this section and the outline above differ, this section wins.

### Facts from the code that change the outline
1. **There is no OBJ importer.** The model importers are glTF (`concordia-import-gltf`, importer version 6) and FBX (`concordia-import-fbx`, version 5). Both finish their parts through `concordia-import-model`. The gate's "OBJ without UVs" needs a new importer, `concordia-import-obj` over `tobj` (MIT).
2. **"No UVs" is lost early.** `finish_mesh` (`concordia-import-model/src/mesh.rs`) zero-fills a missing `uv0`, and `generate_tangents` then treats all-zero UVs as "no UVs". FBX clears `uv0` when the mesh has none, and glTF leaves it empty, so `uv0.len() != n` is a reliable "missing" signal in both.
3. **The unwrap is a new per-part step, not code inside `finish_mesh`.** `finish_mesh` gets no settings, cache or job pool. The model is `MeshletContext`: a `UvContext { settings, derived, jobs }` is passed to each importer's part builder and runs before `finish_mesh`. It is therefore before MikkTSpace and before `attach_meshlets`, which the importers call afterwards for each mesh. Each material part gets its own 0–1 atlas, which suits per-material texture slots.
4. **Seams split vertices.** Every stream (normals, colours, joints, weights, `uv0`/`uv1`) is remapped through an `xref` (new vertex → source vertex), and the indices change. Regenerating `uv0` also drops the source's tangents, so MikkTSpace runs again.
5. **Views.** The `uv` view (mode 33) shows `uv0` only, with 8 checker cells per unit. `texel_density` (34) needs a texture. `UvPoint::uv1` silently falls back to `uv0` when a mesh has no second set. A new `uv1` view mode is appended (`view_mode_order_is_stable`).
6. **Caching.** `ImportInput::derived` (`DerivedCache`) and `concordia-cluster/src/blob.rs::cache_key` are the template. The key hashes only what the unwrap reads, plus the algorithm and library versions, and doesn't depend on the platform.
7. **Undo needs no new path.** `Engine::write_text` writes the sidecar with an actor, and the assets module's `documents_changed` re-imports every record whose sidecar changed (`AssetDb::source_files` includes the sidecar). That covers edit, undo and redo alike. Precedents: `concordia-cloth/src/methods.rs` and `concordia-fracture/src/methods.rs`.
8. **`ImportReport` has no notes field**, so nothing can yet say which UVs were generated. `asset.meshlet_stats` is the template for a read-only statistics method.
9. **Generated meshes.** `concordia-gen` writes planar `TEXCOORD_0` (SDF meshes over XZ), and `mesh/mod.rs::import_settings` already sets `meshlets: true` for `Rock` and `CanyonTile`. Unwrapping at import leaves the generators' bytes and provenance hashes unchanged.
10. **Native code.** `manifold-sys` and `meshopt-sys` set the pattern: upstream vendored unmodified, `-O2`, `-ffp-contract=off`, threading off, and hand-written bindings checked against a header BLAKE3. The workspace already has `libm`.
11. **ADR numbers.** No block was recorded for M14 or M15. M15 takes 0320–0339 and leaves 0300–0319 free for M14.
12. Godot's `meshes/light_baking` is mapped as Approximated today (`concordia-import-godot/src/map/import_params.rs`). Unity's "Generate Lightmap UVs" belongs to M17.

### Overlaps with sibling milestones
| Sibling | Owns | M15 does |
|---|---|---|
| M5 5.0 | UV sets, slot transforms, the `uv` and `texel_density` views | Reuses them; appends a `uv1` view and leaves modes 33 and 34 alone |
| M5 importers (glTF, FBX, Godot, Unreal GLB) | Parsing | Integrates once, in `concordia-import-model`. glTF goes to version 7 and FBX to 6. Godot's `light_baking = 2` becomes `uv1: generate`. Unreal GLBs keep their exported `TEXCOORD_1` |
| M4 4.2 meshlets | `attach_meshlets` and its key | The unwrap runs first, so the meshlet key changes only for unwrapped meshes |
| M3 `concordia-gen` | Generators, provenance | Generators unchanged; `import_settings` adds `uv1: generate` |
| M8 8.15 (planned) | Attributes through the cut | No code overlap; a backlog item covers unique `uv1` on interior faces |
| M9 Photon | GI without lightmaps | Nothing; lightmaps stay a non-goal |
| M17 Unity | Unity import | A note: "Generate Lightmap UVs" becomes `uv1: generate` |
| M14 | Not yet refined | No dependency; ADR block 0300–0319 is left to it |
| Existing packers (UI atlas, Photon's quadtree) | Integer rectangles | Not reused, because they don't pack padded chart outlines; ADR-0320 records why |

### Decisions on the open questions
- **R1. First consumer: agent-generated textures.** They need only `uv1` and `asset.uv_layout`, a PNG of chart masks that an agent paints over through `gen` or the Blender bridge, and they fit rule zero. AO baking comes second. Texture painting needs editor UI and goes to the backlog.
- **R2. Generated UVs go to `uv1` by default.** The settings:
  - `uvs: keep | generate_if_missing | regenerate`, for `uv0`. The default is `keep`; the OBJ importer defaults to `generate_if_missing`.
  - `uv1: keep | generate`, with `keep` as the default.
  - `uv_resolution`: the texels that padding is measured in, 1024 by default.
  - **Unreal:** "Generate Lightmap UVs" writes channel 1, and we match that. Unreal turns it on by default at import, with a minimum resolution of 64; we differ on both, by design. Lightmaps aren't a goal, and generating by default would change every existing artifact. ADR-0321 records this.
- **R3. xatlas or our own: the spike decides.** Choose xatlas if it meets the bars and stays bit-identical with nothing more than the forced-include libm shim. Otherwise choose our own, provided its prototype is within 20% of xatlas's L2 stretch and within 0.05 of its utilisation. The author makes the call from the numbers.
- **R3, decided (2026-12-05):** the spike was measured on the 13-mesh corpus, with release timings on an idle machine.
  - **Our own:**
    - meets every quality bar (L2 ≤ 1.02, L∞ ≤ 1.97);
    - utilisation is ≥ 0.60 everywhere except a lone triangle;
    - bit-identical at 1, 2 and 8 threads;
    - pure Rust.
  - **xatlas:**
    - misses L∞ on four meshes (2.28, 3.78, 83.9, 27.6);
    - changes its output with mesh scale;
    - needs its maths and its `qsort` redirected to stay deterministic;
    - is 3–29× slower on the large generated meshes (SDF rock 30 s against our 9.7 s).
  - **Where ours is weaker:**
    - more charts (rock, torus and canyon are over 1.5× xatlas's);
    - lower utilisation where xatlas fills the holes inside rings (FlightHelmet 0.68 against 0.89);
    - the SDF rock misses the time bar (about 6.4 s per 100k triangles).
  
  Neither side met R3's rule cleanly. **The author chose our own** ("start with ours… gaps worked on, optimized and filled later"). 15.1 is therefore split:
  - **15.1a** the production core, from the spike;
  - then, in parallel, **15.1b** a hole-filling packer, **15.1c** chart merging and **15.1d** large-chart speed.
  
  Bars still missed at the gate become known gaps in M7. ADR-0322 is withdrawn. The tables and layouts are on the "M15 Automatic UVs goldens" artifact.
- **R4. Thresholds**, approved:

| Metric | Bar |
|---|---|
| Flips, overlaps | 0 |
| L2 stretch (Sander et al. 2001) | ≤ 1.10 |
| L∞ stretch | ≤ 2.0 (≤ 3.0 on surface-nets meshes) |
| Utilisation (2-texel padding at 1024²) | ≥ 0.60 |
| Charts, seams | Reported; ours within 1.5× of xatlas |
| Time | ≤ 1 s per 100k triangles with all threads; reported, not asserted |
| Determinism (a gate item) | Bit-identical at 1, 2 and 8 threads; one pinned hash on Linux, with the Mac run on the pre-release list |

- **R5. Defaults change nothing.** Imports keep their existing UVs by default, so no existing artifact or golden changes until a step deliberately turns generation on.

### Spike protocol (15.0b and 15.0c; throwaway branches, only the metrics are kept)
- **A, xatlas:** an `xatlas-sys` prototype.
  - jpcy/xatlas is vendored unmodified at a pinned commit.
  - A forced-include header sends its platform maths (`sinf`, `cosf`, `atan2f`, `acosf`, `sqrtf` and the rest it calls) to Rust `libm` exports.
  - It is built with `-ffp-contract=off`, with `XA_MULTITHREADED` set to 0 and to 1 as two variants.
- **B, our own, in safe Rust:**
  - charts grown by normal deviation (Sander et al. 2003; Lévy et al. 2002);
  - LSCM in `f64`, solved by sequential conjugate gradient;
  - charts that flip are split and run again;
  - a skyline packer (Jylänki 2010) over charts rotated to their minimum-area box;
  - parallel across charts only;
  - ABF++ (Sheffer et al. 2005) if L∞ fails.
- **The corpus:**
  - a rock and a torus as OBJ files without `vt` lines;
  - `concordia-gen`'s SDF rock and `CanyonTile`;
  - Fox and our own `lamplighter.glb`;
  - FlightHelmet and BoomBox;
  - edge cases: one triangle, an open plane, a cylinder, a non-manifold edge, zero-area triangles.
- **The report:** a metrics table and UV layout images, on the "M15 Automatic UVs goldens" artifact.

### Steps and waves (one PR each, tests first, at most 4 implementers)
- **Wave 0:**
  - **15.0a** metrics and the corpus (`concordia-unwrap::metrics`);
  - **15.0b** spike A, in parallel with **15.0c** spike B;
  - then the author's decision and ADR-0320.
- **Wave 1:**
  - **15.1** `concordia-unwrap` (our own; split per R3 into 15.1a core, then 15.1b packing, 15.1c charts and 15.1d speed): `unwrap_has_no_flips_or_overlaps`, `reference_meshes_meet_the_stretch_bars`, `unwrap_is_identical_across_thread_counts`, `unwrap_output_hash_is_pinned`, `bad_meshes_are_refused_not_panicked`, `split_vertices_carry_every_stream`;
  - **15.2a** `concordia-import-obj`: `obj_without_uvs_imports`, `obj_groups_become_parts`, `obj_import_is_deterministic`;
  - **15.4a** the `uv1` view: `uv1_view_renders`, plus the golden `render/view_mode_uv1`.
- **Wave 2:**
  - **15.2b** import integration: `UvContext`, the settings, the derived-cache key, glTF version 7 and FBX version 6, notes on `ImportReport`. Tests: `missing_uvs_are_detected_before_the_zero_fill`, `uv1_generate_leaves_uv0_and_shading_unchanged`, `unwrap_hits_the_derived_cache`, `default_settings_keep_artifacts_byte_identical`, `skinned_mesh_keeps_weights_after_split`;
  - **15.4b** `asset.uv_stats` and the MCP tool `asset_uv_stats`: `uv_stats_reports_the_metrics_per_part`, `uv_stats_names_which_set_was_generated`.
- **Wave 3:**
  - **15.3** `gen` asks for `uv1: generate` on `Rock`, `Sdf` and `CanyonTile`: `generated_rock_gets_unique_uv1`, `provenance_output_hash_is_unchanged`;
  - **15.4c** `asset.unwrap` (a sidecar edit through `write_text`, with an actor) and its Studio tool: `unwrap_is_one_undo_step`, `undo_restores_the_previous_mesh`, `unwrap_without_actor_is_refused`;
  - **15.4d** `asset.uv_layout` (PNG): `layout_marks_every_chart_texel`;
  - **15.2c** Godot's `light_baking` mapping and the M17 note: `godot_static_lightmaps_maps_to_uv1_generate`.
- **Wave 4:** **15.5** the gate, the docs, the `AGENTS.md` files and the pre-release Mac rows.

### Amended gate (`just gate M15`)
1. `m15_obj_without_uvs`: the OBJ fixture imports with a generated `uv0`. It has 0 flips and 0 overlaps, meets the stretch and utilisation bars, and matches the pinned hash at 1, 2 and 8 threads.
2. `m15_generated_rock_uv1`: `gen.run` makes a rock with a unique `uv1`. Its `uv0` and its provenance output are bit-identical to before.
3. `m15_uv1_view`: a golden of the rock and the Fox, plus a numeric L∞ check (a golden alone can't prove "no visible distortion").
4. `m15_agent_unwraps_over_mcp`: `asset_unwrap`, then `asset_uv_stats`, then `txn_undo` restores the sidecar and the mesh hash.
5. `m15_defaults_change_nothing`: every existing glTF and FBX fixture's artifacts are byte-identical under default settings.
6. `m15_reimport_is_cached`: re-importing reports `cached: true`.

### Risks
| Risk | Mitigation |
|---|---|
| libm or FMA differences in xatlas | The forced-include redirect and `-ffp-contract=off`; the pin checked on both operating systems |
| Vertex splits grow meshes and change meshlets | Reported in `uv_stats`; off by default |
| The silent `uv1`→`uv0` fallback hides a missing set | `uv_stats` warns about slots that read a missing set |
| Large canyon meshes are slow | DDC caching, the time bar, charts in parallel |
| Fractured pieces lose uniqueness | A backlog item, not M15 |
| No Mac in the loop | Pinned hashes and pre-release rows, as fracture does |

### ADRs (block 0320–0339)
- **0320** The method (xatlas or our own) and the determinism contract.
- **0321** Where unwrapping runs: the settings, the `uv0`/`uv1` policy and the Unreal differences, the DDC key, the report.
- **0322** (if xatlas) Vendoring xatlas: the flags and the libm redirect.

## As built
(Each step fills its `#### 15.<n>` entry.)

#### 15.0a Metrics and the reference corpus
New crate `concordia-unwrap` (library) with the `metrics` module and, behind the dev-only `corpus` feature, the `corpus` module. API: `measure(&UvMesh, &MetricSettings) -> Result<UvMetrics, MetricsError>`, `uv_hash(uvs, indices)`, `STRETCH_CAP`, `MAX_RESOLUTION`; `corpus::{Corpus, CorpusMesh, CorpusError, NAMES, generate_obj}`.

**Metric definitions (as measured by the spikes and every later step):**
- **Stretch** (Sander et al. 2001): per triangle, Sₛ and Sₜ of the UV→3D map give a = Sₛ·Sₛ, b = Sₛ·Sₜ, c = Sₜ·Sₜ, Γ² = ((a+c) + √((a−c)² + 4b²))/2. The UVs of the *solid* triangles (non-zero 3D area) are scaled so their total |UV area| equals their total 3D area. `l2_stretch = √(Σ((a+c)/2)·A / ΣA)`, `linf_stretch = max Γ`. Zero-3D-area triangles are skipped; a solid triangle with collinear UVs contributes `STRETCH_CAP` = 10⁶ to both (and is a flip). No solid triangles: both 1.0.
- **Flips:** solid triangles whose exact UV winding opposes their chart's majority winding (by count; a tie counts as counter-clockwise), plus solid triangles with collinear UVs.
- **Overlaps:** pairs of triangles with non-collinear UVs whose UV interiors intersect. A uniform grid (√n cells a side, at most 1024) over the UVs' bounds; each pair is tested once, in the low corner of the cell ranges they share, with exact orientation tests (Shewchuk 1997). Touching along an edge or at a vertex doesn't count.
- **Charts:** vertices are welded by exact position bits (−0 = +0); faces join across an edge when they have bit-identical UVs at both its ends (−0 = +0 here too). Components of that relation.
- **Seams:** an edge (welded) is a seam when two of its faces disagree on the UVs at either end. `seam_length` is the sum of seam edges' 3D lengths (each edge once); `seam_length_normalised = seam_length / √(total 3D area)`.
- **Utilisation:** a `resolution²` texel grid over [0,1]². A texel is *touched* when its closed square meets a triangle's UV interior; the touched set is dilated by a (2p+1)² square, p = `padding_texels`; utilisation = used texels / resolution². So a packing that leaves exactly its padding between charts scores 1.0, and the bar (≥ 0.60 at 1024², 2 texels) measures packing efficiency at that padding. UVs outside [0,1]² are clipped there and counted per triangle in `out_of_unit_square`.
- `uv_hash`: BLAKE3 of `uvs.len()` (u64 LE), every UV's f32 bits (LE), `indices.len()` (u64 LE), every index (LE).

**The corpus** (`Corpus::workspace().load(name)` / `load_all()`; positions and indices only, no reference-port content): `obj_rock` (668 triangles) and `obj_torus` (1,024; genus 1, closed) as committed OBJs without `vt` in `crates/concordia-unwrap/tests/corpus/`, written by `generate_obj` from `concordia-gen`'s `Rock` and `Torus` and checked against it by `corpus_obj_files_match_their_generator`; `gen_sdf_rock` (the M4 canyon's first rock, 151,092 triangles) and `canyon_tile` (its first ground strip, 76,800); `fox`, `flight_helmet` (94,722), `boom_box` (Khronos, `CorpusError::Missing` when `just gltf-assets` hasn't run); `lamplighter` (ours); edge cases `one_triangle`, `plane_grid`, `open_cylinder`, `non_manifold_edge`, `zero_area_triangles`.

**Decisions:**
- **Exact orientation (Shewchuk's filter, then Two-Sum/Grow-Expansion over the six products)** for flips, overlaps and collinearity: every product of two `f32` is exact in `f64`, so the sign is exact for any finite UVs, with no platform dependence. A plain `f64` determinant can't tell a touching edge from a sliver overlap.
- **Triangle overlap by the edge-separation test:** convex polygons with disjoint interiors are separated by the line through one of their edges, so "no edge of either has the other entirely on or right of it" is exact and treats touching as disjoint.
- **Utilisation by rasterised coverage plus a square dilation**, not the exact UV area: the brief's "dilated by padding counted as used" needs a dilation, and a texel grid makes it exact, simple and deterministic. Touched texels are conservative (a texel a chart only grazes counts), as a baker would need it.
- **Charts and seams weld by exact position**, so a mesh whose importer split vertices at old seams still has one edge there; `uv_hash` and every result are independent of `HashMap` order (sorted vectors, union-find with the smaller index as root).
- **Flip majority by triangle count** (ties counter-clockwise): an area-weighted majority would let one large flipped triangle mark a whole chart flipped.
- **Empty meshes and bad settings are refused** (`NoTriangles`; `resolution` 1..=8192; `padding_texels` < resolution/2) rather than measured as zeros.
- **Generated corpus entries come from `concordia_gen::mesh::build`'s `MeshData`**, not the GLB bytes the provider writes: the GLB encodes the same positions and indices, and this avoids a parse. glTF entries are read with the `gltf` crate (default scene, node transforms applied, skinned meshes in their bind pose); OBJ entries with `tobj` (MIT), which 15.2a's importer will use too. Edge cases use `libm` trigonometry so a pinned unwrap hash can't move between platforms.
- **`opt-level = 2` for the crate in dev builds** (like `concordia-gen`): measuring a 150k-triangle mesh rasterises a 1024² grid and tests millions of pairs.

#### 15.1a `concordia-unwrap` core
Our own unwrapper (the author's decision, 2026-12-05; ADR-0320), brought over from spike 15.0c (`m15/15.0c-spike-own`) and hardened. API: `unwrap(&UnwrapInput, &UnwrapSettings, &JobSystem) -> Result<Unwrapped, UnwrapError>`, `Unwrapped { xref, indices, uvs, charts }`, `remap(xref, stream)`, `ALGORITHM_VERSION` (1), `UnwrapSettings { resolution, padding_texels }` (1024, 2). Modules `input topology chart lscm solve stretch flatten skyline outline pack unwrap geom`. Tests: `tests/unwrap.rs` (`unwrap_has_no_flips_or_overlaps`, `unwrap_is_identical_across_thread_counts`, `unwrap_output_hash_is_pinned` with five corpus pins, `output_keeps_the_source_triangles`, `split_vertices_carry_every_stream`), `tests/bars.rs` (`reference_meshes_meet_the_stretch_bars`, the whole corpus), `tests/robustness.rs` (`bad_meshes_are_refused_not_panicked`, `empty_meshes_unwrap_to_nothing`, `pathological_meshes_unwrap_validly`, `extreme_meshes_stay_well_formed`, proptests `random_soups_unwrap_validly_or_are_refused`, `extreme_soups_stay_well_formed`, `random_index_soups_never_panic`), `tests/perf.rs` (`unwrap_time_per_100k_triangles`, ignored, release, reported only), and unit tests per module (`lscm_of_a_planar_patch_is_isometric`, the split cap, the exact single-triangle layout, the sliver outline guard). Example `unwrap_report` (was `spike_report`). ADR-0320 written (Proposed); ADR-0322 withdrawn.

Decisions:
- **`UnwrapSettings` is only `resolution` and `padding_texels`.** The spike's knobs (60° cone, Γ ≤ 2.0 split, hull fill 0.7 above 0.2% of the area, CG 1e-9 / 2000, split depth 16) are an internal `TUNING` constant tied to `ALGORITHM_VERSION`. Why: no consumer needs them, and the 15.2b cache key then hashes only the two settings and the version.
- **Spike outputs kept bit for bit.** The five pinned hashes (`obj_rock`, `obj_torus`, `open_cylinder`, `non_manifold_edge`, `zero_area_triangles`) equal the spike's, so its metrics table stands; no tuning changed.
- **Split depth cap 16.** Past 16 halvings a still-failing piece is kept if it is valid (no flips, no boundary crossing) whatever its stretch or hull fill, and becomes single triangles if not. Why: halving already bounds depth by log₂ of the chart, but a pathological chart could solve LSCM at every level; the cap bounds that work deterministically and the output stays valid. It never triggers on the corpus (no chart reaches 2¹⁶ faces with failing pieces).
- **Single triangles LSCM leaves invalid are laid out exactly** (corner 0 at the origin, edge 01 on +u), only for solid triangles or non-finite UVs, so degenerate triangles keep the spike's output.
- **The outline packer refuses a scale at which a chart is wider than the atlas before rasterising it.** Found by the new sliver test: the area-based upper bound asked a 5e-19-area sliver for ~1e11 texels per unit, overflowing the mask width (a panic in debug, a huge allocation in release). Equivalent to the old result whenever the old code finished (such a mask never fits), so no hash moved.
- **Validity contract by input class.** Meshes on sane coordinates (the corpus, the grid-soup proptest) get 0 flips and 0 overlaps by `measure`. Beyond f32 precision (a 1e30-long sliver, coordinates spanning 1e-38 to 3e38) a solid triangle's UVs can collapse when rounded to f32 in the unit square; such output stays well formed (finite, in [0, 1]², triangles and `xref` intact), and the metrics count the collapsed triangle as a flip. Recorded in ADR-0320's consequences.
- **Isolated vertices are dropped** (no `xref` entry), and an empty mesh unwraps to an empty result rather than an error: there is nothing to refuse.
- **`UnwrapError` is `#[non_exhaustive]`** and gains `XrefOutOfRange` for `remap`.
- **Tests split into binaries** (`unwrap`, `bars`, `robustness`, `perf`) so mutant runs can name the cheap ones; `bars` unwraps the whole corpus (~15 s in the dev profile, `opt-level = 2`).
- **By-design differences:** xatlas (and Blender's Smart UV Project) make fewer charts on low-poly meshes and fill holes when packing; 15.1b and 15.1c close that. Unreal's lightmap UV generation is documented only as a per-mesh option writing a destination channel at a minimum resolution; our settings map onto it in 15.2b (ADR-0321).

#### 15.1b Hole-filling chart packer
The column height map is replaced by an occupancy-grid packer (`ALGORITHM_VERSION` 2): `outline` rasterises each chart to a `Mask` of row runs (the texels its closed triangles meet, with 1/256 texel of slack, square-dilated by the padding; its largest inscribed rectangle as `core`), and the new `occupancy` module places masks first-fit on row bitsets with each row's longest free run. The skyline still sets the floor scale; 8 bisection steps above it on the grid, whose layout is kept when it fits. `unwrap_timed` returns `StageTimes { charts, pack }`, and `unwrap_report` prints the packing stage's median separately. Tests: `small_chart_fills_a_ring_hole`, `packing_never_overlaps_with_padding` (proptest; its oracle is the utilisation metric's touched texels, exposed after the 15.4b merge as `concordia_uv_metrics::touched_texels`, which `utilisation` now uses too) in `pack`; `utilisation_does_not_regress`, `flight_helmet_utilisation_improves`, `packing_is_identical_across_thread_counts` in `tests/packing.rs`; unit tests for masks (ring holes, slack centring, quarter turns, the core rectangle) and the grid (bottom-up first fit, holes, row-run bookkeeping); `unwrap_output_hash_is_pinned` re-pinned deliberately (every layout moved).

Utilisation at 1024², padding 2 (15.1a → 15.1b; xatlas in the spike): obj_rock 0.641 → 0.649 (0.620); obj_torus 0.604 → 0.705 (0.601); gen_sdf_rock 0.703 → 0.897 (0.766); canyon_tile 0.792 → 0.819 (0.688); fox 0.657 → 0.776 (0.605); **flight_helmet 0.684 → 0.913** (0.894); boom_box 0.786 → 0.861 (0.666); lamplighter 0.925 → 0.930 (0.803); one_triangle 0.254 → 0.255; plane_grid 1.000; open_cylinder 0.786; non_manifold_edge 0.750; zero_area_triangles 0.990 (unchanged). Layouts: `target/m15-15.1b-layout-{flight_helmet,gen_sdf_rock}-{before,after}.png`.

Decisions:
- **Masks are conservative supersets of the metric's touched texels**, widened by 1/256 texel and centred in their whole texels (so a chart edge never sits on a texel boundary, where the slack would cost a row). Why: the final UVs are rounded to `f32`; the slack covers that rounding up to 16384², and without centring every chart paid an extra row and column. The skyline fallback uses the same centring, so a chart placed by either never touches a texel inside another's padding, even at padding 0 (15.1a could share a texel there; the proptest's first seed).
- **Padding semantics unchanged:** each chart owns its touched texels dilated by the padding, so charts are `2 × padding` apart, as the utilisation metric (and 15.1a) count it.
- **First fit, rows bottom-up then columns, four quarter turns, lowest top then leftmost.** Why: the brief's fixed scan order; the lowest top keeps the fill front low like the skyline, and in the bisection's tight steps it drops small charts into holes. No mirroring: it would flip the winding, and four turns already beat xatlas on every corpus mesh.
- **Largest UV area first** (then longest side, then index): rings and large charts are placed before the small charts that fill their holes; the order is the same at every scale.
- **Speed without changing the result:** row bitsets; each row's longest free run (rows too narrow for every mask row are skipped whole); a sliding first fit per row band; one rasterisation per chart and step (the other turns rotate the mask); and each mask's core rectangle, whose first free row is cached per size (and bounded by smaller sizes' rows) because occupancy only grows. These cut the scanned rows about 5× on flight_helmet (op counts, not timings).
- **Sequential 8-step bisection**, not a parallel k-ary search: a 3-round, 7-candidate search was tried (same candidates at any thread count, so deterministic) but costs 21 packs on one thread for +0.1% utilisation, and its wall-time gain could not be measured here. The packing stage is reported separately for the lead's idle-machine run; a parallel search is the next lever if it misses the time bar.
- **`unwrap_timed` / `StageTimes`** are public so the example can report packing separately; `unwrap` calls it and drops the times, which never touch the output.
- **15.1a's height-map tests** (`HeightMap::best_drop` width refusal, least-waste turn choice) went with the height map; their intents are kept where they still apply (`a_mask_wider_than_the_atlas_does_not_fit`, the zero-width/height and point-only masks, the skyline fallback's padding and turn tests, now allowing the slack's centring).
- **By-design differences:** xatlas's documentation describes a bitmap packer that can also place charts at random positions with a fixed attempt count; ours is always the exhaustive first fit, which is deterministic by construction. Unreal and Godot document lightmap UV packing only as settings (minimum resolution, padding), not the algorithm.

#### 15.1c Fewer, cleaner charts
Chart merging after flattening (new module `merge`) and crease-following splits (new module `split`, replacing the median-plane halving in `flatten`), with a utilisation floor over the merge rounds in `unwrap`. `ALGORITHM_VERSION` 3 (15.1b took 2). Tests: `tests/charts.rs` (`merging_reduces_charts_without_breaking_bars`, `chart_counts_are_within_one_and_a_half_xatlas` with xatlas's counts pinned from the 15.0b log, `seam_length_does_not_grow` against 15.1a's pinned seams; every corpus mesh), unit tests `merge::tests::{merge_order_is_deterministic, a_round_takes_each_piece_once_and_skips_failed_pairs, a_failed_pair_is_not_retried_after_either_side_grows, a_flat_grid_cut_into_strips_merges_back_into_one_piece, a_union_over_the_face_cap_is_not_merged, a_union_that_would_stretch_past_the_limit_is_not_merged}`, `split::tests::{a_split_follows_a_crease_off_the_middle, a_split_border_on_a_flat_grid_is_short, every_face_lands_in_exactly_one_part}`, `stretch::tests::l2_stretch_of_a_two_to_one_squash_is_known`, `flatten::tests::a_boundary_that_touches_itself_is_not_valid`, and tests for the mutation sweep's expected survivors (failure inheritance from either side, collapsed triangles, the split's ties and unreached faces, utilisation above the metrics cap, the utilisation floor, the tuned L2 limit, face cap and merging-off knob). 15.1b's `utilisation_does_not_regress` moved to the lib test `packer_alone::utilisation_does_not_regress`, unchanged floors, run with merging off. `unwrap_output_hash_is_pinned` re-pinned deliberately on 15.1b's packer (obj_rock, obj_torus, open_cylinder moved; the other two pins are unchanged).

Charts, normalised seams and utilisation per corpus mesh (1024², padding 2; xatlas's charts from the 15.0b log; every R4 bar met, 0 flips and 0 overlaps everywhere, 1/2/8 threads identical). Utilisation is shown against 15.1a and 15.1b (unmerged, 15.1b's packer) so the trade is visible:

| mesh | charts 15.1a → 15.1c (xatlas, 1.5× bar) | seams 15.1a → 15.1c | L∞ | util 15.1a / 15.1b → 15.1c |
|---|---|---|---|---|
| obj_rock | 26 → 8 (14, 21) | 9.14 → 5.35 | 1.55 | 0.641 / 0.649 → 0.669 |
| obj_torus | 22 → 16 (14, 21) | 8.73 → 7.43 | 1.09 | 0.604 / 0.705 → 0.683 (unmerged: every merge round packs under 0.60) |
| gen_sdf_rock | 848 → 393 (904) | 45.52 → 31.87 | 2.00 (≤ 3.0) | 0.703 / 0.897 → 0.834 |
| canyon_tile | 107 → 42 (28, 42) | 18.74 → 13.90 | 1.63 | 0.792 / 0.819 → 0.755 |
| fox | 97 → 48 (70) | 24.67 → 15.28 | 1.75 | 0.657 / 0.776 → 0.782 |
| flight_helmet | 2861 → 1314 (3536) | 100.97 → 73.96 | 1.98 | 0.684 / 0.913 → 0.896 |
| boom_box | 152 → 117 (117) | 16.05 → 11.17 | 1.97 | 0.786 / 0.861 → 0.716 |
| lamplighter | 120 → 90 (120) | 21.68 → 18.39 | 1.38 | 0.925 / 0.930 → 0.907 |
| open_cylinder | 4 → 2 (4) | 2.26 → 1.13 | 1.00 | 0.786 / 0.786 → 0.782 |
| one_triangle, plane_grid, non_manifold_edge, zero_area_triangles | unchanged | unchanged | | unchanged |

Layouts before and after: `target/m15-15.1c-layout-{fox,obj_rock,obj_torus}-{before,after}.png`.

Decisions:
- **Merging in rounds, by shared border length.** Each round sorts neighbouring pairs by shared 3D border length (longest first, ties by piece ids), takes them greedily with each piece at most once, flattens the unions in parallel and applies them in that order. Why: the brief's deterministic order (Sander et al. 2003, Julius et al. 2005) with the parallelism kept; output is bit-identical at 1, 2 and 8 threads.
- **A union is kept when it passes the split test (valid, Γ ≤ 2, hull fill) and also has L2 ≤ 1.05 and a hull fill no lower than its parts' joint hull fill** (their area over their summed hull areas). Why: without the last two, merging took obj_rock to 4 charts at utilisation 0.53 and obj_torus to L2 1.096; a sweep of hull-fill floors, area caps and L2 limits (target/m15-15.1c-sweep*.txt) found the joint-hull rule kept packing best with no area or hull floor knob.
- **Failures are inherited.** A pair that failed stays failed when either side later grows. Why: the union of a grown piece with the same neighbour almost always fails too, and retrying made gen_sdf_rock's merge cost unbounded; this bounds the solves to about the number of neighbouring pairs plus merges.
- **Unions over 4096 faces aren't tried.** Why: each attempt is a fresh LSCM solve; large unions on the big meshes dominated the cost. 4096 against 8192 left canyon_tile and flight_helmet unchanged and gen_sdf_rock at 398 against 325 charts (xatlas 904).
- **Utilisation floor.** If the fully merged layout packs below 0.60, earlier merge rounds are packed from the most merged down and the first at 0.60 is kept (or at the unmerged layout's own utilisation when that is lower; the unmerged layout when none is). Only rounds that merge something are counted. Why: R4's bar must hold whatever the packer does with merged shapes, and 15.1b's grid packer is not monotone in the rounds (obj_rock packs 0.58 at rounds 2–7, 0.67 at 8–9 and 0.58 at 10–11), so 15.1c's first bisection fell back to 25 charts; the scan costs one pack when the last round passes, which it does on every large corpus mesh.
- **Fewer charts are traded for density, within R4 (the lead's decision).** The merged pipeline is held to utilisation ≥ 0.60 and charts ≤ 1.5× xatlas at once; merging lowers utilisation against the unmerged 15.1b layout on canyon_tile, boom_box, lamplighter, gen_sdf_rock and flight_helmet (table). The floor is not raised to the unmerged utilisation, as that would undo merging where it matters. 15.1b's `utilisation_does_not_regress` guards the packer, so it now runs with merging off (`Tuning::merge_max_faces` 0, internal) and keeps its 15.1a floors unchanged.
- **A piece whose boundary touches itself is not valid.** A boundary vertex within 1e-4 of the piece's extent of a boundary edge it isn't on counts as a self-intersection, as a proper crossing does. Why: on 15.1b's packer flight_helmet had 2 overlaps in some merge rounds, both inside one merged piece whose boundary touched itself at a T-junction (exact in `f64`; the packer's scale, turn and `f32` rounding pushed the corner through by an ulp, depending on the layout).
- **Crease-following splits.** Seeds at the ends of a double sweep of centroid shortest paths; two fronts grow at once with step cost distance × (1 + 10 (1 − cos dihedral)); up to 8 smoothing passes move a face to the side holding most of its neighbours. Why: the median-plane halving cut straight through faces and left jagged, long borders; this follows creases (Lévy et al. 2002's feature-guided growth) and shortens seams. 15.1a's tests of the median split's axis and tie order (`an_axis_tie_splits_along_x`, `a_median_tie_goes_by_face_index`) were removed with it.
- **Vertices used only by collapsed (zero 3D area) triangles are moved onto the nearer corner they share**, and collapsed triangles no longer count toward a piece's boundary edges. Found by the 5000-case `random_soups_unwrap_validly_or_are_refused` (seed committed): LSCM gives such a vertex no energy, so its UV was arbitrary and a collapsed sliver poked into its neighbour (1 overlap); and a triangle like (0, 0, 1) walked edge 0–1 both ways, hiding it from the crossing test. Both are 15.1a behaviours; no pinned hash moved.
- **`stretch::l2_stretch`** (per piece) shares `max_stretch`'s area normalisation and singular values (refactored, bit-identical). **`concordia_uv_metrics::utilisation_of`** (new, public) reuses `measure`'s validation and coverage, so the floor is the bar's own definition.
- **Seams and charts are compared with `measure`**, which is independent of packing positions, so the tests survived 15.1b's packer; the utilisation half of the bars was rechecked on it (table).
- **By-design differences:** xatlas makes fewer charts on boom_box (117 = 117) and canyon_tile (42 against 28, at the 1.5× bar); ours keeps L∞ ≤ 2 where xatlas reaches 3.78 on canyon_tile.

#### 15.1d Large-chart speed
The LSCM normal equations are now solved exactly by a sparse Cholesky factorisation (new modules `order`: geometric nested dissection; `cholesky`: up-looking factorisation along the elimination tree, then two triangular solves), with 15.1a's Jacobi-PCG kept as the fallback. The matrix is assembled from its 2×2 vertex-block pattern instead of sorted triplets. Both of `pack`'s scale searches (15.1b's grid search and the rectangle fallback) run through a new `bisect` that tests the next steps' midpoints in parallel and follows the sequential path, so packing output is unchanged. 15.1c's merge rounds flatten each union through `flatten_piece` → `lscm::flatten`, so they use the direct solve too. Merged after 15.1b and 15.1c: `ALGORITHM_VERSION` 3 → 4 (the solve changes the output); four of the five pins moved (`zero_area_triangles` kept its hash). Tests: `solver_converges_to_the_same_answer` and `a_singular_system_falls_back_to_conjugate_gradients` (lscm), `cholesky_solves_a_spd_system_in_any_order`, `cholesky_solves_a_dense_block_exactly`, `cholesky_refuses_a_singular_matrix`, `cholesky_refuses_fill_past_the_budget`, `nested_dissection_fills_less_than_the_natural_order`, `an_empty_matrix_factors_to_nothing` (cholesky), `nested_dissection_is_a_permutation`, `nested_dissection_puts_a_separator_last`, `a_small_matrix_keeps_its_order` (order), `zeros_sum_added_values_like_triplets` (solve), `bisection_matches_the_sequential_loop_at_any_thread_count`, `one_thread_tests_only_the_sequential_midpoints`, `more_threads_take_fewer_rounds` (bisect); `unwrap_is_identical_across_thread_counts` unchanged; `tests/perf.rs` renamed `unwrap_time_per_100k_triangles_report` and now also reports fox and one_triangle (the fixed cost per call). Mutant follow-up tests: `a_pivot_under_the_floor_is_refused`, `nested_dissection_fill_on_a_grid_is_pinned` (cholesky); `ties_on_the_cut_axis_go_by_row_index` (order); `lscm_charts_factor_within_the_fill_budget`, `the_fill_budget_is_32_times_the_matrix` (arrow matrices, 190 rows fit and 191 don't), `a_non_finite_solution_is_refused`, `the_normal_pattern_stores_each_entry_once`, `each_unknown_orders_by_its_vertex_guess`, `flatten_output_is_pinned` (lscm); `levels_per_round_fit_the_threads`, `a_short_last_round_takes_only_the_steps_left` (bisect); `the_rectangle_search_takes_24_bisection_steps_past_the_first_fit` (pack). After merging 15.1c: `hull_fill_ties_within_rounding_keep_the_union`, `a_union_with_a_flat_triangle_is_refused`, `a_union_without_flat_triangles_is_kept` (merge); `a_piece_with_a_flat_face_is_not_good`, `flattening_sets_a_flat_face_apart`, `only_distinct_corners_on_a_line_make_a_face_flat` (flatten); a new `random_soups_unwrap_validly_or_are_refused` seed. Second mutant follow-up (26 entries, 9 survived at first): `a_union_that_fills_its_hull_less_than_its_parts_is_refused` (merge), `a_factor_past_the_fill_budget_is_refused` (lscm: an arrow whose hub the guesses order first), and in pack, after splitting the rectangle search into `rectangle_scale_bound` and `search_scale` (the scale test passed in), `the_rectangle_bound_is_the_tighter_of_area_and_length`, `a_search_with_no_pass_above_its_first_fit_keeps_that_fit` and `the_search_halves_up_to_64_times_for_a_first_fit`. Four of the nine were already killed by `--lib` tests their entries didn't run; those entries now run `--lib`. Equivalent mutants: the pivot test's `diagonal > 0.0` and `d.is_finite()` are implied by `d > 1e-12 · diagonal`, because `d` starts at the diagonal and only has non-negative squares subtracted, so `d ≤ diagonal`; a diagonal that is zero, negative, NaN or +∞ fails the comparison anyway.

**Profile** (release, one mesh, before the change; `perf` is not permitted on the dev machine, so a temporary timing trace, not committed; shares, not timings, since the machine was loaded):
- gen_sdf_rock: about 83% of an unwrap in the conjugate gradient, dominated by 57 solves per unwrap that hit the 2000-iteration cap unconverged: the three charts of 30–38k faces and their first two levels of split halves. Sorting the normal-equation triplets (72 per triangle) was another ~9%, packing ~7%, the stretch/validity checks under 1%.
- fox (576 triangles): ~97% packing (the outline scale search: 8 bisection steps, each rasterising every chart in four turns onto a 1024² height map); flattening is a few milliseconds. That is the fixed per-call cost.
- flight_helmet: packing about two thirds, flattening one third.
- After: the rock's largest chart (39,674 unknowns) factors with a fill of 4.7× the matrix's entries; numeric factorisation is now most of the flatten time, the ordering ~5%. The flatten work on the rock is several times smaller and its critical path is one large chart (about a third of the total flatten work), so it now parallelises across the three large charts. The lead measures the times on an idle machine.

**Corpus quality, 15.1c (main, its table above) → 15.1d** (`unwrap_report --no-time`, 1024², padding 2): every R4 bar met, 0 flips and 0 overlaps everywhere, charts within 1.5× xatlas, 1/2/8 threads identical.

| mesh | charts (xatlas) | L2 | L∞ | util | seams (norm) |
|---|---|---|---|---|---|
| obj_rock | 8 → 8 (14) | 1.024 | 1.55 | 0.669 → 0.669 | 5.35 → 5.35 |
| obj_torus | 16 → 16 (14) | 1.002 | 1.09 | 0.683 → 0.683 | 7.43 → 7.43 |
| gen_sdf_rock | 393 → 368 (904) | 1.030 | 2.00 (≤ 3.0) | 0.834 → 0.819 | 31.87 → 32.38 |
| canyon_tile | 42 → 42 (28; bar 42) | 1.006 | 1.63 | 0.755 → 0.756 | 13.90 → 13.90 |
| fox | 48 → 46 (70) | 1.002 | 1.75 | 0.782 → 0.770 | 15.28 → 15.09 |
| flight_helmet | 1314 → 1302 (3536) | 1.005 | 1.98 | 0.896 → 0.900 | 73.96 → 73.80 |
| boom_box | 117 → 115 (117) | 1.016 | 1.97 | 0.716 → 0.716 | 11.17 → 11.14 |
| lamplighter | 90 → 63 (120) | 1.006 | 1.38 → 1.47 | 0.907 → 0.879 | 18.39 → 15.16 |
| open_cylinder | 2 → 2 (4) | 1.000 | 1.00 | 0.782 | 1.13 |
| one_triangle, plane_grid, non_manifold_edge, zero_area_triangles | unchanged | | | | |

Exact solves tie more hull fills that the PCG's rounding used to split, so merging goes a little further (lamplighter most).

Decisions:
- **An exact sparse Cholesky instead of a stronger preconditioner.** Why: the time went into solves that never converged; IC(0) or SSOR cut the iteration count by a constant factor and would still cap on the largest charts, while a factor under nested dissection costs about O(n^1.5) on a surface chart, is exact, and is sequential with a fixed operation order (`sqrt` is correctly rounded), so determinism is unchanged. The output changes (the large charts are now actually solved), so `ALGORITHM_VERSION` is bumped and the pins re-pinned deliberately.
- **Geometric nested dissection on the chart's planar projection** (median split along the longer axis, `(coordinate, index)` order; the separator is the low half's rows coupled to the high half; regions of ≤ 64 rows in index order) rather than minimum degree. Why: the planar positions are already there, it is short and deterministic, and it gives a 4–5× fill on the corpus's large charts (and at least half the natural order's fill on a 64² grid, by test).
- **15.1a's PCG stays as the fallback** when a pivot is not above 1e-12 of its diagonal entry (a singular system: energy components without a pin, e.g. triangles joined at a single vertex) or the factor would exceed 32× the matrix's entries (a memory bound for pathological charts). Why: the PCG handled those before, and they keep the 15.1a behaviour.
- **Pattern-first assembly.** The normal equations' pattern is a full 2×2 block for every pair of free vertices sharing a triangle; values are accumulated row by row into it, starting from −0.0 (the additive identity). Each entry gets its terms in the same order as the stably sorted triplets did, so the PCG path still reproduces 15.1a's five pins bit for bit (checked by switching `flatten` to the PCG and running `unwrap_output_hash_is_pinned`). `Csr::from_triplets` is now test-only.
- **Parallel packing bisection with output identical at any thread count.** A round tests all `2^k − 1` midpoints of the next `k` steps (`2^k − 1 ≤ threads`, `k ≤ 4`) and then walks the path the sequential loop takes. The midpoints are computed by the same expressions, so the chosen scale and layout never depend on the thread count; only the speculative work does, which differs from `JobSystem`'s rule of thread-independent chunking but not from its guarantee (bit-identical results). One thread tests exactly the sequential midpoints. Both searches use it: 15.1b's grid search (its "sequential 8-step bisection") now runs its steps through `bisect`, with the same midpoints and the same chosen scale.
- **Hull-fill ties within 1e-9 keep the union** (15.1c's `union ≥ joint` test). Why: with exact solves, two rectangles and their union all fill 1 up to the last bits, and `≥` decided those ties by rounding: the flat grid in strips no longer merged back into one piece. 15.1c's test counts that changed, old → new: `unwrap_tuned_follows_the_merge_tuning`'s 12-step staircase 8 → 3 charts (its unions are all exact strips; 8 came from the PCG's rounding); `unwrap_tuned_follows_the_utilisation_floor` was rewritten, because rounds 1 and 2 now pack 0.76, above the unmerged 0.75, so a raised floor no longer separates them: the staircase merges 12 → 6 → 3 → 2 → 1 packing 0.75, 0.76, 0.76, 0.19 and 0.09, the tuned floor 0.60 backs off past the last two rounds to 3 charts, and a floor of 0.05 takes 1.
- **A piece with a flat face (distinct corners on one line in 3D) is not good**, so splitting sets the face apart as its own one-triangle piece (and past the split cap it falls to single triangles). Why: the 5000-case `random_soups_unwrap_validly_or_are_refused` found 2 overlaps (seed committed): valid UVs make a flat face a positive sliver in `f64`, which the packer's scale and `f32` rounding can turn over onto its neighbours. Main's PCG path gives the same 2 overlaps on that soup, with or without merging, so it is a 15.1a/15.1c gap, not the solve's. Collapsed faces (a repeated corner) are not flat: their UVs repeat a corner too.
- **Not done, with reasons:** no warm start (a direct solve does not use one); no cheaper stretch check (under 1% of the flatten); no re-solve avoidance after splits (each half is a different LSCM problem with its own boundary, and halves cost about a third of their parent); no parallelism inside a chart (the largest chart's chain of solves is the critical path; a follow-up if the lead's timings miss the bar).
- **Determinism tests:** the existing `unwrap_is_identical_across_thread_counts` (1, 2, 8 threads) and `unwrap_output_hash_is_pinned` cover the new solve; `bisect` has its own at 1, 2, 3, 8 and 24 threads.
- **References:** Davis 2006 (*Direct Methods for Sparse Linear Systems*, ch. 4: up-looking Cholesky, elimination tree, row patterns as tree reaches; from the text, CSparse not read), Liu 1990 (elimination trees), George 1973 (nested dissection), Saad 2003 (PCG), Lévy et al. 2002 (the LSCM system).

#### 15.2a OBJ importer
`concordia-import-obj` (importer `obj`, version 1) parses with `tobj` 4.0.5 (MIT, no default features) and finishes everything through `concordia-import-model`; `concordia-app`'s `model_importers()` registers it beside glTF and FBX. Tests: `obj_without_uvs_imports` (the corpus `obj_rock`, `concordia-unwrap/tests/corpus/rock.obj`), `obj_groups_become_parts`, `obj_v_is_flipped`, `obj_mtl_maps_to_material`, `missing_mtl_is_a_warning_not_a_failure`, `obj_import_is_deterministic` (`tests/import.rs`), `malformed_obj_is_refused_not_panicked` and the proptest `random_obj_lines_never_panic` (`tests/robustness.rs`), unit tests for grouping and the MTL mapping, and `project::assets_module_imports_obj_through_the_api` in `concordia-app`.

**The 15.2b seam.** `mesh::build_part` concatenates a part's tobj meshes and then calls `finish_mesh`; a file without `vt` reaches that point with `uv0` empty, so 15.2b's `UvContext` unwrap goes between the two (and makes `generate_if_missing` the OBJ default). Until then such a part's `uv0` is zero-filled, as for glTF and FBX.

Decisions:
- **The FBX material mapping moved to `concordia-import-model`** (`MaterialValues`, `TextureFile`, `import_textures`, `import_materials`), unchanged, and both importers use it. Why: the brief asks to reuse it rather than write a parallel MTL → slab path; FBX tests pass unchanged and the warning text is now format-neutral.
- **A mesh per `o`/`g` name, a part per material.** tobj starts a new model at every `o`, `g` or `usemtl` change; models with the same name merge into one mesh and runs of one material into one part, in order of first use (`mesh/<mesh>/<part index>`). Why: Unreal imports an OBJ as a static mesh with one material slot per material; glTF and FBX use the same sub-path shape. Faces outside any `o`/`g` form a mesh named after the file (Unreal names the mesh after the file).
- **Meters, Y-up, no transform; V flipped.** OBJ has no unit or axis convention, and exporters (Blender, Maya, Houdini) write Y-up by default. `finish_mesh` expects glTF's V-down UVs.
- **Welding is tobj's `single_index`** (one vertex per distinct (v, vt, vn) triple), faces are fan-triangulated, and points and lines are skipped. tobj parses `l` like `f`, so a polyline of three or more vertices would become triangles; `l` statements are removed before parsing (found by the 15.2a mutant follow-up). Smoothing groups (`s`) are ignored, and missing normals are computed smooth by `finish_mesh`. A stream only some corners of a part have (`vt`, `vn`, vertex colours) is dropped with a warning rather than misaligned. Godot and Blender split by smoothing group; Unreal recomputes normals: by-design differences.
- **MTL mapping:** `Kd` × `d` is the base colour and alpha (alpha below 1 blends), metallic is 0, roughness is `sqrt(2 / (Ns + 2))` (the Blinn-Phong-to-GGX approximation; the slab default without `Ns`), `Ke` is emission at strength 1 (times the project's emission scale, as FBX), and `map_Kd`, `map_Bump`/`bump`, `map_Ke` are the base-colour, normal and emissive textures. Options before a texture's file name (`-bm 1.0 n.png`) are skipped. `bump` is read as a normal map, as Blender's exporter writes it; a true height map would be misread. `Ka`, `Ks`, `Ni`, `illum` and `map_d` are ignored.
- **Missing companions are warnings.** A missing or unparsable `.mtl` logs a warning and its materials are the default; a missing texture logs a warning and the material keeps its factor (the shared FBX behaviour). A malformed OBJ (not UTF-8, bad numbers, indices out of range, non-finite values, no faces) is an `AssetError::Import` starting `OBJ: `.
- **tobj panics are caught.** tobj 4.0.5 indexes unchecked on some inputs (a short `Kd` line, a relative index before the first `vt` overflows), so each tobj call runs under `catch_unwind` and a panic becomes the refusal above. Why: public APIs must not panic on bad input, and tobj is used unmodified.
- **No `OutlineReader`.** Godot imports an `.obj` as a `Mesh` resource, not an instanced scene, so registering an outline would make Godot projects place OBJ files as scenes; that mapping belongs to a Godot step, not this one.
- **`tobj` without default features** (no `ahash`): its hash maps are only looked up, so output order is file order, and the same spec as 15.0a's corpus loader keeps one lock entry.

#### 15.2b Import integration
`concordia-import-model::uvs` (`UvsMode`, `Uv1Mode`, `UvResolution`, `UvSettings`, `UV_PADDING_TEXELS`, `UvContext`, `generate_uvs`, `finish_part`) runs the 15.1a unwrap on each material part before `finish_mesh` in the glTF (version 7), FBX (6) and OBJ (2) part builders. `ModelSettings` gains `uvs`, `uv1` and `uv_resolution`. `concordia-assets` gains `UvProvenance`/`UvGeneration`, `ImportOutput::{notes, uv_provenance}`, `ImportReport::notes`, `asset.import`'s `notes`, `AssetDb::uv_provenance` and a versioned import index. ADR-0321 is completed (still Proposed). Tests: `concordia-import-model/tests/uvs.rs` (`missing_uvs_are_detected_before_the_zero_fill`, `keep_is_the_default_and_changes_nothing`, `uv1_generate_leaves_uv0_and_shading_unchanged`, `split_vertices_carry_every_stream`, `regenerate_replaces_uv0_and_retangents`, `both_sets_share_one_unwrap`, `unwrap_hits_the_derived_cache`, `corrupt_cache_entries_are_rebuilt`, `isolated_vertices_are_dropped`, `charts_that_do_not_fit_suggest_a_larger_uv_resolution`, `bad_uv_settings_are_refused_naming_the_field`, `defaults_json_does_not_list_the_uv_keys`) plus unit tests in `uvs.rs`; `concordia-import-gltf/tests/uvs.rs` (`default_settings_keep_artifacts_byte_identical`, `skinned_mesh_keeps_weights_after_split`, `generated_uvs_are_identical_across_thread_counts`, `import_report_names_the_generated_sets`); `concordia-import-fbx/tests/uvs.rs` (`default_settings_keep_artifacts_byte_identical`); `concordia-import-obj/tests/import.rs` (`obj_without_uvs_gets_generated_uv0`, `obj_with_uvs_keeps_them`); `concordia-assets/tests/import_notes.rs` (`notes_reach_the_report_fresh_and_cached`, `uv_provenance_is_read_per_part`, `old_import_index_is_reimported_not_an_error`, `loading_through_an_old_import_index_reimports_not_errors`). After the mutant sweep (39 of 40 killed on the first run): `fbx_importer_version_is_6`, `fbx_parts_generate_uvs_as_the_settings_ask`, `gltf_importer_version_is_7`, `the_padding_reaches_the_unwrap`, `partial_streams_finish_mesh_fills_are_dropped_not_carried` and `a_cached_unwrap_with_fewer_triangles_is_rebuilt` (the survivor, `fits-ignores-triangle-count`). With 15.4b merged first, 15.2b wires `UvSetStats::generated` (each set's `UvGeneration` from `AssetDb::uv_provenance`) and owns `uv_stats_names_which_set_was_generated` (`concordia-import-gltf/tests/uv_stats.rs`).

Decisions:
- **The UV keys are left out of `ModelSettings::defaults()`.** A fresh sidecar's settings are written from it, and those settings are hashed into the import key; listing the keys would change every new import's key. Missing keys take their defaults, so the canonical settings text of glTF and FBX sidecars is unchanged.
- **"Import keys unchanged" is pinned at the old importer version.** The brief asks for both the version bumps and unchanged keys, which can't both hold: the version is part of the key. The byte-identity test pins each fixture's artifact hash and its import key computed with the pre-bump version (6 for glTF, 5 for FBX) and a fixed platform string, so only the version moves the key. Pins were captured on main before any change: 14 glTF files (the hand-made fixtures and every Khronos sample) and all 7 FBX fixtures.
- **OBJ's default is an override in `ObjImporter`,** both in its `default_settings()` (so new sidecars show `"uvs": "generate_if_missing"`) and when importing (a missing or null `uvs` gets it, so sidecars written by OBJ version 1 follow R2 too).
- **`uv_resolution` uses the unwrapper's range, 16..=16384** (15.1a's API), not 1..=8192, and is a validated newtype (`UvResolution`); padding is fixed at 2 texels. Every bad value is refused with an error naming `uvs`, `uv1` or `uv_resolution` (hand-written `Deserialize`, like `meshlets`).
- **`generate_uvs` returns `Option<UvProvenance>`** rather than a separate `UvNote`: the provenance is what 15.4b reads, and the notes are made from it (`UvProvenance::notes(sub)`), so the two can't disagree. `finish_part` records both and then finishes the mesh, so every importer calls one function.
- **Provenance is stored in the import index, not in `MeshData`** (approved shape, agreed with 15.4b through the lead): a `MeshData` field would change every mesh's postcard bytes.
- **The import index is versioned by a leading magic** (`concordia-index-2`), not by a key salt: a salt in `import_key` would change every import key. An index without the magic (written before 15.2b) is a miss and the asset re-imports, never an error. An old blob starts with a varint artifact count, so it would have to spell out the magic by chance.
- **Writing `uv0` clears the tangents** in both `generate_if_missing` and `regenerate`: tangents follow `uv0`, so MikkTSpace has to run again.
- **Partial streams:** normals, tangents and `uv0` that don't cover every vertex are dropped before the split (`finish_mesh` would have recomputed them anyway); a partial `uv1`, colour, joint or weight stream is an error with `validate`'s wording, as before.
- **Unreferenced source vertices are dropped** when generation runs. The unwrap's output names only referenced vertices; imported meshes almost never have unreferenced ones, and they can't be drawn. Tested by `isolated_vertices_are_dropped`.
- **`DoesNotFit` is an import error** naming the part (the importers prefix the sub-path) and asking for a larger `uv_resolution`.
- **The unwrap cache entry** is a postcard `CachedUnwrap` (xref, indices, UVs, charts) under `DdcKey::of("concordia-unwrap", format 1, ALGORITHM_VERSION, resolution, padding, positions, indices)`; a hit that doesn't decode or whose references fall outside the mesh is rebuilt. Like meshlets, it survives unrelated setting changes.
- **Report notes say "generated" for a set the source lacked and "regenerated" for one it replaced** (`mesh/<m>/<p>: uv0 generated (12 charts, 1.34× vertices)`). `asset.import` returns them as `notes`, omitted when empty, so existing results are unchanged.
- **The Fox's test asserts `>=` vertices, not `>`.** The Fox is a triangle soup, so every corner is already its own vertex and seams need no new ones (a mistake in the first failing-test commit, corrected when it ran).
- **`asset.uv_stats` reports generation per set, not the full provenance** (the lead's call): `UvSetStats::generated: Option<UvGeneration>`, absent when the set came from the source (serialised `"Filled"`/`"Replaced"`; the Reflect derive refuses `rename_all`, so variants keep their Rust names as `UvSet` does). The full `UvProvenance` stays in the Rust API and the import notes. Why: the M15 additions keep the tech-artist role under the ADR-0073 budget. With `MeshUvs.generated: Option<UvProvenance>` the role measured about 50,093 tokens against 50,000; per-set it is about 49,787 after tightening descriptions on the tools 15.2b touched (no field removed, no behaviour change): `asset.uv_stats`'s method description, `UvSetStats.flips`, `utilisation` and `seam_length_normalised`, the new `generated`, and `asset.import`'s `notes`.
- **Unreal:** generated UVs go to `uv1` with `uv1: generate`, as "Generate Lightmap UVs" writes channel 1; generation is off by default (ADR-0321). **Godot** generates UV2 only for lightmaps at import (`light_baking`), mapped in 15.2c; **Blender/xatlas** pack lightmap UVs on request only. By-design differences, recorded in ADR-0321.

#### 15.2c Godot `light_baking` → `uv1: generate`
`concordia-import-godot/src/map/import_params.rs` maps `meshes/light_baking`: Static Lightmaps (2) sets the new `IxAsset.generate_uv1` (interchange 1.8), which lowering writes as `uv1: generate` in the model copy's sidecar. `concordia-interchange` lowers it (`lower/assets.rs::model_settings`; on a non-model asset it is `Dropped`) and `apply.rs` now overlays planned settings on the importer's defaults key by key (`overlay`), as `PlannedAsset::settings` already documented. `concordia-import-model`'s `Uv1Mode` gains `name` and `Serialize`. `plans/M17-unity-import.md` gets the Unity note (Notes). Tests: `godot_static_lightmaps_maps_to_uv1_generate`, `godot_light_baking_off_keeps_uvs` (`concordia-import-godot/tests/godot_map/materials.rs`; `model_import_params_become_model_settings`'s `light_baking` assertion deliberately moves from Approximated to Info), `generate_uv1_lowers_to_the_model_uv1_setting` (`concordia-interchange/tests/lower.rs`), `import_run_writes_generate_uv1_over_the_model_defaults` (`tests/import_api.rs`), `uv1_modes_round_trip_through_their_sidecar_names` (`concordia-import-model` unit). For the expected mutant survivors: `static_lightmaps_with_the_default_texel_size_reports_no_texel_size` (`godot_map`), `planned_settings_overlay_object_defaults_key_by_key` and `settings_that_are_not_both_objects_are_replaced_whole` (`apply.rs` unit; settings that aren't both objects are replaced whole, not refused: the plan's settings are its whole intent, replacing was the behaviour before the overlay, and the importer validates what it reads), `interchange_version_is_1_8` (`tests/document.rs`). The `m5_godot` and `m5_unreal` report snapshots move only by the schema version (1.7 → 1.8).

**Decisions**
- **A new interchange field, `IxAsset.generate_uv1: Option<bool>` (v1.8), mirroring `generate_lods`.** Why: the Godot mapper produces interchange, not sidecars; lowering is the one place model settings can reach the sidecar, and another importer (M17's Unity) needs the same field. `None` and `Some(false)` both write nothing, so sidecars stay byte-identical unless generation is asked for (ADR-0321).
- **Planned settings overlay the importer's defaults** instead of replacing them. Why: `{"uv1": "generate"}` alone would drop `meshlets: "auto"` and the null `emissive_reference_ev100`; image variants already plan full `ImageSettings`, whose keys equal the image importer's defaults, so their sidecars are unchanged.
- **Static (1) is quiet; Disabled (0) is Dropped.** Why: 1 is Godot's default, and defaults are quiet. Disabled also takes the mesh out of Godot's baked GI, which the engine can't express per mesh, so the value is dropped (UVs kept), not mapped.
- **Other values (e.g. 3) are Approximated as Static**, naming the value. Why: the brief; the engine keeps the model's UVs, which is what Static does.
- **`lightmap_texel_size` is not mapped to `uv_resolution`.** Why: Godot's value is world units per lightmap texel, so the atlas size it implies depends on the mesh's surface area; `uv_resolution` is a per-asset texel count that only sets padding. With Static Lightmaps a non-default value is Approximated (resolution keeps 1024); without it, it is Dropped (Godot doesn't read it either).
- **By design:** Godot's Static Lightmaps is the closest to Unreal's "Generate Lightmap UVs" (channel 1, on by default in Unreal). We generate only when asked: Godot's default (Static) and every other importer's default leave `uv1` alone (ADR-0321).
- **Found, not fixed:** `IxAsset.generate_lods` (since 1.2) is still never lowered into a sidecar (reported to the lead).

#### 15.3 Generated meshes ask for a unique `uv1`
`concordia-gen`'s `mesh::import_settings` returns `{"meshlets": true, "uv1": "generate"}` for `Rock` and `CanyonTile` and `{"uv1": "generate"}` for `Sdf`; `gen.run` merges it into the sidecar and re-imports, so 15.2b's import unwraps the mesh into a second UV set. The generators and their GLB bytes are untouched. Tests: `import_settings_ask_for_uv1_on_unique_textured_shapes` (unit, `mesh/mod.rs`); `generated_rock_gets_unique_uv1`, `sdf_meshes_get_uv1_and_other_shapes_do_not`, `provenance_output_hash_is_unchanged` and `canyon_tiles_get_uv1` (`concordia-gen/tests/uv1.rs`, through `gen.run` and the import, measured with `concordia_uv_metrics::measure` against R4's bars: 0 flips, 0 overlaps, inside the unit square, L2 ≤ 1.10, L∞ ≤ 3.0, utilisation ≥ 0.60). `generators_use_no_platform_maths` and `every_example_recipe_restores_to_its_recorded_hash` are unchanged and green. The canyon's eight ground strips (614,400 triangles) generate and import with `uv1` in 22.9 s in a debug test build on a loaded machine (3.7 s per 100k; 3.5 s after merging 15.1c; generation and `gen.run`'s two imports included); reported, not asserted.

Decisions:
- **`Rock`, `Sdf` and `CanyonTile` only.** They are the surface-nets and terrain meshes, textured uniquely and lit by baked or cached lighting; `Heightfield`, `Extrude`, `Lathe` and the primitives keep no `uv1` (the brief's default, to keep the step tight: they are small props whose `uv0` already covers them once, and an agent can still ask with `uv1: generate` in the sidecar or, from 15.4c, `asset.unwrap`).
- **`Sdf` does not also get `meshlets: true`.** Meshlets were a 4.4c decision for the canyon's dense meshes; an SDF request's density is the caller's choice, so the `auto` rule still decides.
- **Only `gen.run` adds the setting; `gen.restore` does not merge settings,** so the tracked examples' sidecars (the M4 canyon, M10's scenes) and their goldens and meshlet counts stay as they are until the next `just canyon-build`. Turning `uv1` on for the canyon example changes its vertex counts, meshlet counts and canyon goldens, which needs a GPU review (left to the lead).
- **`canyon_tiles_get_uv1` runs the canyon's tile recipes (`Canyon::M4.assets()`) through `gen.run` in a temporary project**, not the tracked example, for the same reason; the rocks are left out of the test because twelve 150k-triangle unwraps would break nextest's two-minute hang guard (about 6.4 s per 100k in the spike).
- **The recipes' `inputs_hash` is pinned too,** from `main` before the change: the import settings are not part of a recipe, and the pins prove it.
- **Unreal match:** procedural meshes get lightmap UVs only when asked ("Generate Lightmap UVs" per mesh, writing channel 1); here the generator asks for the shapes that need unique texturing. **By-design differences:** Godot generates `UV2` only through the import's light-baking mode, never for procedural meshes; Blender's procedural geometry has no automatic second UV map.

#### 15.4a The `uv1` view
`ViewMode::uv1` (mode 38) shows a checker of the second UV set with 64 cells per unit, shaded by `facing_shade` like `uv`, and flat magenta on a mesh without a second set. Tests in `concordia-render`'s `tests/uv_sets.rs`: `uv1_view_renders` (sampled cells on the M1 path and every meshlet path, plus the golden `render/view_mode_uv1`), `uv1_view_shows_missing_set` (both paths), `uv1_view_shades_the_checker_not_the_missing_colour` (a quad turned 70° away: the checker is shaded darker, the missing colour stays exactly flat magenta) and `uv_view_unchanged`; `view_mode_order_is_stable` gains `uv1` at the end. Goldens: `render/view_mode_uv1` (new, blessed by the lead from the Vulkan capture); `view_mode_uv` and `view_mode_texel_density` unchanged.

Decisions:
- **Appended as mode 38, after the M16 post views.** `view_mode_order_is_stable` is append-only, so `uv` (33), `texel_density` (34) and `bloom`/`exposure_histogram`/`coc` (35–37) keep their numbers and saved requests stay valid.
- **One checker, with a cell count.** `uv_checker(uv, cells)` serves both views (`UV_CELLS` 8, `UV1_CELLS` 64), so `uv`'s pixels are unchanged and there is no second checker. 64 cells, because a unique set packs many charts into the square and 8 cells would hide their distortion.
- **The missing set is detected from the stream indices, not a new push field.** `GpuMesh::uv1s` already repeats `uvs` for a mesh without a second set, so `surface_vertex` sets the new `VsOut.has_uv1` from `uvs != uv1s`; both draw paths (the M1 `DrawPush` and the meshlet table's row) pass it through. Push layouts stay unchanged, and materials keep the silent uv1→uv0 fallback.
- **Flat magenta, unshaded,** so a missing set reads as a mistake at a glance and can't be confused with a checker.
- **Unreal match:** Unreal's Static Mesh Editor shows one chosen UV channel at a time, and that is the behaviour matched (one view per set). **By-design difference with Godot:** Godot has no per-channel UV debug view; its second set (`UV2`) is visible only through lightmap debugging. Blender's UV editor shows the active map, which is the same choice as Unreal's.

#### 15.4b `asset.uv_stats`
The read-only method `asset.uv_stats { asset }` (`concordia-assets/src/uv_stats.rs`, `AssetUvStats`; MCP `asset_uv_stats`, given to the modeler and tech artist beside `asset_meshlet_stats`). Per mesh part: `vertices`, `triangles`, `uv0` and `uv1` (`null` without one) as `UvSetStats` (`measure` at the default `MetricSettings`), and `warnings` (`UvWarning { code, set, message }`) with the stable codes `uv1_missing_but_read`, `uvs_overlap` and `uvs_all_zero`. `AssetDb::uv_stats(&AssetRef, &TypeRegistry)` is the library entry point. Tests: `uv_stats_reports_the_metrics_per_part`, `uv_stats_warns_when_a_slot_reads_a_missing_uv1`, `uv_stats_flags_overlapping_and_zero_uvs`, `uv_stats_refuses_what_is_not_a_mesh_of_an_asset`, `uv_stats_flags_the_second_set_and_orders_warnings` (`concordia-import-gltf/tests/uv_stats.rs`); `uv_stats_unknown_asset_is_an_error`, `uv1_warnings_are_one_per_material_in_reference_order`, `a_renderer_of_another_assets_mesh_is_ignored`, `assets_without_a_prefab_have_no_material_warnings`, `a_mesh_measure_refuses_is_an_internal_error_naming_the_part`, `uv_stats_is_read_only` (`concordia-assets/tests/uv_stats.rs`, through the Engine API with a scripted importer), `slots_reading_a_set_need_a_texture_a_uv_and_a_reachable_node` (`material_uv.rs`), `only_the_modeler_and_tech_artist_read_uv_stats` and `uv_stats_roles_know_the_warning_codes` (`concordia-studio/tests/roster.rs`). `uv_stats_names_which_set_was_generated` stays with whichever of 15.2b and 15.4b merges second.

Decisions:
- **The metrics moved to a new leaf crate, `concordia-uv-metrics`, unchanged.** `concordia-assets` → `concordia-unwrap` is a cycle, because the unwrapper's dev-only corpus feature depends on `concordia-gen`, which depends on `concordia-assets`. `concordia-unwrap` re-exports the crate as `metrics` (and `measure`, `uv_hash`, … at its root), so every existing path and the pinned tests are unchanged. The alternative, moving the corpus out, would have broken the paths 15.1a is writing against.
- **The glTF-backed tests live in `concordia-import-gltf`,** as `meshlet_stats`'s do: `concordia-assets` cannot import glTF. Its own test covers the Engine API (unknown ids, malformed references, built-ins, a sub-asset that isn't a mesh, unknown params: all `-32602`).
- **An asset without a main artifact, or whose main artifact isn't a prefab, has no part materials** (found by the follow-up tests: it used to be refused as unknown, while `meshlet_stats` accepted it). A mesh `measure` refuses (a NaN UV) is an internal error naming the part and set, since it is stored data, not the caller's params.
- **Lookup and errors are shared with `meshlet_stats`** through `AssetDb::mesh_selection` (`mesh_parts.rs`), which `meshlet_stats` now uses too; there is no second copy of the rules.
- **A part's materials come from the model's own prefab** (`MeshRenderer`s whose mesh is the part), read with the engine's type registry; an asset that isn't a model has none. A scene that overrides the material isn't consulted: the stats describe the asset.
- **A slot "reads" a set only when it has a texture, its node is reachable and its slab isn't triplanar** (`Material::slots_reading`, `Slab::textured_uv_slots`): only then does the renderer's silent `uv1`→`uv0` fallback change a pixel. A `Horizontal` node's `mix_uv` counts with a `mix_texture`.
- **`uvs_all_zero` replaces `uvs_overlap`** for the same set: all-zero UVs are collinear, so the metrics count no overlaps, and the cause to fix is the missing UVs. Warnings come in a fixed order (missing `uv1` per material, then `uv0`'s, then `uv1`'s).
- **Codes are string constants on `UvWarning`** (`UV1_MISSING_BUT_READ`, …), not a reflected enum, so the JSON shows exactly the snake_case codes and stays stable when variants are added; `set` says which set.
- **"Which set was generated and how" is reserved, not defined:** per the lead, 15.2b defines `UvProvenance` and `AssetDb::uv_provenance`, and `MeshUvs` gets `generated: Option<UvProvenance>` (a comment marks the place) when the second of the two PRs merges.
- **Unreal match:** Unreal's Static Mesh Editor shows each UV channel and warns about overlapping lightmap UVs; our warnings play that role for agents, from Epic's public documentation. **By-design differences:** Godot has no UV report (its second set is visible only through lightmap debugging); Blender's UV editor shows overlaps interactively but has no reported metrics.

#### 15.4c `asset.unwrap`
The method `asset.unwrap { asset, uvs?, uv1?, uv_resolution? }` (`concordia-assets/src/unwrap_method.rs`, `AssetUnwrap`; mutating, so the dispatcher refuses a call without an actor) and its MCP tool `asset_unwrap`, given to the modeler. It reads the asset's sidecar, sets only the keys passed (`UvEdit::apply`), checks the new settings with `AssetDb::import_with_settings`, writes the sidecar with `Engine::write_text` (label `asset.unwrap`, the caller's actor) and returns `written` plus `asset.uv_stats`'s `meshes` (through `AssetDb::uv_stats`). The assets module's `documents_changed` re-imports after the edit, its undo and redo, and a `txn.abort`. Tests: `concordia-assets/tests/unwrap.rs` (`unwrap_is_one_undo_step`, `undo_restores_the_previous_mesh`, `unwrap_without_actor_is_refused`, `unwrap_returns_the_new_uv_stats`, `unwrap_of_a_non_mesh_is_refused`, `unwrap_is_registered_and_mutates`, `unwrap_of_one_mesh_reports_that_mesh`, `unwrap_without_settings_generates_uv1`, `unwrap_keeps_the_other_settings`, `bad_requests_are_refused_naming_the_field`, `settings_that_do_not_import_change_nothing`, `aborting_the_transaction_restores_the_sidecar_and_mesh`, `unwrap_without_a_scene_is_refused`, and after the mutant pass `uvs_alone_leaves_uv1_alone`, `import_with_settings_changes_no_record_key_or_generation`, `a_sidecar_whose_settings_are_not_an_object_is_refused_cleanly`; a scripted importer that reads the UV keys), `uv_settings.rs` unit tests (`every_mode_name_reads_back_as_that_mode`, `an_edit_sets_only_its_keys`, `resolution_bounds_are_inclusive`, `a_sidecar_resolution_must_be_a_whole_number_in_range`), `concordia-import-gltf/tests/uvs.rs` (`unwrap_settings_import_before_the_sidecar_is_written`, on the Khronos Box), `concordia-studio/tests/roster.rs` (`only_the_modeler_unwraps_and_knows_how`, `the_modeler_can_undo_its_unwrap`), and the Studio lists (`PROJECT_TOOLS`, the modeler's sync snapshot, the M3 gate snapshots).

Decisions:
- **The UV settings types moved to `concordia-assets`** (`UvsMode`, `Uv1Mode`, `UvResolution`, unchanged, with `NAMES` and `name()` added), and `concordia-import-model` re-exports them. The method lives in `concordia-assets` beside the other `asset.*` methods, which can't depend on `concordia-import-model` (it depends on `concordia-assets`); moving them keeps one definition and one set of error messages instead of a second list of the spellings.
- **The params are strings, checked through those types,** not reflected enums. The Reflect derive takes variant names as spelled and refuses renames, so a reflected `UvsMode` would advertise `Keep` while sidecars say `keep`; renaming the variants would have touched every 15.2b call site. Each bad value is `InvalidParams` pointing at `/uvs`, `/uv1` or `/uv_resolution`, with the choices in the message.
- **The settings are imported before the sidecar is written** (`AssetDb::import_with_settings`: the import into the DDC only, sharing `build` with `import_at`). Settings the model doesn't import with (charts that don't fit at a small `uv_resolution`) are refused as `InvalidParams` with the importer's reason, and nothing is written or journaled. Without it the edit would stand with a failing import (`documents_changed` logs failures and keeps the old artifacts), and undoing it would need a second path. The check costs nothing extra: the re-import after the edit hits the import key it filled. This follows `fracture.generate`, which cuts before it writes its recipe.
- **No settings given means `uv1: generate`.** R2 sends generated UVs to `uv1` by default, so a bare "unwrap this" asks for the unique second set and leaves `uv0` alone; `uvs` alone leaves `uv1` as it is.
- **A mesh sub-asset reference is accepted,** and its stats are what the result reports, but the settings are the whole asset's (a sidecar holds one set); the description says so.
- **An asset without `mesh/` sub-assets is refused** at `/asset` ("has no meshes to unwrap"), as are unknown ids, malformed references and built-ins. A missing actor is the dispatcher's `ActorRequired`, and no open scene is `NoSceneOpen` from `write_text`, both before any file changes.
- **The tool goes to the modeler only, with `txn_undo` and `txn_history`.** The tech artist is at about 49,787 of 50,000 tokens and `asset_unwrap`'s definition (with the `MeshUvs` output schema) is well over the 200 tokens of headroom the lead asked for. The lead's rule: a role that can mutate must be able to undo its own edit, so the modeler also gets `txn_undo` and `txn_history` (`the_modeler_can_undo_its_unwrap`); the role budget test still passes (modeler: 17 tools with 15.4d's `asset_uv_layout`, about 17,067 tokens).
- **The scene comes from the session:** with no open scene the call is `NoSceneOpen`; an MCP server opens the project's startup scene, so agents usually have one (the lead's call: no change, noted in the agent guide and the modeler's prompt).
- **Unreal:** "Generate Lightmap UVs" is a per-asset build setting that writes a destination channel (1 by default) and rebuilds the mesh when changed, and the edit is undoable in the editor; `asset.unwrap` matches that shape (a setting on the asset, `uv1` by default, a rebuild, one undo step). **By-design differences:** Godot generates UV2 only as an import option for lightmaps (re-import from the Import dock, no undo); Blender's Smart UV Project / Lightmap Pack edit the mesh data directly rather than an import setting.

#### 15.4d `asset.uv_layout`
The read-only method `asset.uv_layout { asset, part, set, size? }` (`concordia-assets/src/uv_layout.rs`, `AssetUvLayout`; MCP `asset_uv_layout`, given to the modeler) writes one mesh part's UV charts as an RGB8 PNG to `.concordia/uv-layout/<id>/<part>-<set>-<size>.png` and returns `{path, charts, legend}`. R is the chart mask (0 none, else `1 + chart % 254`), G is 255 on charts and 128 in their 2-texel padding, B is 0. Each `UvChart` in the legend gives `chart`, `mask`, 3D `area`, area-weighted `centroid` and owned `texels`. `AssetDb::uv_layout(&AssetRef, UvSet, LayoutSize)` (→ `UvLayout { png, legend }`, `UvLayoutError`) is the library entry point; the rasterising is the new `concordia_uv_metrics::chart_layout` (`ChartLayout`, `ChartInfo`), built on utilisation's own rasteriser and dilation (`coverage::for_each_touched` and `coverage::dilate`, factored out of `touched` and `utilisation`). Tests: `every_touched_texel_has_its_chart_and_no_other_does`, `overlapping_texels_take_the_lowest_chart`, `padding_rings_the_charts`, `charts_report_their_area_and_centroid`, `a_chart_without_area_is_placed_at_its_triangles_mean`, `bad_input_is_refused` (`concordia-uv-metrics` `layout`); `layout_marks_every_chart_texel`, `layout_is_deterministic`, `layout_refuses_a_missing_set`, `layout_legend_matches_the_charts`, `layout_refuses_bad_params`, `uv_layout_is_read_only` (`concordia-assets/tests/uv_layout.rs`, through the Engine API with a scripted importer); `fox_uv1_layout_marks_every_chart_texel` (`concordia-import-gltf/tests/uv_layout.rs`; `CONCORDIA_UV_LAYOUT_EXAMPLE=<file>` keeps the PNG); `the_modeler_reads_uv_layouts` (`concordia-studio/tests/roster.rs`). After the mutant review: `the_lowest_chart_wins_even_when_a_higher_one_is_drawn_first`, `the_centroid_is_weighted_by_triangle_area`, `padding_lands_beside_an_asymmetric_chart` (the survivor, `dilate-columns-transposed`) (`layout`); `sizes_at_both_ends_are_accepted`, `a_missing_part_points_at_part`, `coverage_and_padding_have_the_documented_values`, `part_names_keep_dashes_and_dots_in_the_file_name` (`tests/uv_layout.rs`).

Decisions:
- **The PNG goes to `.concordia/uv-layout/`, and the path is returned** rather than the image inline: it is scratch an agent paints over with other tools (`gen`, Blender), not an asset, and an inline 1024² image would cost every call its tokens. The name is the part (non-alphanumerics as `_`), the set and the size, so the same request overwrites the same file.
- **B is 0 (reserved)**, not a UV checker: the texel's UV position is already its pixel position, so a checker adds nothing a painter needs, and a zero channel keeps the PNG small and free for later use.
- **G has two levels**, 255 for texels a chart touches and 128 for the padding around them (2 texels, the metrics' default padding at any size), so a painter sees where to bleed colour; 0 is free space.
- **Where charts overlap, the lowest chart wins** (a minimum, so triangle order doesn't matter); the R channel still covers exactly the texels utilisation counts. With overlaps the layout isn't unique; `asset.uv_stats` reports them.
- **Row 0 is v = 0**, the image row a texture sample at v = 0 reads (glTF and Vulkan convention, as the engine samples), so a texture painted on the PNG lines up without a flip.
- **The legend is inline, numbered as `asset.uv_stats` counts charts** (`chart`, plus its `mask`, since masks repeat after 254 charts), with the area-weighted 3D centroid in mesh space (the plain mean when the chart has no area) and the texels it owns, so an agent can find a chart too small to show.
- **`set` reuses `UvSet` (`"Uv0"`/`"Uv1"`)**, the spelling a material slot's `{"set": "Uv1"}` uses, rather than a second lowercase enum. `asset` must be the whole model and `part` the `mesh/...` sub-asset as `asset.uv_stats` names it; a missing set is refused with pointer `/set` and a hint to generate one, a bad size with `/size`, an unknown part with `/part`.
- **Only the modeler gets the tool:** the tech artist is at its ADR-0073 budget (about 49,787 of 50,000 tokens), so the tool goes to the role that makes and paints models; the modeler's prompt and the agent guide carry the unwrap → layout → paint → `Uv1` slot workflow.
- **Unreal match:** Unreal's Static Mesh Editor UV display and its "Export UVs" snapshot (an image of a channel's layout to paint over) play this role, from Epic's public documentation. **By-design differences:** Godot has no UV layout export (its UV2 is visible only through lightmap debugging); Blender's "Export UV Layout" draws outlines or filled faces per face, not per-chart masks with a legend, which an agent needs to tell the charts apart.

## References (clean room)
- Lévy et al., *Least Squares Conformal Maps for Automatic Texture Atlas Generation* (SIGGRAPH 2002); Sheffer et al., *ABF++* (2005); Sander et al., *Multi-Chart Geometry Images* (2003).
- Sander et al., *Texture Mapping Progressive Meshes* (SIGGRAPH 2001; the stretch metric); Julius et al., *D-Charts* (2005); Jylänki, *A Thousand Ways to Pack the Bin* (2010).
- xatlas (MIT) and its documentation, if chosen; `tobj` (MIT) for OBJ.
- Never Blender's unwrapper (GPL).
- No Unreal or other source-available engine code.
