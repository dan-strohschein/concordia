# Concordia Exporter for Unreal Engine

An Unreal Engine 5.4+ editor plugin that exports levels, and everything they use, to a Concordia
`.ixbundle`: one GLB per mesh plus JSON. `concordia import unreal <bundle>` (M5 5.11) maps it
into a project. The plugin is a thin dumper: every mapping decision is made in Rust, where it is
tested in CI (ADR-0124). Source only, MIT OR Apache-2.0, our own code written against Unreal's
public documentation.

> **Not compiled here.** Concordia's CI has no Unreal Engine, so the C++ module
> (`Source/ConcordiaExporterEditor`) has never been built and the Python editor calls have only
> run against a stub of the `unreal` module (`tests/stub/unreal.py`). Building the plugin and
> exporting a real level are on the pre-release list (`plans/README.md`).

## Install and use
1. Copy `ConcordiaExporter/` into `<YourProject>/Plugins/`. It enables the Python Editor Script
   Plugin, Editor Scripting Utilities and the glTF Exporter.
2. Open the project (Unreal builds the module), then **Tools → Export to Concordia**: the open level
   goes to `Saved/Concordia/<Project>.ixbundle`.
3. Headless, with the commandlet:
   `UnrealEditor-Cmd <Project>.uproject -run=ConcordiaExport -Levels=/Game/A,/Game/B -Out=<dir> [-IncludePlugins=X]`
   (or `just unreal-export <uproject> <levels> <out>`). Don't pass `-nullrhi`: the glTF exporter
   bakes materials on the GPU.

From Python: `concordia_exporter.orchestrate.export_levels(["/Game/Courtyard"], out_dir)`.

## The bundle
| Path | What |
|---|---|
| `bundle.json` | Manifest: format and versions, coordinate system, levels, every file with its SHA-256, `/Engine` references, skipped content |
| `levels/<path>.level.json` | One interchange v1 document per level, in Unreal space; each actor is a node, each component an `Unknown` with its raw properties |
| `meshes/<path>.glb`, `<path>.mesh.json` | Static and skeletal meshes from the glTF exporter (materials baked); simple collision (body setup) |
| `animations/<path>.glb` | Animation sequences |
| `textures/<path>.png`, `<path>.texture.json` | Source images; sRGB, compression (normal maps), address modes |
| `sounds/<path>.wav` | Sound waves |
| `materials/<path>.json` | A material's expression graph and root inputs, or an instance's parent and parameter values |
| `physics/<path>.json` | Physical materials |
| `blueprints/<path>.json` | Components, variables, graphs (nodes, pins, links) and timelines |
| `landscapes/<Level>/<Actor>.height.r16`, `.<Layer>.weight.r8` | Landscape height map (16-bit LE, 32768 = 0, z cm = (h − 32768) / 128 × Z scale) and paint layers |
| `oracle/bounds.json` | Each actor's world bounds and transform as the editor measures them |
| `oracle/<Name>.trace.json` | A play-in-editor trace (`pie.py`): values per tick at a fixed rate and named events, the Godot trace's shape with `unreal` marking Unreal space |

`<path>` is the asset's package path without the `/Game` mount (`/Game/Meshes/SM_Crate` →
`meshes/Meshes/SM_Crate.glb`); plugin content goes under `@<Plugin>/` and is exported only with
`include_plugins`. Instanced static meshes also list `instances`, each instance's transform
relative to the component; timeline keys carry `arrive_tangent`/`leave_tangent` (value per
second). `/Engine` and `/Script` content is never exported: references to it are written
`engine_ref:<object path>` and listed in `bundle.json`'s `engine_refs`. Content that is referenced
but not written (plugin content not asked for, classes with no exporter) is listed in `skipped`
with the reason, never dropped silently; editor properties that can't be read are listed under
`_unread`.

