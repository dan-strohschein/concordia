# concordia-script-protocol: agent guide

## Purpose
The script protocol's data types (ADR-0062), shared by the engine side and the guest SDK. Pure data plus structural validation and the packed-id form; no engine dependencies, so guests build small. Every backend (WASM, native, in-process) is a binding of these types; the WIT world `wit/concordia-game` is the WASM one.

## Public entry points
- `ModuleDesc` (`validate`), `ProcessorDesc`, `TraitDesc`, `Phase`
- `TickContext`, `Batch` (`column`, `signal`), `Column`, `SignalColumn`
- `RunOutput`, `Command` (`Spawn`, `SpawnTemplate`, `Insert`, `Remove`, `Despawn`, `Signal`), `Target` (`Entity`, `Pending`), `Value`
- `ids_to_bytes` / `ids_from_bytes` (16 big-endian UUID bytes per id), `ProtocolError`, `PROTOCOL_VERSION`
- `codec` (2.6c, ADR-0061): the native run envelope: `encode_call`/`decode_call` (`Call`), `encode_reply`/`decode_reply` (`Reply`: log lines plus output or `GuestError`)
- Script assets (M21 21.9, `asset`): `Command::Asset(Box<AssetCommand { op, record }>)` (boxed since 21.56); `AssetOp` (`CreateMesh(MeshArrays)`, `ReplaceMesh`, `PatchMesh(id, MeshPatch)`, `CreateMaterial { parent, params }`, `SetParams(id, Vec<Param>)`, `CreateTexture(TextureImage)`, `PatchTexture(id, TexturePatch)`, `Release`; `creates()`, `check()`), `Param` / `ParamValue` (`Scalar`, `Vector`, `Texture`, `Json`, `Clear`), `PixelFormat`; `QueuedAsset` / `AssetQueue` (the play world's resource of staged commands). Codec command tag 6.
- Save games and settings (M21 21.26, `save`, ADR-0445): `SaveCache` (`users`: `UserSlots` by user; `settings`; `read`, `exists`, `list`, `insert`, `apply`) is what a processor declares (`SAVE_CACHE`) to read saves synchronously, carried as a one-row column. `Command::Save(SaveOp)` (`Write`, `Delete`, `WriteSettings`; `check()`, `name()`; codec tag 7, ops 0 to 2, settings as JSON), `SaveData` (`format`: `Json`/`Ron`/`Text`/`Bytes`, `bytes`; `json`, `text`, `bytes`, `as_text`, `read_json`, `check`), `UserSettings` (`get`, `set`, `check`), `WindowMode`, `QueuedSave`, `check_slot`, `check_name`.
- Subsystems and lookups (M21 21.32, `subsystem`, ADR-0447): `SubsystemDesc` (`component`, `scope`; `of`, `world`, `game_instance`) in `ModuleDesc.subsystems` (serde default; validated: the module's own components, once each), `SubsystemScope` (`World`, `GameInstance`), `Access::parse` (one parser for `reads`/`writes` names: `Component`, `SaveCache`, `Subsystem`, `Lookup`; lookups only in `reads`, side names never in `with`/`without`), `subsystem_access`, `lookup_access`, `pack_rows`/`unpack_rows` (a side column: row count, ids, wire), `subsystems_as_traits`/`split_subsystem_traits` (the WIT binding's `concordia:subsystem` traits).
- Tweens (M21 21.30, `tween`): `Transition`, `Ease`, `PropertyTween` (moved from `concordia-anim`), `Timelines` (`get`, `is_valid`, `is_running`), `Timeline` (`check`), `TimelineTrack` (`span`), `TimelineProperty`, `TimelineValue`, `TimelineEvent`, `TimelinePause`, `TweenOp`, the signals `TweenControl`, `TweenStep`, `TweenCallback`, `TweenFinished`, and `TweenBuilder` (Godot's step layout; errors at `build`). `concordia-anim` plays them.

- Data documents (M21 21.34, `data`): `DataDoc` (`validate`, `to_json`, `decode::<T>`), `DataValue`, `DataObject`, `DataDocError`, `DATA_DOC_VERSION` (moved from `concordia-assets`, which re-exports them and reads and writes the text); `DataService` (`QueryServices::data`) and `WorldQuery::data`.
- Input (M21 21.34, `input`): the device vocabulary, `InputEvent`, `TextInput`, action values and trigger events, `InputListener` and `InputMessage` with its rules, and the mirrors `InputActions`, `InputButton`, `InputDevices`, `GamepadState`, `ScreenView` (moved from `concordia-input`, which re-exports them and keeps sampling and delivery).
- `level` (M21 21.35, ADR-0450): `LevelInfo` (`option`, `has_option`, `int_option`, `is_first_tick`), `options`, `check_scene`, `check_stream_scene`, `check_options` (`OPTIONS_MAX` 4 KiB); `Command::OpenLevel {scene, options}` and `Command::StreamLevel {scene, load}` (codec tags 11, 12); `WorldQuery::level` (`HostWorld::level`, `NoWorld` none).
- `registry` (M21 21.36, ADR-0451): `AssetEntry` (`key`, `res_path`, `file_name`), `AssetQuery` (`in_folder`, `recursive`, `of_class`, `validate`, `matches`), `source_key`, `TEXT_CLASS`; `DataService::{assets, text}` and `WorldQuery::{assets, text}`. `data::CLASS_KEY` (`"$class"`): `to_json` writes a nested object's class there; `validate` refuses an object field of that name.
- M21 21.37 (ADR-0452): `reference` (`AssetRef`, `AssetRefError`, moved from `concordia-assets`) and `ui` (`concordia-ui`'s components and `UiComponent`, moved; both re-export them); `body` (`BodyOp`, `BodyQueue`, `CollisionExceptions`), `edit` (`check_patch`, `merge_patch`), `date` (`WallClock`, `DateTime`, `CivilTime`, `WALL_CLOCK_SOURCE`); `NavService`/`NavRoute` (`QueryServices::nav`), `WorldQuery::{nav_project, nav_path, date_time}`; `Command::{Body, SetParent, DespawnTree, Patch}` (codec tags 13–16).
- M21 21.41 (ADR-0456): `prefab` (`PrefabSpawn`, `SpawnTransform`, `PrefabOverride`, `PREFAB_REF_MAX`, `OVERRIDES_MAX`) and `Command::SpawnPrefab` (codec tag 18, WIT `edits.spawn-prefab`): the fill of a root spawned as an ordinary `Spawn`; `body::HEIGHT_FIELD_MAX`.
- M21 21.43 (ADR-0458): `body::Teleport`; `ui::geometry::UiGeometry` (written by the UI's simulation); `ui::text_effect` (`TextEffect`, `check_effects`, `MAX_TEXT_EFFECTS`, `MAX_EFFECT_OFFSET`, `MAX_EFFECT_RATE`) on `TextRun.effects` (`UiText::check` checks them). No new command or codec tag.
- M21 21.46 (ADR-0481): `nav::RebuildNavigation`, the signal that rebuilds a volume's navmesh (or every volume's) at run time; the nav module registers and serves it.

## Invariants
- `spawn_id(seed, n)` is shared by guest and host; never change it without a replay-format note (reserved ids are in recorded worlds).
- Component data is always wire-encoded (`concordia_reflect::wire`): a `Column` is `rows × stride` bytes then the arena; a `Value` is a one-row column.
- A batch's columns are the processor's reads then writes, one row per id; signal columns are per received type, by entity then raise order.
- `Target::Pending(n)` names the n-th spawn (`Spawn` or `SpawnTemplate`) of the same run output.
- `validate` checks names (non-empty, unique per kind), that a processor names a component at most once across reads, writes, with and without, and that traits add at least one component, each once. Type shapes are checked when registered.
- The `codec` envelope is little-endian with `u32` lengths and copies column bytes whole; decoding checks every length and tag, rejects trailing bytes and never panics (proptested).
- Packed ids must be valid entity ids (UUID v7 or v5); anything else is an error, never a panic.
- `AssetOp::check` is the one argument check of script asset commands (the SDK runs it so modules see the error; the host runs it again before staging): finite floats, stream lengths, indices in range, ids of the right kind, sane texture sizes and byte counts. Errors name the field and element. `Command`/`RunOutput` are `PartialEq` only (floats).
- `AssetOp::Instances { entity, edit }` (M21 21.11): `InstanceEdit` adds, sets a range of, removes or clears `InstanceData` (translation, rotation, scale, colour, custom; `INSTANCE_FLOATS` floats each, flat on the WIT boundary) or sets the visible count; `check` refuses empty edits, non-finite values and zero rotations. Native codec tag 8.

## How to test
`cargo nextest run -p concordia-script-protocol`. The conformance suite (`concordia-script`) exercises the types end to end.

## Common tasks
- **Add a command:** add the variant here, to the WIT `command` variant, to both bindings' conversions (`concordia-script-guest/src/wasm.rs`, `concordia-script-wasm/src/convert.rs`), to the SDK's `RunCtx`, and to `ScriptProcessor::stage_commands`; extend the conformance module and suite.

## Don'ts
- Don't add engine dependencies (Terra, scene): guests compile this crate.
- Don't change a type's meaning without bumping `PROTOCOL_VERSION` and the WIT package version.

## References
- M21 21.38 (ADR-0453): overlap signals (Epic's public docs: `UPrimitiveComponent::OnComponentBeginOverlap`/`OnComponentEndOverlap`, Generate Overlap Events, `GetOverlappingActors`), `spawn_id`/`ReserveId` (Epic's public docs: `UWorld::SpawnActor`), the audio types (Epic's public docs: `UGameplayStatics::PlaySound2D`/`PlaySoundAtLocation`/`SpawnSoundAttached`, `UAudioComponent` (`IsPlaying`, `OnAudioFinished`, `bAutoDestroy`), `SetSoundMixClassOverride`).
- WebAssembly Component Model and WIT documentation (component-model.bytecodealliance.org) for the binding's shape; the protocol itself is our own (ADR-0062).
- Subsystems (M21 21.32, ADR-0447): Epic's public "Programming Subsystems" page (`UGameInstanceSubsystem`, `UWorldSubsystem`, `GetSubsystem<T>()`) and `AGameStateBase` docs; Godot's "Singletons (Autoload)" page and `Engine.get_singleton` reference. No engine source.
- Unreal Engine's public Mass documentation on processors, queries and deferred commands, concepts only (clean room, ADR-0067).
- Instanced meshes (M21 21.11): Epic's public Instanced Static Mesh and Hierarchical Instanced Static Mesh documentation (one mesh, per-instance transforms and PerInstanceCustomData, instances culled one by one and in clusters, AddInstances / BatchUpdateInstancesTransforms / RemoveInstance / ClearInstances) and Godot's `MultiMesh` / `MultiMeshInstance3D` class reference (instance colour and custom data, `visible_instance_count`, the saved buffer layout), behaviour only; no engine code read.
- M21 21.29: Epic's public `FImage` and Godot's `Texture2D.get_image` (texture reads).
- M21 21.27: Unreal trace, sweep and overlap queries (https://dev.epicgames.com/documentation/en-us/unreal-engine/traces-in-unreal-engine---overview), `GetBoneTransform`, `SetGamePaused`.

- M21 21.30: Epic's public `UTimelineComponent`/`FTimeline` docs and Godot's `Tween`/`Tweener` class reference.
- Time, logs, settings and input-map edits (21.33, ADR-0448): Epic's public docs for `SetGlobalTimeDilation`, `GetTimeSeconds` / `GetUnpausedTimeSeconds` / `GetRealTimeSeconds`, `UE_LOG` verbosities, `UGameUserSettings::ApplySettings` and Enhanced Input mapping contexts; Godot's `Engine.time_scale`, `Time`, `push_error` and `InputMap` class reference for the mapping only. No engine source read.

- M21 21.34: Epic's public `UPrimaryDataAsset`, `UDataTable`, `UAssetManager` and `FSoftObjectPath` docs; Godot's `load`, `preload`, `ResourceLoader` and `Resource` class reference, behaviour only. No engine code read.
- M21 21.35 (ADR-0450): Epic's public docs on `UGameplayStatics::OpenLevel` and travel URLs (`ParseOption`, `HasOption`, `GetIntOption`), `UGameInstance` and `UGameInstanceSubsystem` lifetime, Level Streaming (`LoadStreamLevel`, `UnloadStreamLevel`) and the `PreLoadMap`/`PostLoadMapWithWorld` delegates; Godot's `SceneTree` class reference. No engine source was read.
- M21 21.36 (ADR-0451): Epic's public Asset Registry docs (`FAssetData`, `IAssetRegistry::GetAssetsByPath`/`GetAssetsByClass`), `FSoftObjectPath`, `UAssetManager`, instanced sub-objects and `FFileHelper::LoadFileToString`; Godot's `DirAccess`, `ResourceLoader` and `FileAccess` class reference and its export `include_filter` docs, behaviour only. No engine source was read.
- M21 21.37 (ADR-0452): Epic's public UMG (`CreateWidget`, `AddToViewport`, `RemoveFromParent`), `UNavigationSystemV1` (`ProjectPointToNavigation`, `FindPathToLocationSynchronously`), `UPrimitiveComponent` (`AddImpulse`, `AddForce`, `IgnoreActorWhenMoving`), `UCameraComponent::SetFieldOfView`, `UMaterialInstanceDynamic::SetTextureParameterValue` and `FDateTime::UtcNow` docs; Godot's `Control`, `NavigationServer3D`, `RigidBody3D`, `PhysicsBody3D`, `Camera3D`, `BaseMaterial3D` and `Time` class reference, behaviour only. No engine code read.
- M21 21.39 (ADR-0454): `anim` (the animation components and signals, moved here; `QueuedClip`, `ClipLibrary`, `AnimMontage` and its blend weight, `BoneOffset`, `AnimFinished`, `MontageEnded`), `overlay::MaterialOverlay`, `mesh::{MeshInfo, MeshSurface}`, `MeshService` and `DataService::asset_ref` in `query`, `asset::mesh_items`. References: Epic's public docs (`FSoftObjectPath`, `TSoftObjectPtr`, `PlayAnimation`, AnimInstance state machines, `Montage_Play`/`Montage_Stop`/`Montage_IsPlaying`/`Montage_GetPosition`/`OnMontageEnded`, `AttachToComponent` sockets, UE 5.1 Overlay Material, `UStaticMesh::GetBounds`); Godot's class reference (`AnimationPlayer`, `AnimationTree`, `AnimationNodeStateMachinePlayback`, `BoneAttachment3D`, `GeometryInstance3D.material_overlay`, `Mesh`).
- M21 21.41 (ADR-0456): Epic's public docs (`UWorld::SpawnActor`, `SpawnActorDeferred`/`FinishSpawning`, `FSoftClassPath`, `UProceduralMeshComponent` `bUseComplexAsSimpleCollision`, Landscape collision, Slate input) and Godot's class reference (`PackedScene`, `ResourceLoader`, `Node.add_child`, `StaticBody3D`, `CollisionShape3D`, `ConcavePolygonShape3D`, `HeightMapShape3D`, `ConvexPolygonShape3D`, `MeshInstance3D`).
- M21 21.40 (ADR-0455): `asset::array` (texture arrays packed with wrapping gutters) and `vfx` (Sparx's component types moved here) from Epic's public docs (`UTexture2DArray`, Niagara components) and Godot's class reference (`Texture2DArray`, `GPUParticles3D`).
- M21 21.43 (ADR-0458): Epic's public docs (`SetActorLocation` with `bTeleport`, `TeleportTo`, `ETeleportType`; `GetCachedGeometry`, `GetTickSpaceGeometry`, `FGeometry`; Sound Classes, `SetSoundMixClassOverride`; `URichTextBlock` decorators) and Godot's class reference (`PhysicsBody3D`, `CharacterBody3D`, `RigidBody3D`, `Control`, `AudioServer`, `RichTextLabel`, `RichTextEffect`, BBCode effect tags), behaviour only. No engine code read.
- M21 21.44 (ADR-0459): texture arrays with mip chains (`ArrayLayout`, `AssetOp::CreateTextureArray`) from Epic's public docs (`UTexture2DArray`) and Godot's class reference (`Texture2DArray`).
- M21 21.46: Clean room (ADR-0481): Epic's public docs on the Unreal Header Tool and reflection system (every reflected type gathered before references resolve) and the Navigation System's runtime generation (`Dynamic`, dirty areas, tile rebuilds, `UNavigationSystemV1::Build`); Godot's class reference (`NavigationRegion3D.bake_navigation_mesh`), behaviour only. No engine code read.
- M21 21.48 (ADR-0483): `BusEffect`, `BusEffectDef`, `BusEffectSet`, `SetBusEffect`, `MAX_BUS_EFFECTS` (Epic's submix effect chain and Submix Effect Filter; Godot's `AudioServer` bus effects).
- M21 21.49 (ADR-0484): `MaterialValues` / `MaterialService`, `AssetOp::DrawMaterial` (codec asset tag 10), `RenderTransform` / modulates on `UiNode`, `UiFocusRequest` and `UiNavigation` from Epic's public docs (`UMaterialInstance` parameter getters, `FWidgetTransform`, `SetColorAndOpacity`, `SetFocus`, widget navigation, `DrawMaterialToRenderTarget`) and Godot's class reference (`ShaderMaterial`, `Control`, `CanvasItem`); no engine source was read.
- M21 21.50 (ADR-0485): Epic's public docs on `UAssetUserData`, Niagara user parameters, `FSkinWeightVertexBuffer`, `USkinnedMeshComponent::GetBoneTransform` and `GetRefPoseMatrix`; Godot's class reference for `Object` metadata, `Skin`, `Mesh.ARRAY_CUSTOM0` and `GPUParticles3D`. Docs only (clean room).
- M21 21.53 (ADR-0488): `MeshNode`, `MeshInfo::{nodes, surface_named, node}`, `MeshSurface.name` after Epic's `MaterialSlotName` and `GetRelativeTransform` docs and Godot's `surface_get_name` / `surface_find_by_name`. Docs only (clean room).
- M21 21.55 (ADR-0490): `SkinBind.parent` and `SkinInfo::parent` after Epic's `FReferenceSkeleton::GetParentIndex` and Godot's `Skeleton3D.get_bone_parent`.
- M21 21.56 (ADR-0491): `MeshArrays::custom1`–`custom3` (`customs()`) after Godot's `Mesh.ARRAY_CUSTOM1`–`3` and Unreal's extra UV channels; the codec writes them after `custom0`.
- M21 21.58 (ADR-0493): `report` (`ReportOp`, `UserFiles`, `MachineFacts`, `MachineGpu`, `check_user_path`, `check_report_path`), `SaveOp::Report` (codec save-op tag 3), `SaveCache.files`, `WorldQuery::machine`; `UiDropdown.icons`, `UiSpinBox.prefix`/`suffix` (`parse`). Epic's public docs: `IPlatformFile`, `FFileHelper`, `FScreenshotRequest`, `FPlatformMisc::GetOSVersions`/`GetCPUBrand`/`GetPrimaryGPUBrand`, `UComboBoxString`, `SSpinBox`/`TNumericUnitTypeInterface`; Godot's `OS`, `DirAccess`, `OptionButton`, `SpinBox` class reference. Tests: `tests/report.rs`.
- M21 21.91 (ADR-0526): `cursor` (`CursorOverEvents`, `CursorOver`, `CursorOut`), `body::SleepChanged`, and `ui` `UiHoverChanged`, `UiVisibilityChanged`, `UiPointerInput`/`UiPointerKind`. Epic's public docs (mouse-over events, `OnComponentSleep`/`Wake`, UMG mouse events, `OnVisibilityChanged`); Godot's class reference (`CollisionObject3D`, `RigidBody3D`, `Control`, `CanvasItem`).
- M21 21.59 (ADR-0494): `TextureArray::pack_volume` and `ArrayLayout::volume` (square slices, one-row gutters, one mip: the layout reads back from the size) after Epic's `PseudoVolumeTexture` material function.
- M21 21.109 (ADR-0544): `InputEvent::Key.echo`, `InputMessage::is_echo`/`is_action_pressed_or_echo`, `CursorMode`, `Command::MoveChild` (codec tag 19) and `Command::SetCursorMode` (tag 20), `WorldQuery::entity_exists` with `LiveEntities` and `HostWorld.entities`, `UiKeyInput.echo`, `UiModal`, `UiTooltip.content`/`UiTooltip::widget`. Epic's public docs (`EInputEvent::IE_Repeat`, `APlayerController::SetShowMouseCursor`, `SetInputMode` and `FInputModeUIOnly`, viewport mouse lock and capture, UMG `UPanelWidget::InsertChildAt`/`ShiftChild`, `IsValid`, `UWidget::SetToolTip`) and Godot's class reference (`InputEvent.is_echo`, `is_action_pressed` `allow_echo`, `Input.mouse_mode`, `Popup`, `AcceptDialog.dialog_close_on_escape`, `Window.exclusive`, `Node.move_child`, `is_instance_valid`, `Control._make_custom_tooltip`); no engine source was read.

## Status
M21 21.26: the save cache and save commands. M21 21.11: instance edits. M2 phase 2.6b complete (2026-11-20); 2.6c added `codec`.

M21 21.29: `TextureService` (`QueryServices::textures`) and `WorldQuery::texture`: an imported texture's mip 0 as a `TextureImage`. M21 21.27: `query` (`TraceQuery`, `OverlapQuery`, `QueryShape`, `QueryFilter`, `TraceHit`, `BoneSpace`, `BonePose`; the `TraceService`/`BoneService` a host module provides through the `QueryServices` resource; `WorldQuery`, what a run sees: `HostWorld` or `NoWorld`). `Command::SetPaused` (codec tag 8, one byte 0 or 1; tag 7 is 21.26's `Command::Save`).

M21 21.30: `tween` (timelines, tween signals and the Godot-step builder).

M21 21.34: `data` (data documents and `DataService`; a document crosses WIT as JSON because `source` is omitted when empty) and `input` (the input types scripts read).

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
