# concordia-interchange: agent guide

## Purpose
The engine-neutral import model (interchange v1, ADR-0120): every source format (Godot, Unreal, later Unity) reads into an `IxDocument`, which is normalized to engine space, lowered (pure) to an `ImportPlan`, and applied as one attributed transaction with an import report and a provenance sidecar.

## Public entry points
- `IxDocument` (`model/`): the wire model; `from_json`, `from_ron`, `to_json`, `to_ron` (`load.rs`).
- `normalize` (`normalize.rs`): one basis change to right-handed, +Y up, metres.
- `lower(doc, &LowerOptions) -> ImportPlan` (`lower/`): flattening, materials, lights, physics, report, provenance.
- `apply(engine, ctx, &plan)` (`apply.rs`): one transaction; `plan_ops` gives the ops.
- `ImportReport`, `ReportEntry`, `entry_key` (`report.rs`); `ImportProvenance` (`provenance.rs`).
- `IxFormat` (`format.rs`): the trait source formats implement; `ImportModule` (`module.rs`): `import.scan`, `import.run`, `import.report`.
- `testing::assert_no_silent_drop`: for every importer's test suite.
- `UnitWriter` (`units.rs`): writes a script's translation unit (`port/units/<id>.unit.ron`); `StubUnits` until `concordia-translate` (5.7) registers its own with `ImportModule::with_units`. `ImportPlan::add_units` plans them.

## Invariants
- **No silent drops.** Every source component and material is mapped or has a report entry (`coverage`); every dropped component's raw value is in provenance under its report key.
- **Scenes only hold registered components.** Unmapped data goes to `import-provenance.ron`, never into scenes.
- **Determinism.** Same document and destination give byte-identical files: ids are UUIDv5 (ADR-0121), lists are sorted, RON is canonical. Re-import of an unchanged source commits nothing.
- **Units are written once.** A unit file that exists is never overwritten (`PlannedContent::TextIfAbsent`), so translation progress survives re-import.
- **Instance origins** (`IxNode.instance_of`, since 1.1): a format that flattens its own instances lists them on each node; lowering appends them to the record's `instance_of` after its prefab instances.
- **Bodies are roots** (since 1.2): a node with a rigid body under another node is lifted to the root at its world transform (`lower/hoist.rs`); its children stay under it, `ProvenanceRecord.hoisted_from` keeps the source parent and an `Approximated` `hoisted_body` entry names it.
- **Shapes** (since 1.2): `Cylinder` and `ConvexPoints` map directly; `Triangles` is a `TriMesh` on static and kinematic bodies and its hull on dynamic ones (`Approximated` `moving_mesh`). A mirroring basis flips triangle winding.
- **Project settings** (since 1.2): `input` lowers to `<dest>/project.input.ron` (buttons; keys by UI Events `code`, chords, mouse buttons; gamepad and unknown keys `Dropped`; names made engine-safe) with a `NeedsAgent` entry to set `[input] map`; `ui` converts through `ui_root` (5.6's UI mapper uses it); a script's `singleton` goes onto its unit; `IxPbr.triplanar` becomes the slab's `Triplanar` (mean scale if per-axis, `Approximated`); `inventory` is returned sorted as `import.scan`'s `counts`.
- **Raw-grid terrains** (since 1.3, `lower/terrain.rs`): an `IxTerrain` with a `grid` reads its little-endian `u16` heightmap and `u8` weightmaps from the source (height = `height_base` + (`height_scale` − `height_base`) · v / 65535, columns along `axes[0]`, rows along `axes[1]`; `normalize` maps both and fills the default, the system's two non-up axes in X, Y, Z order). Lowering replaces the component by its triangles as the entity's collider (a `TriMesh`; physics has no heightfield shape), adds child entities `<node>#terrain/<x>_<z>` drawing generated 32-quad chunk GLBs (`PlannedContent::Bytes`, written with `concordia_gen::glb::write_glb`), and writes `<dest>/terrain/<name>.terrain_splat4.material.ron`: up to four layer slabs (albedo tiled `size / tile_size`) chained by `Horizontal` nodes whose `mix_texture`s are generated cumulative mix maps (layer k's weight over the sum of layers 0..=k, texel centres on the vertices). More layers are `Approximated`; PNG heightmaps stay `NeedsAgent`.
- **Engine built-ins and model materials** (since 1.3): a mesh asset id `builtin:<kind>/<name>` lowers to `AssetRef::Builtin`; an `IxMaterial` with `from_model` writes no file and is referenced as the model's sub-asset.