**Coordinates.** Levels, bounds, collision and landscapes are in Unreal space: centimetres, +Z up,
+X forward, left-handed. Rotations are quaternions `[x, y, z, w]` (from the editor's own
`Rotator.quaternion()`). GLBs are glTF 2.0 (+Y up, +Z front, metres): `bundle.json`'s
`glb_from_unreal` gives the axis map, glTF = 0.01 × (−Y, Z, X).

**Schemas.** Level documents validate against `crates/concordia-interchange/schema/interchange-v1.schema.json`;
every other JSON file against `schema/ixbundle-v1.schema.json`. Every JSON file is canonical
(sorted keys, two-space indent, rounded to 1e-6, a final newline), so re-exports diff cleanly.

## Layout of this folder
- `ConcordiaExporter/ConcordiaExporter.uplugin`: the plugin.
- `ConcordiaExporter/Content/Python/concordia_exporter/`: the export. The pure modules (no
  `unreal`): `canonical`, `paths`, `tables`, `level`, `materials`, `oracle`, `manifest`, `bundle`,
  `trace` (trace documents and the per-frame recorder) and `sample` (the Unreal sample's layout).
  The editor modules: `editor` (actors and components into records), `gltf` (glTF and asset
  export tasks), `orchestrate` (the export), `menu`, `pie` (play-in-editor traces) and
  `build_sample` (lays out `examples/unreal-sample`; `just export-fixtures unreal`).
  `init_unreal.py` adds the menu entry.
- `ConcordiaExporter/Source/ConcordiaExporterEditor/`: `UConcordiaExportLibrary` (Blueprint,
  material graph, body setup and landscape dumps, called from Python) and
  `UConcordiaExportCommandlet`.
- `schema/ixbundle-v1.schema.json`: the bundle's JSON Schema.
- `tests/`: pytest against `tests/stub/unreal.py` (`just test-tools`).

The synthetic bundle CI imports, `tests/fixtures/unreal/sample.ixbundle`, is written by
`tools/fixtures/unreal/make_bundle.py` with this package's writer, property tables and the
sample's layout (`just unreal-bundle`); the real sample is built from the same layout
(`examples/unreal-sample`).

## Traces
`pie.record_into_bundle(bundle, specs)` records each `trace.TraceSpec` in play-in-editor and adds
it to a finished bundle. Run the editor at a fixed step (`-UseFixedTimeStep -FPS=60`): a tick of
another length stops the recording. Movers (engine spheres overlapping dynamic objects) are placed
before play and moved each tick to start + velocity · t in the traced actor's space; tracks sample
a component's relative or world location or rotation; events are a component's delegate firing
(for example `on_component_begin_overlap` as `"overlap"`). Frame f is sampled at the end of the
f-th tick (frame 0 when play starts): every `every` frames, the last, and each frame with an
event and the one after.

## Unreal behaviour that differs from Godot (for the importer)
- Units and axes: centimetres, Z up, X forward, left-handed (Godot: metres, Y up, −Z forward,
  right-handed).
- Lights use physical units: directional in lux; point, spot and rect in candela, lumens, EV or
  unitless (`intensity_units`); falloff is inverse-square inside `attenuation_radius`. Godot's
  `light_energy` is unitless by default.
- Spot cones: `inner_cone_angle` and `outer_cone_angle` are half-angles in degrees.
- Normal maps are DirectX convention (green down); textures marked `TC_NORMALMAP` need the green
  channel inverted for an OpenGL-convention engine.
- `BoxComponent.box_extent` is a half size; a body setup's box `x`, `y`, `z` are full sizes; a
  sphyl's `length` excludes the caps and lies along local Z (Godot's capsule `height` includes the
  caps and lies along Y).
- Simple versus complex collision is chosen per mesh (`collision_trace_flag`); complex-as-simple
  means the render mesh is the collider.
- Mobility (`STATIC`, `STATIONARY`, `MOVABLE`) has no Godot counterpart.
- Landscape heights are 16-bit with 32768 at zero and 1/128 unit per step, times the actor's Z
  scale (scale 100 gives ±256 m); Godot has no built-in terrain.
- Material instances override named parameters of a parent graph; Godot's materials are
  self-contained resources.
