# concordia-interchange: agent guide

## Purpose
The engine-neutral import model (interchange v1, ADR-0120): every source format (Godot, Unreal, later Unity) reads into an `IxDocument`, which is normalized to engine space, lowered (pure) to an `ImportPlan`, and applied as one attributed transaction with an import report and a provenance sidecar.

## Public entry points
- `IxDocument` (`model/`): the wire model; `from_json`, `from_ron`, `to_json`, `to_ron` (`load.rs`).
- `normalize` (`normalize.rs`): one basis change to right-handed, +Y up, metres.
- `lower(doc, &LowerOptions) -> ImportPlan` (`lower/`): flattening, materials, lights, physics, report, provenance; `lower/world/` (1.3) lowers navigation, UI and themes, audio and buses, particles, the environment and data documents.
- `apply(engine, ctx, &plan)` (`apply.rs`): one transaction; `plan_ops` gives the ops.
- `ImportReport`, `ReportEntry`, `entry_key` (`report.rs`); `ImportProvenance` (`provenance.rs`).
- `IxFormat` (`format.rs`): the trait source formats implement; `ImportModule` (`module.rs`): `import.scan`, `import.run`, `import.report`.
- `testing::assert_no_silent_drop`: for every importer's test suite.
- `license` (M5 5.13, ADR-0125): `LicenseReport` and its types, `build_report`, `to_markdown`, `LicenseDeclarations` (`<project>/import/licenses.toml`), the implications table (`data/license-implications.ron`, `Implications::standard`); `IxFormat::license_evidence` is how formats add evidence; `import.licenses` returns the report and `import.run` writes `license-report.ron`/`.md`.
- `UnitWriter` (`units.rs`): writes a script's translation unit (`port/units/<id>.unit.ron`); `StubUnits` until `concordia-translate` (5.7) registers its own with `ImportModule::with_units`. `ImportPlan::add_units` plans them.
- `ImportPlan::add_companions(source_root, names)` (`companions.rs`, M21 21.1): plans each copied asset's companions (`AssetDb::companions`) as plain copies at the same relative place beside it; `import.run` and `import.scan` call it after lowering. `ImportPlan::add_report_entries` adds entries found after lowering and rewrites `import-report.ron`.

