# Importing from Unreal

Concordia brings an Unreal Engine 5.4+ project across in three steps:
1. **Export** levels from the Unreal editor to an `.ixbundle` folder with the Concordia Exporter plugin (`tools/unreal-exporter`).
2. **Import** the bundle into a Concordia project: `concordia import unreal <bundle>`.
3. **Translate** each Blueprint to a gameplay graph with the `translate.*` tools (see `porting-from-unreal.md`).

Concordia never reads `.uasset` files. The plugin is a thin dumper; every mapping decision is made in Rust, where CI tests it (ADR-0124). The engine never calls an LLM, and nothing here needs an API key.

The examples use the committed synthetic bundle `tests/fixtures/unreal/sample.ixbundle`: the "Courtyard" level of `examples/unreal-sample`, written without an editor by `tools/fixtures/unreal/make_bundle.py` (`just unreal-bundle`). You can import it today, with no Unreal installed.

## 1. Export from Unreal
> The plugin is source only, and it has not been built in Concordia's CI, which has no Unreal. Building it and exporting a real level are pre-release checks. See `tools/unreal-exporter/README.md`.

1. Copy `tools/unreal-exporter/ConcordiaExporter/` into `<YourProject>/Plugins/`. It enables the Python Editor Script Plugin, Editor Scripting Utilities and the glTF Exporter.
2. Open the project. Unreal builds the plugin's C++ module.
3. Choose **Tools → Export to Concordia**. The open level is written to `Saved/Concordia/<Project>.ixbundle`.

Headless, use the commandlet. Don't pass `-nullrhi`: the glTF exporter bakes materials on the GPU.

```sh
UnrealEditor-Cmd MyGame.uproject -run=ConcordiaExport -Levels=/Game/Courtyard -Out=target/MyGame.ixbundle
# or, with UE_EDITOR set to UnrealEditor-Cmd:
just unreal-export ~/MyGame/MyGame.uproject /Game/Courtyard target/MyGame.ixbundle
```

Plugin content is exported only with `-IncludePlugins=<Plugin>`.

