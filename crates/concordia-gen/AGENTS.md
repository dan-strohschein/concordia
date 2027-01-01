# concordia-gen: agent guide

## Purpose
The provider interface (`ContentProvider`, `ProviderRegistry`, `PluginProvider`, `GenConfig`, `skin`, `GenError`) lives in `concordia-gen-api` since M19 19.1a and is re-exported here at its old paths. Generated content without APIs: the `ContentProvider` interface and registry, the `[gen]` engine module (`gen.list`, `gen.run`: write, import, record provenance in the sidecar), and the procedural providers. Meshes as GLB (3.7a); sound effects, scored music and tileable textures (3.7b); the Blender bridge and opt-in out-of-process plugins (3.7c, ADR-0085).

## Public entry points
- The `Sdf` shapes' distances and `smooth_min` come from `concordia_sdf::analytic` (M9 P9): one set for the meshing and the distance fields' tests.
- `ContentProvider` (`id`, `kind`, `version`, `extensions`, `request_schema`, `procedural`, `skins(request)` (the wearers' skins a request binds to; none by default), `generate(request, seed, &GenContext) -> Generated`), `GenContext { project, skins }` (`GenContext::new(project)`: no skins), `GenKind`, `inputs_hash` (provider, version, request, seed and input files)
- `procedural()` (a `ProviderRegistry` with the procedural providers; was `ProviderRegistry::procedural()` before M19 19.1a), `ProviderRegistry::with(provider)`, `without(id)` (M6 6.5b: a disabled plugin's provider), `without_instance(&provider)` (M6 6.7a: a linked plugin's)
- `GenModule::new(&GenConfig)` (`[gen]`): `GenList` / `GenRun` (`GenRunParams { provider, request, seed, path, actor }`) / `GenRestore` (`GenRestoreParams { actor }` → `restored`, `unchanged`, `skipped`)
- `restore::{restore, restore_with, skins_needed, regenerate, output_hash, RestoreReport}`: remake generated files from their sidecars' recipes, checked against `Provenance::output` (M4 4.4c); `restore_with` takes the skins `skins_needed` lists (M8 8.11b)
- `skin::{WearerSkin { joints: Vec<SkinJoint { name, bind }>, mesh, source }, Skins, wearer_skin}` (M8 8.11b): a wearer's skin as a panel needs it (joint names in skin order, each joint's bind matrix in model space, the bind mesh's model matrix, the model file's path and BLAKE3), resolved from the `AssetDb` through `concordia_anim::load_skeleton`; `Skins::resolve(project, db, registry, refs)`
- `canyon::{Canyon, CanyonAsset, Placement, CameraKey, Family, LENGTH, WIDTH, TILES}`: `Canyon::M4`'s `height`, `centre`, `floor_half_width`, `wall_height`, `assets`, `layout`, `ground_path`, `overhead_path` (M4 4.4c)
- `GenConfig { blender: Option<BlenderConfig { path }>, plugin: Vec<PluginConfig { id, kind, extensions, command, timeout_s }> }`
- `blender::{BlenderProvider, BlenderRequest { script, timeout_s }, locate, parse_version, check_version, MINIMUM}`: runs `tools/blender-bridge/bridge.py` (embedded) in Blender ≥ 4.2
- `PluginProvider`: the one out-of-process runner. It runs a `[[gen.plugin]]` program, or (M6 6.7b) an Evolve `process` module mapped by `concordia_evolve::process_providers` (`owned_by(plugin)` makes its errors name the plugin). JSON `{request, seed, out}` goes on stdin and `{"info": …}` comes back on stdout.
- `GenConfig::legacy_hint`: the one-line deprecation hint `GenModule::new` logs for `[[gen.plugin]]` entries
- `mesh::{MeshRequest, SdfShape, build, MeshProvider}`: box and sphere (shared with `concordia_assets::shapes`), capsule, cylinder, torus, extrude, lathe, heightfield, SDF surface nets, `Rock {size, detail, roughness, strata, lumps}` and `CanyonTile {tile, of, cells}` (M4 4.4c; their sidecars get `meshlets: true`; with `Sdf`, also `uv1: "generate"`, M15 15.3); `ClothPanel(ClothPanel { skin, joints, form: PanelForm { Cape { width, length, flare }, Skirt { top, hem, length } }, segments, offset })` (M8 8.11b), `cloth_panel(&ClothPanel, &WearerSkin)`, `build_with(request, seed, &Skins)`
- `glb::write_glb(&MeshData)` (JOINTS_0 and WEIGHTS_0 when the mesh has a skin; TEXCOORD_1 and COLOR_0 when it has a second UV set or colours, M21 21.4); `glb::write_glb_model(&GlbModel { mesh, skin, clips, base_color })` (M12 12.0a, R8): a skin (`GlbSkin::new` / `with_rest_inverse_binds` over `GlbJoint { name, parent, translation, rotation, scale, inverse_bind }`, `rest_models`), clips (`GlbClip { name, channels: Vec<GlbChannel { joint, path, interpolation, times, values }> }`, the `concordia_assets` path and interpolation enums) and a base-colour texture (`GlbTexture { name, width, height, rgba }`, an embedded PNG with a nearest sampler). Imports through `concordia-import-gltf` into `SkinData` / `ClipData` and plays through `concordia-anim`; M12's gate characters (`concordia-tests`' `rig_fixtures`) and M13's fixtures use it
- `sfx::{SfxRequest, SfxPreset, SfxProvider}` (presets `pickup`, `hit`, `jump`, `explosion`, `ui_click`; `duration_ms`, `pitch_sweep`, `base_hz`), mono 16-bit 48 kHz WAV at −1 dBFS
- `music::{Score, Track, Note, Instrument, MusicProvider}` (one mixed WAV; `loop_from_bar`; loop points into the sidecar's sound settings)
- `texture::{TextureRequest, Pattern, NoiseKind, TextureProvider}` (tileable value and Worley noise with octaves, checker, stripes; RGBA8 PNG); `texture::png(width, height, rgba)` encodes any RGBA8 image (public since M5 5.11, for interchange's terrain mix maps)
- `Generated::settings`: import settings `gen.run` merges into the sidecar before re-importing; `Generated::inputs`: files the output depends on (a Blender script's path and BLAKE3), folded into `inputs_hash`

## Invariants
- Same provider, version, request and seed give the same bytes; `inputs_hash` (BLAKE3 of the four) and `output` (BLAKE3 of the bytes) are in the sidecar's `Provenance`, so a file can be made again and checked. `gen.restore` never runs a non-procedural provider and refuses a recipe whose bytes changed.
- The mesh generators use only `+ − × ÷`, `sqrt`, `floor` and integer hashing (no `sin`, `cos`, `exp`, `pow`, whose last bits differ between platform maths libraries), so rocks, canyon strips and the canyon's layout pin the same bytes on macOS and Linux (`generators_use_no_platform_maths`). The existing sweeps use `sin_cos` and are not pinned across platforms.
- Surface nets output is closed and consistently wound for any field: ambiguous faces (corners alternating in and out) are resolved by moving the corner nearest zero across it, and quads are wound by the sign along their grid edge, not by vertex normals. A rock's noise is evaluated only within a band of the lumps' surface (plus three cells), where it can change the sign; outside, the mesh is identical (`narrow_band_mesh_equals_full_grid_mesh`).
- **Generated meshes ask for a unique `uv1`** (M15 15.3): `Rock`, `Sdf` and `CanyonTile` return `uv1: "generate"` in `Generated::settings`, so the import unwraps them into a second UV set (lightmaps, unique texturing). The generators' bytes and `Provenance` hashes don't change: the unwrap happens at import (`provenance_output_hash_is_unchanged`). The sweeps, primitives and heightfields ask for nothing.
- Canyon strips compute vertex positions from global grid indices, so neighbouring strips share their edge bit for bit.
- `gen.run` needs an actor, checks the path's extension and the request before writing anything, writes atomically, then imports through `asset.import` (the same log and events) and records provenance. Studio holds its `path` to the role's write paths (`concordia-mcp`).
- **Garment panels** (M8 8.11b) are bound to their wearer by joint name: `gen.run` and `gen.restore` resolve the request's skin (`ContentProvider::skins`) from the asset database first, the panel looks its joints up by name (an unknown one is an error listing the skin's), and every vertex carries those joints' skin indices, weighted by inverse squared distance to their bind places, summing to 1. The panel is laid out in the wearer's model space (+Y up, facing +Z) from the joints' mean plus `offset`, then mapped into the bind mesh's space in `f64`. No randomness: the seed is unused. The model file is one of the recipe's inputs, so a changed wearer changes its inputs hash and `gen.restore` refuses it rather than make another panel. Their bytes are pinned on macOS (`panels_are_deterministic`); circles use a Taylor series, not platform `sin`/`cos`, but the skin's matrices come from the import (glam), so the cross-platform check waits for the next Linux regression run, as fracture's does.
- **Skinned GLB** (M12 12.0a): `write_glb` is `write_glb_model` with no skin, clips or texture, and its bytes are pinned from before skins (`write_glb_static_output_is_unchanged`). Node 0 is the mesh (named `mesh`, which no joint may take); joint `j` is node `j + 1`, so scene roots are the mesh and the parentless joints. Joints list parents first (a parent's index is lower), names are unique, rotations unit; vertex joint indices must lie in the skin. Clips need a skin; channel times are finite, ≥ 0 and strictly increasing; values match the path's width (×3 for cubic splines); morph weights are refused. Equal key times share one accessor. Inverse binds from `with_rest_inverse_binds` are computed in `f64` (scalar glam), so they're the same bits on every platform.
- Closed shapes are watertight with outward winding (`Builder::triangle` turns each triangle to agree with its vertices' normals); no degenerate triangles on the axis.
- Sounds peak at −1 dBFS; noise comes from a seeded xorshift, so seeds make variations. Notes past a score's end wrap to its top, so loops are seamless. Noise lattices wrap at the texture's edge, so textures tile.
- Requests are validated (positive sizes, at least 3 segments, simple polygons, SDF grids at most 256 points per axis); errors name the field.
- Blender and plugins are separate processes (`process::run`): stdin/stdout/stderr pipes, a timeout that lasts until the output closes, and the whole process group killed when the run ends, also after success (system `kill`, no `unsafe`; M6 review S8). A process module runs in its plugin's folder (`PluginProvider::in_dir`). Scratch files live under `.concordia/gen/` and are removed after each run.
- A Blender script is a project-relative `.py` file (no `..`, no absolute path); Studio also requires it inside the role's write paths. A script that makes nothing is refused.
- Plugins load only when `[[gen.plugin]]` lists them or an approved Evolve process module declares them; nothing model-backed is built in.
- **`[[gen.plugin]]` is the legacy spelling of an Evolve `process` module** (M6 6.7b, ADR-0141). It keeps working unchanged and unapproved (the user wrote it into their own `concordia.toml`), and `GenModule::new` logs one deprecation line. Both spellings run through `PluginProvider`. Never write a second process runner.
- No `unsafe`; providers never panic on bad input.

## How to test
`cargo nextest run -p concordia-gen` (`tests/canyon.rs` covers the canyon spec; `tests/uv1.rs` the generated `uv1` through `gen.run` and the import, measured with `concordia-uv-metrics`; the example itself is tested by `concordia-tests`' `canyon` binary). The Blender tests run when Blender is found (`BLENDER_PATH` or the default install) and skip with a message otherwise; `CONCORDIA_REQUIRE_BLENDER=1` makes a missing Blender a failure. The plugin test needs `python3`.

## Common tasks
- **Add a provider:** implement `ContentProvider`, register it in `ProviderRegistry::procedural()` (or run it as a `[[gen.plugin]]` program), give its request a `Reflect` type for `gen.list`'s schema, and test determinism and validation.
- **Add a mesh shape:** a `MeshRequest` variant, a builder in `mesh/` using `Builder`, and a case in `generated_mesh_is_watertight_and_has_consistent_winding` with its hand-derived volume.
- **Change the canyon:** edit `canyon.rs` (or a rock family), run `just canyon-build` (it regenerates `examples/m4-canyon` and its perf scenes through the Engine API), update the pins in `tests/canyon.rs`, and re-review the `m4_culling/canyon_*` goldens.

## Don'ts
- Don't link or call model APIs: model providers are opt-in plugins only (ADR-0002).
- Don't write outside `gen.run`'s checked path, or skip the import (provenance lives in the sidecar).

## References
- glTF 2.0 specification (Khronos, the GLB container and accessors).
- Surface nets: S. Gibson, "Constrained Elastic Surface Nets" (1998).
- Signed distance functions and the polynomial smooth minimum: Íñigo Quílez's published articles.
- Ear clipping: D. Eberly, "Triangulation by Ear Clipping" (Geometric Tools).
- Ambiguous faces in cube-based isosurfaces: G. Nielson and B. Hamann, "The Asymptotic Decider" (IEEE Visualization 1991), and Lorensen and Cline, "Marching Cubes" (SIGGRAPH 1987), for why alternating faces split a surface; resolved here by the simpler corner move described above.
- Ellipsoid distance bound and rounded boxes: Íñigo Quílez's articles on distance functions.
- SplitMix64: G. Steele, D. Lea and C. Flood, "Fast Splittable Pseudorandom Number Generators" (OOPSLA 2014).
- Fractal sums of value noise (fBm): K. Perlin, "An Image Synthesizer" (SIGGRAPH 1985), and Ebert et al., *Texturing and Modeling: A Procedural Approach*.
- Value noise with smoothstep interpolation (standard; integer hashing of lattice points); Worley, "A Cellular Texture Basis Function" (SIGGRAPH 1996).
- sfxr's public design notes (oscillator, sweep, envelope, filter), reimplemented, not copied.
- MIDI pitch to frequency (A4 = 440 Hz, 12-tone equal temperament).
- Blender manual: command-line arguments, `bpy` and the glTF 2.0 exporter options; the GNU GPL FAQ on separate programs (ADR-0085).

## Status
M6 6.7b: `[[gen.plugin]]` is the legacy spelling of an Evolve process module (`PluginProvider::owned_by`, `GenConfig::legacy_hint`).

M15 15.3: `Rock`, `Sdf` and `CanyonTile` ask for a generated `uv1` at import.

M12 12.0a: skinned and animated GLB output (`write_glb_model`).

M8 phase 8.11b: garment panels (`ClothPanel`), wearers' skins in the context, skinned GLB.

M3 phase 3.7a (provider interface, `[gen]`, meshes), 3.7b (sfx, music, textures) and 3.7c (Blender bridge, plugins). M4 phase 4.4c: 3D noise and fBm, the shared surface-nets mesher, rocks, canyon strips, the canyon spec, `Provenance::output` and `gen.restore` (ADR-0085 amendment).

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
