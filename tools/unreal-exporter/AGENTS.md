# AGENTS.md: tools/unreal-exporter

## Purpose
Concordia's Unreal Engine 5.4+ editor plugin (ADR-0124): exports levels to an `.ixbundle` (GLB
per asset plus JSON) for `concordia-import-unreal` (M5 5.11). It only records what the editor
holds; all mapping is Rust's.

## Invariants
- `/Engine` and `/Script` content is never written to a bundle; references to it are
  `engine_ref:<object path>` and listed in `bundle.json`'s `engine_refs`.
- No silent drops: referenced content that isn't written is in `skipped` with a reason; editor
  properties that can't be read are in `_unread`.
- Every JSON file is canonical (`canonical.dumps`); same editor state, same bytes.
- The pure modules (`canonical`, `paths`, `tables`, `level`, `materials`, `oracle`, `manifest`,
  `bundle`, `trace`, `sample`) never import `unreal`: the synthetic bundle generator and the tests
  use them.
- The Unreal sample has one description, `sample.py`: `build_sample.py` lays it out in the editor
  and `make_bundle.py` writes the synthetic bundle from it, so the two can't drift.
- Traces (`oracle/<Name>.trace.json`, `trace.py`) have the Godot trace's shape with `unreal` for
  `godot`; frame f is sampled at the end of the f-th tick at a fixed rate; values come from the
  editor (`Rotator.quaternion()`), never converted in Python.
- `paths.KINDS` and the JSON shapes are the contract with the Rust importer: a change needs a new
  `manifest.BUNDLE_VERSION` (minor for additive changes), `schema/ixbundle-v1.schema.json` updated
  and `just unreal-bundle` rerun.
- Bundle versions: 1.0 (M5 5.10) is the layout; 1.1 and 1.2 only add optional fields and files.
- `asset_tags` (bundle 1.1, M5 5.13): each exported asset's metadata tags from `EditorAssetLibrary.get_metadata_tag_values`, recorded as text for the licence report and never interpreted.
- Bundle 1.2 (M5 5.12): ISM/HISM `instances`, timeline keys' `arrive_tangent`/`leave_tangent` and
  `oracle/<Name>.trace.json`.
- Bundle 1.3 (M16 16.7c): cameras add `post_process_blend_weight` and `post_process_settings`, and a `PostProcessVolume`'s actor record adds `post_process` (`enabled`, `unbound`, `priority`, `blend_radius`, `blend_weight`, `settings`); `settings` hold only the `tables.POST_SETTINGS` fields whose `override_*` flag is set (`editor.read_post_settings`).
- What is read per class lives only in `tables.py`, shared with `make_bundle.py`, which fails if
  its synthetic properties differ from the tables.

## How to test
- `just test-tools` (pytest against `tests/stub/unreal.py`; CI job `tools`).
- `just unreal-bundle` regenerates `tests/fixtures/unreal/sample.ixbundle` from
  `tools/fixtures/unreal/make_bundle.py` and refreshes its `fixtures.lock.ron` set (`unreal-bundle`).
- The bundle: `cargo nextest run -p concordia-tests --test integration -E 'test(/^unreal_bundle::/)'`.
- The C++ module and real editor calls can't be tested here (no Unreal); they are on the
  pre-release list, with `just export-fixtures unreal` (the sample, its export and its trace).

## References (public documentation only; never Unreal Engine source)
- Unreal Engine Python API reference: `unreal.EditorActorSubsystem`, `LevelEditorSubsystem`,
  `EditorAssetLibrary`, `MaterialEditingLibrary`, `AssetExportTask`, `Exporter`,
  `GLTFExporter`/`GLTFExportOptions`, `ToolMenus`, `SystemLibrary`, the math structs;
  `AssetImportTask`/`AssetToolsHelpers`, `SubobjectDataSubsystem`,
  `InstancedStaticMeshComponent` (`add_instance`, `get_instance_count`,
  `get_instance_transform`), `UnrealEditorSubsystem.get_game_world`,
  `register_slate_post_tick_callback`, multicast delegates (`add_callable`), `GameplayStatics`,
  `EditorAssetLibrary.get_metadata_tag_values` (5.13).
- Unreal Engine Python API reference (M16 16.7c): `PostProcessSettings` (fields and their `override_*` flags), `PostProcessVolume` (`settings`, `priority`, `blend_radius`, `blend_weight`, `enabled`, `unbound`), `CameraComponent.post_process_settings`/`post_process_blend_weight`, `Vector4`.
- Unreal Engine documentation: "Scripting the Unreal Editor Using Python", "glTF Exporter",
  "Commandlets", "Plugins" (`.uplugin` descriptors), "Coordinate System and Spaces", "Physical
  Lighting Units", "Landscape Technical Guide" (heightmap format), "Simple versus Complex
  Collision".
- Unreal Engine C++ API reference (docs.unrealengine.com): `UBlueprintFunctionLibrary`,
  `UCommandlet`, `UBlueprint`, `USimpleConstructionScript`/`USCS_Node`, `UEdGraph`/`UEdGraphPin`,
  `UK2Node_*`, `UTimelineTemplate`, `FRichCurveKey` (`ArriveTangent`, `LeaveTangent`), `UMaterial`/`UMaterialExpression`/`FExpressionInput`,
  `UBodySetup`/`FKAggregateGeom`, `ULandscapeInfo`/`FLandscapeEditDataInterface`,
  `IPythonScriptPlugin`, `FJsonObject`.
- glTF 2.0 specification (Khronos): axes (+Y up, +Z front), units (metres).
- Unreal Engine documentation: "Command-Line Arguments" (`-UseFixedTimeStep`, `-FPS`,
  `-ExecutePythonScript`), "Scripting the Unreal Editor Using Python" (`-run=pythonscript`).
- Cubic Hermite interpolation (any numerical analysis text): the synthetic trace's timeline
  curve (`make_bundle.curve_value`), from the keys' values and tangents.

## Status
M5 5.10 (plugin, schema, synthetic bundle); 5.12 (`build_sample.py`/`sample.py`, the PIE trace
recorder `pie.py`, `just export-fixtures unreal`, `examples/unreal-sample`, bundle 1.2); 5.13
(`asset_tags`, bundle 1.1). The C++ module and the editor calls have run only against the stub;
the real export and PIE trace are on the pre-release list.
