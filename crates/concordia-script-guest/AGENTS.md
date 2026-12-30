# concordia-script-guest: agent guide

## Purpose
The SDK gameplay modules are written with (ADR-0062). One crate for every backend: it builds natively (the in-process `TestBackend` and 2.6c's native tier link it) and for `wasm32-wasip2` with plain `cargo build` plus `wit-bindgen` (ADR-0021), where `export_module!` emits the component's exports.

## Public entry points
- `Module` (`describe() -> ModuleDesc`, `run(processor, &mut RunCtx) -> Result<(), String>`), `export_module!(Type)` (WASM exports on `wasm32`; the native C ABI when the module crate's `dylib` feature is on, ADR-0061)
- `RunCtx`: `tick`, `dt`, `time`, `rng` (the engine-seeded `SimRng`), `ids`, `read::<T>()`, `write(&[T])`, `signals::<T>()`, `spawn`, `spawn_template`, `insert`, `remove::<T>`, `despawn`, `signal`, `log`
- Script assets (M21 21.9, `ctx/assets.rs`): `RunCtx::{create_mesh, replace_mesh, patch_mesh, create_material(parent, params), set_params, create_texture, patch_texture, release, set_recording}`; `MeshBuilder` (Godot SurfaceTool-like: `set_normal/uv/uv2/color/tangent`, `add_vertex`, `add_index`, `generate_normals`, `clockwise()`, `build`, `commit(ctx)`: one create call, no per-vertex crossings); `material` (`DEFAULT_MATERIAL` and parameter helpers: `albedo`, `roughness`, `metallic`, `emission`, `alpha_mode`, `cull`, `unlit`, `depth_test`, `depth_write`). `SurfaceMesh` (`surfaces.rs`, Godot's multi-surface ArrayMesh): one transient mesh per surface, each with its own material (`add_surface`, `replace_surface`, `patch_surface`, `set_material`, `surface_count`, `from_surfaces`, `release` frees every surface); `show(ctx, entity)` puts surface 0 in the entity's `MeshRenderer` and surface i on a new child `surface <i>`, as the importers lay out a model's primitives. `scene` mirrors the engine components that takes (`Name`, `Transform`, `Parent`, `MeshRenderer`, `Mobility`). On WASM `export_module!` runs through `wasm::run_gameplay`, which sends asset commands through the `concordia:game/assets` imports; Evolve plugins' `wasm::run` refuses them (their world has no `assets`).
- `describe_type::<T>()`, `processor(name, phase)` → `ProcessorBuilder` (`reads`, `writes`, `with`, `without`, `receives`, `reads_named`, `writes_named`, `after`, `before`, `build`)
- `value(&T)`, `run_module::<M>` (what backends call), `math` (libm), re-exports `EntityId`, `SimRng`, `Phase`, `Target`, `TraitDesc`, `ModuleDesc`, `protocol`
- M21 21.29: `noise` (Godot's `FastNoiseLite`: `NoiseSettings` with Godot's property names and defaults, `FastNoiseLite::new(settings)`, `get_noise_1d/2d/3d`, `get_image`); `image` (`Image`, Unreal's `FImage` with Godot's `Image` semantics: `new`, `from_data`, `from_texture`, `pixel`, `set_pixel`, `fill`, `fill_rect`, `to_texture(ColorSpace)`, `to_patch`, `to_patch_rect`; `ImageFormat` L8, La8, R8, Rg8, Rgb8, Rgba8, Rf, Rgbaf, Rgbah); `RunCtx::read_texture` / `texture_image` (an imported texture's mip 0 through `queries.texture`); re-exports `regex` (translated `RegEx`).

- M21 21.34: `RunCtx::load_data(reference)` and `load_data_as::<T>(reference)` (a data document by its `.data.ron` path or the path it was imported from, through `queries.data`; JSON over WASM); re-exports `DataDoc`, `DataValue`, `DataObject`, `DataDocError` and the input types (`InputListener`, `InputMessage`, `InputEvent`, `ActionEvent`, `TriggerEvent`, `ActionValue`, `ActionState`, `ActionKind`, `ConsumeRule`, `DeviceFilter`, `ListenerStage`, `KeyCode`, `Modifier`, `MouseButton`, `GamepadButton`, `GamepadAxis`, `InputActions`, `InputButton`, `InputDevices`, `GamepadState`, `ScreenView`, `TextInput`, `EditKey`): the engine's own types, never mirrors.
- M21 21.35 (ADR-0450): `RunCtx::{level, open_level, reload_level, load_stream_level, unload_stream_level}` and `LevelInfo`; on WASM through `queries.level`/`open-level`/`stream-level`.
- M21 21.36 (ADR-0451): `RunCtx::list_assets(&AssetQuery)` and `load_text(reference)` through `queries.list-assets` and `queries.text`; re-exports `AssetEntry`, `AssetQuery`, `TEXT_CLASS` and `CLASS_KEY` (decode sub-resources with `#[serde(tag = "$class")]`).
- M21 21.37 (ADR-0452): `ui` (the engine's UI types), `Widget` and `RunCtx::{create_widget, remove_widget}`; `RunCtx::{set_parent, clear_parent, despawn_tree, patch, set_field_of_view}`; `RunCtx::{project_point_to_navigation, project_point_to_navigation_within, find_path, date_time}`; `RunCtx::{add_impulse, add_impulse_at, add_angular_impulse, add_force, add_force_at, add_torque, ignore_when_moving}`; `RunCtx::set_texture_parameter` and `material::{normal_texture, normal_scale, metallic_roughness_texture, occlusion_texture, emission_texture}`; on WASM through the `edits` interface and `queries.nav-*`/`date-time`.
- M21 21.41 (ADR-0456): `RunCtx::spawn_prefab`/`spawn_prefab_with` + `SpawnOptions` (`at`, `under`, `set`): the root as an ordinary spawn, the fill through `edits.spawn-prefab`; `physics` mirrors (`RigidBody`, `Collider`, `ColliderShape` with `tri_mesh`, `from_faces`, `convex_hull`, `height_field`, `PhysicsLayer`, `BodyKind`) and `RunCtx::set_static_collision`.
- M21 21.43 (ADR-0458): `RunCtx::teleport(target, &Transform)` and `teleport_and_stop` (insert the `Transform` and a one-shot `Teleport`: dynamic and kinematic bodies and characters jump there at the next step without sweeping); `RunCtx::cached_geometry(id)` (another widget's `UiGeometry` through a declared `looks_up::<UiGeometry>()`); `Teleport`, `ui::UiGeometry` and `ui::TextEffect` re-exported.
- M21 21.46 (ADR-0481): `RunCtx::rebuild_navigation(volume)` raises `RebuildNavigation` (Unreal's `UNavigationSystemV1::Build`, Godot's `bake_navigation_mesh`).

## Invariants
- Component, signal and helper types are `#[derive(Reflect)]` Rust types with a stable `#[reflect(name = "<module>.<Type>")]`; `describe_type` sends their `TypeDesc`, and the engine registers them as dynamic types that behave exactly like the Rust type (same wire bytes, JSON and hash).
- `read` and `write` move whole columns; `write` must cover every batch row. Writing a column twice in one run keeps the last.
- Spawns (`spawn`, `spawn_template`) return `Target::Pending(n)` in recording order; commands apply at the end of the phase.
- Modules keep no state between runs: on WASM every run is a fresh instance, so statics reset. Natively they would survive; don't rely on them.
- Use `math` (libm) for transcendental functions so native and WASM builds agree bit for bit; the WASM host canonicalizes NaNs.
- `noise` matches Godot 4.7's `FastNoiseLite` bit for bit (`tests/noise.rs` against `tests/fixtures/godot_noise.json`, which `just godot-noise-oracle` regenerates from the official binary): it builds on the vendored `fastnoise-lite` (`third_party/fastnoise-lite`, patched to the C++ rounding Godot ships), and keeps Godot's wrapper order (offset, then warp; `get_noise_1d` is y = 0 with the offset and warp applied twice, as measured). Pure math: no host call.
- `Image` quantizes as Godot 4.7 measures (times 255 in double, clamped, truncated; L8 is the largest of r, g, b; halves truncate the mantissa) and reads back as `get_pixel`. Images upload expanded as Godot samples them (L8 as (l, l, l, 1); floats as half-float RGBA); the colour space is the caller's (`source_color` is sRGB). Fields are private and every call validates (no panics on bad sizes, data or coordinates).
- Log through `ctx.log`; on WASM, stdout and stderr also become log lines. Time and randomness come only from `RunCtx` (on WASM, WASI clocks read simulated time and WASI random is the processor's stream 1).
- `SurfaceMesh::show` needs an existing entity (a child's `Parent` holds its id); the `scene` mirrors must keep the engine types' shapes (the app's `procgen_guest` tests decode them as the engine types).
- A create's id is `TransientId::scripted(kind, tick.seed, n)` (n counts the run's creates), known before the host applies it; bad arguments are `Err` in the module (`AssetOp::check`) and record nothing. `set_recording(false)` marks later asset commands of the run as regenerated on replay (ordered, not logged).

## Native libraries (ADR-0061)
- `export_module!` also emits `pub type ConcordiaModule`, which a packaged game's player links the module by (M19 19.5), so call it at the crate root.
- `export_module!` emits the `concordia_module_v1` exports (through `concordia-script-abi`) only when the calling crate enables its own `dylib` feature, so plain `rlib` builds export no C symbols and many modules can be linked statically into one binary.
- The native backend copies and loads the library; `check_module_source` (in `concordia-script-native`) rejects statics that keep state.
- Saves (M21 21.26, `ctx/save.rs`, ADR-0445), named after Unreal's `UGameplayStatics`. Reads are synchronous: declare `SaveCache` (`.reads::<SaveCache>()`, or `.writes::<SaveCache>()` so later processors in the phase see this one's writes) and `RunCtx::{load_game_from_slot, load_json_from_slot, does_save_game_exist, list_save_games, load_user_settings}` answer from the batch's one-row `SaveCache` column (decoded on first use; a missing declaration is an error naming it). `RunCtx::{save_game_to_slot, save_json_to_slot, delete_game_in_slot, save_user_settings}` are checked here, change the run's copy at once, and record `Command::Save` (on WASM, sent through the `save` imports after the run). `json` (`stringify` with sorted keys and an indent, `parse`) is Godot's `JSON`.
- Subsystems and lookups (M21 21.32, `ctx/subsystem.rs`, ADR-0447): declare `ModuleDesc.subsystems` (`SubsystemDesc::game_instance::<T>()` for a Godot autoload or `UGameInstanceSubsystem`, `::world::<T>()` for `UWorldSubsystem`; `T` needs `#[reflect(default)]`). Readers: `ProcessorBuilder::reads_subsystem::<T>()` then `RunCtx::subsystem::<T>()` (as of the run, with its own write applied); writers: `writes_subsystem::<T>()` then `set_subsystem(&v)`; `subsystem_id::<T>()` targets signals and commands. Other entities: `looks_up::<T>()` then `find_component::<T>(id)` or `lookup::<T>()` (`Lookup`: `get`, `contains`, `ids`, `len`), read only. On WASM, subsystems cross `describe` as `concordia:subsystem` traits (`wasm.rs`).
- Lag compensation (M22 22.3c): `QueryFilter { seen_by: Some(player), .. }` on any trace, sweep or overlap; an error says why the server can't answer it.
- Network sides (M22 22.3-pre-c): `ProcessorBuilder::server_only()` / `client_only()` (both sides when neither is called; standalone runs all). `.predicted()` (22.3a, ADR-0462): the server as usual, a client only over the entities it predicts, re-run after a correction.
- Instance edits (M21 21.11): `RunCtx::add_instances`, `set_instances`, `remove_instances`, `clear_instances` and `set_visible_instances` send `AssetOp::Instances` for an entity's `InstancedMesh` (native: the run's commands; WASM: `assets.edit-instances`); an entity spawned in the same run has no instances to edit until a later run.
- Tweens (M21 21.30, `ctx/tween.rs`): `RunCtx::create_tween` (a `TweenBuilder` whose handle comes from the run's seed and a counter, non-zero), `play_tween(owner, &builder)` (builds, then raises `TweenControl::Start` on `owner`: it starts next tick and dies with `owner`), `control_tween(owner, id, TweenOp)`, `kill_tween`. Receive `TweenStep`, `TweenCallback` and `TweenFinished`; read `Timelines` for `is_valid`/`is_running`. Re-exports the tween types.

## RPCs (M22 22.2b)
- **Declare:** derive `Reflect` on a signal type with `#[reflect(rpc(server))]`,
  `#[reflect(rpc(client))]` or `#[reflect(rpc(multicast))]` (add `unreliable` to allow drops, e.g.
  `rpc(multicast, unreliable)`; `rpc(server, predicted)` is an input of the caller's prediction); `rpc` implies `signal`. List it in the module's `signals`
  (`describe_type::<T>()` carries the mark).
- **Call:** raise it with `ctx.signal(target, value)`. On a client a server RPC is sent to the
  server and never delivered locally; the server checks that the caller's player owns `target`
  (`NetOwner`), validates the value and any Rust hook, then delivers it there as a normal signal.
  Client and multicast RPCs raised on the server are delivered there and on the owning (client) or
  every relevant (multicast) client.
- **Handle:** receive it like any signal (`.receives::<T>()`, `ctx.signals::<T>()`). Target an
  entity that has a network id (one the server replicates); others are logged and dropped.
- Without `[net]` an RPC type is an ordinary signal.

## How to test
`cargo nextest run -p concordia-script-guest` (run-context unit tests). The conformance module (`tests/fixtures/script/conformance-guest`) is written with this SDK and checked on every backend; `just wasm` builds it for `wasm32-wasip2`, and `just lint` runs clippy for that target.

## Common tasks
- **Write a module:** a `cdylib` + `rlib` crate depending on this SDK, `concordia-reflect` and `serde`; implement `Module`, call `export_module!(MyModule)`; build with `cargo build --target wasm32-wasip2 --release`.
- **Process entities:** `let vel: Vec<Vel> = ctx.read()?; let mut pos: Vec<Pos> = ctx.read()?; ...; ctx.write(&pos)` with `processor("m.move", Phase::PostPhysics).reads::<Vel>().writes::<Pos>()`.

## Don'ts
- Don't keep state in statics or thread-locals; store it in components.
- Don't use `f32::sin` and friends where results feed the simulation; use `math`.
- Don't call WASI APIs for files, sockets or the environment: the host provides none.

## References
- M21 21.38 (ADR-0453): `spawn_actor` (Epic's public docs: `UWorld::SpawnActor`); `ctx/audio.rs` (Epic's public docs: `UGameplayStatics::PlaySound2D`/`PlaySoundAtLocation`/`SpawnSoundAttached`, `UAudioComponent` (`IsPlaying`, `OnAudioFinished`, `bAutoDestroy`), `SetSoundMixClassOverride`).
- wit-bindgen README and the WebAssembly Component Model documentation (guest bindings, `pub_export_macro`).
- Subsystems (M21 21.32, ADR-0447): Epic's public "Programming Subsystems" page (`UGameInstanceSubsystem`, `UWorldSubsystem`, `GetSubsystem<T>()`) and `AGameStateBase` docs; Godot's "Singletons (Autoload)" page and `Engine.get_singleton` reference. No engine source.
- libm (Rust port of musl's libm, MIT/Apache-2.0) for portable float math.
- Bytecode Alliance `wasip2` crate documentation (clocks and random APIs used by the conformance module).
- Instanced meshes (M21 21.11): Epic's public Instanced Static Mesh and Hierarchical Instanced Static Mesh documentation (one mesh, per-instance transforms and PerInstanceCustomData, instances culled one by one and in clusters, AddInstances / BatchUpdateInstancesTransforms / RemoveInstance / ClearInstances) and Godot's `MultiMesh` / `MultiMeshInstance3D` class reference (instance colour and custom data, `visible_instance_count`, the saved buffer layout), behaviour only; no engine code read.
- M21 21.27: Unreal `LineTraceSingleByChannel`/`MultiByChannel`, `SweepSingleByChannel`, `OverlapMultiByChannel`, `GetBoneTransform`, `SetGamePaused` (Epic public docs).
- M21 21.29: Godot's `FastNoiseLite`, `Noise`, `Image`, `ImageTexture`, `Texture2D` and `RegEx` class reference (behaviour), measured against the official Godot 4.7 binary (`tools/godot-oracle/noise_oracle.gd`); Auburn's FastNoise Lite (MIT; C++ 1.1.1 and the official Rust port 1.1.1); Epic's public `FImage` and `UpdateTextureRegions` docs. No Unreal code.

- M21 21.30: Epic's public `UTimelineComponent` docs and Godot's `Tween` class reference (`create_tween`, `bind_node`, `kill`).
- M21 21.33 (ADR-0448): Epic's public docs for `SetGlobalTimeDilation`, the world time getters, `UE_LOG` verbosities, `UGameUserSettings::ApplySettings` and Enhanced Input mapping contexts; Godot's `Engine.time_scale`, `Time.get_ticks_*`, `push_error` / `push_warning` and `InputMap` class reference, behaviour only. No engine code read.

- M21 21.34: Epic's public `UPrimaryDataAsset`, `UDataTable`, `UAssetManager` and `FSoftObjectPath` docs; Godot's `load`, `preload`, `ResourceLoader` and `Resource` class reference, behaviour only. No engine code read.
- M21 21.35 (ADR-0450): Epic's public docs on `UGameplayStatics::OpenLevel` and travel URLs (`ParseOption`, `HasOption`, `GetIntOption`), `UGameInstance` and `UGameInstanceSubsystem` lifetime, Level Streaming (`LoadStreamLevel`, `UnloadStreamLevel`) and the `PreLoadMap`/`PostLoadMapWithWorld` delegates; Godot's `SceneTree` class reference. No engine source was read.
- M21 21.36 (ADR-0451): Epic's public Asset Registry docs (`FAssetData`, `IAssetRegistry::GetAssetsByPath`/`GetAssetsByClass`), `FSoftObjectPath`, `UAssetManager`, instanced sub-objects and `FFileHelper::LoadFileToString`; Godot's `DirAccess`, `ResourceLoader` and `FileAccess` class reference and its export `include_filter` docs, behaviour only. No engine source was read.
- M21 21.37 (ADR-0452): Epic's public UMG (`CreateWidget`, `AddToViewport`, `RemoveFromParent`), `UNavigationSystemV1` (`ProjectPointToNavigation`, `FindPathToLocationSynchronously`), `UPrimitiveComponent` (`AddImpulse`, `AddForce`, `IgnoreActorWhenMoving`), `UCameraComponent::SetFieldOfView`, `UMaterialInstanceDynamic::SetTextureParameterValue` and `FDateTime::UtcNow` docs; Godot's `Control`, `NavigationServer3D`, `RigidBody3D`, `PhysicsBody3D`, `Camera3D`, `BaseMaterial3D` and `Time` class reference, behaviour only. No engine code read.
- M21 21.39 (ADR-0454): `ctx/anim.rs` (clips, queues, graph variables, travel/start, montages, bone attachments) and `ctx/look.rs` (overlays, material parameters, flashes) are commands on the engine's own components; `asset_ref`, `mesh_info`, `mesh_arrays` in `ctx/queries.rs`. References: Epic's public docs (`FSoftObjectPath`, `TSoftObjectPtr`, `PlayAnimation`, AnimInstance state machines, `Montage_Play`/`Montage_Stop`/`Montage_IsPlaying`/`Montage_GetPosition`/`OnMontageEnded`, `AttachToComponent` sockets, UE 5.1 Overlay Material, `UStaticMesh::GetBounds`); Godot's class reference (`AnimationPlayer`, `AnimationTree`, `AnimationNodeStateMachinePlayback`, `BoneAttachment3D`, `GeometryInstance3D.material_overlay`, `Mesh`).
- M21 21.41 (ADR-0456): Epic's public docs (`UWorld::SpawnActor`, `SpawnActorDeferred`/`FinishSpawning`, `FSoftClassPath`, `UProceduralMeshComponent` `bUseComplexAsSimpleCollision`, Landscape collision, Slate input) and Godot's class reference (`PackedScene`, `ResourceLoader`, `Node.add_child`, `StaticBody3D`, `CollisionShape3D`, `ConcavePolygonShape3D`, `HeightMapShape3D`, `ConvexPolygonShape3D`, `MeshInstance3D`).
- M21 21.40 (ADR-0455): `set_parameter`, texture arrays and effect calls from Epic's public docs (Dynamic Material Instances, `UTexture2DArray`, Niagara's spawn/activate/reset calls) and Godot's class reference (`ShaderMaterial`, `Texture2DArray`, `GPUParticles3D`).
- M21 21.43 (ADR-0458): Epic's public docs (`SetActorLocation` with `bTeleport`, `TeleportTo`, `ETeleportType`; `GetCachedGeometry`, `GetTickSpaceGeometry`, `FGeometry`; Sound Classes, `SetSoundMixClassOverride`; `URichTextBlock` decorators) and Godot's class reference (`PhysicsBody3D`, `CharacterBody3D`, `RigidBody3D`, `Control`, `AudioServer`, `RichTextLabel`, `RichTextEffect`, BBCode effect tags), behaviour only. No engine code read.
- M21 21.46: Clean room (ADR-0481): Epic's public docs on the Unreal Header Tool and reflection system (every reflected type gathered before references resolve) and the Navigation System's runtime generation (`Dynamic`, dirty areas, tile rebuilds, `UNavigationSystemV1::Build`); Godot's class reference (`NavigationRegion3D.bake_navigation_mesh`), behaviour only. No engine code read.
- M21 21.66 (ADR-0501, gap 96): `material::TextureChannel`, `material::pack_metallic_roughness` and `RunCtx::create_metallic_roughness_texture` pack separate roughness/metallic maps as the slab's metallic (B) roughness (G) texture. References: Epic's public docs (material instance texture parameters, `SetTextureParameterValue`); Godot's `BaseMaterial3D` class reference (`roughness_texture`, `metallic_texture`, `TextureChannel`); no engine source was read.
- M21 21.49 (ADR-0484): `material_values`, `entity_material_values`, `set_focus`, `clear_focus`, `focused_widget`, `has_focus`, `focus_neighbor`, `create_render_target` and `draw_material_to_render_target` from Epic's public docs (`GetScalarParameterValue` family, `SetFocus`, `HasKeyboardFocus`, widget navigation, `UTextureRenderTarget2D`, `DrawMaterialToRenderTarget`) and Godot's class reference (`ShaderMaterial.get_shader_parameter`, `Control` focus methods, `Viewport.gui_get_focus_owner`); no engine source was read.
- M21 21.50 (ADR-0485): `get_meta`/`set_meta`, `create_effect`, `mesh_skin`/`skin_pose` and `material::depth_prepass` after Godot's class reference and Epic's public `UAssetUserData`, Niagara and skeletal mesh docs. Docs only (clean room).
- M21 21.53 (ADR-0488): `ctx.mesh_info` returns a model's nodes and surface slot names (WIT `mesh-node`, `mesh-surface.name`). Docs only (clean room).
- M21 21.94: `get_seamless_image`/`_3d` follow `Noise`'s documented default ("requests an oversized image", "reverses the quadrants", "uses the strips of extra width to blend over the seams"): sampled `skirt` longer per axis, halves swapped, the strip blended linearly over the middle seam. Godot documents no blend weights; no oracle binary was available to measure them.
- M21 21.104 (ADR-0539): the strip's weight is 1 − smootherstep(j / strip), fitted to three of Godot's own 64 × 32 `NoiseTexture2D` images (`tests/fixtures/seamless_noise.txt`): seamless off equals byte for byte; skirts 0.1 and 0.5 within one grey level on 100% and 99.9% of texels (largest errors 1 and 2; linear gave 9 and 12).

## Status
M21 21.29: `noise`, `image`, texture reads, `regex`. M21 21.26: saves and `json`. M21 21.11: instance edits. M2 phase 2.6b complete (2026-11-20); 2.6c added the native export (ADR-0061).

M21 21.27: `RunCtx::line_trace`, `line_trace_multi`, `sweep`, `sweep_multi`, `trace`, `overlap`, `bone_transform`, `is_paused` and `set_paused`, answered by the run's `WorldQuery` (`run_module_in`; `run_module` has `NoWorld`). On WASM the gameplay world's `queries` imports answer (`WasmWorld`); the native tier has none yet, so its queries are errors.

M21 21.30: `create_tween`, `play_tween`, `control_tween`, `kill_tween`.

M21 21.59 (ADR-0494): `FastNoiseLite::get_image_3d`, `get_seamless_image`, `get_seamless_image_3d` after Godot's class reference (`Noise.get_image_3d`, `get_seamless_image`); `RunCtx::set_volume_texture_parameter` after Epic's `SetTextureParameterValue` with a volume texture.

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