## Invariants
- **No silent drops.** Every source component and material is mapped or has a report entry (`coverage`); every dropped component's raw value is in provenance under its report key.
- **Scenes only hold registered components.** Unmapped data goes to `import-provenance.ron`, never into scenes.
- **Determinism.** Same document and destination give byte-identical files: ids are UUIDv5 (ADR-0121), lists are sorted, RON is canonical. Re-import of an unchanged source commits nothing.
- **Units are written once.** A unit file that exists is never overwritten (`PlannedContent::TextIfAbsent`), so translation progress survives re-import.
- **Instance origins** (`IxNode.instance_of`, since 1.1): a format that flattens its own instances lists them on each node; lowering appends them to the record's `instance_of` after its prefab instances.
- **Bodies are roots** (since 1.2): a node with a rigid body under another node is lifted to the root at its world transform (`lower/hoist.rs`); its children stay under it, `ProvenanceRecord.hoisted_from` keeps the source parent and an `Approximated` `hoisted_body` entry names it.
- **Shapes** (since 1.2): `Cylinder` and `ConvexPoints` map directly; `Triangles` is a `TriMesh` on static and kinematic bodies and its hull on dynamic ones (`Approximated` `moving_mesh`). A mirroring basis flips triangle winding.
- **Project settings** (since 1.2): `input` lowers to `<dest>/project.input.ron` (buttons; keys by UI Events `code`, chords, mouse buttons; gamepad buttons and axes by SDL index onto the standard layout (y axes flipped up-positive, the action's `deadzone` as the binding's, out-of-range dead zones `Approximated` to the default), paddles, touchpad and unknown keys `Dropped`; names made engine-safe) with a `NeedsAgent` entry to set `[input] map`; `ui` converts through `ui_root` (5.6's UI mapper uses it); a script's `singleton` goes onto its unit; `IxPbr.triplanar` becomes the slab's `Triplanar` (mean scale if per-axis, `Approximated`); `inventory` is returned sorted as `import.scan`'s `counts`.
- **World systems (since 1.3)** lower onto their engine crates and every output reads back through its own loader: `NavVolume`/`NavArea`/`NavAgent` → `concordia-nav` (a volume dearer than 1 also gets a cost `NavArea`; agents get no target); `Ui` → `UiNode`, a `UiRoot` from `ui_root` on tree tops, widgets/`UiStyle`, and `UiThemed` when the nearest theme up the chain styles the element's class; `AudioSource` → `AudioEmitter` + a generated `audio/<clip>.cue.ron`; `Particles` → `VfxEffect` + a generated `vfx/<node>.vfx.ron` of Sparx built-ins; `Environment` → `Fog` and `Environment` (unitless sky energy × `UNITLESS_LUX`/π nits); `audio_buses` → `audio/default_bus_layout.buses.ron`; `ui_themes` → `ui/<name>.theme.ron`; `data` → `data/<name>.data.ron` (plain files like the bus layout: no importer; `read_data_doc` reads them). Generated documents with the same text are written once (`Ctx::generate`).
- **Animation** (since 1.4, M5 5.5): `IxAnimation.sampled` clips lower to `<dest>/anim/<name>.clip.ron` (sub-asset `clip/<name>`); a clip with a `source` stays in its model (`asset:<model>#<sub_path>`). `IxAnimGraph` carries the engine's `AnimGraph` (format-neutral already) with clip references as `builtin:animation/<n>` indexes into its `animations`, resolved at lowering; `IxRig` carries a `Rig` whose skeleton becomes its `skin` sub-asset. Each written file is an asset whose id is `ctx.id("asset", <ix id>)`. A graph or rig that can't resolve or validate is `Blocked`, never written half-made. Normalize converts sampled bone transforms; rigs keep the source's axes (reported).
- **Raw-grid terrains** (since 1.5, `lower/terrain.rs`): an `IxTerrain` with a `grid` reads its little-endian `u16` heightmap and `u8` weightmaps from the source (height = `height_base` + (`height_scale` − `height_base`) · v / 65535, columns along `axes[0]`, rows along `axes[1]`; `normalize` maps both and fills the default, the system's two non-up axes in X, Y, Z order). Lowering replaces the component by its triangles as the entity's collider (a `TriMesh`; physics has no heightfield shape), adds child entities `<node>#terrain/<x>_<z>` drawing generated 32-quad chunk GLBs (`PlannedContent::Bytes`, written with `concordia_gen::glb::write_glb`), and writes `<dest>/terrain/<name>.terrain_splat4.material.ron`: up to four layer slabs (albedo tiled `size / tile_size`) chained by `Horizontal` nodes whose `mix_texture`s are generated cumulative mix maps (layer k's weight over the sum of layers 0..=k, texel centres on the vertices). More layers are `Approximated`; PNG heightmaps stay `NeedsAgent`.
- **Instanced meshes** (`lower/instances.rs`, M5 5.12; no schema change): the engine has no instanced-mesh component (the renderer batches equal meshes), so each of an `InstancedMesh`'s instances becomes a child entity `<node>_instance_<k>` (id `<node>#instance/<k>`) drawing the mesh at its transform, reported `Approximated` (`instanced_mesh`); one with no instances stays `NeedsAgent`.
- **Post-processing** (since 1.6, `model/post.rs`, `lower/world/post.rs`, M16 16.7c): `IxPost` holds optional bloom, exposure (mode, EV100 or an `IxPhysicalCamera` lowered through `ev100_from_camera`, compensation, auto limits), tonemap, depth of field (focus distance is a length `normalize` converts), motion blur, grading (a `.cube` LUT asset) and lens fields, plus a `weight`; unset fields keep the camera's value. `IxEnvironment.post` (with `post_priority`) is the world's: per scene, the highest-priority one is laid under every camera's own `IxCamera.post` (`IxPost::overlay`; the others `Approximated` `post_shadowed`, a weight below 1 `Approximated` `post_weight`: blending waits for the backlog's post-process volumes), and a scene with none of its cameras gets a `NeedsAgent` `post_without_camera`. Lowering clamps every field into the engine's ranges (`clamped` entries) and fixes inconsistent pairs (min above max EV, low percent not below high, shadows above highlights).
- **Engine built-ins and model materials** (since 1.5): a mesh asset id `builtin:<kind>/<name>` lowers to `AssetRef::Builtin`; an `IxMaterial` with `from_model` writes no file and is referenced as the model's sub-asset.
- **Character bodies** lower to a `CharacterController` sized from their Y capsule collider (feet at the origin; another offset is `Approximated`); without one it's `NeedsAgent`.
- **The licence report informs, never decides** (ADR-0125): no field, variant or definition names a verdict and none is a boolean (`license_report_schema_has_no_verdict_fields`); implications are questions ending in `?` and `https://` links, each family's notice starts "Not legal advice". Shown origin: an engine reference, else the user's declaration, else the strongest evidence; every piece of evidence stays listed. Cache scans happen only when `scan_fab_cache` is set (formats get `LicenseScan.fab_cache` only then); licence data is never logged, and cache locations never enter the report.
- **One file per output path** (M21 21.2): `finish` keeps exact copies once; files from different sources that map to one path are all left out, with one `Blocked` `output_path` entry naming each (`PlannedFile::origin`: the interchange id or source file it came from), so a clash never reaches the command layer as a document conflict. The summary's scene, prefab, material and asset counts follow what is left.
- **`lower` is pure**; only `apply` touches the project, through `concordia-command` with an actor.
- **Companions travel with their asset** (M21 21.1): a companion already planned keeps its plan, one missing from the source is skipped (the asset's import names it if needed), and one outside the source folder is a `Blocked` `companion` entry. `apply` stages each asset's planned companions beside its staging copy, so the staged and the committed import read the same files.
- **Versioning policy:** `schema_version` is `major.minor`. Minors are additive (new optional fields, new enum variants only with a new minor): a newer minor's unknown fields become `Info` entries; at the current minor they are errors; another major is `UnsupportedVersion`. A major bump needs a migration and a v1 fixture. Bump `CURRENT_MINOR` with each additive change and regenerate the schema.
- **Report format:** `import-report.ron` = `{schema_version, importer, source, summary, entries}`; an entry has `key` (16 hex, BLAKE3 of a versioned tag + category + source ref + feature; never changes without a decision), `severity` (`Info | Approximated | Dropped | NeedsAgent | Blocked`), `category`, `source_ref {file, object, property_path}`, `feature`, `message`, optional `fallback_applied` and `agent_hint {tool, args}`. Entries sort by source ref, category, feature, severity, message.

## How to test
`cargo nextest run -p concordia-interchange`

## Common tasks
- **Add a source format:** implement `IxFormat` in its own crate, add it to `concordia_app::import_formats()`; it shows up in `import.*` and `concordia import <format> <dir>`.
- **Map a new component kind:** add the `IxComponent` variant (new minor), lower it in `lower/entity.rs`, report what approximates, add a test using `assert_no_silent_drop`, then regenerate the schema: `CONCORDIA_WRITE_SCHEMA=1 cargo nextest run -p concordia-interchange -E 'test(ix_schema_json_matches_snapshot)'`.
- **Change units or conversion constants:** keep them in one place (`lower/light.rs`, `normalize.rs`) and report every approximation.

## Don'ts
- Don't hand-edit `schema/interchange-v1.schema.json`.
- Don't write files outside `apply`, and don't let the asset database rewrite a sidecar after the commit (undo would conflict): `apply` stages assets under `.concordia/import-staging/` first.
- Don't add engine-specific fields to the model; use `IxComponent::Unknown` and report it.
- Never copy reference-port names, paths or content into tests or fixtures.

## References
- glTF 2.0 specification (Khronos, CC-BY 4.0): PBR metallic-roughness inputs, alpha modes, `KHR_materials_clearcoat`, `KHR_texture_transform`, `KHR_lights_punctual` units.
- RFC 4122 / RFC 9562: UUIDv5 name-based ids.
- Godot 4 class reference (stable 4.7) for the world types the 1.3 model generalises, and Unreal's public docs for their counterparts (NavMeshBoundsVolume, UMG anchors, Sound Cues, Niagara, Exponential Height Fog, Data Assets). No engine source.
- Unreal Engine public documentation: "Coordinate System and Spaces" (left-handed, Z up, centimetres) and "Physical Lighting Units". No engine source.
- Licence report: Fab Standard License summary (fab.com/eula), Godot "Complying with licenses", the SPDX License List (links only; no licence text is copied or interpreted).
- Unity manual (public): left-handed, Y up, metres. Godot 4 documentation: right-handed, Y up, -Z forward, metres.
- JSON Pointer, RFC 6901 (unknown-field paths).
- ADR-0280/0282 and the `.clip.ron`, `.animgraph.ron` and `.rig.ron` formats (`concordia-anim`, `concordia-assets`, `concordia-rig`) for animation lowering.

## Status
M15 15.2c: v1.8 (`IxAsset.generate_uv1`: a model's copy gets `uv1: generate` in its sidecar; on another kind it is `Dropped`). Planned asset settings are overlaid on the importer's defaults key by key (`apply::overlay`), so a model keeps its other defaults. M16 16.8: v1.7 (`IxExposure.calibration_ev`, the auto meter's calibration). M5 step 5.1 (interchange v1 core); 5.4a: v1.1 (`IxNode.instance_of`, translation units, character controllers); 5.4b: v1.2 (shapes, hoisted bodies, input map, UI scaling, singletons, model LOD setting, triplanar, inventory); 5.6: v1.3 (world systems); 5.5: v1.4 (animation: sampled clips, graphs and rigs); 5.11: v1.5 (raw-grid terrains, built-in meshes, model materials); 5.12: instanced meshes expand to entities (still v1.5); 5.13: the licence report (its own layout version 1.0; the interchange schema is unchanged). The Godot and Unreal formats are in `concordia-import-godot` (5.4) and `concordia-import-unreal` (5.11). Texture slots' UV sets and transforms are written to the slab's slot UVs since 5.0 (`lower::assets::slot_uv`); a set past 1 or a non-finite transform falls back to set 0 or the identity, reported `Approximated` (`uv_set`, `uv_transform`).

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
