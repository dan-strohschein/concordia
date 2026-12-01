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
| `concordia-render` | 79 | Fog (`RenderModule.with_fog`, `Renderer.set_fog`/`fog_settings`/`prepare_fog`, `RenderThread.set_fog`, `add_translucent_depth`), GI view modes (`GiView`, `ViewMode.gi_view`/`shows_clear`), `PrepassTargets.marking_depths`. Workflows that need rewriting: world extraction and representation, render-thread lazy setup and lifecycle, the renderer frame lifecycle, scene update and asset shipping, forward-pass graph assembly, draw routing and batching, and transient memory recycling. Also `set_gi`, `add_depth_part` and `RenderWorld.assemble_owned`. M11 11.5 added `EntityItems.effect` and `RenderWorld.effects` (fields added by hand; the extraction workflow should mention them). M11 11.8.1 changed the frame lifecycle and asset shipping: `MemoryAssets` holds effects and project modules (`insert_effect`, `insert_vfx_module`) and `resolve` adds them, `SceneUpdate.particle_steps`, `Renderer::queue_particle_steps`/`set_sparx_kernel_store`/`set_sprite_draws`, `Prepass.depth`, `Draw.command`, `FrameBlocks.rows`, `merge_particles`, and the passes `sparx.simulate` and `sparx.sort` before the forward pass (see `concordia-render.sparx.aid`). M11 11.11b merged the Layer 1 entries missing here in by hand (Sparx assets, the `Renderer`'s particle and telemetry hooks, `VfxFrameStats`, and the fog entries above) and updated `.l1/concordia-render.aid`; the frame workflow should gain `sparx.simulate`, `sparx.sort` and the telemetry ring. M11 11.8.3 appended `ViewMode::vfx_overdraw` (31) and `counts_particles`, gave `Uploads::buffer_with` and `GpuMesh::index_buffer` (mesh index buffers now have `INDEX` usage), `Renderer::particle_material_reports`, and `Draw.command` for opaque mesh particles (kept out of the normals prepass). |
| `concordia-app` | 6 | `Project`/`Manifest` (`modules_for`), `RenderSection` and its defaults, and the `project_to_engine` workflow (`project.rs`; M11 11.5 added `[vfx]` to `modules_for` and its importers to `[assets]`). |
| `concordia-scene` | 5 | `read_document`/`write_document` errors, `SceneError`, and the new `document_json`. |
| `concordia-api` | 0 | Layer 1 changed only by adding `RenderSetFog` to the method implementors. Add it to the method lists. |

| `concordia-assets` | 2 | M11 11.11a: `asset_load` workflow line refs moved (`db.rs`); the new entries (`Importer.dependencies`, `AssetDb.source_key`/`revision`/`import_dependencies`/`dependency_ids`, dependency-aware `on_files_changed`) were merged in from Layer 1 by hand; a hot-reload workflow (dependencies re-imported round by round) is still to write. |

M11 11.11a also merged `Engine.after_sim` (now run after `sim.step` too) into `concordia-api` and `Project.vfx_module` into `concordia-app` from Layer 1 by hand, and updated their `.l1/` snapshots with them.

`concordia-assets` also gained `AssetSource::artifact` (M11 11.8.1; a default method, `AssetDb` overrides it): its source-trait claims should mention it. `concordia-core`, `concordia-graph`, `concordia-physics`, `concordia-rhi`, `concordia-script` and `concordia-ui` have no stale claims, and their Layer 1 is unchanged apart from `@code_version`.

## Layer 1-only modules that changed most

These are refreshed already, but the render ones are good candidates for promoting to Layer 2:

- `concordia-render.gi`: `ProbeVolume`, `GiTier`, GI resolution (`resolve`, `hardware_tracing`, `photon_supported`, `warm_up`), and `GiFrame.physical_sky`.
- `concordia-render.gi.photon`: the irradiance and hit caches (`CacheSettings`, `Gather.set_cache`/`set_hit_cache`) and far clipmap rows (`GpuClipmap.far_rows`/`far_refs`).
- `concordia-render.fog` (new): froxel fog (`FogSettings`, `FogVolume`, `FroxelCamera`) and the `RenderSetFog` method.
- `concordia-render-types`: the `Fog` model (extinction, optical depth, transmittance and phase).
- `concordia-pathtrace`: fog paths (`FogPath`, `LightPaths`, `through_fog`, `transmittance`, `shadow_through`).
- `concordia-render.vsm`, `concordia-testkit` and `concordia-tests`.