### What a bundle holds
- `bundle.json`: the manifest. Format and versions, the coordinate system, levels, every file with its SHA-256, `/Engine` references, and `skipped` content with a reason for each.
- `levels/<path>.level.json`: one interchange v1 document per level, in Unreal space. Each actor is a node; each component is kept raw for the importer to map.
- `meshes/*.glb` (with `*.mesh.json` simple collision), `textures/*.png` (with `*.texture.json`), `sounds/*.wav`, `materials/*.json` (expression graphs and instance parameters), `physics/*.json` (physical materials), `blueprints/*.json` (components, variables, graphs and timelines) and `landscapes/<Level>/` height and weight maps.
- `oracle/bounds.json` (each actor's world bounds, as the editor measures them) and `oracle/<Name>.trace.json` (play-in-editor traces).

Paths mirror the package path without `/Game`: `/Game/Meshes/SM_Crate` becomes `meshes/Meshes/SM_Crate.glb`. `/Engine` content is never exported; it is listed in `engine_refs`. Nothing is dropped silently: content that is referenced but not written goes to `skipped`, and properties the editor can't read go to `_unread`.

The bundle format is versioned: 1.1 added `asset_tags` (for the licence report), and 1.2 added instanced mesh `instances`, timeline key tangents and `oracle/*.trace.json`. Its schema is `tools/unreal-exporter/schema/ixbundle-v1.schema.json`; level documents follow `crates/concordia-interchange/schema/interchange-v1.schema.json`.

## 2. Import
The import methods register with the `[assets]` module:

```toml
# concordia.toml
[assets]
```

Look first, then import (paths are relative to `--project`, default `.`):

```sh
concordia import unreal tests/fixtures/unreal/sample.ixbundle --dest imported/courtyard
```

Over MCP, `import_scan` previews the import without writing, and `import_run` imports, with the same `format`, `source` and `dest` parameters (plus an `actor` for `import_run`):

```json
{"format": "unreal", "source": "tests/fixtures/unreal/sample.ixbundle", "dest": "imported/courtyard"}
```

The import is **one transaction**; `txn.undo` removes everything it wrote. It first checks the bundle: the manifest against the schema, every listed file's size and SHA-256, and every JSON file against its schema. A bundle that fails is refused with the reason.

What lands under `dest` for the Courtyard:
- `scenes/Courtyard.scene.ron`;
- meshes, textures, sounds and materials with their sidecars;
- `terrain/Landscape_1/chunk_<x>_<z>.glb`, its mix maps (`mix_1.png`, …) and `terrain/Landscape_1.terrain_splat4.material.ron`;
- `import-report.ron`, `import-provenance.ron`, `license-report.ron` and `license-report.md`.

Each Blueprint actor also gets a translation unit, `port/units/blueprints/<name>.json.unit.ron` (language Blueprint). The import report is the same work list as for Godot: every entry has a stable key and a severity (`Info`, `Approximated`, `Dropped`, `NeedsAgent`, `Blocked`). `import_report {"dest": "imported/courtyard"}` reads it again. Re-importing the same bundle gives byte-identical files.

### What maps
- **Space.** Unreal is centimetres, +Z up, +X forward, left-handed. Concordia is metres, +Y up, −Z forward, right-handed. The import converts once: a location (x, y, z) becomes (y, z, −x) × 0.01.
- **Actors and components.** An actor's root component maps onto the actor's entity. Every other component becomes a child entity `<actor>/<component>`, because each component has its own transform and an entity holds one of each component kind.
- **Meshes** come through their GLB. Instanced static meshes (ISM/HISM) become one child entity per instance (`Approximated`; the renderer batches equal meshes).
- **Lights** in physical units, from Unreal's "Using Physical Lighting Units": directional in lux, point and spot in candela. Rect lights become hemisphere spots (`Approximated`). Sky light and exponential height fog become `Environment` and `Fog`.
- **Cameras.** A CineCamera's vertical field of view comes from its filmback and focal length.
- **Collision and physics.** Simple collision from body setups, with the actor's world scale baked in. Collision profiles map to the built-in object channels; trigger and overlap profiles become sensors. Physical materials map.
- **Materials** become Substrate slabs. Constants, parameters (with instance overrides), texture samples, component masks, multiplies, `OneMinus` and `TextureCoordinate` tiling are traced. DirectX normal maps get their green channel inverted. A graph that doesn't trace falls back to the material the glTF exporter baked into the mesh (`Approximated`), or to a default reported `NeedsAgent` naming each untraced expression.
- **Landscapes** become terrain: a triangle-mesh collider, drawn by 32-quad chunks, with up to four paint layers in a `terrain_splat4` material.
- **`/Engine` content** maps to built-ins: `BasicShapes/Cube`, `Sphere` and `Plane` to the built-in meshes; engine materials and textures to the defaults. Each is reported (`engine_ref`).
- **Sound.** A `SoundWave` becomes an audio source. A `SoundCue` is `NeedsAgent`.

## 3. Blueprints
A Blueprint becomes a gameplay graph (`.graph.ron`), not Rust. The workflow is in `porting-from-unreal.md`:
1. `translate_inspect` on `blueprints/BP_Door.json` shows its components, variables, events, graphs and timelines.
2. `translate_map {"k2": "KismetMathLibrary::Lerp"}` shows how a node maps (`crates/concordia-translate/maps/unreal-k2.map.ron`).
3. `translate_scaffold` writes one `.graph.ron` skeleton per Blueprint graph. Nodes with no mapping become `translate.placeholder` nodes, which fail `graph.check` until you replace them.
4. Record the oracle from a play-in-editor trace with `translate_oracle`, link the playtest with `translate_mark`, and check it with `translate_verify`.

The worked example is `examples/unreal-sample-port`: BP_Door, from the synthetic bundle, translated and verified.

## 4. Licences (M5 5.13)
Every import writes `license-report.ron` and `license-report.md`. The report **informs and never decides**: it lists each asset's likely origin with its evidence and confidence, and links to the terms to read. It is not legal advice.

For Unreal, the evidence is:
- references to `/Engine` content: always listed as `UnrealEngineContent` (High);
- Epic template and starter content folders (Medium);
- asset metadata tags that name a store (Fab, Marketplace, Megascans, Quixel) (Medium; bundle 1.1's `asset_tags`);
- matches in your local Fab cache, only when you opt in (Medium).

To compare against the Fab cache, pass `--scan-fab-cache --fab-cache <dir>` to `concordia import` (or `scan_fab_cache` and `fab_cache` to `import_run` and `import_licenses`). The scan is read-only: it matches package paths and file names, opens no file, and never writes the cache's location into the report. There is no default cache folder.

Declare what you know in `<project>/import/licenses.toml`. A declaration is shown as `UserDeclared`, never checked, and the evidence stays beside it:

```toml
fab_cache = "/path/to/your/fab/cache"   # optional; still needs --scan-fab-cache

[[declare]]
path = "/Game/Bought/"                  # a file, or a folder ending with /
license = "Fab Standard License"
note = "order 1234"
```

Preview the report without importing with `import_licenses {"format": "unreal", "source": "tests/fixtures/unreal/sample.ixbundle"}`. Add `--require-license-ack` to `concordia import` to read the report and answer "yes" before anything is written. Import itself never waits on licences.

## 5. Known gaps
- No `.uasset` reader (it moves to M17); no USD. The bundle is glTF plus JSON.
- The plugin has not been built against a real Unreal yet, and whether Unreal's glTF exporter matches the declared axis map is a pre-release check.
- BP_Door's oracle trace is computed from Unreal's documented semantics until the editor records the real one.
- A compiled graph reaches only its own entity, so a Blueprint that moves another component needs that component's collider or logic moved by hand.
- `bundle.json`'s trace files aren't validated against the bundle schema yet.
- Shape rotations from body setups, non-uniform scale on spheres and capsules, custom collision profiles, rect lights, Unreal's `Specular` input and more than four landscape layers are `Approximated`.
- Skinned mesh lowering is not done yet.
- Whether real Fab content carries store metadata tags, and a real Fab cache's layout, are checked on the pre-release list.
