# Layer 2 findings: likely bugs and doc drift

While writing the Layer 2 AID for the core crates (2026-11-29), the generator agents recorded code that looks wrong. **None of this has been run or tested.** Each item is reasoned from reading the source, so treat it as a lead to check, not a confirmed bug. Severity is a rough guess.

Line numbers refer to the source the docs were written against: `m9/9.0b6-defaults-gate-scaffold` at `de07f0e3`, which has the same content as `main` for every crate except four render files (`forward_pass.rs`, `frame.rs`, `pipelines.rs`, `renderer.rs`). Lines in those four files may have moved on `main`.

Legend: **High** = data loss, wrong output or a hang reachable in normal use · **Med** = wrong behaviour in an edge case, a leak, or a silent failure · **Low** = docs, perf, or hardening.

## Doc comments attached to the wrong item

Several `///` blocks have a stale first line left from an item that was moved or renamed. rustdoc shows the wrong text, and L1 AID picked it up as `@purpose` (corrected in the L2 files). Known cases:

- `concordia-render/src/renderer.rs`: `CaptureSource`, `report_invalid_representations` (its first line belongs to `report_unskinnable`), `capture_pass`, `prepass_normals`, `add_temporal`, `OverlayDraw`, `append_caster`. The stray lines belong to `FramePlan`, `report_unskinnable`, `splits`, `vsm_runs`, `timeline`, `add_tonemap` and `shadow_key`.
- `concordia-api/src/engine.rs:95`: `DocumentEdit` starts with the doc line for `OpenScene` ("The open scene: its edit world and history").
- `concordia-script/src/processor.rs:29-30`: the doc on `receives` describes the `types` and `templates` fields.
- `concordia-render/src/renderer.rs:3407`: `retire`'s doc mentions a `wait` parameter that doesn't exist.
- `concordia-ui/src/methods.rs:49`: doc says the default viewport is the first root's canvas; the code tries the input viewport first.
- `concordia-assets/src/module.rs:35`: `AssetsModule::new` doc mentions only the image importer.
- `concordia-app/src/project.rs:337`: error text hardcodes 256 but the check uses `MAX_VOICES`.

## concordia-render

