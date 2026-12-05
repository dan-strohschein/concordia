# Layer 2 refresh needed

Work list for the next AI-assisted Layer 2 pass, from the 2026-11-29 refresh against `main` at `cda649eb`. The Layer 1-only modules were replaced in that refresh. The Layer 2 files and their `.l1/` snapshots were left as they were. Update each `.l1/` snapshot only when its Layer 2 file is regenerated.

For each module, from the workspace root:

```bash
aid-gen-rust --internal --output /tmp/l1 .
aid-gen-l2 generate --l1 /tmp/l1/<module>.aid --old-l1 .aidocs/.l1/<module>.aid \
  --existing-l2 .aidocs/<module>.aid --source .
aid-gen-l2 stale --aid .aidocs/<module>.aid --project-root .
```

## Stale claims (`aid-gen-l2 stale`)

| Module | Stale claims | Main areas |
|---|---|---|
| `concordia-render` | 0 | Refreshed (post-11.11 fixes, 2026-12-01; `@code_version git:4e667d92`, `.l1/` snapshot updated). Every `[src:]` ref was re-pointed to the current source, and the claims whose code changed were re-checked: fog, GI view modes, the translucent depth prepass, M11's effects and project modules in `MemoryAssets`/`resolve`/`reload`, `SceneUpdate.particle_steps`, the particle hooks, `merge_particles`, `Draw.command`, `Prepass.depth`, `vfx_overdraw`, `Uploads::buffer_with`, `GpuMesh::index_buffer`, `particle_material_reports`, and `FrameResources.pipelines` (replaced Sparx kernels destroyed when the frame that dropped them retires). The workflows were rewritten: frame lifecycle with `sparx.simulate`/`sparx.sort` and the telemetry ring, asset resolve and shipping, extraction, forward-pass assembly, draw routing, transient memory, stats and render-thread setup. Left: about a dozen entries merged by hand in 11.11b are still Layer 1-only: trivial accessors and setters such as `sparx_definitions`, `sparx_pools`, `RenderThread.set_fog`, `with_fog` and `effect_textures`. M10 10.3 (2026-12-01) added the transmittance layers' entries as Layer 1 (`shadow_layer.rs`: `CasterKind`, `LayerPlan`, `CascadeLayers`, `blended_spheres`; `shadow_pass.rs`: `ShadowMaterialPush`, `CasterMaterial`, `ShadowPipelines`, `record_casters`, `add_layer_passes`; `frame.rs`: `LayerRows`; `layer_rows`, `Pipelines.shadow_pipelines`) and changed, without re-checking their Layer 2 notes: `ShadowDraw` (`material`), `ShadowJob` (`pipelines`, `layers`), `add_shadow_passes`, `FrameParams` (`layers`), `DrawOrder` (`caster`), `VsmCasters` (`cutout`, `translucent`), `Renderer.prepare_vsm` (`blended`) and the per-draw caster routing in `prepare_frame`. M10 10.3b (2026-12-01) added, as Layer 1: `Renderer.particle_shadows`, `caster_boxes`, `ShadowTextures`; changed without re-checking: `add_shadow_passes` (returns the layers too), `Renderer.prepare_vsm` and `prepare_shadows` (the particles' bounds), `FramePlan` (`particle_shadows`) and the graph order in `execute` (`sparx.simulate`/`sparx.sort`, then the particle shadow passes, now before fog). M12 12.13a (2026-12-02) added, as Layer 1: `RigPart`, `RigOverlay` (`shows`, `covers`), `GizmoBasis`, `WORLD_BASIS`, `GizmoAxis.index`, `gizmo_pick_in`, `PickedControl`, `Anchor`, `RenderModule.with_rig_view_source`, and the private `rig_overlay.rs`/`rig_views.rs`; refreshed only the `@fields` of `GizmoOverlay`, `Overlays`, `ViewportPickResult`, `ViewportGizmoParams`/`Result`, `RenderRequest` (`rigs`), `GizmoDrag`, `RenderState`, `RenderModule`, `FrameTarget`, without re-checking their notes; `triangles`, `handles`/`rings`, `refresh_anchor`, `ViewportPick.call` and the gizmo's `begin`/`drag`/`dragged` changed. M12 12.13b (2026-12-02) added, as Layer 1: `ControlDrag`, `AutoKey`, `CHANGED`, the gizmo's `auto_key`/`set_keys`/`changed_channels`/`keys_at` and `rig_views.rs`'s `previewed`/`view_of`; refreshed only the `@fields` of `Overlays` (`auto_key`) and `GizmoDrag` (`now`); `finish` (now takes `commit: bool` and keys first), `drag`, `control_start`, `views`, `control_frame` and `draggable` changed without re-checking their notes. |
| `concordia-app` | 6 | `Project`/`Manifest` (`modules_for`), `RenderSection` and its defaults, and the `project_to_engine` workflow (`project.rs`; M11 11.5 added `[vfx]` to `modules_for` and its importers to `[assets]`; M12 12.10a chains `concordia_anim::importers()` (`.clip.ron`) into `[assets]` when `[anim]` is on; `aid-gen-l2 stale` now reports 57, mostly shifted `project.rs` lines). |
| `concordia-scene` | 5 | `read_document`/`write_document` errors, `SceneError`, and the new `document_json`. |
| `concordia-api` | 0 | Layer 1 changed only by adding `RenderSetFog` to the method implementors. Add it to the method lists. |

| `concordia-assets` | 2 | M5 5.5 merged `AnimNode::OneShot.reference` into the `AnimNode` variant line by hand (also `clips`, `check_simple`'s Add-only rule, `V2_ONLY` gaining `reference`, `AnimGraphImporter` version 3), without refreshing `.l1/`. |
| `concordia-assets` (earlier) | 2 | M11 11.11a: `asset_load` workflow line refs moved (`db.rs`); the new entries (`Importer.dependencies`, `AssetDb.source_key`/`revision`/`import_dependencies`/`dependency_ids`, dependency-aware `on_files_changed`) were merged in from Layer 1 by hand; a hot-reload workflow (dependencies re-imported round by round) is still to write. |

M11 11.11a also merged `Engine.after_sim` (now run after `sim.step` too) into `concordia-api` and `Project.vfx_module` into `concordia-app` from Layer 1 by hand, and updated their `.l1/` snapshots with them.

M12 12.8 merged `EngineModule.documents_changed` (`concordia-api`) and `AssetsModule.documents_changed` (`concordia-assets`) by hand, without refreshing `.l1/`. Still to re-check in `concordia-api`: `Engine.notify_documents`, `Engine.write_text`/`call`/`poll`/`close_session`/`abort_held` (they now notify modules, and a refused abort keeps the hold), the `TxnConflict` error map (`map.rs`: document conflicts carry `path`, `expected`, `found`), `TxnAbort` and `edit_all` (a refused rollback keeps the transaction held).

M16 16.4 (depth of field) changed `concordia-render` without a Layer 2 pass: the `DofPush`, `DepthOfField`, `Sensor` and `DofError` re-exports, `Renderer::dof_job`, `Pipelines::dof`, `FramePlan.dof`, `ForwardTargets.sampled_depth`, `add_forward`'s `(keep_depth, sample_depth)` and `add_temporal`'s `color`; the new `post/` directory is Layer 1 (`concordia-render.post.aid`). Its `.l1/` snapshot was not refreshed.

`concordia-assets` also gained `AssetSource::artifact` (M11 11.8.1; a default method, `AssetDb` overrides it): its source-trait claims should mention it. `concordia-core`, `concordia-graph`, `concordia-physics`, `concordia-rhi`, `concordia-script` and `concordia-ui` have no stale claims, and their Layer 1 is unchanged apart from `@code_version`.

M5 5.6 (2026-12-03) merged the `data_doc.rs` entries (`DataDoc`, `DataValue`, `DataObject`, `DataDocError`, `read_data_doc`, `write_data_doc`, `DATA_DOC_VERSION`) into `concordia-assets` from Layer 1 by hand, without refreshing `.l1/`; `register_types` now registers `DataDoc` too.

M12 12.6b merged by hand into `concordia-app` (`Manifest.rig`, `RigSection`) and `concordia-script` (`PROCESSORS` is 11 long; `script_writes_a_map_field_by_name`), without refreshing `.l1/`. Still to re-check in `concordia-app`: `Project::modules_for` (the rig module, its importer and its pose source) and `Project::load` (`rig_needs`). M12 12.10b changed `modules_for` again: `[anim]` takes the rig module's `ClipRig` (`AnimModule::with_clip_rig`) when `[rig]` is on, and the renderer gets the anim module's preview pose source before the rig's.

M5 5.11 changed `concordia-app`'s `import_formats` (`project.rs`): it now returns the Godot and Unreal formats (`UnrealFormat::new(outlines)`); re-check its claims in the next pass.

## Layer 1-only modules that changed most

These are refreshed already, but the render ones are good candidates for promoting to Layer 2:

- `concordia-render.gi`: `ProbeVolume`, `GiTier`, GI resolution (`resolve`, `hardware_tracing`, `photon_supported`, `warm_up`), and `GiFrame.physical_sky`.
- `concordia-render.gi.photon`: the irradiance and hit caches (`CacheSettings`, `Gather.set_cache`/`set_hit_cache`) and far clipmap rows (`GpuClipmap.far_rows`/`far_refs`).
- `concordia-render.fog` (new): froxel fog (`FogSettings`, `FogVolume`, `FroxelCamera`) and the `RenderSetFog` method.
- `concordia-render-types`: the `Fog` model (extinction, optical depth, transmittance and phase).
- `concordia-pathtrace`: fog paths (`FogPath`, `LightPaths`, `through_fog`, `transmittance`, `shadow_through`).
- `concordia-render.vsm`, `concordia-testkit` and `concordia-tests`.

M5 5.0 (2026-12-03) merged by hand, without refreshing `.l1/`: in `concordia-assets` the slot UV types (`UvSet`, `TextureUv`, `ProjectionSpace`, `NormalBlend`, `Triplanar`, `Slab.uv_slots`, `omit_uv_defaults`, `UV_FIELDS`) and `Slab`'s and `Horizontal`'s new fields; in `concordia-scene` `write_document_with`; in `concordia-render` the `uv1s` fields (`DrawPush`, `ShadowMaterialPush`, `GpuMesh`, `Streams`, `CasterMaterial`), `mesh_row`'s purpose and the `uv`/`texel_density` view modes. Still to re-check there: `prepare_frame` and `build_mesh_table` (they pass `uv1s`), `MaterialProgram`-consuming claims about texture reads (now through each slot's UV entry), and `concordia-assets`' `Slab.check_ranges` and `write_material` notes. `concordia-material`, `concordia-pathtrace`, `concordia-import-gltf`, `concordia-import-fbx` and `ufbx-sys` are Layer 1-only and were replaced.

M5 5.1 (2026-12-03) merged by hand from Layer 1, without refreshing `.l1/`: `name_based` (`concordia-core`); `ChannelSource`, `ChannelMap`, `AssetDb.sidecar_for`, `fresh_sidecar` and `ImageSettings.channels` (`concordia-assets`); `import_formats` (`concordia-app`, which now also pushes `ImportModule` under `[assets]` in `modules`). Still to re-check: `AssetDb.import_at` (a cache hit now fills missing sub-asset ids through the private `cached_sub_ids` from `ImportIndex.sub_paths`; an unreadable index is a miss), `SubIds.id` (`importer.rs`, now via `name_based`) and the image decode workflow (the channel map runs before mips).

- concordia-assets (M5 5.6): `AssetDb::gate_extensions`, `AssetsModule::with_gated_importers` and `AssetError::ModuleOff` were added by hand to the Layer 2 file; line refs in `db.rs` and `module.rs` shifted.
- concordia-graph (M5 5.12): `PLACEHOLDER` (`translate.placeholder`, a dynamic core node that fails checking with `Code::placeholder`), and `named_id` (`edit.rs`) are now in the Layer 2 file (and `.l1/` matches Layer 1); still to describe there: the core node `quat.from_euler` (lowered in `ir/lower.rs` with polynomial sin/cos), and `Quat`/`Vec4` lowering to four scalars. Re-check `signal_fields`/`entry_outputs` claims in `ir/event.rs` (signals with entity fields now compile; their scalar fields are readable). `concordia-graph.check` and `concordia-graph.ir` (Layer 1) were replaced.

## M5 5.14 refresh (2026-12-04, against `e8cf1318`)

Layer 1 was regenerated and compared, entry by entry, with each module and with Layer 1 from before M5 (`f2803968^`).

- Layer 2 edited by hand for M5's public items: `concordia-app` (`gate_off_module_importers`, `import_formats` with Unreal, `modules_for` calls and order with import + translate, `Project` methods), `concordia-assets` (`AssetDb.gate_extensions`, `AssetsModule.with_gated_importers`, `cached_sub_ids`, `omit_node_defaults`, `V2_ONLY` at 15, `ImportIndex.sub_paths`, `AssetDb` and `AssetsModule` fields and methods), `concordia-render` (`has_uv1`, `GpuMesh.buffers` at 9, `GpuMesh.upload`'s second UV stream), `concordia-physics` (TriMesh in `validate`, `Geometry`, `body_desc`), `concordia-rhi` (`dispatch_groups` in `CommandList.validate` and `Structure.pass_step`), `concordia-scene` (`document_json`; `write_document_with` line refs).
- No stale claims, `@code_version` and `.l1/` updated: `concordia-physics`, `concordia-scene`, `concordia-core`. `concordia-graph` was already current.
- `.l1/` updated (every Layer 1 entry is in the Layer 2 file) but claims still stale: `concordia-rhi`, 30, in `command.rs`, `caps.rs` and `conformance/cases.rs`. Its line refs were already off before `@code_version 4e667d92` (e.g. `CommandList.validate`'s errors cite 371-378, which was `mesh_task_groups` then), so they need re-pointing by hand, not by shifting.
- `.l1/` left as it was, because the Layer 2 file still lacks non-M5 entries from Layer 1 (M11, M12, M13): `concordia-app` (66 stale: the `[rig]` entries `rig_module`, `RigUnits`, `rig_needs`), `concordia-assets` (362 stale, mostly shifted `db.rs`, `material.rs` and `anim_graph*` lines; missing `AnimGraph.optional_trigger`, `AssetSource.artifact`/`AssetDb.artifact`), `concordia-render` (307 stale; missing the M12 rig overlay and rig view entries listed above).
- `ColliderShape::TriMesh` in fresh Layer 1 reads `triangles: [u32]`; the source is `Vec<[u32; 3]>` and the Layer 2 file keeps that (an `aid-gen-rust` rendering slip for arrays in variant fields).
