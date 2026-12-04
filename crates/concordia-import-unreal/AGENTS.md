# concordia-import-unreal: agent guide

## Purpose
The `unreal` import format (M5 5.11, ADR-0124): `Bundle::open` validates an `.ixbundle` (manifest against `$defs/Manifest` of `tools/unreal-exporter/schema/ixbundle-v1.schema.json`, every listed file's size and SHA-256, every JSON sidecar against its `$defs` entry) and `UnrealFormat` maps it onto an interchange v1 document in Unreal space; interchange's `normalize` does the one basis change (cm, Z up, left-handed) and `lower` writes the project. `Blueprint` parses Blueprint dumps (graphs, pins, links, timelines) for 5.12's translation; nothing here translates them.

## Public entry points
- `UnrealFormat::new(outline_readers)`: the `IxFormat` named `unreal` (registered in `concordia_app::import_formats()`); `map(&Bundle)` maps an opened bundle.
- `Bundle::open(root)`, `Bundle::path`, `Bundle::skipped`; typed sidecars in `sidecar` (`Manifest`, `MaterialFile`, `MeshInfo`, `TextureInfo`, `PhysicalMaterialFile`).
- `Blueprint::from_json`, `Blueprint::node(graph, id)`.

## Invariants
- No silent drops: every component class, property, material input and skipped export is mapped, an `Unknown` (`<Class>` or `<Class>:properties`, kept in provenance) or a report entry. `unreal_import_report_has_no_silent_drops` checks it.
- Ids: actors keep the level's `unreal:<level>:PersistentLevel.<Actor>`; non-root components are child nodes `<actor>/<component>` under their attach parent; a GLB is drawn by `<component node>#glb`, whose transform turns the declared glTF axes (`glb_from_unreal`, glTF in metres) back onto Unreal's. Materials `unreal:<path>`, textures `unreal:<path>#texture`, baked materials `unreal:<path>#baked:<mesh>`, physics materials `unreal:<path>`.
- One basis change only: the document stays in Unreal space; only interchange's `normalize` converts.
- Colliders don't scale with their entity: the component's world scale is baked into each shape; a landscape's actor scale is baked into its terrain (node scale 1).
- Collision profiles map to the object channel layers `WorldStatic, WorldDynamic, Pawn, PhysicsBody, Vehicle, Destructible` (document `layer_names`); custom profiles are layer 0, `Approximated`. `QUERY_ONLY` and trigger/overlap profiles are sensors.
- Lights: directional lux; point and spot candela (lumens / solid angle, unitless / 625); rect lights are hemisphere spots (`Approximated`); colours are sRGB → linear. Sky lights and height fog are kept as `Unknown` with `NeedsAgent` until interchange carries the environment (5.6).
- Materials, in order: instance parameters over parents'; traced constants, parameters, texture samples, component masks, multiplies by constants, `TextureCoordinate` tiling and `OneMinus`; the material baked into the mesh's GLB (`IxMaterial.from_model`, `Approximated`); a fallback naming every untraced expression class (`NeedsAgent`). Roughness reads G and metallic B of one texture; DirectX normal maps (`TC_NORMALMAP`, normal samplers) invert green.
- `/Engine/...` references map to engine built-ins (`builtin:mesh/cube`, `sphere`, `plane`, the default material and textures) with an `Approximated` `engine_ref` entry.

## How to test
`cargo nextest run -p concordia-import-unreal` (binary `unreal_import`; the fixture is 5.10's `tests/fixtures/unreal/sample.ixbundle`, and tests edit copies with refreshed hashes through `common::edited`). End to end: `cargo nextest run -p concordia-cli --test cli_import -E 'test(import_unreal_sample_bundle)'`.

## References (clean room: public documentation only, never Unreal source)
- Unreal Engine documentation: "Coordinate System and Spaces", "Using Physical Lighting Units" (1 cd = 625 unitless; lumens over the light's solid angle), "Cine Camera Actor" (filmback, focal length), "Simple versus Complex Collision", "Collision Overview" and collision profiles, "Physical Materials", "Instanced Static Mesh Component", "Landscape Technical Guide" (heightmap 16-bit, 128 units per height step at scale 100, raw r16/r8 export), "Material Expressions Reference" (Constant, Vector/Scalar parameters, TextureSample, ComponentMask, Multiply, OneMinus, TextureCoordinate, LandscapeLayerBlend), "Material Instances", "glTF Exporter".
- Khronos glTF 2.0 specification (axes, metres).
- ADR-0124 and `tools/unreal-exporter/AGENTS.md` (bundle layout and conventions).
