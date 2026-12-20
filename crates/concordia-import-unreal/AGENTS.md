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
- Lights: directional lux; point and spot candela (lumens / solid angle, unitless / 625); rect lights are hemisphere spots (`Approximated`); colours are sRGB → linear. Sky lights and height fog become an `Environment` component (intensity as unitless energy; fog density and falloff read per metre at the actor's height, `Approximated`).
- Materials, in order: instance parameters over parents'; traced constants, parameters, texture samples, component masks, multiplies by constants, `TextureCoordinate` tiling and `OneMinus`; the material baked into the mesh's GLB (`IxMaterial.from_model`, `Approximated`); a fallback naming every untraced expression class (`NeedsAgent`). Roughness reads G and metallic B of one texture; DirectX normal maps (`TC_NORMALMAP`, normal samplers) invert green.
- Licence evidence (5.13, `license.rs`, `UnrealFormat::license_evidence`) reads the manifest only: `engine_refs` (High, `UnrealEngineContent`), sources under `EPIC_SAMPLE_FOLDERS` (Medium), `asset_tags` whose name or value has the word Fab, Marketplace, Megascans or Quixel (Medium), and, only when `LicenseScan.fab_cache` is set (user opt-in), packages under a `Content/` folder of that cache (Medium, by path). The cache walk lists names and file types only, follows no symlinks, opens no file, and its location never enters the report.
- ISM/HISM components are an `InstancedMesh` whose `instances` (bundle 1.2) are conjugated by the `#glb` correction; with no `instances` the mesh has no copies and is `NeedsAgent` `instances`. Interchange expands instances into child entities.
- Visibility (M21 21.6, ADR-0442): a scene component hidden in game (`hidden_in_game` true or `visible` false) makes its node `visible: false`, which lowers to `Hidden` (a root component's is the actor's node). Entities inherit hiding, Unreal components don't: when shown components or other actors are attached to a hidden one, `hidden` is `Approximated`. Bundle 1.3 carries no actor `bHidden` and no tick flags (`PrimaryActorTick`), so nothing maps to `Inactive` yet; that needs new exporter fields (a bundle minor version).
- Sound: a `SoundWave` is the clip; a `SoundCue` (the exporter skips it) is `NeedsAgent` `sound_cue`; a missing `auto_activate` means autoplay, as in Unreal.
- Bundle versions: the importer reads layout major 1 (`check_version`). 1.0 is 5.10's layout; 1.1 adds `asset_tags` (5.13); 1.2 adds ISM `instances`, timeline key `arrive_tangent`/`leave_tangent` (`blueprint::Key`) and `oracle/*.trace.json` (5.12); 1.3 adds cameras' `post_process_settings`/`post_process_blend_weight` and post-process volumes' `post_process` actor record (M16 16.7c). Every 1.1, 1.2 and 1.3 field is optional.
- Post-processing (bundle 1.3, M16 16.7c, `post.rs`): only overridden `FPostProcessSettings` fields are in the bundle. An enabled **unbound** `PostProcessVolume` becomes an `IxEnvironment.post` with its `priority` (lowering applies the highest one to the level's cameras and reports the others); a **bounded** volume is `NeedsAgent` `post_volume` naming the backlog item "post-process volumes" and a disabled one `Dropped`, both kept in provenance (`PostProcessVolume:post_process`); its `BrushComponent` is `Info`. A camera's `post_process_settings` (with `post_process_blend_weight` as the weight) is its `IxCamera.post`; a cine camera's aperture, manual focus and filmback go over it. Bloom intensity i → i/(1+i) (ADR-0340, `Approximated`), threshold −1 → 0; `AEM_HISTOGRAM` → auto, `AEM_BASIC` → auto (`Approximated`), `AEM_MANUAL` → manual with an `IxPhysicalCamera` (fstop, 1/shutter, ISO; Unreal's defaults f/4, 60, 100) when "Apply Physical Camera Exposure" is on (its default), else EV100 −log2 1.2 (a scale of 1); min/max brightness are EV100; bias → compensation. DoF focal distance (> 0 turns it on), fstop and sensor width; motion blur amount, max (percent → fraction), target FPS; grading white balance (a `TEMP_COLOR_TEMPERATURE` mirrored about 6500 K in mireds), every correction set and the range bounds; vignette, scene fringe → chromatic aberration, grain (per-range intensities → one `response`, `Approximated`), texel size; the dirt mask image and intensity. The Color Grading LUT (a strip texture) is `NeedsAgent` until a strip importer exists.
- `/Engine/...` references map to engine built-ins (`builtin:mesh/cube`, `sphere`, `plane`, the default material and textures) with an `Approximated` `engine_ref` entry.

## How to test
`cargo nextest run -p concordia-import-unreal` (binary `unreal_import`; the fixture is 5.10's `tests/fixtures/unreal/sample.ixbundle`, and tests edit copies with refreshed hashes through `common::edited`). Licence evidence: `cargo nextest run -p concordia-import-unreal -E 'test(/^license::/)'`. End to end: `cargo nextest run -p concordia-cli --test cli_import -E 'test(import_unreal_sample_bundle)'`.

## Common tasks
- **A new component class:** add its arm to `component::map` (read its properties through `Props`, so unread ones stay in the `<Class>:properties` leftovers), a fixture edit in a test under `tests/unreal_import/`, and the Unreal doc page to References.
- **A new material expression:** add the class to `material::TRACED` and its arm to `Tracer`; untraced classes fall back to the baked material and are named in the report.
- **A new bundle file kind:** add its `$defs` entry to the bundle schema (5.10's exporter owns it) and its arm to `Bundle::read_file`.

## Don'ts
- Don't read or port Unreal source; public documentation only (`docs/clean-room.md`).
- Don't convert coordinates here: the document stays in Unreal space and interchange's `normalize` does the one basis change.
- Don't drop data silently: every unmapped property, class or reference goes to the report (`assert_no_silent_drop`).
- Don't edit the sample bundle by hand; regenerate it through 5.10's generator.

## References (clean room: public documentation only, never Unreal source)
- Unreal Engine documentation: "Coordinate System and Spaces", "Using Physical Lighting Units" (1 cd = 625 unitless; lumens over the light's solid angle), "Cine Camera Actor" (filmback, focal length), "Simple versus Complex Collision", "Collision Overview" and collision profiles, "Physical Materials", "Instanced Static Mesh Component", "Landscape Technical Guide" (heightmap 16-bit, 128 units per height step at scale 100, raw r16/r8 export), "Material Expressions Reference" (Constant, Vector/Scalar parameters, TextureSample, ComponentMask, Multiply, OneMinus, TextureCoordinate, LandscapeLayerBlend), "Material Instances", "glTF Exporter".
- Post-processing (M16 16.7c): Unreal Engine documentation "Post Process Effects", "Post Process Volume" (Unbound, Priority, Blend Radius, Blend Weight), "Bloom", "Auto Exposure" (methods, min/max EV100, speeds, percents, Apply Physical Camera Exposure), "Cinematic Depth of Field", "Motion Blur", "Color Grading and Filmic Tonemapper" (white balance, Color Temperature type, correction sets, Color Grading LUT), "Lens Flare and Film Grain"/"Chromatic Aberration"/"Vignette", "Cine Camera Actor"; the Python API's `PostProcessSettings` (`override_*` flags). ADR-0340 for the bloom intensity mapping.
- Licence evidence: Unreal Engine docs on project templates and Starter Content (their folder names), "Asset Metadata" (`EditorAssetLibrary.get_metadata_tag_values`), and the Fab Standard License summary (fab.com/eula). No cache format was reverse-engineered: matching is by path only.
- Khronos glTF 2.0 specification (axes, metres).
- ADR-0124 and `tools/unreal-exporter/AGENTS.md` (bundle layout and conventions).
- Visibility (M21 21.6): Unreal Engine documentation "USceneComponent" (`bVisible`, `bHiddenInGame`, `SetVisibility`'s propagate-to-children flag).
- World Position Offset (M21 21.13): a linked `WorldPositionOffset` root input is reported Dropped with a reason naming the engine's equivalent (`vertex.world_position_offset`); expression graphs aren't translated into shader graphs.
- Texture Filter (M21 21.81): a texture sidecar's `filter` property (`TF_Nearest` → nearest, `TF_Bilinear`/`TF_Trilinear` → linear, else the default) becomes every slot's filter (`TextureInfo::filter`), when the bundle carries it. Epic's public `UTexture::Filter` / `TextureFilter` docs.

## Status
M5 5.11: bundle validation, levels, actors and components (meshes, instanced meshes, lights, cameras, audio, sky light, height fog, collision and bodies), materials and instances, landscapes (raw grids lowered by interchange 1.5), `/Engine` references, the Blueprint graph model. 5.13: licence evidence (bundle 1.1 `asset_tags`). 5.12: ISM `instances` and timeline key tangents (bundle 1.2); Blueprint translation lives in `concordia-translate`. M16 16.7c: post-processing (bundle 1.3). Open: `Bundle::open` doesn't check `oracle/*.trace.json` against the bundle schema yet.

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