| Sev | Where | Finding |
|-----|-------|---------|
| Med | `shaders/forward.slang` `vsm_local_shadow` (M4 4.7d) | A sized local light's soft shadow passes `(dist, texel, radius, range)` to `vsm_local_soft`'s `float4 geo`: in Slang that is the comma operator, so every component is the range (search width, penumbra and texel size all wrong). Noticed in M10 10.3, kept as is there (it changes sized local lights' images); may be part of 4.7d's under-softening, which 10.4 (SMRT) takes up. **Fixed in M10 10.4** (a `float4`, with a per-tap slope allowance; `pcss_penumbra_widens_with_the_local_lights_radius`). |
| High | `renderer.rs:2909-2917` vs `3169-3175` | Motion-vector readback buffer is sized to the internal (scene) resolution, but `w*h*4` is read at the output size and the image is labelled with it. Wrong whenever temporal upscaling is on. |
| High | `thread.rs:192, 205-207` | A live `Redrawer` keeps the job queue connected, so dropping `RenderThread` can block forever in `join`. |
| Med | `renderer.rs:668-672`, `701-704` | `destroy_surface` doesn't clear `ahead`; a held image is later handed back to the destroyed surface. |
| Med | `renderer.rs:591, 695` | `render_offscreen` and `present_with` keep callbacks stored when a frame fails or no image is free; they fire on a later frame. |
| Med | `scene_cache.rs:161-175`, `thread.rs:533` | `RenderScene.apply` (non-tick deltas) never clears `previous`, so the viewport can keep blending against last tick's items. |
| Med | `scene_cache.rs:134`, `thread.rs:530` | Two tick deltas in one drain: the second `apply_tick` clears `previous`, so entities that moved only in the first tick jump. |
| Med | `scene_cache.rs:217` | Punctual lights are interpolated by index (`zip`); adding or reordering lights pairs the wrong ones. |
| Med | `gpu.rs:248-250, 378-380`, `cloth.rs:253-259` | Buffers from a pooled `Uploads` are destroyed directly, leaving stale entries in `BufferPool.out` (renderer uploads meshes this way, `renderer.rs:1164, 2296`). |
| Med | `overlay.rs:342` | `skin.joints[j]` is indexed without a bounds check: panics when the skeleton has more joints than the skin. |
| Med | `overlay.rs:176` vs `303-307` | Hit-testing uses scale 1 while drawing uses `Overlays.scale` (possible HiDPI mismatch, depending on caller units). |
| Med | `module.rs:1062, 1097` | `queue_present` refreshes the gizmo anchor before storing the new world, so the first present on a different world uses the old world's anchor. |
| Med | `environment.rs:79-96` | A failed environment prefilter isn't remembered: a bad map is reloaded and re-prefiltered on every `ensure`. |
| Med | `gizmo.rs:286-294` | `finish` drops the drag before `txn.commit`, so a failed commit can't be retried. |
| Med | `meshlet.rs:461-463` | With `cascades == 0`, shadow casters silently get no bucket. |
| Med | `pipelines.rs:752-754` | If `vsm_set` fails, `vsm` stays `None` and every later `vsm()` call recompiles all VSM shaders. |
| Med | `cluster.rs:81` | `x*y*z` is unchecked `u32` math: panics in debug; in release it can wrap past the 65536 check. |
| Med | `renderer.rs:3658-3680`, `cloth.rs:236-247`, `gpu.rs:312-364`, `scan.rs:119-126`, `environment.rs:97-101`, `ui_pass.rs:157-158` | Partial failure leaks: resources created before an error are left without an owner. |
| Low | `cull.rs:451-465` | `cone_space` doesn't check the axes are orthogonal, so sheared transforms pass as rigid. |
| Low | `orbit.rs:131` | `Preset::iso` turns ortho on; no preset turns it off. |
| Low | `meshlet.rs:432` | The `view < 256` check is only a `debug_assert`. |
| Low | `meshlet.rs:505`, `meshlet_pass.rs:272, 421` | Possible `u32` overflow/truncation. |
| Low | `perf_frames.rs:41-43, 53` | O(n) `remove(0)` eviction; a duplicate `seq` strands the older entry. |
| Low | `pipelines.rs:881` | `forward` clones `shape` to build the cache key on every call, even on a hit (hot path). |
| Low | `ui_pass.rs:159`, `programs.rs:53-57` | Caches never evict. |
| Low | `pointer.rs:18` | `camera_ray` doesn't guard height 0. |
| ? | `cull_stats.rs:243` | `counters` uses `write_into`, so the upload barrier doesn't cover it (may be added elsewhere). |

## concordia-ui

| Sev | Where | Finding |
|-----|-------|---------|
| Med | `scene.rs:206` | A `UiRoot` nested under a root with a higher id is added to `seen` before being refused, so its own tree is dropped too. |
| Med | `hit.rs:151, 170` | `to_ui(node.root)?` makes the whole hit test return `None` when one root has no layout, instead of skipping that node. |
| Med | `textbox.rs:291-309` | `insert` doesn't enforce `MAX_BOX_BYTES`; typing or pasting can produce text that `check` later drops. |
| Med | `interact.rs:702-707, 724-725` + `controls.rs:251-258` | Empty dropdown: a second Accept stores `selected = Some(0)`, which fails `UiDropdown.check`, so the dropdown is dropped on the next gather. |
| Med | `interact.rs:633-634` | A widget disabled while focused still receives keys. |
| Med | (interaction) | When a `UiState` fails its check, interaction overwrites it with a default, clearing `disabled`. |
| Low | `textbox.rs:186` | `UiSpinBox.fit` panics in `f32::clamp` if min > max (only `check` prevents it). |
| Low | `paint.rs:120-124` | TileFit segment count has no `MAX_TILES` cap. |
| Low | `text.rs:346` | `ellipsize` sums line text lengths instead of using `l.start`. |
| Low | `atlas.rs:194`, `draw.rs:490`, `interact.rs:684, 719` | `u32` overflow: `side*side` past page size 65535, `x + w`, `selected + 1`. |

## concordia-api

| Sev | Where | Finding |
|-----|-------|---------|
| High | `handle.rs:104, 173` | No panic guard on the engine thread. A panic in `EngineHandle.run` or a method ends the thread; `handle_jsonrpc` then returns `None` and requests with an id get no reply. |
| Med | `engine.rs:396` | `restart_play` drops the old play world before building the new one; a failure leaves none. |
| Med | `events.rs:182`, `engine.rs:477, 511` | Aborts from timeout, session close or a failed op publish emit no `pending` aborted event. |
| Med | `events.rs:204-205` | `publish_edit` reports only the last transaction when a call commits or undoes several. |
| Low | `methods/mod.rs:181, 212` | `edit_all` with empty `ops` returns Ok but marks the scene dirty. |
| Low | `handle.rs:74` | `join_engine` also returns false when the thread panicked. |
| Low | `engine.rs:579`, `map.rs:170` | `require_unique_layers` says "two modules" for a duplicate within one module; `map.command` matches on the string "changed since". |

## concordia-script

| Sev | Where | Finding |
|-----|-------|---------|
| High | `reload.rs:79`, `90`, `106`; `host.rs:397-399` | Hot reload isn't atomic. If `register` fails partway, types already registered at the new version aren't restored. If `register_traits` fails after the world migrated, `reload` keeps the old module on new types. If `restore` fails, the error is `Type` instead of `Migration` and the registry is left mixed. |
| Med | `processor.rs:233-242` | `apply` writes columns one at a time; a later failure leaves earlier columns written. |
| Low | `host.rs:244-250` | `desc()` returns an empty description on a poisoned lock, unlike the other lock helpers. |

## concordia-physics

| Sev | Where | Finding |
|-----|-------|---------|
| High | `module.rs:131-133` | On a poisoned lock, `step_system` returns silently every tick: physics stops with no log. |
| Med | `runtime.rs:309, 360` | `users` entries are never removed (despawn, rebuild, `PhysicsDisabled` toggles), so the map only grows. |
| Med | `runtime.rs:124-128` | On a failed step, Impulse/Sleep are already removed while write-back and contact signals are skipped. |
| Med | `runtime.rs:324-329`, `407-411` | Edits to a `CharacterController` are never picked up; writes to a character's `Transform` are overwritten. |
| Low | `module.rs:243` | Edit-time raycasts use default settings, not the module's, and rebuild a whole Jolt world per call. |
| Low | `components.rs:204-222` | serde deserialization skips `ContactReports` validation. |

## concordia-assets

| Sev | Where | Finding |
|-----|-------|---------|
| High | `key.rs:13-29`, `db.rs:298-301, 535-541` | Files read through `read_relative` (glTF buffers, textures) aren't in the import key and `on_files_changed` ignores them: editing a texture used by a model doesn't re-import it. |
| Med | `meshlet_stats.rs:42-47`, `importer.rs:69-93`, `db.rs:302` | Sub-asset ids are never pruned; if a model loses a mesh, `meshlet_stats` fails with NotFound. |
| Med | `db.rs:235-253` | A new sidecar on a cache hit (deleted sidecar, or a byte-identical copy of an imported file) gets no sub-asset ids. |
| Low | `db.rs:110-112` | `ArtifactMemory.keep` over-counts bytes when it replaces an entry. |
| Low | `image_importer.rs:190-191` | `f32_to_f16` rounds subnormals half-up, not to even as documented. |
| Low | `db.rs:209` | `scan` has no symlink-loop protection. |

## concordia-app

| Sev | Where | Finding |
|-----|-------|---------|
| High | `project.rs:436-439` | On Windows, `inside()` accepts a root-relative path like `\foo`, so a manifest path can escape the project. |
| Med | `shared.rs:138-142` | The version check only runs after a successful connect. A different-version engine that refuses the connection counts as stale, and a second engine is hosted alongside it. |
| Med | `player.rs:217` | An event that fails to serialize is injected as JSON `null` with no warning. |
| Low | `player.rs:187-188` | If the `ui.clipboard` generation resets (sim restart), copies stop syncing until it passes the old value (unconfirmed). |
| Low | (project) | `[scene] main` isn't checked with `inside()`; `[physics] max_bodies` (1..=65536) isn't range-checked in this crate. |

## concordia-scene

| Sev | Where | Finding |
|-----|-------|---------|
| Med | `write.rs:175`, `convert.rs:56-61` | A newtype wrapping an enum doesn't round-trip: the writer drops the wrapper and the reader treats any one-item named call as the wrapper (`Circle(1.0)`). |
| Med | `write.rs:55-57` | `format()` returns the scene error when the prefab read also fails, hiding the real prefab error. |
| Med | `prefab.rs:37` | `instantiate_prefab` panics if a hand-built doc's root isn't among its entities. |
| Low | `builtin.rs:180-188` vs `217-228` | Inside a Parent cycle, `world_transform` and `world_transforms` disagree, though documented as the same rules. |
| Low | `convert.rs:159-169` | Typed maps silently overwrite duplicate keys. |
| Low | `world.rs:17-21` | `load_into_world` isn't atomic. |

## concordia-graph

| Sev | Where | Finding |
|-----|-------|---------|
| Med | `runtime.rs:342-343, 431` | `Image.signals` never checks a target row against the row count; a bad row reads or writes a neighbouring column. |
| Med | `runtime.rs:296-298` | Slicing panics if the function returns fewer results than expected. |
| Med | `format.rs:167-176` | Exec and data links are never validated. |
| Low | `runtime.rs:170`, `341-345` | `Raise.job` is documented as the signal's index, but it's the index among matched signals. |
| Low | `runtime.rs:335-337` | Payload stride is integer division; leftover bytes are ignored silently. |
| Low | `runtime.rs:281-311` | `interpret_with` isn't atomic, and its budget is only checked before running. |
| Low | `types.rs:89-90, 103` | A reflected type named `Scalar` or `Numeric` becomes a generic type. |
| Low | `format.rs:162` | A hash failure is reported as `GraphError::Parse`. |

## concordia-rhi

| Sev | Where | Finding |
|-----|-------|---------|
| Med | `command.rs:434-449` | Alignment is checked only for `DrawIndirect`/`DrawIndexedIndirect` offsets, not `DispatchIndirect` or `DrawIndexed` (backends may check). |
| Low | `command.rs:87` | Doc says colors are `1..=8`, but validation accepts 0 (depth-only passes). |
| Low | `check.rs:187-197`, `34-36` | `render_extent` returns `Invalid` when `max_render_extent` is 0 (which means unsupported); `depth_resolve` reports a missing feature as `Invalid`. |
| Low | `transfer.rs:73-87` | `download` doesn't short-circuit size 0 and records a zero-byte copy; neither helper records barriers. |
| Low | `accel.rs:31, 37`, `slots.rs:25, 31` | Unchecked byte-end arithmetic; generation counter wraps and index saturates past `u32::MAX` slots. |

## concordia-core

| Sev | Where | Finding |
|-----|-------|---------|
| Med | `ddc.rs:103-105` | `Ddc.put` leaves its temp file behind when the rename fails (`write_atomically` cleans up). |
| Med | `ddc.rs`, `fs.rs` | No fsync on either path: writes are atomic against readers and crashes, not power loss. |
| Med | `log.rs` (`LogRing.tail`) | Clones records while holding the ring lock, stalling every logging thread meanwhile. |
| Low | `id.rs` | A cloned `DeterministicIdGen` yields the same ids as the original. |
| Low | `rng.rs:24-26` | `SimRng.fork(s)` always restarts stream `s` at word 0: forking the same id twice gives identical sequences. |
| Low | `external.rs` | `ExternalInputs.recorded` returns `None` both outside playback and for a missing record; in playback a duplicate (tick, source) keeps only the last. |
| Low | `process.rs`, `fs.rs` | On non-Unix, `process::alive` always returns true and `Visibility::OwnerOnly` is ignored. |
