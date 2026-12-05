# M5: Bring your game
> **ADR-0048:** this milestone also takes the reference port from M2: phases 2.1 (Godot text formats and the interchange model), 2.2 (GDScript tools and the translation workflow) and 2.9 (the playable slice). M2's refinement (ADR-0067) also moves here every Godot-specific mapping that was inside M2 2.3–2.7: the gdshader→Slang translator, Godot `.import` and `StandardMaterial3D` mapping, AnimationTree→`.animgraph.ron` import, the `NavigationAgent3D`/`NavigationRegion3D` mapping, `Control`→UI prefab import and sound-bank cues. These map onto M2's engine-native features; the AnimationTree features M2 2.4.3 left out come in M13 (ADR-0017; the full list is M13's Refinement, approved 2026-12-03: one-shot abort, fade-out requests, `abort_on_reset`, autorestart, `break_loop_at_end` and additive `mix`; transition-node auto-advance, break-loop-at-end and transition to self; advance expressions, break-loop-at-end and `trigger_time` on state-machine transitions, and `max_transitions_per_tick` on machines; `Curve` fades and Unreal's fade shapes, split fade-in/fade-out on one-shots; and `TimeSeek`; as built, see M13's As built entries and ADR-0281), which lands before the AnimationTree import. Where Godot and Unreal differ, graphs follow Unreal (ADR-0282), so the import writes Godot's choice explicitly wherever a tree depends on it. **Requirements M13 sets for that import:**
  - write `.animgraph.ron` `version: 2`, with `break_loop_at_end` explicit (Godot's default is `false`; ours is `true`);
  - map Godot's one-shot `request` enum (`FIRE`, `ABORT`, `FADE_OUT`) onto the `request`, `abort` and `fade_out_request` triggers, and `mix_mode` (`MIX_MODE_BLEND`, `MIX_MODE_ADD`) onto `mix: Blend | Add` (additive scale multiplies, ADR-0282 point 7);
  - map a Transition node's `transition_request` for the current input onto its `request` trigger with `allow_transition_to_self`;
  - write each machine's `max_transitions_per_tick` explicitly (Godot has no limit, ADR-0282 point 11) and, where a tree depends on Godot's `AtEnd` timing, each `AtEnd` transition's `trigger_time` (ADR-0282 point 6);
  - keep advance expressions that fit ADR-0280's grammar, and report the rest (calls, members, other base-node properties) as unmapped;
  - resolve `TANGENT_LINEAR` curve points to slopes, and write a custom cross-fade `xfade_curve` mirrored, 1 − c(1 − p), since Godot shapes the outgoing weight and ours the incoming (ADR-0282 point 4);
  - map a clip's `RESET` track onto the additive reference (M13 uses the rest pose);
  - report as unmapped the nodes M13 leaves to the backlog (blend spaces, `Add2`/`Add3`/`Sub2`, `Sync`, end states, nested and grouped machines, `start`/`stop`/`next`). `concordia-interchange` v0 and ADRs 0064–0065 move too, so 5.1 builds interchange v1 directly. The moved phase text stays in the M2 plan until this plan is refined after M4.

Status: **Done (2026-12-04)**: every step merged (#352–#370, fixes #372–#378); `just check full` run once on main (4,737 of 4,749; the 12 misses fixed in #373–#375 and #376's wasmtime advisories, or load: see the close-out); `just gate-tests M5` green on Linux/Vulkan (strict validation); goldens blessed by the lead from Vulkan images; accepted deferrals: the known gaps → M7 7.0k, the Mac items and the private port gate (D14) → the pre-release list (see the close-out below) · Refined (2026-12-03, approved by the author) · Scope: Godot and Unreal (Unity moved to M17, ADR-0127) · Depends on: M2 (Terra, WASM host, anim, nav, UI, audio, Substrate materials), M3 (replay, assertions, Studio), M4 (`concordia-graph`), M11 (Sparx), M12 (rigs), M13 (`.animgraph.ron` v2) · Detail level: **Refined** · Estimated effort: ~12 weeks (range 9–16), author plus agents

> Refined on 2026-12-03: the **Refinement** section below supersedes the outline wherever they differ. The outline's Unity phases (5.3–5.5), its C# translation, Unity licence evidence and the `.uasset` reader moved to [M17](M17-unity-import.md).

## Refinement (approved by the author 2026-12-03)
This section supersedes the outline below wherever they differ. It comes from reading the code as built (M0–M13), the sibling plans (M2's moved Godot phases, M6, M8 8.15, M11, M12, M13, M15, M16, the backlog) and the kickoff's port questions. The outline's phases 5.3–5.5 (Unity), the C# half of 5.7, the Unity licence evidence and the experimental `.uasset` reader move to **M17** (`M17-unity-import.md`, ADR-0127).

**The author's rulings (2026-12-03):**
- **Scope:** Godot and Unreal now; Unity later (M17).
- **Gate:** public CI gates on an MIT Godot sample we author. The reference port is checked by a separate private gate (`just gate-port M5`) that runs on this machine once the port sits in git-ignored `private/`.
- **Shaders:** custom and toon shaders map to a stand-in Substrate material, reported as `NeedsAgent`. The gdshader→Slang translator and a custom-shader material node are not on M5's gate path.
- **Godot version:** 4.7.2, the oracle binary M13 installed. `design.md` is corrected from 4.6.
- **Standing order:** never stop to ask. On an open question I take my own recommendation and document it with its reason; I bless initial goldens and merge PRs; work is TDD, with no duplicated functionality.

**Port questions settled by recommendation** (no survey output had arrived at refinement):
- **OQ12:** the port project is its own private repo, reached only through `CONCORDIA_PORT_PROJECT`. Separating it keeps the game repo untouched and matches M2's plan.
- **GDExtension:** none is assumed on level 1. If one turns up, it becomes a Rust stub driven by the game's tests. Native plugins are M6's.
- **"The first level":** the port's opening zone (M2 2.9's slice). It is named only in `private/port-target.md`.
- **Mapping priority:** mappings follow the public sample and M2 2.9's slice needs. The survey's counts are folded in if they arrive.

### Gaps between the outline and the code (with evidence)
- **Never built in M2 (ADR-0067):**
  - `concordia-interchange` v0, `concordia-import-godot`, the GDScript tools, and ADR-0064/0065.
  - No `import.*`, `port.*` or `translate.*` methods exist. Methods register as `Method` impls in an `EngineModule` (`concordia-assets/src/module.rs:212`), and MCP exposes them automatically (`concordia-mcp/src/tools.rs:33`).
- **Prefabs:** they are flattened copies with fresh ids, with no instance links or overrides (`concordia-scene/src/prefab.rs:1`). Scene read rejects unknown components (`concordia-scene/src/read.rs:255`). Outline OQ7 is therefore answered *no*.
- **Materials:** Substrate (ADR-0068). `MaterialNode` has Slab, Vertical, Horizontal and Coverage (`concordia-assets/src/material.rs:35`), and there is no custom-shader node. The outline's glTF metallic-roughness `IxPbr` target is wrong for this engine.
- **UVs:**
  - glTF accepts `KHR_texture_transform` but ignores it (`concordia-import-gltf/src/lib.rs:24`).
  - glTF does read `uv1` (`mesh.rs:71`), but the renderer drops it (`concordia-render/src/gpu.rs:337`).
  - FBX reads only uv0 (`concordia-import-fbx/src/mesh.rs:67`).
  - There are 33 view modes, not 18.
- **Animation:** the `.animgraph.ron` v2 types live in `concordia-assets/src/anim_graph.rs`: `FadeCurve` :58, `StateTransition` :167, `OneShot.mix` :330, `max_transitions_per_tick` :382. The Godot oracle harness exists (`tools/godot-oracle/`, `tests/src/anim_oracle.rs`).
- **Targets for the importer's other mappings:**
  - nav: `NavMeshVolume`, `NavArea`, `NavAgent` (`concordia-nav`)
  - UI: ECS widgets plus `.theme.ron`; there is no separate UI prefab format
  - audio: `.cue.ron` with `AudioEmitter` and `PlayCue`; there are **no sound banks**
  - particles: Sparx `.vfx.ron`
  - environment: `Fog` and `Environment`; there are no camera post settings until M16
- **Scripting:** WIT is batch-oriented (`describe`/`run`, ADR-0062), and the only interfaces are `host` and `types`. Translated gameplay therefore targets Rust (native `GameModule` crates, as M2 2.2 planned) or a WASM processor or `.graph.ron`, not per-object transform calls.
- **Missing:** OBJ import. Unity-only, so it moves to M17.

### Decisions (each with its reason)
- **D1. No v0 migration.** v0 was never built, so 5.1 builds interchange v1 directly and `ix_v0_godot_fixture_migrates_to_v1_snapshot` is dropped.
- **D2. Materials lower to a Substrate slab.** `IxPbr` lowers to a slab (ADR-0068), with glTF-style inputs on the wire because external exporters speak glTF. Substrate is the engine's only material model.
- **D3. Instances are flattened at lowering, and provenance goes to a sidecar.** Lowering applies instance overrides and writes flattened entities. Source ids and unmapped raw properties go to `import-provenance.ron` beside the import report (ADR-0122). M5 re-import is a deterministic overwrite, so instance links would add nothing yet. Scenes can't hold unknown components, and preserving them is M6's. This replaces M2's `GodotProvenance` component.
- **D4. Names.** Use `import.scan|run|report|licenses` and `translate.list|inspect|map|scaffold|verify|mark|oracle`. M2's `port.*` names are retired. The M2 "port ledger" is the set of translation units (`port/units/*.unit.ron`) plus the import report, with M2's statuses kept (`untranslated → scaffolded → translated → verified`, and `reopen` with a reason). The `port.unmapped` graph node becomes `translate.placeholder`.
- **D5. Audio:** Godot buses map to `concordia-audio` buses, and players map to emitters plus generated `.cue.ron` cues. That is the audio model that exists.
- **D6. `WorldEnvironment`:** fog, sky and ambient map now. Glow, exposure and adjustments are reported as `NeedsAgent` naming M16, until M16 16.7 adds the mapping.
- **D7. Grid layers (OQ11):** base64 in `.data.ron`, as M2 decided. It keeps output deterministic and needs no image round trip. PNG layers remain a backlog option (:68).
- **D8. Probes (OQ13):** run with `godot --headless --script` against the 4.7.2 binary. Step 5.3 proves this on the sample. Probes that need a window are captured once by hand and committed to the port project.
- **D9. No grid-to-polygon nav builder (OQ14).** Recast is the nav source, and reachability disagreements become known gaps.
- **D10. Skeleton modifiers (M12 OQ15):** `SkeletonIK3D` and `LookAtModifier3D` map to rig units; the rest are reported. Retargeting stays in the backlog (:95); outline OQ10 is closed as "later".
- **D11. Unreal is fixture-first.** `tools/fixtures/unreal/make_bundle.py` writes a synthetic `.ixbundle` from our shared sources, so CI tests the importer without an editor. The author exports the real sample on the Mac with `just export-fixtures unreal`, and the checks against that export are on the pre-release list.
- **D12. Godot behaviour that differs from Unreal** is written explicitly by the importer (ADR-0282), and the quirks are documented as by-design differences. Example: `break_loop_at_end: false`.
- **D13. Privacy guard: reuse, don't duplicate.** `repo_hygiene::no_private_markers_in_tracked_files` already fails on any tracked file containing a line of `private/markers.txt`. 5.9 fills `private/markers.txt` with the port's names once the port is here; no new test is written.
- **D14. The private gate** (`just gate-port M5`) fails, never skips, when `CONCORDIA_PORT_SRC` or `CONCORDIA_PORT_PROJECT` is unset, as M2's private-content rule says. It is not part of `just gate-tests M5`. If the port hasn't reached this machine by the milestone's end, the private gate is recorded as a known gap and its run goes on the pre-release list.
- **D15. Outline OQ1–6:**
  - OQ1–2: plugin terms and committed `.uasset` files go to the backlog's plugin-terms review (:64). M5 ships the plugin as source only and commits no `.uasset`; the Unreal sample is rebuilt by `build_sample.py`.
  - OQ3: the `.uasset` reader goes to M17.
  - OQ5: the oldest supported version is UE 5.4.
  - OQ6: there is no USD reader; glTF plus JSON is the only path.
- **D16. Outline OQ9:** no `porter` role. The porting skills go on the Gameplay Programmer role, keeping the roster small.

### Sibling milestones: overlaps resolved
- **M2 2.1/2.2/2.9 (moved text, M2:4878/:4919/:5139):** absorbed as follows.
  - 2.1's parser tests → 5.2
  - its mapping tests → 5.4 and 5.6
  - 2.2 → 5.7
  - 2.9 → 5.9
  
  The M2 text stays for reference, with a pointer here.
- **M6 (Planned):** M5 keeps unknowns out of scenes (D3). Importers use today's `Importer` trait and methods; M6's `Registrar::importer` wraps them later without changing their tests. A GDExtension becomes a stub (see above).
- **M12 OQ15:** D10.
- **M13 (Done):** 5.5 implements every requirement listed at the top of this plan, and the oracle is 4.7.2.
- **M15, M8 8.15, M9:** they depend on 5.0. 5.0 fixes the `uv1` convention as set 0 or 1 per texture slot, with the transform applied in `KHR_texture_transform` order (offset, rotation, scale). M8 8.15 and M15 use it as is.
- **M11 (V11):** particle mapping is in 5.6.
- **M16 16.7:** D6.
- **Backlog :68, :95, :97, :124:** :97's nodes are reported as unmapped; the rest stay in the backlog.
- **ADR-0017:** still "Proposed" though M13 is Done; marked Accepted in this plans PR.

### Steps and waves (≤ 4 implementers a wave; one PR per step, branch `m5/5.<n>-<slug>`; tests listed first)
**Wave 1: foundations** (independent)
- **5.0 Materials use UVs fully.** The outline's 5.0, with these corrections:
  - glTF already reads `uv1`; the fix is the GPU upload and per-slot sampling.
  - Two view modes are added, making 35.
  - Substrate slab texture slots carry the UV set and transform.
  
  Tests: the outline's list.
- **5.1 Interchange v1 core** (`concordia-interchange`):
  - Types: v1, engine-neutral; the Unity-only variants are kept in the schema for M17.
  - `ImportReport` with stable keys, and `normalize` as a single basis change.
  - Deterministic ids: UUIDv5 from `IxId` plus a project namespace, reusing the sub-asset id pattern in `concordia-assets/src/importer.rs:89` (ADR-0121).
  - A pure `lower` to an `ImportPlan`, and `apply` as one transaction through `concordia-command` with an actor. Materials lower to Substrate (D2), and provenance goes to the sidecar (D3).
  - A JSON Schema generated from reflect.
  - `import.scan`, `import.run` and `import.report`, with MCP tools and the CLI command `concordia import`.
  
  Tests (first): the outline's 5.1 list minus `ix_v0_*` and the Unity channel-map test, which moves to M17, plus:
  - `ix_material_lowers_to_substrate_slab`
  - `unmapped_component_goes_to_provenance_not_scene`
  - `instances_flatten_with_overrides_applied`
  - `import_run_writes_report_and_provenance_sidecars`
- **5.2 Godot text formats** (`concordia-import-godot::{text, uid, project, import_file}`): the variant parser (formats 3 and 4, packed arrays, typed arrays, `Object(...)`), the tscn/tres sections, uid resolution, `project.godot` (input map, autoloads, layers, display stretch) and `.import` sidecars into a typed Godot document model. No mapping yet.
  - Tests: M2 2.1's parser tests (`variant_parser_roundtrips_all_literal_kinds`, `tres_format4_packed_byte_array_decodes_base64`, `tres_format3_packed_arrays_decode_inline`, `tscn_parser_reads_header_ext_sub_nodes_connections`, `uid_references_resolve_through_uid_and_import_files`, `instanced_scene_overrides_merge_in_document_order`), plus `import_file_settings_parse`, `parse_errors_carry_spans_and_never_panic` (proptest), and the corpus test `corpus_parses_every_tscn_tres_and_project_godot` (`#[ignore]`, needs `CONCORDIA_PORT_SRC`).
- **5.3 Godot sample and oracle pipeline:**
  - `examples/godot-sample/`: an MIT Godot 4.7 mini-level, generated by `tools/fixtures/godot/make_sample.py` from assets made by `concordia-gen`. It has:
    - terrain and props (glTF), lights, a camera, `WorldEnvironment` fog
    - static, character and rigid bodies with layers
    - an AnimationTree character (state machine, one-shot, blend)
    - a nav region and agent, a Control HUD, an audio bus layout and players, `GPUParticles3D`
    - a `script_class` resource
    - a few small GDScripts: a pickup, a mover, a door
    - a `ShaderMaterial` to exercise the stand-in
  - `tools/godot-oracle` extended with three capture kinds: `scene_bounds` (world AABBs and transforms), `probe` (headless `--script`, D8) and `trace` (fixed 60 Hz, scripted input, sampled properties). They produce `tests/fixtures/godot/oracle/*.json`, and `tests/fixtures/fixtures.lock.ron` records the generator hash and the Godot version.
  - Tests:
    - `godot_sample_files_are_generated_and_licensed`
    - `godot_fixtures_lock_matches_generator_sources`
    - `godot_oracle_captures_parse_and_cover_every_node`
    - `godot_probe_runs_headless_with_script` (D8; runs only when the binary is present, and fails if it is present but errors)

**Wave 2: Godot mapping** (needs 5.1 and 5.2; 5.4 and 5.5 also need 5.3's sample)
- **5.4 Godot scenes, nodes and materials:**
  - the table-driven node mapping (`mappings/nodes.ron`): Node3D, MeshInstance3D, lights, cameras, bodies and shapes, layers and masks, groups → tags
  - instancing (D3), the input map → `concordia-input` bindings, autoloads → singleton resources, and display stretch → UI scaling
  - `.import` settings → glTF and FBX sidecar settings
  - `StandardMaterial3D` and `ORMMaterial3D` → Substrate, including `uv1_*`, `uv2_*` and triplanar through 5.0
  - `ShaderMaterial` → stand-in plus `NeedsAgent`
  - `script =` → a `ScriptSlot` reference in provenance plus a translation unit
  
  Tests: M2 2.1's mapping tests renamed (`standard_nodes_map_per_table`, `unmapped_node_type_is_reported_not_dropped`, `import_preserves_unknown_properties_in_provenance`, `reimport_is_idempotent_and_ids_are_stable`, `project_godot_input_map_maps_to_engine_bindings`, `project_godot_autoloads_become_singleton_resources`, `project_display_stretch_settings_map_to_ui_scaling`, `script_references_become_translation_units`), plus `standard_material_maps_to_substrate` (snapshot), `shader_material_becomes_stand_in_needs_agent`, `imported_world_bounds_match_godot_oracle` (1 mm), `godot_import_report_has_no_silent_drops`, and `import_scan_over_mcp_returns_counts_by_type`.
- **5.5 Godot animation:**
  - `AnimationLibrary` and `AnimationPlayer` → `.clip.ron` and glTF clips
  - AnimationTree → `.animgraph.ron` v2, meeting every requirement in this plan's banner (M13)
  - `SkeletonIK3D` and `LookAtModifier3D` → rig units (D10)
  - unmapped nodes reported
  
  Tests:
  - `animation_tree_imports_to_animgraph_v2` (snapshot)
  - `one_shot_request_enum_maps_to_triggers`
  - `xfade_curve_is_mirrored`
  - `linear_tangents_resolve_to_slopes`
  - `reset_track_becomes_additive_reference`
  - `break_loop_at_end_written_explicitly`
  - `max_transitions_written_explicitly`
  - `unsupported_tree_nodes_reported`
  - `skeleton_modifiers_map_to_rig_units`
  - `imported_tree_matches_godot_oracle` (1e-4, through `tests/src/anim_oracle.rs`)
- **5.6 Godot world systems:**
  - nav (`NavigationRegion3D`, `NavigationAgent3D`, obstacles and links → `concordia-nav`)
  - `Control` → `concordia-ui` widgets plus `.theme.ron`
  - bus layout and players → buses, emitters and cues (D5)
  - `GPUParticles3D` and `CPUParticles3D` → `.vfx.ron` (M11 V11)
  - `WorldEnvironment` (D6)
  - `script_class` resources → `.data.ron` (D7)
  
  Tests:
  - `nav_region_and_agent_map`
  - `control_tree_maps_to_ui_widgets` (snapshot)
  - `bus_layout_tres_maps_to_audio_bus_config`
  - `audio_players_become_emitters_with_cues`
  - `gpu_particles_map_to_vfx_effect`
  - `unmapped_particle_params_reported`
  - `world_environment_fog_maps_and_glow_reported`
  - `script_class_resource_becomes_typed_data_doc`
- **5.7 `concordia-translate` and the GDScript tools:**
  - translation units and their statuses (D4)
  - a GDScript front end: `tree-sitter` plus `tree-sitter-gdscript`, MIT, as crates.io dependencies (lead's decision, 2026-12-04; the licence is checked by `cargo deny`)
  - the structure output; the dependency graph and slice closure
  - `maps/godot-api.map.ron` and `idioms.ron`, checked against reflect and WIT
  - scaffolds: a Rust module skeleton, and one failing test per GDScript suite label
  - the oracle harness template
  - trace → `.replay.ron` plus assertions
  - `translate.*` methods with MCP tools and the CLI
  - the `port-gdscript` skill (on the Gameplay Programmer role, D16) and `docs/guides/porting-from-godot.md`
  
  Tests: M2 2.2's list with `port.*` renamed to `translate.*` (AST, await/tween sites, API mapping status, dependency graph, slice closure, map validation, scaffolds that fail first, oracle message format, the zero-assertion and error-log rules, the baseline parser, actor-required and monotonic statuses, verified-needs-parity, no API keys), plus `trace_converts_to_replay_and_assertions_snapshot` and `translate_verify_reports_per_assertion_diffs`. `GodotRng` (PCG32 parity) lives in the scaffold's template crate, with `godot_rng_matches_oracle_sequence` against a probe capture.

**Wave 3: playable, and Unreal begins**
- **5.8 The Godot sample is playable:**
  - An agent translates the sample's GDScripts using only the `translate_*` and `import_*` tools, plus file edits.
  - The level runs 600 ticks with the translated scripts and zero error logs.
  - Godot's behaviour trace replays within tolerance, and hashes match at 1 and 8 threads.
  - The goldens pass.
  
  Tests: `godot_sample_imports_into_playable_scene`, `godot_sample_trace_replays_within_tolerance`, `godot_sample_is_deterministic_across_threads`, and `godot_sample_matches_goldens`.
- **5.9 Port level 1** (private; runs when the port is in `private/`; nothing private reaches a PR):
  - Tracked: the private gate harness (D14) and `just gate-port M5`. The port's names go into `private/markers.txt` (D13).
  - Private, in the port repo: import, then translate the slice closure through the 5.7 workflow, then oracle suites at or above the Godot baseline, the playthrough and the replay, as M2 2.9 lists.
  - Tracked tests: `port_gate_fails_without_env`.
  - Private tests: M2 2.9's list.
- **5.10 Unreal exporter plugin** (`tools/unreal-exporter/ConcordiaExporter`, UE 5.4+, source only): the outline's 5.6 plugin deliverables, the synthetic bundle generator (D11), and `just test-tools` (pytest against a stub `unreal` module, plus a CI job).
  - Tests: `test_manifest_writer_sorts_and_versions`, `test_asset_path_to_bundle_path_is_stable`, `test_engine_paths_never_exported`, `test_level_json_is_canonical`, `test_bundle_layout`, `ixbundle_fixture_validates_against_schema`, and `fixtures_lock_matches_exporter_sources`.
- **5.11 `concordia-import-unreal`:** the outline's 5.6 importer deliverables, minus the `.uasset` reader (M17): bundle validation, actors, meshes through glTF, lights in physical units, cine cameras, collision and physics materials, landscape → heightfield plus a `terrain_splat4` material, material graph → Substrate rules with the DirectX green inversion, and `/Engine` → defaults.
  - Tests: the outline's 5.6 Rust list minus `uasset_*`.

**Wave 4: Blueprints, licences, the gate**
- **5.12 Blueprint translation:** the outline's 5.7 Blueprint half: the Blueprint model, `maps/unreal-k2.map.ron` checked against the graph node registry, a mechanical `.graph.ron` skeleton with `translate.placeholder` nodes that fail compilation, and BP_Door translated and committed.
  - Tests: `blueprint_skeleton_transliterates_mapped_nodes`, `unmapped_k2_node_becomes_placeholder_with_source_payload`, `graph_with_placeholders_fails_compile_listing_them`, `k2_map_targets_resolve_in_graph_node_registry`, and `committed_bp_door_graph_passes_replay`.
- **5.13 Licence report:** the outline's 5.8 licence half, minus Unity.
  - Evidence: Unreal (`/Engine`, Epic sample paths, Fab cache opt-in, asset-registry tags), Godot (`addons/*/LICENSE*`, Asset Library `plugin.cfg` metadata, `project.godot` credits) and user declarations.
  - Tests: the outline's list minus Unity, plus `godot_addon_license_file_is_medium_confidence`.
- **5.14 The gate:** wire `tests/gates/m5_*.rs` and `just gate-tests M5`; goldens go on the private artifact "M5 Bring your game goldens"; known gaps go to M7; docs and `.aid` updates.

### Milestone gate (amended)
`just gate-tests M5` runs on Linux/Vulkan with strict validation (`just gate M5` on Metal is a pre-release item). The inputs are the committed sample, the fixtures and the translations; no editor is needed.
1. **`m5_uv`:** the `uv` and `texel_density` view goldens, and triplanar with no seams.
2. **`m5_godot_import`:** the sample is imported through `import.run` with actor `agent:gate` as one undoable transaction. The report and provenance snapshots match, two imports are byte-identical, and world bounds are within 1 mm of the Godot oracle.
3. **`m5_godot_anim`:** the imported AnimationTree matches Godot 4.7.2 poses within 1e-4.
4. **`m5_godot_playable`: the first Godot level is playable.**
   - 600 fixed ticks with the translated scripts, zero `error` logs, finite transforms
   - Godot's trace replays within tolerance; the pickup is collected within ±2 frames and the score is 1
   - identical hashes at 1 and 8 threads and under replay
   - goldens from two cameras
5. **`m5_unreal_import`:**
   - the synthetic bundle imports, and bounds match the bundle oracle within 1 mm
   - the report snapshot matches, and two imports are byte-identical
   - BP_Door's committed graph compiles and its replay passes (door yaw ±0.5°)
   - goldens
6. **`m5_licenses`:** snapshots for both samples, and no verdict fields in the schema.

**The private gate (`just gate-port M5`, D14):** M2 2.9's gate (reproducible import, oracle suites at or above the baseline, honest translation units, the playthrough, the replay at 1 and N threads, goldens) on the port's level 1.

**Pre-release (Mac):**
- `just gate M5` on Metal, and re-blessing the M5 goldens on the M3 Pro
- the real Unreal export (`just export-fixtures unreal`) and its oracle checks
- the private gate, if the port never reached this machine

### As built (one entry per step, written by its implementer: what was built, Decisions with reasons, known gaps)
#### 5.0
Built: `TextureUv { set, offset, rotation, scale }` on every slab texture slot and `Horizontal::mix_uv`, and `Slab::triplanar: Option<Triplanar { space, scale, sharpness, normal_blend }>` (`concordia-assets`, validated by field); `concordia_material::uv` (`UvPoint`, `uv_matrix`, `sample_slot`, `triplanar_weights`/`coords`/`normal`) as the CPU reference, mirrored in `material.slang`; material rows grow to ten per closure (UV entries in row 8, the emissive entry and triplanar words in row 9, two rows per distinct transform after the closures). glTF applies `KHR_texture_transform` and `texCoord` (importer version 6); FBX imports the second UV set (`ufbx-sys` shim `has_uv1`/`uv1`, importer version 5). The renderer uploads uv1 (`GpuMesh::uv1s`, the last field of `DrawPush`, `ShadowMaterialPush` and the VSM page push, and `[1].w` of the meshlet mesh-table row), carries (uv0, uv1), the object position and the instance through `VsOut`, and reads every texture through `read_tex` (forward, prepass, card capture, shadow and VSM casters; particles through `flat_point`). The path tracer (CPU and GPU) reads slots through `Scene::uv_point`/`slot_texel` (uv1 in the GPU UV rows' zw, object → world in `shading` rows 4–6). View modes `uv` (33) and `texel_density` (34); `material.get`/`set` and the editor schemas carry the new fields. Tests: `cargo nextest run -p concordia-assets -p concordia-material -p concordia-import-gltf -p concordia-import-fbx -p concordia-render -E 'binary(material_uv) | binary(uv) | binary(texture_transform) | binary(uv_sets) | test(material_get_and_set_carry_uv_settings_and_triplanar) | test(a_merge_keeps_each_kept_textures_uv_settings) | test(only_a_full_second_set)'` (and `-p concordia-pathtrace -E 'binary(uv_sets)'`). After the mutation run (65 of 78 killed), the 13 survivors are killed by `only_set_zero_with_the_identity_is_default`, the emissive slot in `uv_transforms_and_triplanar_settings_are_validated`, `whiteout_and_reoriented_blends_give_their_own_normals`, `whiteout_uses_the_maps_absolute_z`, the emissive entry in `rows_carry_each_slots_uv_entry_and_the_triplanar_settings`, `textured_with_gives_every_slot_its_own_uv`, the reworked glTF fixture (normal's extension `texCoord`, occlusion's transform, metallic-roughness's `texCoord`), `a_second_set_seam_splits_vertices_the_first_set_shares`, `only_a_full_second_set_is_uploaded`, `a_point_carries_both_uv_sets` and `a_mesh_without_a_second_set_reads_its_first`; `cut_out_shadow_casters_read_their_slots_uv_set` covers the shadow pushes' `uv1s` on CSM and VSM.

Decisions:
- Default UV settings are pruned from canonical text at the JSON level (`concordia_scene::write_document_with`), not with serde `skip_serializing_if`: material artifacts are postcard, which needs every field. Existing materials are written back byte-identical.
- The transform's set is the slot's: `KHR_texture_transform`'s own `texCoord` overrides the texture info's, as the extension says; `texCoord` 2 and up fall back to set 0 (two sets only; there is no import-warning channel for materials yet).
- Normal maps through the default slot keep the vertex (MikkTSpace) frame, so every existing material renders as before; through another set or a transform they use a derivative tangent frame (Schüler 2013) whose sign follows the screen's handedness (found by `each_slot_samples_its_own_uv_set`: Vulkan's y-down derivatives flipped both axes). A slot rotation turns the map's normals with it.
- Triplanar follows Golus 2017: projections X → (z, y), Y → (x, z), Z → (x, y) times `scale`, weights |n|^sharpness normalized, whiteout or RNM. It applies to every slot of the slab but not to mix textures (a mix is between slabs, not of one); each slot's transform still applies to the projected coordinates. Object space uses the instance's model matrix for positions and Mᵀ·n for normals.
- Shadow casters (cut-out and transmittance) take their projection normal from position derivatives (faceted), since the shadow vertex stage has no normal stream; particles have no object space and use their world point twice.
- The budget merge keeps each kept texture's UV settings with it and picks the heavier slab's projection, reporting `<node>.triplanar` when one is dropped.
- The path tracer still applies no normal maps (unchanged by design); `texture_transform_matches_the_cpu_reference` compares at MSAA ×4 so edges match the tracer's samples, and checks the plane texel by texel against `concordia_material::uv`.
- The FBX two-UV fixture is hand-written ASCII FBX 7.4 in the test (Blender isn't on the build machine).
- Interchange lowering (5.1's TODO, done after merging main): each `IxTextureRef`'s `uv_set` and `transform` are written to the slab's slot UVs (`lower::assets::slot_uv`, test `texture_slot_uv_sets_and_transforms_are_written_to_the_slab`); the `uv_set_transform` Approximated entry is gone, and only a set past 1 (`uv_set`) or a non-finite transform (`uv_transform`) is still reported Approximated, falling back to set 0 or the identity.
- `texel_density` measures the first closure's first texture (base, normal, metallic-roughness, occlusion, then emissive) at mip 0 through its slot, against 512 texels/m (blue at ¼ or less, green on target, red at 4× or more; grey untextured).

Known gaps: none asserted. Left open: FBX per-texture `uv_set`/UV transforms aren't mapped (the mesh's second set is). The goldens `render/view_mode_uv` and `render/view_mode_texel_density` were blessed by the lead from Vulkan images and committed in #355 (their Metal re-bless is on the pre-release list). The material importer is at version 3 (5.0 bumped it from 2).

#### 5.1
New crate `concordia-interchange`: the `IxDocument` v1 model (reflected and serde, engine-neutral; `IxSource` Godot, Unreal, Unity, Other), JSON/RON readers with version checks, the generated schema `crates/concordia-interchange/schema/interchange-v1.schema.json`, `normalize`, pure `lower` to an `ImportPlan`, `apply` as one transaction, the import report and provenance sidecar, `testing::assert_no_silent_drop`, and `ImportModule` (`import.scan`, `import.run`, `import.report`; MCP tools `import_*`) registered with `[assets]`. CLI: `concordia import <format> <dir> [--dest]` beside the existing file import. ADR-0120, 0121 and 0122 are completed as built.

Decisions:
- **Binary copies in the transaction: a new `EditOp::File`** (concordia-command) with content hashes, bytes in a blob store in `.concordia/ddc`. `EditOp::Document` holds text only, and the brief needs `txn.undo` to remove copied assets too.
- **Sidecars come from a staged import.** Each asset is first imported from `.concordia/import-staging/`, so the sidecar text (sub-assets included) is final before the commit. If the asset database rewrote a sidecar afterwards, undo would conflict.
- **A derived-data cache hit now still lists sub-assets.** The import index in the cache stores every sub-path the importer gave an id. On a hit, `AssetDb` derives the ids with the importer's own `SubIds`, seeded from the sidecar. Before this, a copy of cached bytes, or a sidecar with a chosen id, got no sub-assets on its first import. An index in the older format can't be read, so it counts as a miss and the import runs again; the key scheme is unchanged.
- **Trace samples of transform properties are converted by `normalize`**, using the same per-path converter as transform overrides. Other properties pass through unchanged. Before this, `trace()` did nothing, so recorded positions would have stayed in source space.
- **One UUIDv5 helper, `concordia_core::id::name_based`.** The asset sub-ids and import-model prefab ids now use it instead of their own copies. The namespace is UUIDv5 of the destination folder. Entity ids are `<scene or prefab>/<node>`, and `<instance>/<prefab node>` when instanced (ADR-0121).
- **A single prefab root merges into its instance node.** This matches how Godot, Unity and Unreal treat an instance (the instance *is* the root). With several roots, they become the instance node's children.
- **Texture channel maps live on `ImageSettings`** (`channels: ChannelMap`, omitted when identity). DirectX normal maps invert green at decode, and different maps of one image get separate copies with their own sidecars. Putting the map in the decode keeps the Substrate slab unchanged and makes the derived data cache key include it.
- **Unitless light intensity:** 100000 lux per unit for directional lights and 1000 lm per unit for point and spot lights, reported as `Approximated`. Candela converts exactly (`render_types::lumens`). A unit that can't convert uses the engine default and is reported.
- **Clear coat is a Substrate coat slab** (`Vertical { top: Coverage(coat, factor), bottom: base }`). Transmission has no slab equivalent yet, so it is reported.
- **Not lowered in v1, each reported and kept in provenance:** skinned and instanced meshes, audio, animators, terrain, scripts (`NeedsAgent` with a `translate_inspect` hint), unknown components (`Dropped`), mesh colliders, character bodies, and project physics settings. Each names the step that maps it.
- **The interchange format is built in** (`interchange.json` or `.ron` in the source folder), so the pipeline is usable before 5.4. `concordia_app::import_formats()` is where Godot and Unreal register.
- **The CLI opens an unsaved scratch scene** to carry the transaction, because mutations need an open scene. Its actor is `tool:cli`.
- TODO(M5 5.0): UV sets and texture transforms are carried in `IxTextureRef` but reported as `Approximated` until 5.0 adds them to material slots (`lower/assets.rs`).

Not seen red first: the `concordia-command` File-op tests (`tests/file.rs`) and `concordia-mcp` `import_tools`. Each is broken by a named mutation listed in PR #354.

#### 5.2
**Built:** the new crate `concordia-import-godot` with its readers (PR m5/5.2-godot-text):
- `text`: a lexer and recursive-descent parser over `GodotVariant` (every Godot 4 literal: math types, `Color`, `&"..."`, `NodePath`, typed `Array[T]` and `Dictionary[K, V]`, `Object(Class, ...)`, `ExtResource`/`SubResource`, all packed arrays, `inf`/`-inf`/`nan`), `emit_variant` back to Godot 4.7's layout, and `parse_document` into the shared `TextDocument` (preamble keys, `[tag attr=...]` sections, `key = value` lines). Errors are `ParseError { kind, span }`; `Span::line_col` gives line and column.
- `document`: `ResourceDocument` for tscn/tres: the header (format, uid, `load_steps`, `type`, `script_class`), `ext_resource`, `sub_resource`, `node` (`parent`, `instance`, `instance_placeholder`, `owner`, `groups`, `unique_id`, `index`), `connection` (`flags`, `binds`, `unbinds`), `editable` and `resource`.
- `instance::flatten`: a pure function that expands instances (and inherited scenes) through a `SceneLoader` (`SceneLibrary`: scenes by path plus a `UidIndex`), merging overrides in document order.
- `uid`: `Uid`, `.uid` files, and `UidIndex::scan`/`resolve` over `.uid` files, `.import` `[remap] uid=` and resource headers.
- `project`: `ProjectSettings` with `get("section/key")` and typed `input_actions` (key, mouse button, joypad button and motion events, modifiers), `autoloads`, `display`, `layer_names`, `physics` and `audio`.
- `import_file`: `ImportFile` with `[remap]` (per-platform `path.*` too), `[deps]` and `[params]`.
- `just corpus` runs `corpus_parses_every_tscn_tres_and_project_godot`.

Tests (binary `godot_text`, `cargo nextest run -p concordia-import-godot`): the nine listed, plus `canonical_literals_reemit_identically`, `special_floats_and_legacy_spellings_parse`, `deep_nesting_is_an_error_not_a_stack_overflow`, `errors_point_at_the_offending_text`, `tres_header_reads_type_and_script_class`, `models_reject_what_godot_rejects`, `later_overrides_win_and_missing_targets_are_reported`, `inherited_scenes_and_cycles`, `uid_text_is_validated`, `duplicate_uids_are_reported_and_the_first_kept`, `project_settings_of_the_wrong_type_are_errors_with_spans` and `import_file_rejects_bad_paths_and_unknown_sections`; after the mutation sweep, `hash_and_semicolon_comments_are_skipped`, `res_paths_are_validated`, `override_groups_are_merged_without_duplicates` and `uid_scan_skips_hidden_folders`, plus new cases in three existing tests. Fixtures are hand-written under `crates/concordia-import-godot/tests/fixtures/` and were loaded once by the 4.7.2 binary to check them.

**Decisions:**
- **Two layers:** one generic `TextDocument` parser, with typed readers on top for each file kind. All four kinds share one grammar, so there is one parser, and attributes and keys the typed model doesn't name stay in `extra` rather than being dropped.
- **Spans on sections, attributes and properties, not on each nested value.** Reports point at lines, and `GodotVariant` stays a plain value type that tests can compare.
- **Text layout measured from the 4.7.2 binary**, not guessed. Constructor components have no `.0` (`Vector3(0, 0.5, 1)`), standalone floats keep it (`1.0`), and exponents are written `1e+20` and `1.5e-07`. Dictionaries are multi-line, `Object(...)` ends with a newline, and negative infinity is `-inf` (the parser also accepts `inf_neg`). Floats use the shortest round-trip digits, so emit and parse are exact.
- **`PackedByteArray` reads both spellings in any file**, as Godot does. Emission follows the file's format: inline for 3, base64 for 4, and `PackedByteArray()` when empty.
- **`load_steps` is optional.** The 4.7.2 binary no longer writes it, but older 4.x files have it.
- **The model enforces what Godot's loader requires:** sub- and ext-resources are declared before use, ids are unique, there is one root and it comes first, and a section belongs to its file kind. Format 2 (Godot 3) is rejected.
- **`flatten` never fails on a stale override.** An override of a missing node, or a child of one, goes to `unresolved`, since Godot warns and drops it and 5.4 must report it. Every merged property carries the `SourceId` of the file whose resource ids it uses. Cycles and missing scenes are errors.
- **A known uid wins over the path, and an unknown uid falls back to the path** (`ResolvedBy::UnknownUid`), as Godot does. When two files claim one uid, the first in path order keeps it and the other is reported.
- **The uid scan skips hidden folders (`.godot`) and ignores `.gitignore`.** The `.godot` folder is a cache; all other project files count.
- **No serde derives yet.** 5.4 decides how provenance stores raw values; `emit_variant` already gives the text form.
- **The corpus test also reads `.import` and `.uid` files**, and fails, never skips, when `CONCORDIA_PORT_SRC` is unset.
- **No workspace-dependency entry yet.** Cargo warns about an unused one; 5.4 adds it with the first user.
- **Reused:** `ignore` for the walk (as `concordia-assets` does) and the workspace `base64`. `Span` is new: `concordia-audio`'s `Span` is a numeric range, and no crate has a source-text span type.
- **References:** the Godot docs and the binary's measured output only. No Godot source was read.

**Known gaps:** none. The private corpus run waits for the port (`just corpus` with `CONCORDIA_PORT_SRC`).

#### 5.3
**Built (2026-12-03):** `examples/godot-sample` ("Grove", MIT, 384 KB), written by `tools/fixtures/godot/make_sample.py` with binary assets from `concordia-gen`; `tools/godot-oracle` extended with `run.sh sample` (`scene_bounds`, `probe`, `trace`, `sample_capture.gd`); the captures in `tests/fixtures/godot/oracle/`; `tests/fixtures/fixtures.lock.ron` (`concordia_tests::fixtures_lock`); `just godot-sample`; ADR-0126's Godot half. The level has every node the step lists (bodies with layers and masks, the mannequin with an idle/walk state machine, a `OneShot` and a `Blend2`, nav region and agent, HUD, bus layout and a 3D player, particles, `uv1_scale`, triplanar and shader materials, the `LootTable` `script_class` resource, the pickup sub-scene instanced with overrides, the three scripts plus the `GameState` autoload). In the trace the player collects the gem on frame 78 (score 1) and opens the door on frame 193. Tests (`concordia-tests --test integration`, `-E 'test(/godot_sample::/)'`): the step's five, plus `godot_sample_audit_flags_unlisted_and_binary_files` and `godot_fixtures_lock_reports_drift_with_the_regenerate_command`.

**Decisions:**
- **Assets through the providers, not `gen.run`.** The `godot_sample_build assets` tool (in `concordia-tests`, `tests/src/godot_sample.rs`) calls `ProviderRegistry::procedural()`'s `mesh`, `texture` and `sfx` providers, the same `generate` that `gen.run` calls. `gen.run` needs a Concordia project and writes Concordia sidecars and an asset database, which don't belong in a Godot project. No new generator was written.
- **The character is M12's mannequin without its embedded palette.** Godot's glTF import extracts embedded images into a PNG beside the `.glb`, a file we wouldn't have generated; the sample gives the mesh a material instead (`write_glb_model` with `base_color: None`).
- **Godot's text format is written directly, not saved by the editor**, so reruns give the same bytes (the editor writes random uids and sub-resource ids). Godot checks it: any error line fails a capture. `just godot-sample` run twice gave identical files.
- **Godot's `.import` and `.uid` sidecars are committed** (5.4 maps `.import` settings). The generator keeps them across reruns, so uids stay stable, and drops orphans.
- **The navigation mesh is written as baked data** (four convex polygons sharing edges, on the 0.25 m cell grid), not baked by Godot, for determinism. The probe's `navigation_path` shows Godot routing around the wall on it.
- **Jolt is set explicitly** (`3d/physics_engine`), so the captures don't depend on Godot's default; it's also Concordia's physics.
- **One lock for every fixture set:** each set records input and output file lists, a SHA-256 per side (sorted `shasum -a 256` lines, hashed), the editor and a date that changes only with a hash. Hashing lives only in Rust (the lock writer and the test share it); 5.10's Unreal sets reuse it. Two sets: `godot-sample` and `godot-oracle-sample`. No earlier lock existed to reuse.
- **No parallel harness:** `oracle.gd` gained `--sample <kind>` and loads its helpers relative to itself instead of `res://`, so the one entry point runs inside its own project and, as a `--script`, inside the sample. A run fails on any Godot error line, except Godot's exit-time leak report: headless, the dummy audio driver never releases the pickup sound's playback.
- **D8 / outline OQ13 answered: yes.** A `--script` outside the project runs headless with the project's settings, autoloads, classes and resources (`probe.json`: `script_outside_project: true`).
- **The probe also records** a seeded `RandomNumberGenerator` sequence (for 5.7's `godot_rng_matches_oracle_sequence`) and a navigation path (for 5.6), and the trace records the character's locomotion state (for 5.5 and 5.8).
- **The Godot tests run on a temporary copy of the sample**, because `--import` writes `.godot/` and sidecars. Trace determinism compares two fresh runs; it doesn't compare against the committed capture, since float identity across machines isn't promised.
- **The coverage test reads the scenes' node paths with 5.2's reader** (`concordia_import_godot::ResourceDocument`), not a scan of its own (switched after 5.2 merged), so it also checks the sample parses.

**Known gaps:** none.

#### 5.4
**5.4a built (2026-12-04):** the `godot` import format (`concordia_import_godot::map::GodotFormat`, registered in `concordia_app::import_formats()`, so `concordia import godot <dir>` and `import.*` read Godot projects). The node table is data (`crates/concordia-import-godot/mappings/nodes.ron`: type, base, mapper, components, target, property map, status, notes) and the mappers are a registry (`NodeMapper`, `MapperRegistry`; `with_mapper`/`with_entries` for 5.5 and 5.6). Mapped: `Node`, `Node3D`, `MeshInstance3D` (meshes of instanced glTF/FBX models), the three lights (energy as `Unitless "godot-energy"`, `Approximated`), `Camera3D`, the four bodies, `Area3D` (a kinematic body with sensor shapes), `CollisionShape3D` (box, sphere, capsule, onto the parent), layers and masks, groups as tags, instancing (5.2's `instance::flatten`, origins in provenance) and `script =` (a Script component and a translation unit). Interchange 1.1: `IxNode.instance_of`, `UnitWriter`/`StubUnits` with `ImportPlan::add_units`, and `CharacterController` lowering for character bodies. `OutlineReader` in `concordia-import-model`, implemented by the glTF and FBX importers. Tests: `cargo nextest run -p concordia-import-godot -E 'binary(godot_map)'` (the step's `standard_nodes_map_per_table`, `unmapped_node_type_is_reported_not_dropped`, `import_preserves_unknown_properties_in_provenance`, `reimport_is_idempotent_and_ids_are_stable`, `script_references_become_translation_units`, plus `collision_layers_and_masks_map_to_layers_and_pairs`, `instanced_scenes_flatten_with_overrides_and_origins`, `model_instances_place_nodes_like_godot`, `node_table_parses_and_every_mapper_is_registered`, `later_steps_add_types_and_mappers_without_editing_the_mapper_code` a fixture-wide `godot_import_report_has_no_silent_drops`, and after the mutation sweep `absent_properties_take_godot_defaults`, `mirrored_nodes_keep_negative_scale_and_groups_become_tags`, `disabled_shapes_and_far_layers_are_reported_not_kept`, `scripts_on_unmapped_types_are_kept_once`, `instance_origins_follow_ancestors_not_name_prefixes`, `model_nodes_keep_file_order_and_unjointed_skins_stay_put` and `added_entries_replace_listed_types`); on the sample, `cargo nextest run -p concordia-tests --test integration -E 'test(/^godot_import::/)'` (`imported_world_bounds_match_godot_oracle`, `godot_import_report_has_no_silent_drops`); the outline tests in `concordia-import-gltf`/`-fbx` (`binary(outline)`) and five new interchange tests (`format_flattened_instance_origins_reach_provenance`, `character_body_lowers_to_character_controller`, `script_units_are_written_once_and_kept_on_reimport`, `a_registered_unit_writer_replaces_the_stub`, `unit_ids_that_leave_the_project_are_refused`; after the sweep `capsules_of_other_bodies_stay_colliders_and_far_layers_fall_back`, `planned_units_are_counted_and_never_planned_twice`, `unit_stubs_name_their_source_script` and `a_registered_unit_writer_is_used_by_scan_and_its_errors_stop_the_run`).

**Decisions:**
- **Split into 5.4a and 5.4b.** 5.5 and 5.6 register mappers in the registry 5.4a builds, so it lands first; 5.4b adds `project.godot` settings, `.import` parameters, materials and `import_scan_over_mcp_returns_counts_by_type`.
- **The mapper lives in `concordia-import-godot` (`map`).** It maps to interchange, never to engine types; the crate is "the Godot importer" of the crate table.
- **Instanced models are scenes synthesized from the model importer's outline** (`OutlineReader`), laid out as Godot's importer lays them out (the glb root, its glTF nodes as children, joints folded into one `Skeleton3D` with skinned meshes under it, clips → `AnimationPlayer`). Overrides into a model (`Crate/mesh`) then flatten like any scene's, and node paths match Godot's (the oracle confirms them). No mesh is decoded to build the outline.
- **Ids by path:** node ids are flattened node paths (root `.`), scene and asset ids `godot:res://<path>`. Re-import is byte-identical and an added node doesn't move other ids; a renamed node gets a new id, as in Godot.
- **Nothing is silently dropped:** an unlisted or unmapped type is an entity with its transform (if it has a `Transform3D`) and an `Unknown` component; properties no mapper reads become an `Unknown` named `<Type>:properties`; a value a mapper can't use is a report entry plus the same `Unknown`. Raw values are JSON scalars, else `{"godot": "<text>"}` from `emit_variant`.
- **Script exported values are the scripted node's leftover properties** (the keys no mapper read). Godot stores them beside the node's own properties; reading the script's `@export`s is 5.7's.
- **Translation units:** one per script file, id = its project-relative path (`port/units/scripts/door.gd.unit.ron`). `UnitWriter` is the interface 5.7 implements (`ImportModule::with_units`); units are written only if absent, so recorded progress survives re-import. Signal connections are `NeedsAgent` entries.
- **Collision layer = the lowest set Godot bit** (`Approximated` when several are set or none). Masks become engine layer pairs; objects sharing a layer with different masks are `Approximated` (the engine decides per pair).
- **Rigid damping combines with the project default** (Godot's `DAMP_MODE_COMBINE` adds it; `REPLACE` doesn't), per D12.
- **Character bodies lower to `CharacterController`** sized from their Y capsule (feet at the origin), in interchange, so Unreal reuses it.
- **The oracle capture now disables processing** (`tools/godot-oracle/sample_capture.gd`). It captured one frame after `_ready`, so the pickup's bob and spin and the player's first step had moved nodes; bounds compare the authored pose. `scene_bounds.json` and the lock were regenerated (`godot-oracle-sample`); the trace and probe are unchanged.
- **Reused:** 5.2's `flatten`, `UidIndex`, `ProjectSettings` and `emit_variant`; the glTF importer's `prefab` tree (refactored to `prefab::tree`) and the FBX one (`indexed_tree`); `concordia_scene::read_document` for the table; `assert_no_silent_drop`.

**Known gaps:**
- Materials fall back to the default (5.4b fixed this for Godot materials); a glb's own material isn't used yet.
- Skinned meshes, skeletons and animation players are `Unknown`/`SkinnedMesh` placeholders until 5.5 lowers them.
- The engine wants bodies on root entities; nested Godot bodies import nested (fixed in 5.4b: hoisted).
- Collision shapes that rotate or scale are `Approximated`; other shapes (cylinder, convex, concave) and shapes saved as files are `Dropped` (fixed in 5.4b).

**5.4b built (2026-12-03):** `project.godot` settings, materials, every Godot shape, model `.import` params and the inventory `import.scan` counts, plus the fixes for 5.4a's gaps. Interchange 1.2 (additive): `IxShape::{Cylinder, ConvexPoints, Triangles}`, `IxScriptRef.singleton`, `IxPbr.triplanar`, `IxAsset.generate_lods`, `IxDocument.{input, ui, inventory}` (`IxInputAction`/`IxInputBinding`, `IxUiScaling`, `IxInventoryItem`), `ProvenanceRecord.hoisted_from` and `ImportScanResult.counts`; lowering hoists nested bodies (`lower/hoist.rs`), writes `<dest>/project.input.ron` (`lower/input.rs`), converts UI scaling through the public `ui_root` (`lower/ui.rs`, for 5.6), and marks singleton units. The engine gains `ColliderShape::TriMesh` (Jolt `MeshShape` through the shim's `CJ_SHAPE_MESH`; static and kinematic only), with nav using its triangles and cloth skipping it. The Godot side adds `map/settings.rs`, `map/material.rs`, `map/import_params.rs`, `map/inventory.rs`, `MapContext::{resources, load}` and `ResourceView` (resource files and sub-resources alike). Tests: `cargo nextest run -p concordia-import-godot -E 'binary(godot_map)'` (new: `project_godot_input_map_maps_to_engine_bindings`, `project_godot_autoloads_become_singleton_resources`, `project_display_stretch_settings_map_to_ui_scaling`, `layer_names_and_the_physics_tick_go_to_physics_settings`, `standard_material_maps_to_substrate` with the `painted_slab` insta snapshot, `shader_material_becomes_stand_in_needs_agent`, `model_import_params_become_model_settings`, `all_godot_shapes_map_or_approximate`, `nested_bodies_are_hoisted_with_world_transform`); interchange `cylinder_hull_and_triangle_shapes_lower_to_engine_colliders`, `nested_bodies_lower_as_roots_at_their_world_transform`, `triplanar_materials_lower_to_the_slab_projection`, `import_scan_returns_the_source_inventory` and `binary(project)` (`input_actions_lower_to_an_engine_input_map`, `ui_scaling_converts_to_ui_roots`, `singleton_scripts_are_marked_on_their_units`); physics `a_static_triangle_mesh_holds_a_falling_body`, `dynamic_and_malformed_triangle_meshes_are_rejected`; nav `triangle_mesh_floors_are_navmesh_sources`; MCP `import_scan_over_mcp_returns_counts_by_type`; CLI `import_godot_sample_project`.

**Decisions (5.4b):**
- **One mesh validator (after the mutation sweep):** `concordia_physics::check_triangle_mesh` returns a `MeshError` (`Dynamic`, `Empty`, `NonFinite`, `IndexOutOfRange`); the Jolt shim's checks became debug `assert`s, since two layers each hid the other's mistakes.
- **Triangle meshes are an engine shape, static and kinematic only.** Jolt mesh shapes have no volume, like Unreal's complex collision. A concave shape on a dynamic body becomes its convex hull, `Approximated` (`moving_mesh`).
- **Bodies are hoisted in interchange lowering, not in the Godot mapper**, so the Unreal and Unity formats get it too. Any node with a rigid body and a parent goes to the root at its composed world transform; its children stay under it.
- **Input lowers to a project file, not the manifest:** `<dest>/project.input.ron` is written with the import, and a `NeedsAgent` entry says to set `[input] map` (an import never edits `concordia.toml`). Keys travel as UI Events `code` names (layout positions, as Godot's physical keycodes and Unreal's keys are). Every action is a button. Gamepad bindings are kept on the wire but `Dropped` on lowering, because the engine has no gamepad input yet. Action names are made lowercase `[a-z0-9_]`, `Approximated`.
- **Autoloads are units marked `singleton`.** The engine has no global-singleton concept; 5.7 decides what a singleton unit translates to. Scene autoloads are `NeedsAgent`.
- **UI scaling is carried, not applied:** the document's `ui` converts to a `UiRoot` through `ui_root`, which 5.6's UI mapper uses for the roots it creates (an `Info` entry says so). `viewport` stretch scales like `canvas_items`, `Approximated`.
- **Layer names and the tick go into the existing `IxPhysicsSettings` fields.** Lowering still reports them `NeedsAgent` (the engine has no named layers and its tick is project-set), as 5.1 decided.
- **Materials:** separate metallic and roughness images are packed into the slab's one metallic-roughness texture by channel swizzle when they're the same image; otherwise the roughness image is kept, `Approximated`. Additive emission textures are multiplied, `Approximated`. UVs go through 5.0's slot UVs (`slot_uv`): UV1/UV2 scale and offset become each slot's transform and set. `IxPbr.triplanar` lowers to 5.0's slab `Triplanar` (space, sharpness, one scale: a per-axis scale becomes the mean, `Approximated`); with Godot's `uv1_triplanar` the UV1 scale is the projection's and slots keep only the offset, as Godot projects `position * uv1_scale + uv1_offset`. `uv2_triplanar` is `Approximated` (slabs project one way). Every material property not read is a `Dropped` entry naming it.
- **ShaderMaterial stand-ins** are guessed from uniform names (colour, texture, metallic, roughness, normal, emission words). The fallback reason names the shader file and the uniforms not guessed; lowering adds the `NeedsAgent` `custom_shader` entry.
- **`nodes/root_scale` is baked into the model's top nodes**, as Godot's default `apply_root_scale` bakes it, so an instance's own transform doesn't undo it. `meshes/generate_lods` becomes `IxAsset.generate_lods`. Other params that differ from Godot 4.7's defaults are `Approximated`, and a non-empty `_subresources` is `NeedsAgent`.
- **Shapes with no engine equivalent are approximated, never dropped:** `WorldBoundaryShape3D` becomes a 2 km × 1 m box at the node, and `SeparationRayShape3D` a 5 cm capsule along Z. `HeightMapShape3D` becomes triangles, and concave faces are flipped from Godot's clockwise winding.
- **The inventory is counted by the format** (`IxDocument.inventory`): scene node types with the node table's status, embedded and file resources, scripts, shaders and asset files by extension.
- **The six generated `MethodImport*.ts` editor types are committed here.** They are the editor types for 5.1's `import.*` methods, which main missed; every other method's generated schemas are committed, and `just editor-schemas` produces them.
- **Reused:** 5.0's `slot_uv` and `Triplanar`, 5.2's `ProjectSettings` accessors and `ImportFile`, 5.4a's `Resolved`/`resolve`, `file_id`, `srgb_to_linear` and `entry`, the interchange `assert_no_silent_drop`, `StubUnits`, `concordia_input::InputMap::{validate, to_ron}` and `concordia_ui::UiRoot::check`.

**Known gaps (5.4b):**
- Gamepad bindings are dropped until the engine has gamepad input.
- Detail, rim, anisotropy, subsurface, refraction, heightmap and other `BaseMaterial3D` features are `Dropped` entries; the slab's fuzz, haze and subsurface lobes could carry some (M7).
- The world boundary and separation ray approximations don't apply the plane's normal or distance, or the ray's direction.
- Binary `.res` shapes and materials aren't read.
- TDD: the interchange tests for 5.4b went green on their first run, because the lowering was written in the same edit as the tests, so their red state wasn't seen. Likewise `nested_bodies_are_hoisted_with_world_transform` passed on its first Godot run, since the hoisting was already in interchange, and the CLI test passed first time. Every other Godot test was seen failing for the right reason.

#### 5.5
**Built (2026-12-04):** Godot animation import. Mappers registered in 5.4a's registry (`crates/concordia-import-godot/src/map/anim/`; table rows in `mappings/nodes.ron`): `animation_player` (libraries → clips: glTF/FBX clips stay in their model by sub-path, `Animation` resources with bone tracks are sampled), `animation_tree` (`tree_root` → an `.animgraph.ron` version 2 graph plus an `Animator` naming it), `skeleton_ik` and `look_at` (D10: one `TwoBoneIk`/`FabrikIk` or `LookAt` unit per `.rig.ron`, with a world-space `target` control), and `skeleton_modifier` (every other `SkeletonModifier3D` is a NeedsAgent entry). Interchange 1.4 (additive, after 5.4b's 1.2 and 5.6's 1.3): `IxAnimation.sampled`, `IxDocument.anim_graphs` (`IxAnimGraph`) and `rigs` (`IxRig`), lowered by `lower/anim.rs` to `<dest>/anim/*.clip.ron`, `*.animgraph.ron` and `*.rig.ron` assets; sampled clips normalize with the document. Every M13 banner requirement is met: `break_loop_at_end: false` written; the one-shot `request` enum → `<n>-request`/`<n>-abort`/`<n>-fade_out` triggers (and `parameter_action` maps a game's `parameters/.../request = 1|2|3` onto them) and `mix_mode` → `mix`; a Transition's `transition_request` → its `request` trigger with `allow_transition_to_self`; `max_transitions_per_tick` = the machine's state count; `AtEnd` → `trigger_time: Some(0.0)`; advance expressions kept when they fit ADR-0280 (`and`/`or`/`not` rewritten, types from the base node or inferred), else a stand-in bool parameter and a NeedsAgent entry; `TANGENT_LINEAR` resolved to slopes; `xfade_curve` mirrored; `RESET` → the additive one-shot's `reference`; blend spaces, Add2/Add3/Sub2/Blend3, sync, End, nested and grouped machines reported, naming what plays in their place. The oracle: a fourth sample capture, `anim_tree` (`tools/godot-oracle/anim_tree.spec.json`, `tests/fixtures/godot/oracle/anim_tree.json`), plays the sample's tree in Godot; `concordia_tests::anim_oracle::{build_model, play_built}` (refactored out of `build`/`play`) play the import against it. Tests: `cargo nextest run -p concordia-import-godot -E 'binary(godot_map) & test(/^anim::/)'` (`animation_tree_imports_to_animgraph_v2` (snapshot), `one_shot_request_enum_maps_to_triggers`, `xfade_curve_is_mirrored`, `linear_tangents_resolve_to_slopes`, `reset_track_becomes_additive_reference`, `break_loop_at_end_written_explicitly`, `max_transitions_written_explicitly`, `advance_expressions_outside_grammar_reported`, `unsupported_tree_nodes_reported`, `skeleton_modifiers_map_to_rig_units`, `resource_clips_become_clip_files`); `cargo nextest run -p concordia-tests --test integration -E 'test(/^godot_anim::/)'` (`imported_tree_matches_godot_oracle`); `-p concordia-interchange -E 'binary(anim)'` (nine lowering tests); `concordia-assets` `additive_reference_reads_validates_and_is_version_2_only`; `concordia-anim` `additive_reference_clip_replaces_the_rest_pose_where_it_has_tracks`. The mutation sweep added `tracks_sample_as_godot_interpolates`, `fade_curve_domains_normalize_from_min`, `blend_tree_nodes_take_godot_defaults`, `filters_are_sets_and_unusable_values_take_defaults`, `machines_start_and_advance_as_godot_does`, `parameter_names_and_actions_keep_godot_values`, `expressions_type_from_the_base_node`, `tree_callback_mode_defaults_to_idle`, `modifier_settings_take_godot_defaults_and_units`, `bone_parents_may_follow_their_children`, `model_clips_loop_by_name`, `node_paths_resolve_inside_the_scene` (all `godot_map` `anim::`) and four interchange tests (`invalid_rigs_are_blocked_not_written`, `sampled_rotation_and_scale_lower_and_normalize`, `normalize_reports_rigs_stay_in_source_axes`, `one_shot_references_resolve_to_clip_assets`).

**Decisions:**
- **Interchange carries the engine's `AnimGraph` and `Rig` directly** (`IxAnimGraph.graph`, `IxRig.rig`): both are already format-neutral (Unreal's import fills the same models), so a parallel interchange graph model would duplicate them. Clip references are `builtin:animation/<n>` placeholders indexing `IxAnimGraph.animations` (an interchange id can't be an `AssetRef` name); lowering resolves them, and an unresolvable one blocks that graph (reported) rather than writing it half-made.
- **Additive reference = a per-one-shot `reference` clip** (`AnimNode::OneShot.reference`, `mix: Add` only, version 2 only). Unreal's additive "base pose from an animation" and Godot's `RESET` both need it; the engine binds its first frame over the rest pose where it has tracks. It is written explicitly (`reference: None`), like the other optional one-shot fields, so the four committed one-shots (`lamplighter`, `townsfolk`, the M13 gate graph) gained the line, and `AnimGraphImporter` went to version 3 so cached binary graphs re-import (its test now expects 3).
- **Graph names:** nodes are the Godot parameter paths joined with `-` (`locomotion-idle`, `wave`), parameters the same (`lean-blend_amount`, `locomotion-conditions-moving`), so `parameter_action` maps a game's `AnimationTree.set(...)` calls (the oracle script uses it). A clip that feeds two inputs is copied (`<name>-2`); other fan-out is Blocked. Nodes the root doesn't reach (inputs of reported nodes) are pruned so the graph validates.
- **Godot defaults written explicitly:** one-shot and transition `break_loop_at_end: false`; `max_transitions_per_tick` = the state count (a longer chain would revisit a state; Godot has no limit); `AtEnd` `trigger_time: Some(0.0)`; one-shot fade curves are not mirrored (Godot shapes the fade weight itself); transition and state cross-fade curves are.
- **Advance expressions:** Godot's word operators become the grammar's; names typed from the base node's stored values, otherwise the first bool/float assignment that type-checks (≤ 6 names). Kept expressions are still a NeedsAgent entry, since the game must set the parameters Godot read from the node. An expression outside the grammar becomes a stand-in bool parameter `<machine>-expression-<from>-<to>` (default false) the game sets.
- **Clips:** a library's clips are named as Godot names them (`lib/name` outside the default library). A resource clip is sampled at the first of 30, 60, 24, 25, 50, 100, 120 or 240 Hz that puts every key and its length on a frame (else 60, reported), at least one frame long (Godot's `RESET` is often 0.001 s). Value, method, audio and node tracks are reported, cubic interpolation is sampled linearly (Approximated), ping-pong loops are Approximated. glTF clips loop when named `*loop*`/`*cycle*` (Godot's import convention); per-clip `.import` loop settings are 5.4b's.
- **Rigs (D10):** a three-bone `SkeletonIK3D` chain is a `TwoBoneIk` (the magnet as the pole, else the mid bone), anything else `FabrikIk` (Godot's own solver); `target_node` and `start()` are NeedsAgent (the game drives the control and the rig's weight). The skin is the skinned model mesh under the modifier's `Skeleton3D`.
- **Small additive extensions to 5.4a's internals, not its registry or table logic:** `NodeView.scene` (lookups across nodes: the player a tree names, the skeleton's mesh), `MappedNode.animations/anim_graphs/rigs`, and model scenes gained bone names/parents/rests and an `AnimationLibrary`, as Godot's importer writes them. On merging 5.4b and 5.6, 5.5's own `.tres` loading and `ResourceView` (with a `MapContext` in it) were dropped for main's: `.tres` files come from 5.4b's `read_resources` into `MapContext::resources`, and the animation mappers read resources through 5.6's `world::res::Res` (which gained `follow_value` and a crate-visible `from_resolved`). Resource ids therefore use main's `file::sub_id` form.
- **Mutation sweep fixes (Godot 4.7.2 measured):** six behaviours the first pass had wrong, each now pinned by a test: (1) with several transitions from Start, Godot starts with the **last** (was the first); with none it plays nothing, so the stand-in is the first state in **file** order (was alphabetical), still reported; (2) `AnimationTree.callback_mode_process` defaults to idle, so an absent value is reported like an explicit idle one (was silent); (3) `LookAtModifier3D.primary_limit_angle` is the whole span centred on the rest direction (π/2 turns 45° each way), so `limit_deg` is half of it (was all of it); (4) a look-at's `influence` is its unit's weight (was ignored); (5) a `Skeleton3D` bone's parent may come after it, so only self-parents are dropped and chains guard against cycles (forward parents broke the chain); (6) every sampled rotation is normalized, including held end keys, and an all-zero rotation key makes the track unreadable (reported). Mutants that are equivalent are argued in the PR, not tested.
- **Oracle:** the capture disables the scene's processing and drives only the tree with manual `advance` (a zero advance first, as M13's harness does); its script is Godot parameter paths, mapped through the importer. Before the first parameter change the import matches Godot exactly (asserted without a gap). The rest is judged against `tests/fixtures/godot/anim_tree_known_differences.ron`; the steady walk is aligned at Godot's switch lag of 2 (ADR-0282 point 3, the spec's `align`), never by loosening the bar.

**Known gaps** (asserted through `known_gap::judge`):
- `godot_sample_tree`: 0.0534 over the run (worst tick 145, `shin_l`): by design (ADR-0282 point 3); the walk, the idle lean and the one-shot's shot move at different lags after their switches, so no window aligns them.
- `godot_sample_tree_steady_walk`: 0.0016 on the walk alone, aligned (ticks 35–55): a residual not yet attributed; for M7.
- The imported `Animator` is not yet a player on the skinned entity (skinned meshes lower in 5.8); rigs keep the source's axes under a non-identity basis (reported; Godot needs none).

#### 5.6
**Built (2026-12-04):** Godot world systems, mapped through 5.4a's registry (`crates/concordia-import-godot/src/map/world/`) onto interchange 1.3 (merged after 5.4b's 1.2) and lowered in `concordia-interchange` (`lower/world/`). Navigation: `NavigationRegion3D` → `NavVolume` (a cost `NavArea` when `travel_cost` > 1), `NavigationObstacle3D` that affects the navmesh → a blocked `NavArea`, `NavigationAgent3D` → `NavAgent`. UI: `Control`, `Label`, `Button`, `TextureRect`, `ColorRect`, `Panel`, `ProgressBar` and the V/H box, grid, margin, panel and center containers → `UiNode` (+ `UiRoot`, `UiText`, `UiButton`, `UiImage`, `UiProgress`, `UiStyle`, `UiThemed`); `Theme` `.tres` → `ui/<name>.theme.ron`. Audio (D5): `AudioStreamPlayer(3D)` → `AudioEmitter` + a generated `audio/<clip>.cue.ron`; the bus layout → `audio/default_bus_layout.buses.ron`. Particles: `GPUParticles3D` (with a `ParticleProcessMaterial`) and `CPUParticles3D` → `VfxEffect` + a generated `vfx/<node>.vfx.ron` of Sparx built-ins. Environment (D6): `WorldEnvironment` → `Fog` and `Environment`. Data (D7): script-class `.tres` → `data/<name>.data.ron` (`concordia_assets::DataDoc`, new). Tests: `cargo nextest run -p concordia-import-godot -E 'binary(godot_world)'` (`nav_region_and_agent_map`, `control_tree_maps_to_ui_widgets` with the `hud_scene` snapshot, `bus_layout_tres_maps_to_audio_bus_config`, `audio_players_become_emitters_with_cues`, `gpu_particles_map_to_vfx_effect`, `unmapped_particle_params_reported`, `world_environment_fog_maps_and_glow_reported`, `world_environment_fog_maps_default_density`, `control_tree_maps_to_ui_widgets_at_the_edges`, `script_class_resource_becomes_typed_data_doc`; each output is read back through its engine loader), `cargo nextest run -p concordia-assets -E 'binary(data_doc)'` (`data_docs_round_trip_canonically`, `invalid_data_docs_name_the_field`); 5.4a's `standard_nodes_map_per_table` fixture gained a node per new type.

**Decisions:**
- **Gated importers name their module:** a file whose importer comes with a project module that is off (`[vfx]`, `[anim]`) is refused with `AssetError::ModuleOff` ("`.vfx.ron` files need the `[vfx]` module; enable it in concordia.toml"), through `AssetDb::gate_extensions` / `AssetsModule::with_gated_importers`, which `concordia-app` fills for each module that is off. Tests: assets `files_a_disabled_module_imports_name_that_module`, CLI `import_without_the_vfx_module_names_it`.
- **Data documents are plain files:** `data/<name>.data.ron` is planned without an asset id, like the bus layout (nothing references it by id, and there is no `AssetKind` for it); `read_data_doc` reads it.
- **Shared with 5.4b:** a UI tree's top is flagged (`IxUiElement.root: bool`) and lowers with the `UiRoot` that 5.4b's `ui_root` makes from the document's `ui` scaling, so the canvas, stretch and aspect are read in one place (`map/settings.rs`). `Res` wraps 5.4b's `ResourceView`/`MapContext::load`, and project files are made into assets by one helper, `map::value::file_asset`.
- **Interchange 1.3, engine-neutral:** `NavVolume`, `NavArea`, `NavAgent`, `Ui`, `Particles`, `Environment` components, `AudioSource` fields (`autoplay`, `bus`, `pitch`, distances, `max_instances`), and document-level `audio_buses`, `ui_themes`, `data`. Unreal has a counterpart for each (NavMeshBoundsVolume, UMG, Sound Cues, Niagara, height fog, Data Assets), so 5.11 reuses the lowering.
- **Small, additive core hooks in 5.4a's map:** `SceneLibrary::resources` (every `.tres`), `MapContext::display`, `file` and `resolve` (follow references into `.tres` files), and a `ProjectMapper` trait run after the scenes, for files no node owns (bus layout, themes, data). `mappers::standard()` chains `world::node_mappers()`; the registry and table code are unchanged.
- **Godot's defaults are written explicitly,** measured with the prebuilt 4.7 binary (a headless script printing `new()` values), not taken from memory.
- **Navigation:** the volume is a box centred on the region covering its baked vertices (y adds the agent height). The engine centres volumes, so an off-centre navmesh is `navmesh_bounds` Approximated. The baked polygons aren't imported: Recast rebuilds them (D9), `Approximated`. Unread `NavigationMesh` settings are `navigation_mesh/<key>` Dropped and kept. `enter_cost` and avoidance obstacles are Dropped (the engine has travel costs only, and no avoidance obstacles). `NavigationLink3D` stays Unmapped: concordia-nav has no off-mesh links.
- **Agents go on their `CharacterBody3D` parent** (the engine's `NavAgent` drives that entity's controller), else on their own node. `target_position` is NeedsAgent and the engine target stays `None`: a Godot agent moves only when a script follows its path, so the translated script sets `NavAgent.target`.
- **UI roots and placement:** a `Control` whose parent isn't a `Control` is a `UiRoot` sized by `[display]` (canvas, `canvas_items`/`viewport` → Scale, aspect). Container children flow (EXPAND grows along the box's main axis; the cross axis stretches, as Godot's FILL does). Other children are anchored from `anchor_*`, `offset_*` and `grow_*`. Godot and Unreal (UMG anchors) agree here.
- **`mouse_filter` defaults per class** (Label ignores; TextureRect and non-panel containers pass, as measured). Pass is the engine's Auto, Approximated only when set explicitly.
- **Themes:** per class, the font colours by state, `font_size` and flat style boxes by state (normal/panel → base, hover, pressed, disabled, focus). Other items are reported Dropped at the theme file. `default_font_size` is written into each class that has none (Approximated). An element gets `UiThemed` when the nearest theme up its chain styles its class. Inline `theme_override_*` (font colour, font size, resting box) become its `UiStyle`.
- **Audio:** `volume_db` → linear in the interchange → dB on the emitter; `pitch_scale` → 12·log2 semitones; `unit_size`/`max_distance` → the cue's spatial min/max (0 → the engine's 10000, Approximated; Godot's attenuation curve is Approximated); `max_polyphony` → `max_instances`. **`autoplay` → `AudioEmitter.playing`, not `PlayCue`:** an emitter starts its cue when `playing` is true at spawn, which is what autoplay does, and translated `play()`/`stop()` then drive `playing`. Cues are generated per player and written once per distinct text. Bus effects are Dropped (the engine's buses carry none); the report names the layout file and says to set `[audio] buses`.
- **Particles:** rate = amount / lifetime; one-shot with explosiveness 1 → one burst, other one-shots → a rate with a one-lifetime duration (partial explosiveness Approximated). Modules: spawn point/sphere/box, `init_lifetime` (randomness shortens the shortest), `init_velocity_cone` (spread in radians), `gravity`, `drag` (mean damping), `color_over_life` (base colour × the ramp's ends), `size_over_life` (quad size × mean scale), `kill_by_age`. Unread `ParticleProcessMaterial` parameters (turbulence, collision, sub-emitters, angular velocity, hue) are `process_material/<key>` Dropped and kept. `fixed_fps` is Approximated. Sprites draw with the draw pass mesh's material, which 5.4b's `map/material.rs` maps like any mesh material (`IxParticles.material`, lowered to `asset:<id>`); with none, or one the document lacks, `builtin:material/default` (Approximated `sprite_material`). Unreal's Niagara matches this module-stack shape.
- **Environment:** volumetric fog when enabled, else depth fog as the nearest volumetric look (anisotropy 0; `fog_height_density` → `height_falloff`, Approximated). A panorama sky maps its HDR; otherwise the ambient colour becomes a white builtin sky of the same luminance (tint lost, Approximated). Unitless sky energy is `UNITLESS_LUX`/π nits per unit. Glow, tonemap, adjustments, SSAO/SSIL/SSR/SDFGI and `camera_attributes` are NeedsAgent naming M16, with their values kept.
- **Data documents (D7):** a `.tres` with a `script_class` header becomes `.data.ron` with that type and every field except `script`. Nested sub-resources become typed objects (their script's `class_name`); `ExtResource`s become project-relative `File` paths; `PackedByteArray` becomes base64 `Bytes`; vectors and colours become float lists.
- **Test fixed deliberately:** `unmapped_node_type_is_reported_not_dropped` used `GPUParticles3D` as its unmapped example; it now uses `NavigationLink3D`, which stays unmapped.
- **Reused:** 5.4a's registry, table, `float`/`int`/`boolean` helpers, `file_id`, `srgb_to_linear` and `raw_json`; the engine's own writers and checks (`write_cue`, `write_buses`/`BusGraph`, `write_effect`/`read_effect_with`, `write_theme`, `UiNode::check`, `NavAgent::validate`, `Fog::validate`); `unique_slugs` and `Ctx::clamp` in lowering.

**Known gaps:**
- `NavigationLink3D`, avoidance and `enter_cost`; `RichTextLabel` and other unlisted controls (reported, kept in provenance); progress bar styles; per-side border widths (the widest is used).
- Particle trails, collision, sub-emitters, turbulence, curves beyond start/end (colour ramp middle stops, scale curves).
- Bus effects; generated audio streams (playlists, randomizers).
- Post-processing waits for M16.

#### 5.7
**Built (2026-12-04):** `crates/concordia-translate` and `crates/concordia-translate-harness`. The GDScript front end (`gdscript/`: `structure`, versioned JSON `Structure` with classes, exports, signals, regions, enums, constants, functions, sites, API calls with mapping status, references and spanned syntax errors; `suite_groups`), the project graph (`project.rs`: `GodotProject::scan`, `DependencyGraph::{edges_from, edges_to, closure}`, `SliceManifest`, `closure_report`), the maps (`maps/godot-api.map.ron`, `maps/idioms.ron`, `maps::validate` against reflect and `wit/concordia-game/world.wit`, `maps/examples.md` compiled as doc tests), scaffolds (`scaffold::{suite, module}`), the runner baseline (`oracle::parse_runner_output`), trace conversion (`trace::{read_godot_trace, convert}`), units (`unit::{TranslationUnit, check_transition, TranslateUnits}`) and the seven methods (`translate.list|inspect|map|scaffold|verify|mark|oracle`, MCP automatic). The harness crate has the runner's assertions, the zero-assertion and error-log rules, per-label results and `GodotRng`. Wiring: `concordia-app` registers `TranslateModule` under `[assets]` and gives `ImportModule` `TranslateUnits`; the CLI has `concordia translate <verb> [json]`; `concordia-replay`'s witness reports a range check's shared left side; the studio gains the `concordia-port-gdscript` skill on the Gameplay Programmer (with the `translate_*` tools and `tests/oracle_*.rs` write path); `docs/guides/porting-from-godot.md`; ADR-0123's as-built section. The probe (`tools/godot-oracle/sample_capture.gd`) also records `randi_range` and `randf_range`. Fixture: our own `crates/concordia-translate/tests/fixtures/mini` Godot project (runner output captured from 4.7.2).

**Tests:** `cargo nextest run -p concordia-translate -p concordia-translate-harness` (binaries `gdscript`, `graph`, `maps`, `scaffold`, `oracle`, `units`, `trace`, `harness`, `godot_rng`); `cargo test --doc -p concordia-translate`; `cargo nextest run -p concordia-replay -E 'test(a_range_check_witnesses_its_shared_left_side)'`; `cargo nextest run -p concordia-studio -E 'test(port_gdscript) | test(the_default_roster_ships_the_planned_skills)'`; `cargo nextest run -p concordia-cli -E 'binary(cli_translate) | test(import_godot_sample_project)'`. M2 2.2's list renamed (`unit_*` for the ledger tests; `port_init_writes_mcp_json_and_skill` → `studio_sync_emits_the_port_gdscript_skill`; `port_tools_work_with_no_api_keys` → `translate_tools_work_with_no_api_keys`), plus `trace_converts_to_replay_and_assertions_snapshot`, `translate_verify_reports_per_assertion_diffs` and `godot_rng_matches_oracle_sequence`. The corpus tests (`corpus_every_gd_file_parses_without_error_nodes`, `corpus_slice_closure_snapshot`) are `#[ignore]` and fail when their env is unset.

**Decisions (5.7):**
- **tree-sitter from crates.io, not vendored:** the lead's call on 2026-12-04, made because an earlier attempt to vendor from `~/.cargo` hung, and depending on the crate keeps the licence check in `cargo deny`. Both crates are MIT.
- **The harness is a real crate** (`concordia-translate-harness`), not template text copied into games: translated suites depend on it, so fixes reach every port, and `GodotRng` lives there as the brief asks. It depends on no engine crate.
- **API calls resolve conservatively:** by declared type, own class and its ancestors, static class, global function, or a member name unique in the map; otherwise `Unresolved`, never guessed. Site hints point at `translate.map {"idiom": …}`.
- **Map targets are `Component` (checked against reflect), `Wit` (checked against the world) or `Rust` (unchecked);** `Mapped` needs a checked target, except `@GlobalScope`/`@GDScript` functions, which map to Rust's own (`clampi` → `i64::clamp`).
- **Units are a superset of 5.4's stub unit** and read old stubs. Forward moves are free; moving back needs a reason; a reason on a forward move is an error, so a reopen is always deliberate. `Verified` needs every linked suite green with at least the baseline's assertion count (the zero-assertion rule applies per label).
- **Harness results are JSON per label** at `port/oracle/results/<suite>/<label>.json`, written when `CONCORDIA_ORACLE_RESULTS` is set: `cargo nextest` stays the runner, and `translate.verify` only reads files.
- **Scaffolds keep exported names** (PascalCase included, with `#[allow(non_snake_case)]`), because the importer bound scene values to them and the reflect derive forbids serde renames. Nodes and resources in fields are `Option<String>` to bind when translating. `translate.scaffold` is read-only and returns files; the agent writes them.
- **Trace conversion:** Godot physics tick n is engine input tick n − 1 (a press is a just-pressed change then a hold change; a release likewise), matching the replay sampler. A sample at frame f is `at f ticks`; numbers with a tolerance are `x >= v − t and x <= v + t` (one assertion per frame, key and axis), booleans are `field` / `not field`, and events are `after f − w ticks, within 2w ticks`. Strings and unbound keys are reported as unconverted. Converted replays carry no hashes (Godot recorded none; verify uses `force`). The trace's length rides on a `trace.frame_count` sample, since `IxBehaviorTrace` has no length field.
- **Diffs via an `.expected.ron` sidecar** plus `assert.eval`'s witness, which now reports a range check's shared left side (extended in `concordia-replay` rather than a second evaluator).
- **Singleton units translate to an ECS resource or one named entity with its state as components** (the `autoload` idiom), since the engine has no globals (5.4b left this to 5.7).
- **Wiring:** `TranslateModule` registers under `[assets]` beside `ImportModule`, which writes full units through `TranslateUnits`. The CLI is one generic `concordia translate <verb> [json]` (mutations open a throwaway scene, as `import` does, with actor `tool:cli`); `verify` exits 1 when not ok.
- **The skill is `concordia-port-gdscript`**, following the roster's `concordia-` prefix; it is added to the existing roster and the Gameplay Programmer, not beside them.
- **`GodotRng` was written from the PCG paper** and fitted to the probe; the probe was extended with ranged draws. No Godot source was read.

**Known gaps (5.7):**
- Calls on untyped values (`var x = get_node(...)`, dictionary values) are `Unresolved`; the agent resolves them.
- `translate.oracle` runs Godot only when given its binary; CI uses captured output.
- TDD: the CLI test and the studio skill tests were written alongside their code, so their red state wasn't seen for the right reason; every other 5.7 test was seen failing first.

#### 5.8
**Built (2026-12-04):** the Godot sample is playable. `examples/godot-sample-port/` is the port: its manifest, the translation units (`port/units/scripts/*.gd.unit.ron`, each `Untranslated → Scaffolded → Translated → Verified` as `agent:gate`, with a `binding`), the oracle (`port/oracle/`: the GDScript runner and suites under `oracle/godot/`, `baseline.ron`, and the walk trace converted by `translate.oracle` into `walk.replay.ron`, `walk.playtest.ron` (259 assertions) and `walk.expected.ron` through `walk.bindings.ron`), and the translated module `scripts/grove-port` (crate `grove-port`: `grove.GameState`, `grove.Pickup`, `grove.Mover`, `grove.Door` and a `grove.sound` processor, with its four oracle suites as `tests/oracle_*.rs`). Bindings: a unit's `binding {component, nodes, with}` (set by `translate.mark`) makes `import.run` put that component on every node running the script (exported values by field, `NodePath`s and `nodes` paths as entity ids, `/root/<Autoload>` included; `with` components over their defaults), a bound autoload becomes a root entity named after it, and bound units are no longer reported as untranslated (`concordia-interchange` `lower/script.rs`, `lower/document.rs`). `[physics] layer_pairs` (`concordia-app` `PhysicsSection::{settings, check}`) carries Godot's collision masks: the import report now gives the value to set. `concordia-assert`'s `with(…)` takes dotted component names. The goldens test needed #366 (compute dispatches within the device's workgroup limit, now in main): the sample's GI volume asks for 82,944 groups in one dimension, which strict validation refuses. `just native-fixtures` builds `grove_port`; `docs/guides/porting-from-godot.md` covers attaching and the settings to wire; the `concordia-port-gdscript` skill's step 5 marks with a binding.

**Tests:** the gate `cargo nextest run --workspace -E 'binary_id(concordia-tests::integration) & test(/^m5_godot_playable::/)'` (`godot_sample_imports_into_playable_scene`, `godot_sample_trace_replays_within_tolerance`, `godot_sample_is_deterministic_across_threads`, `godot_sample_matches_goldens`; known gaps in `tests/fixtures/godot/playable_known_gaps.ron`); `cargo nextest run -p grove-port`; `cargo nextest run -p concordia-interchange -E 'binary(scripts)'`; `cargo nextest run -p concordia-translate -E 'binary(units)'`; `cargo nextest run -p concordia-app -E 'test(physics_layer_pairs_set_which_layers_collide)'`; `cargo nextest run -p concordia-assert -E 'binary(parse)'`. The goldens `tests/golden/m5_godot_playable/{camera,overview}.png` are each the first capture of a fresh engine at tick 120, blessed by the lead from Vulkan images rendered on the RTX 3090 (driver 580.196.07) and reviewed by eye: the level at rest before the walk (the test steps without input), with the gem on its spot, the door closed and the HUD at `Score: 0`. Re-blessing them on the M3 Pro (Metal) is a pre-release item (`plans/README.md`).

**Decisions (5.8):**
- **Native, not WASM:** the translation is a native `GameModule` crate (`dylib` feature, `export_module!`), as D4/ADR-0123 and 5.7's scaffold make it: the module's fingerprint is its source hash, so replays stay valid across rebuilds, and the gate shows it deterministic at 1 and 8 threads and under replay.
- **Scripts attach through bindings on their units,** not hand-written scene edits: the importer stays the one writer of the scene, so re-importing keeps the attachment. `with` exists because a translation needs engine components beside its own (the mover's `InputActions` and `CharacterMotion`).
- **Two imports:** the first import writes the input map and the bus layout, the agent wires `[input] map`, `[audio] buses` and `[physics] layer_pairs` as the report asks, and the second import attaches `InputActions` (registered only once the input module loads). The gate does exactly this; interchange still doesn't write the manifest.
- **`[physics] layer_pairs`:** without it every engine layer collides, so the door's trigger (Godot mask: the player only) touched the floor and opened the door on tick 1. The importer already computed the pairs (5.4b); the manifest now takes them, and the report gives the exact value to copy.
- **Cross-entity calls become signals:** `add_score` and the sound's `play()` are `AddScore` and `Play` signals handled by the target's processor; the module stays stateless and deterministic, at one tick's latency (a known gap below).
- **Tolerances come from the semantics:** player position 0.05 m (Godot's Jolt and the engine's character controller rest the body on the floor at different skin heights, ADR-0282 point 3, and move it at the same 4 m/s from the same tick); pickup bob and yaw 0.001 (the same formula on the same tick count; the margin covers 32-bit transform storage); the door's yaw 0.0524 rad, two frames of its 1.5°-per-frame swing (the brief's "near frame 193"); events within 2 ticks (the brief's ±2 frames); booleans and the score exact.
- **An exact value that misses scores `1 + |diff|`,** over the bar however small the miss, so it fails unless recorded as a gap with its measurement.
- **Review fixes (PR #368):**
  - `Pickup::on_body_entered` returns its effects (`pickup::Effect`: `AddScore`, `HideGem`, `PlaySound`, `Collected`), and `grove.pickup` carries them out with an exhaustive match. The `Pickup` oracle suite now asserts on those effects, as Godot's suite asserts `GameState.score - before` and `not gem.visible`. Before, its score and hidden checks tested the test's own closure. Dropping `AddScore` or `HideGem` now fails the suite (checked by hand). Assertion counts are unchanged (`baseline.ron`: Pickup 11).
  - **`grove.Pose`** (`src/pose.rs`) holds a script's `position.y` and `rotation.y` writes on another node. The pickup and the door insert one on the gem or the hinge in PrePhysics. `grove.pose` applies it in the Physics phase before `physics.step`, then removes it. Only those axes change: `rotation.y` is the YXZ Euler yaw, as Godot's `Basis.get_euler` reads it, so the node's translation x and z, its pitch, its roll and its scale are kept. Scripts can't read another entity's components or patch one field, so the whole-`Transform` inserts are gone. Unit tests cover a non-identity rest transform; an unrotated node gets exactly the old yaw, so the goldens are unchanged.
  - `grove.sound`: a `Play` with `from_start` to an emitter that is already playing turns `playing` off and raises the `Play` again. The engine stops the voice, and the next tick starts the cue from the beginning. A `Play` without `from_start` leaves a playing cue alone, and several `Play`s to one emitter in a tick count as one.
  - `Pickup::physics_process` takes Godot's integer `physics_ticks_per_second` (`godot::physics_ticks_per_second`, `round(1 / dt)` as a `NonZeroU32`), not `1 / dt`, which in f32 is 59.99999. `GameState::add_score` wraps like GDScript's 64-bit int.
  - `concordia-interchange` reports two cases it used to pass over: a `with` value that isn't an object (`Script.with.<name>`; it used to become the defaults silently) and a bound autoload whose component isn't registered (`Script`; the entity stays, so references to it still resolve).
  - `PhysicsSection::check` refuses `layer_pairs = []`, which would stop every collision, and says to leave the key unset for every layer to collide.
  - Tests, each seen failing first: `pickup::tests::collecting_scores_hides_the_gem_and_plays_its_sound_once`, `oracle_pickup::a_body_entering_collects_it_once`, `pose::tests::only_the_axes_godot_writes_change`, `sound::tests::a_repeat_play_restarts_the_cue_on_the_next_tick`, `godot::tests::the_tick_rate_is_a_whole_number`, `game_state::tests::the_score_wraps_like_a_gdscript_int`, interchange `with_values_and_autoloads_that_cannot_attach_are_reported`, and app `physics_layer_pairs_refuse_an_empty_list`. Also added: `pose::tests::an_unrotated_node_gets_exactly_the_yaw` and the two other `sound::tests`.

**Known gaps (5.8):**
- **The score is one tick late:** 0 at frame 78, 1 from 79; Godot calls `add_score` directly, and the translation's `AddScore` is delivered next tick (ADR-0069). Recorded as `name("GameState").grove.GameState.score@78`, measured 2.0 (exact, missed by 1), owned by M7 (same-tick cross-entity calls for translated scripts). The pickup deactivates, `Collected` and `ScoreChanged` fire, and the door opens all within the bars.
- The player has no visible mesh in the goldens: the skinned mannequin and its AnimationTree aren't lowered to a skinned renderer yet (5.5 imports the graph; attaching it to a lowered skinned mesh is open), so `anim_state` is ignored in the trace bindings.
- The goldens' background is black, not the sample's flat `background_color`: the engine draws no flat background colour, and the importer reports `environment/background_color` as approximated (the sky's light stands in).
- **A restarted sound starts one tick late.** It needs a tick with `playing` off, because the engine starts a cue when `playing` turns true.
- **The door's swing starts from `Door::yaw` (0 by default).** Godot starts from the hinge's own `rotation.y`, and the translation can't read the hinge's transform. A hinge with a rest yaw needs `yaw` set to it (the sample's hinge has none).
- The pickup's `loot` (a resource reference) has no engine form and is reported `Script.loot` NeedsAgent; the pickup's unit stays not ready while `loot_table.gd` has no unit.

#### 5.9
**Tracked half built (2026-12-04); the private half is still to do.** This machine has no `private/` folder and no port, so only the harness is built here.

Built: `concordia_tests::port_gate` (`tests/src/port_gate/`) and `just gate-port M<n>`, which runs `tests/gates/port_m5.rs`'s ignored `port_m5_private_gate` (`--run-ignored only`). `just gate-tests M5` selects `^m5_`, so it never runs it. The harness has five parts:
- `env::PortEnv` reads `CONCORDIA_PORT_SRC` (needs `project.godot`) and `CONCORDIA_PORT_PROJECT` (needs `concordia.toml` and `port/gate.ron`). Unset or empty variables fail together, naming the fix (`private/port-target.md`, the guide), so the gate never passes vacuously.
- `manifest::GateManifest` reads `port/gate.ron` (version 1): the level scene, the slice manifest, the import's format and `dest`, the oracle runs (`cargo nextest run` arguments), the playtest, the replay and its thread counts, and the golden suite with its shots (name, tick, camera, size). Paths must stay inside the port project, there must be at least one run and one shot, and the thread counts must include 1 and another count.
- `session` runs the checks on a temporary copy of the port project (without `.concordia`, `target` and `.git`; `copy_project_skipping`). It drives the engine over MCP (`McpClient`, so no API key is in the environment) as `agent:gate`.
- `judge` holds the verdicts, as pure functions with unit tests.
- `report::GateReport` lists PASS or FAIL per check with its problems. A report with no checks never passes.

The six checks:
1. **import:** `import_run` from the Godot project into `dest` changes no committed file (SHA-256 snapshots before and after), and the report has no blocked entries.
2. **oracle:** every run passes, with `CONCORDIA_ORACLE_RESULTS` set to the copy's `port/oracle/results`, and some results are written.
3. **units:** the slice closure's scripts (`GodotProject::graph().closure`) all have `Verified` units (`translate_list`), and `translate_verify` finds each linked suite at parity with the baseline.
4. **playthrough files:** the playtest has assertions and names the replay; both are on the manifest's scene; every golden's tick is within the replay.
5. **playthrough:** at each thread count, `replay_run` matches the checkpoints and `assert_eval` (the scenario) passes every assertion. Every count ends in the same world hash and checkpoints.
6. **goldens:** each shot runs a prefix of the replay (`Replay::prefix`), then compares `capture_screenshot` of the play world with `<port>/tests/golden/<suite>/<name>.png` (`Golden::from_env_at`; failures go to `target/golden-failures/port`).

Engine additions:
- `concordia_replay::Replay::prefix(ticks)` and `ReplayError::Prefix`.
- `concordia_testkit::golden::Golden::from_env_at(root, failures)`; `from_env` now calls it.
- `McpClient::screenshot`.
- A nextest override for `port_m<n>::` (an hour's guard).

Docs: `docs/guides/porting-from-godot.md`, "The private port gate" (its example manifest is read by a test), and `tests/gates/README.md`.

Tests:
- `cargo nextest run -p concordia-tests -E 'test(/port_gate/)'`:
  - in the integration binary: `port_gate_fails_without_env` and `port_gate_fails_on_a_port_without_a_manifest`;
  - unit tests of `env`, `manifest` (the guide's example included), `judge`, `report` and `session` (`snapshot`, the oracle command).
- `cargo nextest run -p concordia-replay --test format -E 'test(/prefix/)'`.
- `cargo nextest run -p concordia-testkit --test golden -E 'test(a_store_at_other_folders_reads_its_goldens_there)'`.

**Still to do on the machine with the port (the private half):**
- Put the port's names in `private/markers.txt`.
- In the port project: import, translate the slice closure through the 5.7 workflow, and write the private tests (M2 2.9's list).
- Write `port/gate.ron`.
- Pass `just gate-port M5`.

Until then, the private gate is a known gap (D14), and its run is on the pre-release list.

**Decisions:**
- **The expectations come from the port project, not code.** `port/gate.ron` names the scene, slice, import folder, oracle runs, playtest, replay, thread counts and shots, so nothing of the game is tracked. The harness only enforces the rules: nothing is empty, and 1 thread plus another count.
- **D13 needs no new code.** `repo_hygiene::no_private_markers_in_tracked_files` already fails on any marker line in a tracked file, and passes with a note when `private/markers.txt` is absent; `private_dir_is_gitignored` checks `.gitignore`'s `/private/`. 5.9 only fills the markers file, which has to wait for the port.
- **"Reproducible import" is a re-import over the committed one that changes nothing.** It is checked by hashing the files under `dest`, which also lists the changed files, rather than by trusting `files_written`. A re-import that reproduces the committed bytes is also deterministic, so a second import adds nothing.
- **"Honest units" means every closure script is `Verified`.** M5's units have no `partial` status (M2's ledger did): regions left out are left out by the slice manifest. Parity is re-checked with fresh results (`translate_verify`), not trusted from `translate.mark` time.
- **The oracle runs in the port project but writes its results into the copy.** The port keeps its build cache, and `translate_verify` sees only this run's results, never stale committed ones.
- **The playthrough is a playtest over the replay** (`assert_eval` with `source: scenario`, whose `replay` must be the manifest's), so "the same assertions hold on the replayed world" is one check, run at every thread count.
- **Goldens come from replay prefixes** (`Replay::prefix` in `concordia-replay`, where the format lives) rather than one replay per shot, so the private side records one playthrough. Prefixes keep inputs before the end, outputs and checkpoints within it, and that many per-tick hashes. They are written to the copy's `port/gate/`.
- **The gate is a test, and `just gate-port` fails fast.** The recipe checks the variables before compiling (cargo would build the workspace first); the Rust check stays the authority, and `port_gate_fails_without_env` pins its message.
- **A milestone with no `tests/gates/port_<prefix>.rs` is refused** (`just gate-port M4`), as `gate-tests` refuses one with no gate files.
- **Review follow-ups (PR #367):**
  - `Replay::prefix` keeps no hashes when the replay has none. It returns `ReplayError::TickHashes` when the hash digits can't cover the prefix or would overflow, and never panics or returns empty hashes.
  - The slice closure's scripts as unit ids are `DependencyGraph::closure_scripts`, shared by `translate.list` and the gate.
  - `just gate-port` refuses to run with `CONCORDIA_BLESS` set: blessing is done on purpose, by running the test directly.
  - Unreadable files under the import are reported as problems.
  - Manifest paths must name something below the project root (`"."` is refused).
  - Shot names use only ASCII letters, digits, `_`, `-` and `.`, and don't start with `.`.

**Known gaps:**
- The harness's MCP orchestration (`session`) has only run against a stand-in port with no content, here. It reports every check's failure, and nothing crashes. Its first real run is the private half's.
- The private gate itself: see above.

#### 5.10
**Built (2026-12-04):** the exporter plugin `tools/unreal-exporter/ConcordiaExporter` (UE 5.4+, source only: `.uplugin`, the Python package `Content/Python/concordia_exporter`, the C++ module `ConcordiaExporterEditor` with `UConcordiaExportLibrary` and `UConcordiaExportCommandlet`, `init_unreal.py`'s Tools menu entry), the bundle schema `tools/unreal-exporter/schema/ixbundle-v1.schema.json`, pytest against a stub `unreal` (`tools/unreal-exporter/tests`, `just test-tools`, CI job `tools`), the synthetic bundle `tests/fixtures/unreal/sample.ixbundle` from `tools/fixtures/unreal/make_bundle.py` (`just unreal-bundle`, lock set `unreal-bundle`), `just unreal-export` (the commandlet, local), and ADR-0124/0126's Unreal halves. Tests: `just test-tools` (the step's five, `test_manifest_writer_sorts_and_versions`, `test_asset_path_to_bundle_path_is_stable`, `test_engine_paths_never_exported`, `test_level_json_is_canonical`, `test_bundle_layout`, plus `test_bad_object_paths_are_refused` (12 cases), `test_unknown_kinds_are_refused`, `test_blueprint_classes_name_their_blueprint`, `test_engine_and_script_paths_are_classified`, `test_manifest_refuses_inconsistent_input`, `test_canonical_json_refuses_non_finite_numbers_and_odd_keys`, `test_level_records_are_validated`, `test_plugin_content_is_exported_only_when_asked`, `test_export_refuses_a_level_that_does_not_load`); `cargo nextest run -p concordia-tests --test integration -E 'test(/^unreal_bundle::/)'` (the step's `ixbundle_fixture_validates_against_schema` and `fixtures_lock_matches_exporter_sources`, plus `ixbundle_manifest_lists_every_file_with_its_hash` and `ixbundle_holds_the_synthetic_courtyard`); `repo_hygiene`'s `justfile_defines_required_recipes` and `ci_workflow_runs_the_fast_checks_on_every_pr` now require `test-tools`. After the Python mutation sweep (80 of 137 killed), pytest grew to 67 tests (`test_editor.py`, `test_validation.py`, `test_make_bundle.py` and more export cases, with a richer stub world: an attached actor, sounds, a sound cue, a physical material, unloadable and engine references in C++ dumps); 136 of 137 are killed, and `paths/absolute-bundle-path-allowed` is equivalent (a leading `/` already gives an empty first segment, which is refused). The synthetic bundle gained an attached actor (`Crate_3` on `Crate_2`), and the generator's oracle composes attach chains.

**Decisions:**
- **Level files are interchange v1 documents with every component `Unknown`.** ADR-0124 says the bundle's JSON validates against ADR-0120's schema, and the plugin must stay a dumper (all mapping in Rust). So each level is an `IxDocument` in Unreal space (`IxCoordSys::UNREAL`, `IxSource::Unreal`): actors are nodes (id `unreal:<actor path>`, raw transform, tags), an `Actor` component carries the class, Blueprint and folder, and each Unreal component is `Unknown { source_type: <class>, raw: {name, class, attach_parent, relative_transform, properties} }`. 5.11 reads them and maps in Rust; `normalize` does the basis change.
- **The other bundle files get their own schema** (`ixbundle-v1.schema.json`, hand-written): interchange is engine-neutral (its AGENTS.md forbids engine-specific fields), so material graphs, Blueprints, body setups and the manifest don't belong in it, and adding them would have bumped interchange's minor while 5.4b–5.6 also bump it. `ixbundle_fixture_validates_against_schema` checks levels against interchange (and loads them with `concordia_interchange::from_json`) and everything else against the bundle schema.
- **Bundle paths mirror the package path without `/Game`** (`/Game/Meshes/SM_Crate` → `meshes/Meshes/SM_Crate.glb`; plugin content under `@<Plugin>/`): stable, collision-free and readable. The fixture puts the level, `BP_Door` and the materials so the brief's paths come out (`levels/Courtyard.level.json`, `blueprints/BP_Door.json`, `materials/Materials/*.json`).
- **Extra sidecars the brief didn't list, because 5.11 needs them:** `meshes/*.mesh.json` (simple collision, complex-as-simple), `textures/*.texture.json` (sRGB and `TC_NORMALMAP`, for the green inversion), `physics/*.json` (physical materials), and landscape `.r16`/`.r8` maps (Unreal's own export formats; 16-bit little-endian, 32768 at zero).
- **Rotations are quaternions from the editor** (`Rotator.quaternion()`), never converted in Python, so no Euler convention is guessed; the synthetic scene is authored as axis-angle quaternions.
- **GLBs are declared, not assumed:** `bundle.json`'s `glb_from_unreal` (glTF = 0.01 × (−Y, Z, X), from glTF's +Y up, +Z front). The synthetic GLBs and oracle use it; whether Unreal's glTF exporter matches is a pre-release check.
- **One property table (`tables.py`) for the plugin and the generator**, and the generator fails when its properties differ from it; the generator also uses the plugin's writer, paths, level, materials, oracle and manifest modules. That is how "the format can't drift" is enforced.
- **No silent drops in the exporter:** referenced-but-unwritten content goes to `bundle.json`'s `skipped` with a reason; unreadable editor properties to `_unread`.
- **The synthetic oracle is computed**, not measured (no editor): GLB accessor bounds through each component's and actor's transform; the landscape from its heights.
- **Shared asset generation:** `tests/src/gen_assets.rs` (`GenAsset`, `write_provider_assets`, `GeneratedFile`) now serves both the Godot sample and the bundle; the Godot sample's assets regenerate byte-identically, and its lock was refreshed for the moved code (inputs list gains `tests/src/gen_assets.rs`).
- **The lock skips `__pycache__` and `.pytest_cache`**, so running the tests doesn't drift the plugin's hash.
- **pytest is pinned in CI (9.2.0) in a venv**, since the runner's system Python refuses `pip install`; `just test-tools` runs it with `-B -p no:cacheprovider`.
- **Not built here:** the C++ module can't be compiled (no Unreal on this machine), and the Python editor calls ran only against the stub. Not in this step: `build_sample.py` (D15) and `just export-fixtures unreal` (D11), the PIE trace recorder and USD export (outline 5.6); `just unreal-export` runs the commandlet for any project.

**Known gaps:** none (no quality or performance bars in this step).


#### 5.11
**Built (2026-12-04):** the crate `crates/concordia-import-unreal`, registered as the `unreal` import format in `concordia_app::import_formats()` (`concordia import unreal <bundle>`). `Bundle::open` validates `bundle.json` against the bundle schema's `$defs/Manifest`, every listed file's size and SHA-256, and every JSON sidecar against its `$defs` entry, then loads the level documents with `concordia_interchange::from_json`. `UnrealFormat::map` keeps the levels in Unreal space (one basis change, interchange's `normalize`) and maps actors and components (`level.rs`, `component.rs`), materials (`material.rs`), landscapes (`landscape.rs`) and `/Engine` references (`engine_ref.rs`); `Blueprint` parses the dumps into a graph model (graphs, nodes, pins, links checked both ways, variables, timelines) for 5.12. Interchange 1.5 (5.6 took 1.3, 5.5 took 1.4): `IxTerrain` gains a raw `grid`, `height_base` and `axes`; `IxMaterial.from_model` (a material a model carries); `builtin:<kind>/<name>` mesh ids lower to engine built-ins; `PlannedContent::Bytes`; raw-grid terrains lower in `lower/terrain.rs` (triangles as the collider, child entities drawing generated 32-quad chunk GLBs, a `terrain_splat4` material). Tests: `cargo nextest run -p concordia-import-unreal` (binary `unreal_import`: the step's 23 tests plus `bundle_reads_every_blueprint`, `static_mesh_component_draws_its_glb_turned_into_unreal_axes`, `sound_wave_becomes_audio_source`, `sky_light_and_height_fog_become_environment`, `audio_component_playback_settings_map`, and the mutation sweep's killers in each file (refused bundles, skipped exports, link-backs, leftovers, scaled and attached collision, profiles, light and camera defaults, material tracing, a non-square landscape); unit test `glb::tests::the_declared_axes_need_a_half_turn_about_up`), `cargo nextest run -p concordia-interchange --test lower -E 'test(raw_grid_terrain_lowers_to_trimesh_chunks_and_splat) | test(builtin_meshes_and_model_materials_lower_to_asset_refs)'`, and `cargo nextest run -p concordia-cli --test cli_import -E 'test(import_unreal_sample_bundle)'` (end to end through `import.run`).

**Decisions:**
- **Components become child nodes.** The actor's root component maps onto the actor's node; every other component is a node `<actor>/<component>` under its attach parent, because an entity has one of each component kind (a door's mesh and its trigger box both collide) and each component has its own relative transform. Properties no mapper reads stay as an `Unknown` `<Class>:properties` (provenance), so nothing drops silently.
- **A GLB is drawn by a `#glb` child node** whose transform maps the declared glTF axes back onto Unreal's (a half turn about up for glTF = 0.01 × (−Y, Z, X); glTF lengths are metres, so its scale is 1 after normalization). Instance transforms of ISM/HISM are conjugated by it. The mesh sub-asset is the importer's (`mesh/<mesh>/<primitive>`, read through the outline readers).
- **Colliders bake their world scale** (the engine's colliders don't scale with the entity): boxes per axis, spheres and capsules by their largest axis (`Approximated` when non-uniform); a landscape's actor scale goes into its terrain and its node keeps scale 1. Shape rotations from body setups are `Approximated` (colliders carry an offset only).
- **Collision profiles map to the object channel of the built-in profile** (layer names `WorldStatic, WorldDynamic, Pawn, PhysicsBody, Vehicle, Destructible` in the document's physics settings); a custom profile is `WorldStatic`, `Approximated`. `QUERY_ONLY` and trigger/overlap profiles are sensors; `NoCollision` has no collider.
- **Light units from Unreal's "Using Physical Lighting Units":** directional lux; point and spot candela, from lumens over the light's solid angle (4π, 2π(1 − cos outer)) or unitless / 625; rect lights become hemisphere spots (π sr) and are `Approximated` (area and barn doors lost); light colours are sRGB bytes → linear.
- **CineCamera FOV from the filmback:** vertical FOV = 2·atan(sensor height / 2·focal length); plain cameras convert the horizontal FOV with the aspect ratio. Unreal's far plane is infinite, so 10⁷ cm is used (`Info`).
- **Material rules as ordered in the plan.** Tracing knows constants, scalar and vector parameters (instance overrides merged down the parent chain), texture samples (and their parameters), component masks, multiplies (by constants, scalars broadcast), `OneMinus` and `TextureCoordinate` tiling (the slot's UV transform). Roughness and metallic share one texture: each traced channel goes to its slot (G, B) with the rest `One`. A graph that doesn't trace uses the material the glTF exporter baked into the mesh's GLB (`IxMaterial.from_model`, one id per mesh, `Approximated` `baked`); otherwise a fallback whose reason names every untraced expression class (`NeedsAgent` `material_graph`). Unreal's `Specular` input is `Approximated`.
- **`from_model` instead of copying baked textures:** the GLB already holds the baked material, and the model importer already makes it a sub-asset, so lowering references `material/<name>` of the model (no parallel texture extraction).
- **DirectX normal maps** (`TC_NORMALMAP` textures or normal samplers) invert green through 5.1's channel map.
- **Chunk tangents carry MikkTSpace's handedness** (+1 when the grid's axes wind clockwise from above, as in Unreal's and the engine's default, else −1); the mutation sweep found a constant +1, and `chunk_tangents_match_mikktspace` checks it against `concordia_import_model::generate_tangents`.
- **MIT-0 is an allowed licence** (`deny.toml`; the lead's decision): `borrow-or-share` (jsonschema → referencing → fluent-uri, reached by the bundle's schema checks) is MIT without the attribution clause, OSI-approved.
- **Raw terrain maps are consumed, not copied:** lowering reads them into the generated chunks and mix maps; copying them would need an importer for `.r16`/`.r8` (found by the end-to-end CLI test).
- **Landscape → terrain, extended in interchange, not in the format** (so Unity, M17, reuses it). No splat or terrain material existed (`concordia-render`, the M4 canyon), so the splat is Substrate's existing `Horizontal` with its `mix_texture`: layer slabs chained with cumulative mix maps (layer k's weight over layers 0..=k, giving each layer its normalized weight), at most four layers (`Approximated` past that). The physics crate has no heightfield shape, so the collider is 5.4b's `TriMesh` of the grid. Chunks are 32 quads; meshes and mix maps are written with `concordia-gen`'s GLB and PNG writers (`texture::png` made public), now a normal dependency of interchange.
- **Layer albedo from the landscape material's `LandscapeLayerBlend`** (`Layer <name>` inputs traced like any graph); other root inputs are `Approximated`.
- **`/Engine` content maps to built-ins:** `BasicShapes/Cube`, `Sphere`, `Plane` → `builtin:mesh/cube|sphere|plane` (with their simple collision), engine materials and textures → the engine's defaults, each an `Approximated` `engine_ref` entry naming the path.
- **Sound:** a `SoundWave` (an audio asset) is the clip; a `SoundCue` (skipped by the exporter) is `NeedsAgent` `sound_cue`; spatial when attenuation is set; `auto_activate` is autoplay (missing: true, as Unreal's audio components auto-activate; found by the mutation sweep) and `pitch_multiplier` the pitch.
- **Sky light and height fog → `Environment`** (5.6): the sky light's intensity is the unitless energy with its colour (captured scenes and cubemaps are not carried, `Approximated`); fog density and height falloff are read as per-metre coefficients at the actor's height (`Approximated`, Unreal documents them only as factors).
- **ISM/HISM → `InstancedMesh`** with an exporter addition `instances` (a list of transforms); the exporter doesn't write it yet, so without it the component is `NeedsAgent` `instances`. Interchange doesn't lower `InstancedMesh` yet (its own `NeedsAgent`).
- **Blueprint actors** get a `Script` translation unit for their dump (`blueprints/<name>.json`, language Blueprint), listed once in the document's scripts; translation is 5.12.

**Known gaps:** none against a bar (no quality or performance bars in this step). Open: the exporter writes no ISM instance transforms (5.10 follow-up); interchange's `InstancedMesh` and `SkinnedMesh` lowering are later steps; Unreal's glTF exporter's axes against the declared map stay a pre-release check (5.10).

#### 5.12
**Built (2026-12-04):**
- **Blueprints in `concordia-translate`.**
  - `blueprint::{BlueprintDump, BlueprintModel}` (model version 1) is built over 5.11's `concordia_import_unreal::Blueprint`. It covers components (parents first), variables, events, function and macro graphs, timelines, and nodes keyed by member reference.
  - `maps/unreal-k2.map.ron` has 46 entries: every BP_Door node, plus flow, math, vector, rotator and actor/scene-component nodes. Each entry has `source, kind, graph_node, pins (with scale), ignore, semantics, coordinate_note, confidence`.
  - `maps::validate_k2` checks every `graph_node` and pin against the engine's graph library.
  - `scaffold::blueprint_skeletons` transliterates each Blueprint graph to a `.graph.ron` deterministically. Ids come from the new `concordia_graph::named_id`.
  - `translate.inspect`/`map`/`scaffold` serve all of this. Inspect returns `blueprint`, `map` takes `k2`, and scaffold returns the graph files plus `placeholders` and `review`.
- **Graphs (committed first, 688cdad9).**
  - `translate.placeholder` holds the source node's JSON and fails checking with `Code::placeholder`, one diagnostic each.
  - `quat.from_euler` is deterministic polynomial sin/cos; the interpreter and WASM agree bit for bit, and it matches glam's YXZ within 1e-5.
  - Quaternion fields lower to four scalars.
  - Signals with entity fields compile, and their scalar fields are readable, so `on.ContactBegan` works.
- **Units verified by playtests.** `TranslationUnit.playtests` is set with `translate.mark {"playtests": [...]}`. `Verified` needs every linked suite at parity and every linked playtest passing `assert.eval`. A Blueprint unit has only playtests.
- **Unreal traces.** Bindings take `space: Unreal`; positions convert from cm and Z up. `rotation: true` converts a quaternion by the basis and asserts it per component, either sign (see the review fixes). A trace with an `unreal` key is `unreal-trace:<version>`.
- **BP_Door ported through the tools (`examples/unreal-sample-port`).** The steps were list → inspect → map → scaffold (2 placeholders, which fail `graph.check`) → the translated `graphs/BP_Door.graph.ron` → `translate.oracle` → mark → verify. The project also has a door scene, the converted replay/playtest/expected files, and the Verified unit.
- **5.10 leftovers.** Done by a helper agent and reviewed by me:
  - `build_sample.py` and the shared `sample.py` layout;
  - `just export-fixtures unreal`;
  - the PIE recorder `pie.py`, built on the pure `trace.py`, which writes 5.3's trace JSON plus an `unreal` key;
  - `examples/unreal-sample` (project file and docs only);
  - pytest for all of these against the stub (`test_trace.py`, `test_pie.py`, `test_build_sample.py`).
  - Timeline keys now carry `arrive_tangent`/`leave_tangent` in the dump, the schema, the generator and import-unreal's `Key`.
- **Review fixes (PR #365).**
  - Unlinked pins: the skeleton honours `ignore`. An unlinked input in neither `pins` nor `ignore` with a value set goes to `review`, naming pin and value; a placeholder would throw away a correct node over one value. Static library calls and variable nodes ignore their hidden `self`.
  - `MakeRotator` roll's scale is −π/180. Unreal's roll turns Z towards Y (head tilts clockwise looking forward), which is −roll about the engine's +Z since Unreal X is engine −Z. Derivation in the entry's note; `make_rotator_angles_turn_unreal_axes_as_unreal_does` checks roll, pitch, yaw and their order through `Basis`.
  - Trace quaternions: q and −q both pass. Each component's assertion reads the anchor component (w when |w| ≥ ½, else the largest) and compares q when it is ≥ 0, −q when not. The example's `bp_door.playtest.ron`/`.expected.ron` were regenerated.
  - `.aidocs`: `concordia-graph.aid` lists `named_id` and `PLACEHOLDER`; the import-unreal AID and the test comment say bundle 1.2 for tangents.
  - An integer pin with a non-unit scale is left unset and reviewed, not truncated.
  - A K2 pin named `source` keeps its link on a placeholder as `k2.source`; names starting `k2.` are escaped the same way.
  - `translate.scaffold` refuses Blueprint and graph names with `/`, `\`, `..` or control characters, naming them.
  - Tests: binary `blueprint_pins` (6 tests) and `a_rotation_matches_whichever_sign_the_engine_holds` in `trace`.
- **5.11 leftovers.**
  - The exporter writes ISM/HISM `instances`. The synthetic bundle gained an ISM row (`CrateRow_1`) and its lock was refreshed.
  - Interchange expands `InstancedMesh` into child entities (`lower/instances.rs`).
- **Tests.**
  - `cargo nextest run -p concordia-translate -E 'binary(blueprint) | binary(maps) | binary(trace)'`: the step's `blueprint_skeleton_transliterates_mapped_nodes`, `unmapped_k2_node_becomes_placeholder_with_source_payload`, `graph_with_placeholders_fails_compile_listing_them` and `k2_map_targets_resolve_in_graph_node_registry`, plus `blueprint_model_summarises_events_variables_components_and_timelines`, `blueprint_skeleton_is_deterministic_and_canonical`, `translate_methods_serve_a_blueprint`, `a_blueprint_unit_is_verified_by_its_linked_playtests`, `k2_map_validation_reports_unknown_ops_pins_and_duplicates` and `unreal_trace_locations_and_rotations_convert_to_engine_space`.
  - `cargo nextest run -p concordia-graph -E 'test(placeholders_fail_checking_one_diagnostic_each) | test(quat_from_euler_matches_glam_and_compiles_identically) | test(a_signal_with_an_entity_field_reads_its_scalar_fields) | test(a_quaternion_field_is_set_from_euler_angles) | test(named_ids_are_stable_v7_and_distinct)'`.
  - `cargo nextest run -p concordia-interchange --test lower -E 'test(instanced_mesh_lowers_to_one_child_entity_per_instance)'`.
  - `cargo nextest run -p concordia-tests --test integration -E 'test(/^unreal_port::/)'`: the step's `committed_bp_door_graph_passes_replay`, plus `unreal_port_bp_door_through_the_translate_tools` and `unreal_port_trace_is_the_bundles_oracle`.
  - The helper's tests: `just test-tools` (113), `sample_instanced_mesh_maps_with_its_exported_instances`, and `ixbundle_holds_bp_door_trace`.

**Decisions:**
- **The oracle is synthetic until the Mac records the PIE trace.** `oracle/BP_Door.trace.json` is computed from the documented semantics:
  - A mover sphere crosses the trigger. Begin-overlap happens on frame U = 65, the end of the first tick where it overlaps.
  - From frame U the timeline's position is (f − U)/60.
  - The track is two cubic keys with flat tangents: s²(3 − 2s).
  - SetRelativeRotation yaws the door by lerp(0, 90, alpha).

  The real PIE trace replaces it on the Mac (pre-release list, "Build the Unreal sample in the real editor"). If the door then misses by more than ±0.5°, that is a translation bug to fix in the graph, not in the oracle.
- **The graph runs on the door's entity, with the trigger's box moved onto it** (offset (0, −0.3, 0)). Compiled graphs reach only their own entity (backlog "Graphs beyond their own entity"). The DoorMesh-reference placeholder becomes the graph's own entity.
- **The timeline becomes `Playing`, `Time` and `Dt` variables.**
  - `event.on_tick` stores `Dt`; while `Playing` it sets `Time = min(Time + dt, 1)`, then yaws the door from the re-read `Time`.
  - Measured: a `var.get` after a `var.set` in one processor reads the new value. Reusing the `min` node gave the next tick's angle, which was 0.6° off.
- **Begin-overlap catches up two ticks.** The handler sets `Time = 2·Dt` when not yet playing. Measured in the engine:
  - `ContactBegan` reaches the graph two ticks after the frame whose movement made the overlap. The step sees the moved transform a tick later, and ADR-0069 delivers the signal the tick after the step.
  - The on-tick processor runs before the signal's processor in a tick.

  Worst yaw difference over 150 ticks: 0.293°, on the delivery tick, whose rotation is set on the next tick. Every other tick is exact to 1e-4°. Before the catch-up the door was 2.25° late.
- **Coordinate conversion in the map, not the graph runtime.** MakeRotator's Yaw is scaled by −π/180 (Unreal yaw about Z is −yaw about the engine's +Y) through an inserted `math.mul`. Pitch and roll are +π/180 (own knowledge, untested; noted in the entry). MakeVector and BreakVector swap axes as locations.
- **Placeholders keep the K2 pin names on their links**, so the agent sees where the timeline's `Alpha` and the `DoorMesh` reference went.
- **No interchange version bump.** Instanced meshes needed no model change. Lowering adds child nodes `<node>#instance/<k>` (named `<node>_instance_<k>`) drawing the mesh, reported `Approximated` `instanced_mesh`. With no instances, it stays `NeedsAgent`. The engine has no instanced-mesh component; the renderer batches equal meshes. Since the schema didn't change, there were no JSON Schema regenerations.
- **Bundle layout 1.2, after 5.13's 1.1.** Both steps were built on bundle 1.0 and each called its additive change 1.1. 5.13 merged first, so its `asset_tags` keep 1.1; this step's ISM `instances`, timeline key tangents and `oracle/*.trace.json` are 1.2 (`manifest.BUNDLE_VERSION`, the schema's "Since 1.2" notes, `test_manifest`). The synthetic bundle carries both and was regenerated with `just unreal-bundle` when `main` was merged in.
- **One skill, extended.** `concordia-port-gdscript` gained an "Unreal Blueprints" section rather than a new skill, so the roster and role budgets are unchanged. The human guide is `docs/guides/porting-from-unreal.md`.
- **From my own knowledge, not checked against a public doc:**
  - cubic timeline keys are Hermite, so two flat keys give smoothstep;
  - `FRotator(0, yaw, 0).Quaternion()` is (0, 0, sin(yaw/2), cos(yaw/2));
  - the sign conventions of MakeRotator's pitch and roll;
  - the helper's Python API names. `tools/unreal-exporter/AGENTS.md` lists them under its public-documentation references, but they weren't checked against the docs or run in an editor; the real-editor run on the pre-release list checks them.

  Everything else is from Unreal's public Blueprint API reference, "Timelines" and "Coordinate System and Spaces".
- **TDD.** Some red runs were muddied: builds raced my edits.
  - The red run of the Blueprint and K2 tests failed to compile instead of failing.
  - `named_ids_are_stable_v7_and_distinct` and the Unreal trace test were written alongside their code.
  - The instanced-mesh, playtest-verification and skeleton-snapshot tests were seen failing for the right reason.

**Known gaps:**
- Yaw differs by 0.293° on the overlap's delivery tick (bar ±0.5°; the tick after is exact).
- The oracle is synthetic (pre-release list).
- Graphs can't reach other entities, so the trigger's collider is moved by hand. An automated port of BP_Door through `import.run` would need that.
- `bundle.rs` doesn't validate trace files against the bundle schema yet.

#### 5.13
**Built (2026-12-04):** the licence report (ADR-0125's As built). `concordia_interchange::license`: `LicenseReport` (layout 1.0) with entries `{key, asset, origin, evidence, implications}`, origins `UserDeclared { license }`, `FabOrMarketplace { hint }`, `EpicSampleOrStarter`, `UnrealEngineContent`, `GodotAddon { name, license_file }`, `GodotAssetLibrary { name, author, version }`, `Unknown`; `Evidence { kind, detail, confidence, suggests }`; `build_report`, `to_markdown`, `LicenseDeclarations` (`<project>/import/licenses.toml`) and the implications table `crates/concordia-interchange/data/license-implications.ron` (questions and links only, each family "Not legal advice"). `IxFormat::license_evidence` (default none) is how formats add evidence: Godot (`map/license.rs`: addon folders Low, licence files Medium, `plugin.cfg` Low, `project.godot` credit settings Low) and Unreal (`license.rs`: `engine_refs` High, Epic template and starter folders Medium, store-naming metadata tags Medium, opt-in Fab cache path matches Medium). `import.licenses` (MCP `import_licenses`, read-only); `import.run` writes `license-report.ron` and `.md` in its transaction and returns `license_report` and `licenses`; `concordia import` prints a licence line, `--require-license-ack` waits for "yes", `--scan-fab-cache [--fab-cache <dir>]` opts in. The exporter writes `asset_tags` (bundle 1.1; `EditorAssetLibrary.get_metadata_tag_values`) and the synthetic bundle tags `SM_Pillar`; the Godot sample gains `addons/grove_tools/` (our own MIT `LICENSE`, `plugin.cfg`, an empty `plugin.gd`; not enabled; the oracle captures are unchanged). Tests: `cargo nextest run -p concordia-interchange --test license` (`license_report_schema_has_no_verdict_fields`, `user_declaration_overrides_display_but_keeps_evidence`, `implications_are_questions_and_links_that_say_not_legal_advice`, `assets_without_evidence_are_listed_unknown_and_folders_cover_their_files`, `declarations_file_is_validated`, `caches_are_offered_to_formats_only_on_opt_in`) and `--test import_api -E 'test(import_run_writes_the_license_report_beside_the_import_report)'`; `cargo nextest run -p concordia-import-godot --test godot_map -E 'test(/^license::/)'` (`godot_addon_license_file_is_medium_confidence`, `folder_heuristic_is_low_confidence`, `plugin_cfg_metadata_is_listed_as_low_confidence_asset_library`, `project_credit_settings_are_listed`, `license_report_matches_snapshot`) and unit `map::license::tests::license_file_names`; `cargo nextest run -p concordia-import-unreal -E 'test(/^license::/)'` (`engine_content_reference_always_listed_as_unreal_engine_content`, `epic_sample_path_pattern_flagged`, `asset_tags_that_name_a_store_are_listed`, `fab_cache_match_requires_opt_in`, `cache_scan_is_read_only`, `license_report_matches_snapshot`, units `store_words_are_whole_words`, `cached_packages_map_to_game_paths`); `cargo nextest run -p concordia-cli --test cli_import -E 'test(import_never_blocks_on_license_without_ack_flag)'`; `just test-tools` (`test_manifest_lists_asset_tags_sorted_and_validated`, `test_asset_metadata_tags_reach_the_manifest`).

**Decisions:**
- **The report has its own layout version (1.0), and interchange stays at 1.5.** Nothing in `IxDocument` changed: evidence comes from the source folder through a new defaulted `IxFormat` method, so no interchange minor was needed and 5.12 keeps the next one.
- **`Evidence.suggests`** (beyond the outline's kind, detail, confidence): each fact names the origin it points at, so a declaration or a stronger fact shown over it never hides what the weaker one said, and implications list every family the evidence names.
- **Shown origin: engine reference > the user's declaration > strongest evidence** (confidence, then kind). `/Engine` content is always listed as `UnrealEngineContent` (the brief's test name), because that is a fact about the source (never exported, replaced by defaults); a declaration over it stays in the evidence.
- **Subjects are interchange ids** (`godot:res://...`, `unreal:/Game/...`); a subject ending in `/` covers the assets under it; declarations compare bare paths (no `<format>:`, no `res://`), so users write `res://addons/x/` or `/Game/Pack/`. Every imported asset with no evidence is listed `Unknown`, so the report accounts for all content; the Markdown lists those compactly. A declaration that matches nothing is its own entry, never dropped.
- **No verdict, by test:** the schema walk rejects verdict words in property, definition and variant names and any boolean field; the table loader rejects statements that aren't questions and families without the notice. Even the result of `import.licenses` is walked.
- **`import.run` writes the report in its transaction** (undo removes it) and `import.licenses` computes it without writing, so the CLI's acknowledgement can show it before anything is written. Import never waits on licences; only the CLI flag pauses, and anything but "yes" (EOF included) stops with nothing written.
- **The cache opt-in is explicit:** `scan_fab_cache: true`, with the folder from `fab_cache` or `fab_cache` in `import/licenses.toml`; a `fab_cache` without the flag is an error rather than silently ignored, and there is no OS default (the launcher's cache folder is user-configurable). Formats only see `LicenseScan.fab_cache` when opted in.
- **The Fab cache is matched by package path** (`<pack>/.../Content/<path>.uasset` → `/Game/<path>`), Medium: names and file types only, no file opened, no symlink followed, depth 32; the cache's location never enters the report (only pack names). Content hashes would need reading `.uasset` files, which the clean-room rule and M17 leave alone.
- **The synthetic Fab cache is built by the tests** in a temporary folder from our own text bytes, not committed: D15 commits no `.uasset`, and a committed cache would be a fake store layout in the tree.
- **Asset-registry evidence is the asset's metadata tags** (`EditorAssetLibrary.get_metadata_tag_values`, enumerable from Python), written by the exporter as bundle 1.1 `asset_tags` and matched by the whole words Fab, Marketplace, Megascans, Quixel ("prefab" doesn't match). Whether real Fab content carries such tags is unknown without an editor: it goes on the pre-release list with the real export.
- **Godot `GodotAssetLibrary` comes from `plugin.cfg`** (name, author, version) at Low: `plugin.cfg` describes a plugin, not where it was downloaded; the addon's licence file (Medium) usually wins. `project.godot` has no standard credits key, so settings whose names mention credit, licence, copyright, attribution or third party are listed (Low, `Unknown`).
- **Licence files are quoted, never interpreted** (first non-empty line); no SPDX detection, so the report can't be read as a licence finding.
- **Links:** the Fab Standard License summary, the Unreal Engine EULA, Godot's "Complying with licenses", the Godot Asset Library and the SPDX License List; no third-party licence text is copied.
- **Mutant sweep (71 hand-written mutants; 25 survived the first run):** every survivor is now killed by a test. The CLI ones are killed by the binary with stdin piped ("no", empty input, "y" and "yes please" exit 1 and write nothing) and by `fab_cache_flags_reach_the_import`. The rest are killed by bad-table, dedup, Markdown, opt-in, Godot quoting and hidden-folder, and Unreal sample-folder and skipped- or tagged-object tests. One mutant, `origin-declaration-ignored`, was equivalent: a declaration is High and the first evidence kind, so it already sorts first. Its redundant lookup was removed from `build.rs`, so that order now carries the precedence and the declaration test pins it.

**Known gaps:** none against a bar (no quality or performance bars in this step). For the pre-release list: whether real Fab or Marketplace content carries metadata tags the matcher finds, and a real Fab cache's layout, need the author's Mac with the editor and launcher.

#### 5.14
**Built (2026-12-04), the gate's tests** (the docs are a separate 5.14 PR): `tests/gates/m5_uv.rs`, `m5_godot_import.rs`, `m5_godot_anim.rs`, `m5_unreal_import.rs` and `m5_licenses.rs` in the integration binary, sharing `tests/gates/support/import_gate.rs` (`ImportGate`: a fresh project on `scene_build::SceneBuilder` acting as `agent:gate`, `import.run` of the Godot sample or the synthetic bundle, the transaction checks, cameras, captures and goldens). `just gate-tests M5` runs every `m5_*` module (so 5.8's `m5_godot_playable` joins with its `mod` line alone) plus, by name, 5.0's `uv_sets` view-golden and triplanar tests, 5.11's bounds tests and 5.13's report snapshots and verdict-free schema test. Items:
- `m5_uv`: 5.0's three tests by name; the imported Godot rock is a triplanar slab, and the grove through its `OverviewCamera` in the `uv` and `texel_density` modes (goldens `m5_uv/grove_uv`, `grove_texel_density`).
- `m5_godot_import`: one `import.run` commit by `agent:gate` that undo removes and redo restores byte for byte, a second import writing nothing (`port_gate::judge::import`), report and provenance snapshots; bounds through 5.4's check (`godot_import::assert_world_bounds_match_oracle`).
- `m5_godot_anim`: 5.5's check (`godot_anim::judge_imported_tree`), both judged lines.
- `m5_unreal_import`: the same transaction checks and a report snapshot; 5.11's bounds by name; BP_Door through 5.12's check (`unreal_port::committed_bp_door_worst_difference`) judged against ±0.5° (0.004 per component); golden `m5_unreal_import/courtyard` from a gate view over the ground; the level camera's sky judged as a known gap (`m5_unreal_import_sky_is_covered_by_fog`).
- `m5_licenses`: both samples' `license-report.ron` as `import.run` writes it, snapshotted, the result's summary equal to the file's, the Godot entries equal to 5.13's snapshot; 5.13's schema and snapshot tests by name.

Tests: `cargo nextest run -p concordia-tests --test integration -E 'test(/^m5_/)'` and the recipe's crate filter (see `justfile`, `gate-tests`).

**Decisions:**
- **Crate-level step checks run by name, as M13 does**, rather than copied: 5.0's goldens, 5.11's bounds and 5.13's snapshots live in crate test binaries the integration binary can't call. Checks in the integration binary are shared by making their bodies `pub(crate)` functions the step tests call.
- **The gate's own checks go through `import.run` as `agent:gate`**, which the step tests (format readers, CLI) don't: one transaction, undo/redo, reproducibility, and the files the engine writes.
- **The port gate's `snapshot` is public** (`concordia_tests::port_gate::snapshot`) so the M5 gate judges reproducibility with the private gate's own hashes and verdict.
- **The gate projects list the modules their content needs** (5.8's list for the Godot sample); the Godot project sets `[render] gi = "off"` because `m5_uv` captures twice in one engine. `import.run` leaves the agent's start scene unsaved, so the gate saves it before opening a level.
- **Heavy gate tests run one at a time, under M13's limit** (`.config/nextest.toml`): `m5_godot_playable`, `m5_uv` and `m5_unreal_import` are in the `m5-gate` test group (max-threads 1), and every `m5_*` test has M13's slow-timeout (60 s × 30). 5.8's playable tests each hit the 10-minute limit when four ran at once under load and passed alone; M13 handled its heavy gate with a slow-timeout entry, and the group removes the contention itself. The entry comes before the other overrides, so it wins over 5.8's own playable entry.
- **BP_Door's measure was always 0, now fixed.** `translate.verify` fills `actual`/`diff` from the assertion's witness, and the sign-agnostic rotation checks 5.12 writes (`w >= 0 and (band) or w < 0 and (negated band)`) had none, so 5.12's step test compared nothing (its assertions still passed or failed on their bands). `concordia-replay` now witnesses the component a sign-agnostic range check's two bands share (test `a_sign_agnostic_range_check_witnesses_its_shared_left_side`; two different left sides still give none). The check measures |engine − trace| with the trace's sign chosen by the engine's `w` at that tick, requires a value for every rotation assertion, the overlap's ticks 65 and 66 among them, and a door that turns. Measured 0.0006 (the delivery tick); scaling the yaw by 0.8% scores 0.0047 and fails.
- **The courtyard's black is empty sky, not a clipped dome.** The bundle's level has no sky actor (a captured-scene sky light, height fog, no sky atmosphere or sphere); the importer maps what is there (the camera's black clear, `Environment` without a skybox, far plane 100 km). Above the horizon and past the 40 m ground's and the landscape's edges nothing is drawn; Unreal's height fog would cover that sky to infinity, but the engine's froxel fog stops at `max_distance` (100 m). Too large for the gate: a known gap (`tests/fixtures/unreal/courtyard_known_gaps.ron`), and the golden is framed on the ground from a gate view.
- **Goldens are 1280 × 720, each the first capture of a fresh engine (Unreal) or with GI off (Godot);** actuals produced on Vulkan, not blessed.

**Known gaps** (through `known_gap::judge`): 5.5's `godot_sample_tree` 0.0534 over 1e-4 (by design, ADR-0282 point 3) and `godot_sample_tree_steady_walk` 0.0016 over 1e-4 (M7); new, `courtyard_camera` `clear_fraction` 0.1003 over 0 (M7: height fog over the sky past the froxel volume's reach). BP_Door's worst component difference, 0.0006, meets 0.004.

**Goldens:** `m5_uv/grove_uv`, `m5_uv/grove_texel_density` and `m5_unreal_import/courtyard` blessed by the lead after review (Vulkan, #370); the Metal re-bless is on the pre-release list.

### ADRs (block 0120–0139; written as Proposed stubs in this plans PR, completed by their steps)
| ADR | Subject | Step |
|---|---|---|
| 0120 | Interchange v1: schema, versioning, JSON wire and RON on disk (replaces the unwritten 0064) | 5.1 |
| 0121 | Deterministic ids for imported entities | 5.1 |
| 0122 | Flattened instances and the provenance sidecar | 5.1/5.4 |
| 0123 | Logic translation workflow (`concordia-translate`, units, maps, scaffolds; the engine never calls an LLM; replaces the unwritten 0065) | 5.7 |
| 0124 | Unreal exporter plugin (glTF-first bundle, Rust-side mapping, no `/Engine` export, source-only distribution) | 5.10 |
| 0125 | Licence surfacing (inform, never decide) | 5.13 |
| 0126 | Sample projects and fixtures (authored by us, generator locks, synthetic bundle, Godot oracle captures) | 5.3 |
| 0127 | Unity import moves to M17 (amends `design.md`'s M5 gate) | this PR |

### Close-out (2026-12-04)
- **Steps:** all merged: 5.0–5.14 (#352–#370), with the two fixes found between steps, the module order (#363) and the dispatch limit (#366). 5.9's private half waits for the port (below).
- **Full check (2026-12-04, main 2a0f80c4, 59 min):** build, deny, doc, fixtures and lint ok; gates M0–M2, M4 and M5 (14 of 14) green; 4,737 of 4,749 workspace tests. The 12 misses: five M5 regressions in suites the scoped step checks never ran (the port-gdscript skill, studio snapshots and the fixture roster, missing `tolerances.ron` for three M5 golden suites; fixed in #375); five M9 tests from a journal corrupted by concurrent appends (an M9 9.10a1 bug, fixed in #374); `lamplight_showcase` and `graph_library` because `check.sh` never built Lamplight's modules (fixed in #373). The two M3 gate misses were the studio tests above. The tauri check failed because `check.sh` ran the Tauri clippy before building `editor/ui/dist` (fixed in #373); the editor's 27 e2e tests time out on Linux compiling shaders cold, the known Mac-only item (M8 8.11f). New wasmtime advisories (RUSTSEC-2026-0633..0648) were patched in #376. After the fixes, on main 339d2ff3 built without sccache: the 86 previously failing suites' tests pass (five studio sync tests timed out under mutation-run load and pass alone), and `just gate-tests M5` 22 of 22. Mutation testing for 5.8 and 5.14 (skipped at merge): 62 mutants, all killed (#378); 5.12's last 8 killed.
- **Lessons:** scoped step checks miss cross-crate snapshots and rosters, so run the studio, testkit and graph-library suites at each wave; deleting worktrees leaves sccache entries with dead absolute paths, so build the milestone check without sccache after a cleanup.
- **Gate:** `just gate-tests M5` green on Linux/Vulkan with strict validation, after one `just check full` on main. Known gaps judged by the gate: `godot_sample_tree` 0.0534 (by design, ADR-0282 point 3), `godot_sample_tree_steady_walk` 0.0016 (bar 1e-4), the score at frame 78 (2.0, bar 1) and the courtyard's `clear_fraction` 0.1003 (bar 0). BP_Door meets its bar (0.0006 against 0.004).
- **Goldens:** `m5_uv/{grove_uv,grove_texel_density}`, `m5_unreal_import/courtyard`, `m5_godot_playable/{camera,overview}` and 5.0's `render/{view_mode_uv,view_mode_texel_density}`, blessed by the lead from Vulkan images on the RTX 3090 after review; the Metal re-bless is on the pre-release list.
- **Known gaps → M7 7.0k:** the four judged gaps above (the by-design one stays recorded), plus the player's missing mesh, the black background, the sound's restart delay, the door's swing from yaw 0 and the unvalidated trace files.
- **ADRs:** 0120–0126 accepted (0127 already was).
- **Pre-release list (`plans/README.md`):** the Metal re-bless of every M5 golden and `just gate M5` on Metal; the real Unreal sample, its export and BP_Door's PIE trace, with the checks against the synthetic bundle (axes, `/Engine` names, 5.12's own-knowledge semantics, 5.11's audio auto-activate default); the Fab tag and cache checks (5.13); and the private port gate (D14), since the port never reached this machine.
- **Plan fixes at close-out:** 5.0's view-mode goldens were committed in #355 (the entry said they awaited blessing), and the material importer is at version 3; 5.12's unchecked Python API names are listed as public-documentation references in the exporter's AGENTS.md, not flagged there; the courtyard golden was blessed in #370.

## Goal & context
Makers should be able to bring an existing Unity or Unreal game over with little fuss. M5 delivers:

1. A generalized, versioned **interchange model** (`concordia-interchange` v1) that every importer (Godot, Unity, Unreal) targets. It includes a machine-readable **unmapped-feature report** that agents use as a work list.
2. A **direct Unity project importer** (`concordia-import-unity`), plus an optional Unity editor package (`tools/unity-exporter`) for data the YAML can't express.
3. An **Unreal path**: our own editor plugin (`tools/unreal-exporter`) that writes an interchange bundle using Unreal's own glTF/USD exporters plus JSON metadata, and `concordia-import-unreal` to read that bundle. An experimental, feature-flagged direct `.uasset` reader sits beside it.
4. **Logic translation tooling.** C# MonoBehaviours and Blueprints are translated *by the user's own agents* (Claude Code on a subscription, with no API keys), using MCP tools the engine provides. Those tools serve structure and ASTs, API mapping tables and test scaffolds generated from observed behavior.
5. A **license surfacing report** that tells the user where content probably came from (Unity Asset Store, Fab, engine or sample content) and what to check. It never decides legality.

All of this is proven on **sample projects we author ourselves** (MIT). Their exported bundles and YAML are committed as fixtures, so CI never needs a Unity or Unreal editor.

Principles applied: subscription-first (the engine provides tools and the agents think), one API (`import.*` and `translate.*` are Engine API methods, so the CLI, MCP and editor all share them), text as source of truth (all import output is `.scene.ron`/`.prefab.ron`/`.material.ron` plus source-format assets with `.import.ron` sidecars), closed loop (oracles, replay and goldens), transactions (an import is one attributed transaction), clean room (the exporter is our code against public plugin APIs, and the `.uasset` reader learns only from permissively licensed readers and public observation), and TDD.

## Scope / Non-goals
**In scope**
- `concordia-interchange` v1: entity/component/scene model, PBR material mapping with fallbacks, skeletons and animation, animation controllers (best effort), lights, cameras, physics shapes, bodies and materials, collision layers, audio references, prefabs, prefab variants and overrides, instancing, terrain/heightfields, script references (translation units), behavior traces, the import report, coordinate-system normalization, schema versioning and migrations, and a generated JSON Schema for external exporters.
- Unity 2022.3 LTS and Unity 6 (6000.x) projects using Force Text serialization; best effort for 2021.3. Built-in Standard, URP Lit and HDRP Lit materials. FBX (via ufbx, from M2) and OBJ models. Textures (PNG, TGA, JPG, PSD composite, TIFF, EXR). Audio formats `concordia-audio` supports.
- Unreal Engine 5.4+ editor plugin (C++ and Python) plus a headless commandlet; `.ixbundle` reader. Unreal 6 support is tracked as an open question.
- An experimental `.uasset`/`.umap` reader for **uncooked editor packages only** (inventory, dependency graph, tagged properties of simple objects), behind the `experimental-uasset` cargo feature, off by default.
- Translation tooling for C# and Blueprints, targeting Rust, WASM (`concordia:game` WIT) or `.graph.ron`.
- The license surfacing report.
- Our own Unity and Unreal sample projects, committed fixtures, `just export-fixtures`, and the M5 gate.

**Non-goals (M5)**
- Automatic logic conversion. Agents translate logic; the tooling only serves structure, maps, mechanical skeletons and tests.
- Unity binary serialization (we detect it and tell the user how to switch), Unity UI/uGUI/UI Toolkit/TextMeshPro layouts, Shader Graph/Amplify custom shaders beyond parameter extraction, VFX Graph, Timeline, Cinemachine, NetCode, and DOTS/Entities.
- Unreal cooked content, IoStore (`.utoc`/`.ucas`), `.pak` reading, Niagara, Control Rig (M12 builds its own rigs from public concepts and imports none; ADR-0016), MetaSounds, World Partition streaming (the plugin exports loaded cells only), and Nanite/Lumen settings beyond what the report records.
- Re-import that preserves user edits made after import (later backlog). M5 re-import is deterministic overwrite, so it diffs cleanly.
- A legal verdict on any asset.
- Round-tripping back *into* Unity or Unreal. "Round-trip" in design.md's M5 gate means source → engine, verified against oracles exported from the source editor.

## Dependencies (what must already exist, from which milestone)
| Need | From |
|---|---|
| ECS, reflection (`#[derive(Reflect)]` → JSON Schema), command log with `Actor`, `.scene.ron`/`.prefab.ron` with prefab overrides, Engine API and MCP adapter | M0 |
| `concordia-assets` (importer registry, DDC, `.import.ron` sidecars), `concordia-import-gltf`, `concordia-render` PBR and capture, `concordia-physics` (Jolt: box/sphere/capsule/convex/trimesh/heightfield shapes), golden-image harness (FLIP) | M1 |
| `concordia-interchange` v0 (Godot), FBX import via ufbx, `concordia-script-wasm`, `concordia-audio`, `concordia-anim` (skeletons, clips, state machines), minimal `concordia-replay`, `concordia-import-godot` GDScript translation support | M2 |
| `concordia-replay` record/replay, playtest assertions (`assert.eval`), `concordia-studio` (`studio sync`, skills, task board) | M3 |
| `concordia-graph` (`.graph.ron`, node registry, compiler) | M4 |
| Local only, for regenerating fixtures: Unity Hub with Unity 6 LTS; Unreal Engine 5.x via the Epic launcher; Blender 5.2 (installed) | user machine |

## Crates, modules & directories (created / touched)
**Created**
- `crates/concordia-import-unity/`
  - `src/project.rs` (folder scan, `ProjectVersion.txt`, serialization-mode detection), `src/meta.rs` (`.meta` GUID database), `src/yaml/` (Unity YAML document splitter and tolerant parser), `src/class_id.rs` (class-ID registry from Unity's public "YAML Class ID Reference")
  - `src/refs.rs` (fileID/GUID resolution), `src/prefab.rs` (instances, variants, overrides, stripped objects)
  - `src/components/` (transform, renderers, colliders, rigidbody, light, camera, audio, animator, terrain, monobehaviour)
  - `src/material.rs` (Standard/URP Lit/HDRP Lit → PBR), `src/model.rs` (ModelImporter settings, FBX/OBJ subobject mapping), `src/texture.rs`, `src/anim.rs` (AnimatorController and `.anim` → interchange), `src/settings.rs` (tags, layers, physics matrix, time)
  - `src/export_bundle.rs` (merges optional `tools/unity-exporter` output), `src/license.rs` (Asset Store/UPM evidence)
- `crates/concordia-import-unreal/`
  - `src/bundle.rs` (`.ixbundle` reader and validation), `src/level.rs`, `src/material_graph.rs` (UE material expression graph → PBR rules), `src/landscape.rs`, `src/blueprint.rs` (Blueprint JSON → translation units and graph skeletons), `src/license.rs` (Fab/engine/sample-content evidence)
  - `src/uasset/` (behind feature `experimental-uasset`): `summary.rs`, `names.rs`, `imports_exports.rs`, `tagged_props.rs`, `inventory.rs`
- `crates/concordia-translate/` (**proposed new crate**; see the final section): the translation-unit model, C# front end (tree-sitter-c-sharp), Blueprint graph model, API map tables (`maps/unity-api.map.ron`, `maps/unreal-k2.map.ron`, migrating `maps/godot-api.map.ron` from M2), scaffold generator, and trace → replay/assertion converter. It is shared with `concordia-import-godot`.
- `tools/unity-exporter/`: a UPM package `com.concordia.exporter` (C#): `Editor/Core/` (pure C#, no UnityEngine references: JSON writer, schema DTOs), `Editor/Export/` (ScriptableObjects, terrain, lighting/baked data, procedural meshes via glTFast, oracle bounds), `Editor/Trace/` (Play Mode behavior-trace recorder), `Editor/CLI.cs` (batch-mode entry points), and `Tests/Editor/` (Unity Test Framework EditMode).
- `tools/unreal-exporter/ConcordiaExporter/`: `ConcordiaExporter.uplugin`, `Source/EngineExporterEditor/` (C++ editor module: Blueprint graph dump, material expression dump, landscape heightmap/weightmap export, `UEngineExportCommandlet`, PIE trace recorder), `Content/Python/concordia_exporter/` (orchestration, glTF/USD export calls, manifest writing), `tests/` (pytest against a stub `unreal` module, runnable in CI).
- `tools/unreal-exporter/samples/build_sample.py`: rebuilds the Unreal sample level from shared sources inside the editor.
- `tools/fixtures/`: `blender/make_sample_meshes.py` (our meshes, FBX/OBJ/glTF), `textures/make_textures.py` (procedural PNGs), `export_fixtures.sh` (driven by `just export-fixtures`).
- `examples/shared-sources/` (meshes, textures and WAVs we generate; MIT), `examples/unity-sample/` (Unity project, Force Text, Visible Meta Files), `examples/unreal-sample/` (UE project, Blueprint-only, no Starter Content).
- `tests/fixtures/unity/` (minimal hand-checked YAML, per-version captures, per-pipeline `.mat` captures, `unity-sample-export/`, `traces/`, `oracle/`), `tests/fixtures/unreal/` (`sample.ixbundle/`, `uasset/`, `traces/`, `oracle/`), `tests/fixtures/license/` (synthetic Asset Store cache and Fab evidence built from our own content), `tests/fixtures/fixtures.lock.ron`.
- `tests/gates/m5_unity_import.rs`, `m5_unreal_import.rs`, `m5_translation.rs`, `m5_licenses.rs`; `tests/golden/m5/`; `tests/replays/m5/`.
- `studio/skills/port-unity-script/`, `studio/skills/port-blueprint/`, `studio/skills/review-import-report/`.

**Touched**
- `crates/concordia-interchange` (generalized to v1), `crates/concordia-import-godot` (migrated to v1 and `concordia-translate`), `crates/concordia-assets` (texture channel repack/invert derived data, `.ixbundle` registry entries), `crates/concordia-api` and `concordia-mcp` (`import.*` and `translate.*` methods), `crates/concordia-cli` (`concordia import ...`, `concordia translate ...`), `crates/concordia-render` (terrain splat material template), `crates/concordia-physics` (collision-layer matrix from import, friction/restitution combine modes), `crates/concordia-anim` (controller import surface) **(refine)**, `justfile` (`gate M5`, `export-fixtures`, `test-tools`), and CI (a Python tool-test job; `cargo-deny` allowlist for new dependencies).

## Phases

### Phase 5.0: Materials use UVs fully (UV sets, transforms, triplanar, UV views)
- **Status:** planned (author, 2026-11-28). Added because no milestone owned UVs: meshes store two
  UV sets (`uv0`, `uv1`), but the material model never got the parts that use them, and M5's
  importers are their first real consumers.
- **Objective:** every texture a material samples says which UV set it reads and how that UV is
  transformed, a material can project its textures instead (triplanar), and anyone can see a
  mesh's UVs.
- **What's wrong today:**
  - **A silent bug:** `concordia-import-gltf` lists `KHR_texture_transform` as supported (so a file
    requiring it imports) but ignores it, and a glTF `texCoord` other than 0 is ignored too. Such
    models render with the wrong tiling, offset or set, with no warning.
  - **`uv1` never reaches the GPU:** the renderer uploads only `uv0` (`gpu.rs`), so anything
    authored on the second set (glTF occlusion maps often are) renders wrong. FBX imports only
    `uv0` (deferred in M2).
  - **No projection** for surfaces without good UVs (rock, cliffs, the generated canyon), which
    Godot offers per material (`uv1_triplanar`).
  - **No way to see UVs:** none of the 18 view modes shows them, so neither agents nor the author
    can spot stretched, missing or overlapping UVs.
- **Work:**
  - **Texture slots carry UV information.** Each of the material's texture slots
    (`base_color`, `metallic_roughness`, `normal`, `occlusion`, `emissive`, `mix`) gains its UV set
    (0 or 1) and a transform (offset, scale, rotation, as `KHR_texture_transform`). `.material.ron`
    stays canonical and backward compatible: the defaults (set 0, identity) are omitted, so
    existing files don't change. `material.get`/`material.set` and the editor's material panel
    expose them.
  - **The renderer** uploads `uv1` when a mesh has it (both draw paths: the M1 streams and the
    meshlet path's mesh-table row) and applies each slot's set and transform in `forward.slang`,
    with `concordia-material`'s CPU reference and the path tracer mirroring it (the rule that the
    forward shader never drifts from `concordia-material`).
  - **Triplanar projection** as a material option: world or object space, a scale and a blend
    sharpness, normal maps blended per axis (a whiteout or reoriented-normal blend).
  - **Importers:** glTF applies `KHR_texture_transform` (and its `texCoord` override) and each
    texture's `texCoord`; FBX imports its second UV set. Phases 5.4 (Unity `_MainTex_ST`,
    `_DetailAlbedoMap` on UV2) and the Godot importer (`uv1_scale`, `uv1_offset`, `uv1_triplanar`,
    `uv2_*`) map onto this model rather than inventing their own.
  - **Two view modes:** `uv` (a checker in UV space, so stretching and seams show) and
    `texel_density` (texels per metre, coloured against a target), in `capture.screenshot` and the
    editor.
- **Tests first:**
  - `texture_slots_round_trip_their_uv_set_and_transform_canonically` and
    `default_uv_settings_are_omitted_so_existing_materials_are_unchanged`
  - `gltf_texture_transform_and_texcoord_are_applied` (a sample with `KHR_texture_transform`; the
    current importer fails it) and `fbx_imports_the_second_uv_set`
  - `uv1_reaches_the_gpu_on_both_draw_paths` and `each_slot_samples_its_own_uv_set`
  - `texture_transform_matches_the_cpu_reference` (forward against `concordia-material`, and the path
    tracer, within the suite's FLIP tolerance)
  - `triplanar_projection_has_no_seams_on_a_rotated_cube` and `triplanar_normal_maps_light_correctly`
  - `uv_and_texel_density_view_modes_render` (goldens)
- **References:** the glTF 2.0 specification and `KHR_texture_transform`; Ben Golus, *Normal Mapping
  for a Triplanar Shader* (2017, public article); Godot's `StandardMaterial3D` documentation (UV1,
  UV2, triplanar) for the mapping only.

### Phase 5.1: Interchange v1 (schema, normalization, report, lowering)
- **Objective:** Turn `concordia-interchange` from the Godot-shaped v0 into a versioned, engine-neutral v1 that all three importers and both external exporters target, and lower it into engine scene, prefab, material and asset files in one transaction.
- **Deliverables**
  - Reflected Rust types: `IxDocument { schema_version, source: IxSource, coordinate_system: IxCoordSys, assets, textures, materials, skeletons, animations, anim_controllers, prefabs, scenes, physics: IxPhysicsSettings, scripts: Vec<IxScriptRef>, traces, report: ImportReport }`.
  - Scene model: `IxNode { id: IxId, name, parent, transform: IxTrs, active, tags, layer, components: Vec<IxComponent>, prefab_instance: Option<IxPrefabInstance> }`. `IxId` is a source-stable string such as `unity:<guid>:<fileID>` or `unreal:/Game/Maps/Courtyard.Courtyard:PersistentLevel.BP_Door_2`.
  - `IxComponent` variants: `MeshRenderer`, `SkinnedMesh`, `InstancedMesh`, `Light`, `Camera`, `Collider`, `RigidBody`, `AudioSource`, `Animator`, `Terrain`, `Script`, `Unknown { source_type, raw }`.
  - Materials: `IxMaterial { name, model: IxPbr, fallback: Option<IxFallback>, source_shader }`. `IxPbr` follows glTF metallic-roughness plus emissive strength, clearcoat, transmission and alpha mode/cutoff. Every texture slot is an `IxTextureRef { texture, uv_set, transform, channels: ChannelMap }`, where `ChannelMap` gives a swizzle plus per-channel invert, so Unity's metallic-R/smoothness-A and Unreal's DirectX normals become derived-data repacks. `IxFallback { reason, nearest: IxPbr, baked: Option<baked textures> }`.
  - Lights carry `IxLightIntensity { value, unit: Lux | Lumen | Candela | Nits | Unitless { source_pipeline } }`; conversion to engine units is centralized and reported when it approximates.
  - Physics: `IxShape` = `Box | Sphere | Capsule { axis } | ConvexMesh | TriMesh | Heightfield`; `IxBody`; `IxPhysicsMaterial { friction, restitution, combine modes }`; a layer matrix.
  - Prefabs: `IxPrefab { roots, variant_of, overrides: Vec<IxOverride { target: IxId, property_path, value }>, removed_components, added_nodes }`.
  - Animation: `IxAnimController { parameters, layers, state_machines, states, transitions (conditions, exit time, duration), blend_trees_1d_2d }` (best effort).
  - Terrain: `IxTerrain { heightmap (16-bit PNG asset), size_m, height_scale_m, layers (albedo/normal textures, weightmaps), holes }`.
  - `IxScriptRef { unit_id, language: CSharp | Blueprint | GDScript, source_path, field_values }`, and `IxBehaviorTrace` (defined in 5.7, schema lives here).
  - **Import report:** `ImportReport { schema_version, importer, source, summary, entries: Vec<ReportEntry> }`, with `ReportEntry { key (stable hash of category, source ref and feature), severity: Info | Approximated | Dropped | NeedsAgent | Blocked, category: ReportCategory, source_ref { file, object, property_path }, message, fallback_applied, agent_hint: Option<{ tool, args }> }`. Entries are canonically sorted. It is written as `import-report.ron` and returned by `import.report`.
  - `normalize(doc) -> IxDocument`: converts any declared coordinate system to engine space (handedness, up axis, forward, meters per unit) for transforms, quaternions, mesh-space references and light/camera directions.
  - `migrate`: v0 (M2 Godot) → v1, with policy: minor versions are additive, and a major bump requires a migration plus a fixture.
  - A generated JSON Schema at `crates/concordia-interchange/schema/interchange-v1.schema.json` (from `concordia-reflect`, never hand-written), consumed by the C# and Python exporters.
  - `lower(doc, opts) -> ImportPlan` (pure) and `apply(plan, actor)`, which writes `.scene.ron`, `.prefab.ron`, `.material.ron`, copied source assets with `.import.ron` sidecars, `import-report.ron` and `port/units/*.unit.ron` through `concordia-command`, in one transaction.
  - Deterministic engine ids for imported entities: a name-based UUID derived from `IxId` plus the project's import namespace, so re-import is stable (see convention additions).
  - Engine API: `import.scan` (dry run that returns plan summary and report), `import.run`, `import.report`; MCP tools `import_scan`, `import_run`, `import_report`.
- **Tests first**
  - `ix_schema_json_matches_snapshot`: the generated JSON Schema equals the committed insta snapshot, so any schema change is visible in review.
  - `ix_document_roundtrips_ron_and_json` (proptest): arbitrary `IxDocument`s survive RON → value → JSON → value unchanged.
  - `ix_rejects_unknown_major_version`: `schema_version: "2.0"` fails with a typed `UnsupportedVersion` error naming the supported range.
  - `ix_accepts_newer_minor_with_unknown_fields_reported`: a v1.9 document with an unknown field loads and produces an `Info` report entry instead of failing.
  - `ix_v0_godot_fixture_migrates_to_v1_snapshot`: the M2 Godot interchange fixture migrates to a v1 snapshot and lowers to scene output identical to M2's.
  - `normalize_left_handed_y_up_negates_z_position`: a Unity-space point `(1,2,3)` maps to engine `(1,2,-3)`.
  - `normalize_left_handed_rotation_preserves_visual_orientation`: a rotated cube's world-space corner positions match after conversion (property test over random quaternions).
  - `normalize_unreal_cm_z_up_to_engine_meters_y_up`: `(100, 200, 300)` cm in UE space maps to the expected meters in engine space, and a UE forward vector maps to engine forward.
  - `normalize_is_identity_for_engine_space`: no-op on a document already in engine space.
  - `pbr_channel_map_unity_metallic_smoothness_repacks`: a 2×2 metallic(R)/smoothness(A) texture produces engine roughness = 1 − smoothness and metallic in the expected channels through `concordia-assets` derived data.
  - `pbr_channel_map_directx_normal_inverts_green`: the green channel is inverted, and the result is cached by content hash.
  - `material_fallback_always_yields_valid_engine_material`: any `IxMaterial` with only a fallback lowers to a `.material.ron` that `concordia-render` loads.
  - `light_unitless_intensity_is_converted_and_reported_approximated`: the result carries an `Approximated` entry naming the source pipeline and the scale used.
  - `report_entries_sorted_and_keys_stable`: the same input in shuffled order gives byte-identical `import-report.ron`.
  - `report_key_stable_across_runs`: the hash for a fixed entry equals a committed constant.
  - `lower_prefab_variant_produces_prefab_with_overrides`: a variant lowers to a `.prefab.ron` that references its base, with only overridden properties.
  - `lower_assigns_deterministic_entity_ids`: lowering twice gives identical ids; a different namespace gives different ids.
  - `apply_is_single_transaction_with_actor`: after `import.run` with actor `agent:porter#1`, the command log has one transaction attributed to that actor, and `txn.undo` removes every created file and entity.
  - `import_scan_does_not_mutate_project`: the project tree hash is unchanged after `import.scan`.
  - `mcp_import_tools_schemas_generated_from_reflect`: MCP `import_*` input schemas equal the reflected schemas.
- **Implementation notes**
  - Keep `IxComponent` closed (an enum) plus `Unknown` so every importer's leftovers become report entries, never silent drops. Every lowering branch that drops data must push a `ReportEntry` (enforced by a test helper `assert_no_silent_drop` used in the importer suites).
  - Coordinate conventions: engine space is right-handed, +Y up, meters (the glTF convention), assuming M0/M1 fixed that **(refine)**. Unity is left-handed, +Y up, +Z forward, meters. Unreal is left-handed, +Z up, +X forward, centimeters. Implement conversion as a single basis-change matrix `B` with `T' = B·T·B⁻¹`, and test it with property tests rather than per-case formulas.
  - JSON on the wire from external exporters; canonical RON for anything written into a game project.
  - References: glTF 2.0 spec (PBR, `KHR_materials_*`, `KHR_texture_transform`), OpenUSD `UsdPreviewSurface` docs, Unity Manual "Standard Shader"/"URP Lit"/"HDRP Lit" pages, Unreal docs "Physical Lighting Units".
- **Done criteria:** all tests green; the Godot importer runs on v1 with its M2 tests unchanged; the JSON Schema is committed; `crates/concordia-interchange/AGENTS.md` documents the versioning policy and the report format for agents.

### Phase 5.2: Sample projects & fixture pipeline
- **Objective:** Create small, legally redistributable Unity and Unreal samples that we author under MIT, plus a reproducible, manual fixture-regeneration step, so every later phase tests against real editor output.
- **Deliverables**
  - `examples/shared-sources/`: Blender-scripted meshes (crate, pillar, door, pickup gem, a skinned "bobber" with a 3-bone rig and one clip, a low-poly ground), procedural textures (albedo, normal, metallic/smoothness, mask), and synthesized WAVs (an ambient loop and a pickup chime). Every file is generated by our scripts, and licenses are recorded in `examples/shared-sources/LICENSES.md`.
  - `examples/unity-sample/` (Unity 6 LTS, URP, Force Text, Visible Meta Files):
    - `Assets/Scenes/Courtyard.unity`
    - Prefabs `Crate`, `CrateVariant` (color and scale override, one added component, one removed component) and `Pickup` (nested prefab)
    - URP Lit materials (opaque, alpha-clip, emissive, metallic-mapped)
    - FBX and OBJ models, a terrain patch, a directional, point and spot light, two cameras
    - Box/sphere/capsule/mesh colliders, a rigidbody stack, a physic material, an AudioSource
    - An Animator for the door (2 states, 1 bool parameter), the bobber clip
    - `Scripts/PickupSpinner.cs` (bob, rotate, trigger → score and deactivate) and `PlayerMover.cs` (CharacterController WASD)
    - A `LootTable` ScriptableObject
    - A deliberately unmappable custom shader and component (to exercise the report)
  - `examples/unreal-sample/` (UE 5.x, Blueprint-only, no Starter Content):
    - `Courtyard.umap` built by `build_sample.py` from the same shared sources
    - `BP_Door` (overlap trigger → timeline → rotate), `BP_Pickup`
    - A master material with parameters and instances, one "complex" material (a noise-driven graph that needs baking)
    - A landscape (64×64 quads, 2 paint layers), lights (directional, point, spot, rect, sky), a CineCamera
    - Static mesh simple collision, a simulated-physics stack, an AudioComponent
  - `tests/fixtures/unity/` captures:
    - per-version minimal YAML (2021.3, 2022.3, 6000.x)
    - per-pipeline `.mat` captures (Standard, URP Lit, HDRP Lit) made in throwaway batch-mode projects
    - a binary-serialized scene sample
    - `unity-sample-export/` (exporter output), `oracle/` (per-renderer world AABBs and per-light world transforms dumped by the exporter), `traces/pickup_spinner.trace.json`, reference screenshots `oracle/*.png`
  - `tests/fixtures/unreal/` captures: `sample.ixbundle/`, `oracle/`, `traces/bp_door.trace.json`, `uasset/` (a few tiny packages we authored, per supported UE version).
  - `tests/fixtures/fixtures.lock.ron`: per fixture set, the editor version, exporter source hash, generator script hash and date.
  - `just export-fixtures [unity|unreal|blender|all]` (manual, local only): reads `UNITY_EDITOR`/`UE_EDITOR` paths from the environment, runs Blender → Unity batch mode (`-batchmode -executeMethod ConcordiaExporter.Cli.ExportFixtures -quit`) → UE commandlet (`UnrealEditor-Cmd ... -run=EngineExport`), and rewrites `fixtures.lock.ron`.
- **Tests first**
  - `fixtures_lock_matches_exporter_sources`: the hash of `tools/unity-exporter/**` and `tools/unreal-exporter/**` equals the hash recorded in `fixtures.lock.ron`. It fails with "run `just export-fixtures`" when an exporter changed without regenerated fixtures.
  - `sample_projects_contain_only_licensed_files`: every file under `examples/unity-sample`, `examples/unreal-sample` and `examples/shared-sources` is either generated by a script listed in `LICENSES.md` or is an editor-generated settings/meta file. The test fails on any unlisted binary.
  - `unreal_sample_has_no_engine_or_starter_content`: no `/Engine/` or `StarterContent` packages are copied under `examples/unreal-sample/Content`.
  - `unity_sample_uses_force_text_and_visible_meta`: `ProjectSettings/EditorSettings.asset` has `m_SerializationMode: 2`, and every asset has a `.meta`.
  - `ixbundle_fixture_validates_against_schema`: `sample.ixbundle/**/*.json` validates against `interchange-v1.schema.json` (using the `jsonschema` crate).
  - `unity_export_fixture_validates_against_schema`: same check for the Unity exporter output.
  - Python (`just test-tools`, CI): `test_manifest_writer_sorts_and_versions`, `test_asset_path_to_bundle_path_is_stable`, `test_engine_content_is_skipped` (against the stub `unreal` module).
- **Implementation notes**
  - The Unreal sample's level layout comes from `build_sample.py` (text), so the scene is reproducible. Blueprint graphs and the landscape are authored once by hand, because adding Blueprint graph nodes isn't exposed to Python. The resulting small `.uasset`s are committed as our own MIT content (see open questions).
  - The Unity sample deliberately avoids Unity package assets in `Assets/`. `Packages/manifest.json` only references packages (URP), which are never vendored. `Library/` is git-ignored.
  - Keep each fixture set small (target < 15 MB total) so no Git LFS is needed.
- **Done criteria:** both samples open in their editors; `just export-fixtures all` regenerates byte-stable fixtures (running it twice gives no diff apart from the lock date); the CI schema and lock tests pass.

### Phase 5.3: Unity project reader (YAML, GUIDs, serialization detection)
- **Objective:** Read a Unity project folder into a resolved object graph: every YAML document, every `.meta` GUID, and every `{fileID, guid, type}` reference.
- **Deliverables**
  - `UnityProject::open(path)`: validates `Assets/`, `ProjectSettings/` and `ProjectVersion.txt`, and detects the serialization mode.
  - `SerializationReport`: Force Text, Mixed or Force Binary, per offending file. For non-text projects it returns a `Blocked` report entry with exact steps: *Edit → Project Settings → Editor → Asset Serialization → Mode: Force Text*, then *Version Control → Mode: Visible Meta Files*. This makes Unity reserialize every asset; it advises committing first and lists the binary files found.
  - `MetaDb`: GUID → path, importer type and settings (`ModelImporter`, `TextureImporter`, `AudioImporter`, `NativeFormatImporter`, `MonoImporter`, `DefaultImporter`, `PrefabImporter`), plus `internalIDToNameTable` (2019.3+) and legacy `fileIDToRecycleName` subobject tables.
  - Unity YAML front end: splits the multi-document stream on `--- !u!<classID> &<fileID>` headers, including the `stripped` suffix and negative/64-bit fileIDs. It honors `%YAML 1.1` and `%TAG !u! tag:unity3d.com,2011:`, then parses each body with a standard YAML parser. The output is `UnityObject { class_id, file_id, stripped, type_name, body: YamlValue }`.
  - `ClassId` registry (GameObject 1, Transform 4, Camera 20, Material 21, MeshRenderer 23, MeshFilter 33, Rigidbody 54, MeshCollider 64, BoxCollider 65, AnimationClip 74, AudioSource 82, Animator 95, RenderSettings 104, Light 108, MonoBehaviour 114, MonoScript 115, SphereCollider 135, CapsuleCollider 136, SkinnedMeshRenderer 137, CharacterController 143, Terrain 218, RectTransform 224, AnimatorController 91, PrefabInstance 1001, …). Unknown IDs keep their raw body.
  - `RefResolver`: local `{fileID: n}`, cross-file `{fileID, guid, type: 2|3}`, built-in resources (well-known built-in GUIDs, mapped to engine defaults with a report entry), and missing references (an `Approximated`/`Dropped` entry, never a panic).
- **Tests first**
  - `splits_multi_document_stream_with_tags`: a 3-object fixture yields 3 `UnityObject`s with the right class IDs and fileIDs.
  - `parses_stripped_document_header`: `--- !u!4 &123 stripped` sets `stripped = true`.
  - `parses_negative_and_64bit_file_ids`: `&-8679921383154817045` and `&9223372036854775807` round-trip as `i64`.
  - `tolerates_unity_specific_yaml_quirks`: the fixture covers the `%TAG` directive, `{fileID: 0}` inline maps, hex-encoded arrays and very long single-line arrays.
  - `yaml_fixtures_parse_for_each_supported_version`: 2021.3, 2022.3 and 6000.x captures all parse with zero errors.
  - `detects_force_text_mode`: the sample project returns `ForceText`.
  - `detects_binary_scene_and_reports_switch_instructions`: the binary fixture gives a `Blocked` entry whose message contains "Force Text" and the menu path, and `import.scan` returns it without panicking.
  - `detects_missing_meta_files_and_advises_visible_meta`: a missing `.meta` produces a `Blocked` entry with the version-control setting.
  - `meta_db_maps_guid_to_path`: every GUID in the sample resolves, and duplicate GUIDs are reported as `Blocked`.
  - `meta_db_reads_internal_id_to_name_table`: an FBX `.meta` maps internal IDs to mesh, material and animation names.
  - `meta_db_reads_legacy_file_id_to_recycle_name`: a 2018-style fixture uses the legacy table.
  - `resolves_local_and_cross_file_references`: a MeshFilter's mesh reference resolves to an FBX subobject.
  - `builtin_resource_reference_maps_to_engine_default_and_reports`: the Unity default cube or material maps to the engine default with an `Approximated` entry.
  - `missing_reference_is_reported_not_fatal`.
  - `class_id_registry_names_match_public_reference`: a snapshot of the registry table.
- **Implementation notes**
  - The YAML parser is `saphyr` or `yaml-rust2` (MIT/Apache); evaluate both on the 6000.x fixture for speed and quirk tolerance. Split documents ourselves first, because Unity's tags and `stripped` markers confuse general YAML loaders.
  - Binary detection: YAML files start with `%YAML`; binary Unity serialized files don't. Never attempt to parse binary serialization (non-goal).
  - Parse in parallel per file with the M0 job system. Memory: stream large scenes document by document.
  - References: Unity Manual "Format of Text Serialized files", "YAML Class ID Reference", "Asset Metadata"; Unity "Prefab" and "Asset Serialization" docs. Format knowledge comes from these docs and from observing our own sample files.
- **Done criteria:** the sample project and all version fixtures load into a fully resolved graph with zero unresolved references except deliberate ones, and the binary and missing-meta paths give actionable messages.

### Phase 5.4: Unity scenes, prefabs, components, materials & models
- **Objective:** Convert the resolved Unity graph into `IxDocument` scenes and prefabs, with mapped components, materials and models, verified against the editor-exported oracle.
- **Deliverables**
  - Hierarchy: GameObject → `IxNode` (name, `m_IsActive`, tag, layer), Transform/RectTransform → local TRS (RectTransform layout is reported as unmapped), and child order from `m_Children` (Unity 6 `SceneRoots` for root order).
  - **Prefabs:** a PrefabInstance (1001) resolves `m_SourcePrefab`, applies `m_Modification.m_Modifications` (`target`, `propertyPath` such as `m_LocalPosition.x` or `m_Materials.Array.data[0]`, `value`, `objectReference`), `m_RemovedComponents`, `m_RemovedGameObjects`, `m_AddedGameObjects`, `m_AddedComponents` and `m_TransformParent`.
    - Nested prefabs and variants (a prefab whose root is a PrefabInstance) become `IxPrefab { variant_of }`.
    - Stripped objects resolve through `m_CorrespondingSourceObject` and `m_PrefabInstance`. References to non-stripped instance objects use the community-observed fileID rule (`(instanceFileID XOR sourceFileID) & 0x7FFF_FFFF_FFFF_FFFF`), verified against fixtures.
    - Unrecognized property paths become report entries that name the path.
  - **Components:**
    - MeshFilter + MeshRenderer → `MeshRenderer` (submesh → material slots, shadow flags); SkinnedMeshRenderer → `SkinnedMesh` (bones, root bone, bounds).
    - Box, Sphere, Capsule (`m_Direction` 0/1/2 → axis), Mesh (convex → `ConvexMesh`, otherwise `TriMesh`) and CharacterController (capsule plus a report hint) → `Collider`, with `isTrigger`.
    - Rigidbody (mass, drag, angularDrag, useGravity, isKinematic, constraints → lock axes, collision detection → CCD) → `RigidBody`; PhysicMaterial (dynamic/static friction, bounciness, combine modes) → `IxPhysicsMaterial`.
    - Light (type, color, intensity, range, spot angles, shadows; HDRP `HDAdditionalLightData` units when present) and Camera (projection, FOV, clip planes, ortho size, clear flags; URP/HDRP additional-data components recognized by known package script GUIDs) are mapped.
    - AudioSource (clip, volume, pitch, loop, playOnAwake, spatialBlend → spatial yes/no with min/max distance and rolloff; mixer groups reported) → `AudioSource`.
    - A MonoBehaviour with `m_Script` → `Script { unit_id, field_values }`, where serialized fields are kept as typed values and object references are resolved to `IxId`s. Package-provided MonoBehaviours with no Assets source are reported as `PackageComponent`.
  - **Project settings:** `TagManager.asset` (tags and layers), `DynamicsManager.asset` (gravity, layer collision matrix), `TimeManager.asset` (fixed timestep) → `IxPhysicsSettings`.
  - **Materials:** shader identification by GUID/fileID (Built-in Standard and Standard (Specular setup), URP Lit/Simple Lit/Unlit, HDRP Lit/Unlit, with GUIDs captured in fixtures). Property mapping:
    - `_Color`/`_BaseColor`, `_MainTex`/`_BaseMap` → base color
    - `_Metallic`, `_Glossiness`/`_Smoothness`, `_GlossMapScale` → metallic and roughness factors
    - `_MetallicGlossMap` (R metallic, A smoothness) → a `ChannelMap` repack
    - HDRP `_MaskMap` (R metallic, G AO, B detail mask, A smoothness) → repack plus occlusion
    - `_BumpMap`/`_NormalMap`, `_BumpScale` → normal (OpenGL convention)
    - `_OcclusionMap`, `_EmissionMap`/`_EmissionColor` (HDR) → emissive with strength
    - `_Mode`/`_Surface`/`_AlphaClip`/`_Cutoff` → alpha mode
    - `_Cull` → double-sided
    - `_MainTex_ST` → UV transform
    - Specular setup → approximate metallic conversion (reported).
    - Unknown shaders (custom, Shader Graph, third party) → `IxFallback`: nearest PBR from common property names, plus a `NeedsAgent` entry naming the shader file. The optional exporter can add baked previews.
  - **Models:** ModelImporter settings (`globalScale`, `useFileScale`, `bakeAxisConversion`, normals/tangents import, material import mode, `importAnimation`, animation clips split by frame ranges) are applied to the FBX (ufbx) and OBJ (`tobj`) loads. Unity's model-space axis conversion is reproduced so world placement matches the oracle. Internal fileIDs map to ufbx nodes, meshes and materials by name table.
  - **Textures:** TextureImporter (`textureType` normal → linear plus normal flag, `sRGBTexture`, wrap/filter, `maxTextureSize`, alpha source); formats PNG/JPG/TGA/TIFF/EXR via `image`/`exr`, and PSD via the `psd` crate (composite only, reported).
  - Terrain from YAML when the heightmap is readable; otherwise report it and defer to the exporter (5.5).
- **Tests first**
  - `gameobject_hierarchy_matches_unity_order`: the Courtyard root and child order equals the snapshot.
  - `transform_local_trs_converted_to_engine_space`: compared with oracle world transforms within 1e-4.
  - `inactive_gameobject_imports_inactive`.
  - `prefab_instance_applies_property_modifications`: the CrateVariant color and scale overrides appear in the lowered prefab.
  - `prefab_variant_lowers_with_variant_of_base`.
  - `prefab_removed_component_is_absent_and_added_component_present`.
  - `nested_prefab_resolves_two_levels`: Pickup inside a Crate group.
  - `stripped_object_resolves_via_corresponding_source`.
  - `prefab_instance_object_file_id_follows_observed_xor_rule`: checked against every instance object in the fixtures.
  - `unknown_modification_property_path_reported`.
  - `mesh_renderer_submesh_material_slots_preserved`.
  - `skinned_mesh_bones_and_root_bone_mapped`.
  - `capsule_collider_direction_maps_axis`: all three directions.
  - `mesh_collider_convex_flag_selects_shape`.
  - `rigidbody_constraints_map_to_lock_axes`.
  - `physic_material_combine_modes_mapped_or_reported`.
  - `layer_collision_matrix_imported_symmetric`.
  - `light_types_and_spot_angles_mapped`; `urp_light_intensity_reported_approximated`; `hdrp_light_uses_physical_units_when_present`.
  - `camera_fov_and_clip_planes_mapped`.
  - `audio_source_spatial_settings_mapped`.
  - `monobehaviour_becomes_script_component_with_typed_fields`: PickupSpinner's `spinSpeed`, `bobHeight` and `scoreValue` are preserved.
  - `package_monobehaviour_reported_as_package_component`.
  - `standard_shader_material_maps_to_pbr` (snapshot); `urp_lit_material_maps_to_pbr` (snapshot); `hdrp_lit_mask_map_repacked` (snapshot).
  - `specular_setup_material_converted_and_reported`.
  - `alpha_clip_material_maps_cutoff`.
  - `emission_hdr_color_maps_strength`.
  - `unknown_shader_yields_fallback_and_needs_agent_entry`.
  - `fbx_model_import_respects_global_scale_and_use_file_scale`.
  - `imported_renderer_world_bounds_match_unity_oracle`: every renderer's world AABB is within 1 mm of `oracle/bounds.json`. This is the key correctness test for axis and scale conversion.
  - `obj_model_matches_unity_oracle_bounds`.
  - `normal_map_texture_imported_linear_and_flagged`.
  - `psd_texture_imports_composite_and_reports`.
  - `unity_import_report_has_no_silent_drops`: every unconsumed YAML field of a known class maps to a report entry or to an explicit ignore-list with a reason.
- **Implementation notes**
  - Implement component mappers as a registry `ClassId → fn(&UnityObject, &mut Ctx) -> Vec<IxComponent>`, so agents can add mappers one class at a time with a fixture each.
  - Known package script GUIDs (URP/HDRP additional data and so on) live in `src/known_scripts.ron`, captured from our fixtures, never copied from Unity packages.
  - Libraries: `ufbx` (MIT, from M2), `tobj` (MIT), `image` (MIT/Apache), `exr` (BSD-3), `psd` (MIT/Apache); all checked with `cargo-deny`.
- **Done criteria:** the Courtyard scene imports with an oracle-bounds match and every material snapshot passes; it opens and renders in the engine (manual check plus the gate goldens in 5.8).

### Phase 5.5: Unity animation, the optional editor exporter & behavior traces
- **Objective:** Best-effort Animator and clip import, plus the optional `tools/unity-exporter` package for data the YAML misses (baked data, ScriptableObjects with typed schemas, terrain, procedural meshes, oracles and behavior traces).
- **Deliverables**
  - `.controller` (AnimatorController 91, AnimatorStateMachine 1107, AnimatorState 1102, AnimatorStateTransition 1101, BlendTree 206) → `IxAnimController`; `.anim` (74) generic transform curves → `concordia-anim` clips (keyed TRS, Hermite tangents resampled at a fixed rate); FBX-embedded clips through ufbx.
  - Humanoid/muscle-space clips, Avatar masks, IK, sub-state-machine edge cases and state behaviours → `NeedsAgent`/`Dropped` entries.
  - `tools/unity-exporter` (UPM package `com.concordia.exporter`, our C#, MIT/Apache) adds these menu items and batch entry points:
    - `Export Interchange Extras`: ScriptableObjects as typed JSON with field types from reflection; terrain heightmap (16-bit PNG), splat maps and layers; lightmap/light-probe presence summary (baked data is reported, not converted, in M5); procedural or `.asset` meshes via glTFast (Apache-2.0, a declared package dependency, not vendored); and shader property dumps for custom shaders plus baked material previews.
    - `Export Oracles`: per-renderer world AABBs, light and camera world transforms, and reference screenshots from scene cameras.
    - `Record Behavior Trace`: Play Mode with `Time.captureDeltaTime = 1/60`, a scripted input file, and recording of selected objects' transforms and selected fields per frame → `*.trace.json` (`IxBehaviorTrace`).
  - `export_bundle.rs` merges exporter output into the `IxDocument` from the YAML importer. The YAML is primary; the exporter fills only declared gaps and never contradicts the YAML silently (conflicts are reported).
  - Pure C# logic in `Editor/Core` is unit-tested with EditMode tests during `just export-fixtures`. Its JSON output is schema-validated in CI (5.2).
- **Tests first**
  - `animator_controller_states_and_transitions_imported`: the Door controller has 2 states, 1 bool parameter, and transitions with conditions and duration.
  - `blend_tree_1d_imported`: a fixture.
  - `anim_clip_curves_resampled_match_unity_samples`: bobber clip poses at 5 timestamps match `oracle/anim_samples.json` within 1e-3.
  - `humanoid_clip_reported_needs_agent`.
  - `scriptable_object_from_yaml_imports_raw_fields`, and `scriptable_object_from_exporter_has_typed_fields`: LootTable entries have typed weights.
  - `terrain_from_exporter_becomes_heightfield_and_splat_material`: the Jolt heightfield collider exists, and the terrain bounds match the oracle.
  - `exporter_conflict_with_yaml_reported`.
  - `exporter_output_absent_still_imports_with_entries`: without the exporter, terrain and typed SO fields become `NeedsAgent` entries naming the exporter menu item.
  - `behavior_trace_fixture_parses_and_validates`.
  - Unity EditMode (run locally in `just export-fixtures`): `TraceRecorder_RecordsFixedStepFrames`, `JsonWriter_IsCanonical`, `OracleBounds_MatchRendererBounds`.
- **Implementation notes**
  - Lower terrain to chunked heightfield meshes (derived data), a Jolt `HeightFieldShape`, and the `terrain_splat4` material template added to `concordia-render` (a proposed addition). More than four layers is reported.
  - Animator mapping targets the M2 `concordia-anim` state machine **(refine)**.
  - The exporter uses only public UnityEditor APIs (`AssetDatabase`, `SerializedObject`, `TerrainData.GetHeights`, `EditorApplication`).
- **Done criteria:** the door animates in the engine with the oracle-sampled poses; the sample imports with and without the exporter output, with the expected report difference snapshotted.

### Phase 5.6: Unreal exporter plugin, bundle importer & experimental `.uasset` reader
- **Objective:** Our own UE editor plugin exports levels to an `.ixbundle`, and `concordia-import-unreal` turns that bundle into a playable scene. Separately, an opt-in experimental `.uasset` reader gives inventory without the plugin.
- **Deliverables**
  - **Plugin** (`tools/unreal-exporter/ConcordiaExporter`, UE 5.4+; MIT OR Apache-2.0, our code only, public APIs). Plugin dependencies are `PythonScriptPlugin`, `EditorScriptingUtilities`, `GLTFExporter`, and optionally `USDImporter`.
    - Python orchestration: walk the level's actors and components; export static and skeletal meshes, animation sequences and textures with the glTF exporter (GLB per asset; material baking on for materials the Rust rules can't map); textures as source PNG/TGA/EXR via `AssetExportTask`; SoundWaves as WAV.
    - Write `bundle.json`, `levels/<Level>.level.json` (actors with raw UE transforms, component data, and `coordinate_system: { handedness: left, up: Z, forward: X, meters_per_unit: 0.01 }`), `materials/*.json`, `blueprints/*.json` and `oracle/`.
    - Optional USD export of a level layer (`.usda`) for users who prefer USD, behind `--usd`.
    - C++ editor module, for what Python can't reach:
      - `DumpBlueprint(UBlueprint*)`: components from the Simple Construction Script, variables with types and defaults, graphs with nodes (class, member reference, pins with direction, type, default and links), and timelines with curves.
      - `DumpMaterialGraph(UMaterialInterface*)`: the expression list (class, relevant properties, input links, root property connections), material-instance parent chain and parameter overrides, and static switches.
      - Landscape heightmap and weightmap export, and a body-setup dump (simple collision boxes, spheres, capsules/sphyls and convex hulls; complex-as-simple flag).
      - `UEngineExportCommandlet` for headless `just export-fixtures`, and a PIE trace recorder (fixed 60 Hz, scripted input).
    - Content filter: `/Engine/**` and `/Script/**` assets are **never exported**. References to them are written as named references (for example `engine_ref:/Engine/BasicShapes/Cube`) and mapped to engine defaults by the importer with a report entry. Plugin content is exported only with an explicit flag.
  - **`concordia-import-unreal`:**
    - Bundle validation against the JSON Schema.
    - Actor → `IxNode`, with mapping for:
      - StaticMeshComponent, InstancedStaticMeshComponent/HISM (→ `InstancedMesh`), SkeletalMeshComponent
      - Directional, Point, Spot, Rect and Sky lights (units: lux, candela, lumens, nits; Rect is approximated)
      - CameraComponent/CineCameraComponent (filmback → FOV)
      - collision (simple shapes, complex-as-simple → `TriMesh`), simulate-physics bodies, physical materials, collision channels/profiles → layers
      - AudioComponent with a SoundWave (a SoundCue is reported, and its first wave is used if it is trivial)
    - Fog, post-process, sky atmosphere and volumetric clouds become report entries **(refine against M4 render features)**; post-process settings (bloom, exposure, grading, depth of field) map onto M16's camera settings once M16 lands (ADR-0018), as Godot's `WorldEnvironment` glow and adjustments will (M16 16.7).
  - **Material graph → PBR** (`material_graph.rs`), applied as ordered rules:
    1. material-instance parameters with recognized names on a known parent pattern;
    2. root inputs traced through `Constant*`, `VectorParameter`/`ScalarParameter`, `TextureSample`/`TextureSampleParameter2D` (+ `ComponentMask` → channel), `Multiply` by constant (→ factor), `TextureCoordinate` tiling (→ UV transform), `OneMinus` (→ invert);
    3. otherwise the glTF-exporter-baked textures with an `Approximated` entry;
    4. otherwise `IxFallback` plus `NeedsAgent`.
    UE normal maps (DirectX convention) get a green-invert `ChannelMap`.
  - **Landscape:** heightmap, scale and weight layers → `IxTerrain` (the same lowering as Unity terrain).
  - **Experimental `.uasset` reader** (cargo feature `experimental-uasset`, off by default, labelled experimental in the CLI as `concordia import unreal --experimental-uasset <Content dir>`).
    - Scope: uncooked editor packages from the UE versions listed in fixtures. Package summary (magic tag, file and licensee versions, custom versions), name map, import and export tables, asset-registry tags, and tagged-property reading for simple classes (material-instance parameters, actor transforms in `.umap` where unversioned) → `import.scan` inventory, dependency graph and license evidence.
    - **Clear limits:** no mesh or texture bulk data, no cooked/IoStore/`.pak`, and no version guessing (unknown versions return `UnsupportedVersion`). It never replaces the plugin path.
    - Sources: learn only from UAssetAPI (MIT, verified) and the Rust `unreal_asset` crate from AstroTechies/unrealmodding (MIT; evaluate it as a direct dependency first), plus hex observation of our own fixtures. CUE4Parse (Apache-2.0) is also an allowed reference per `docs/clean-room.md`; anything derived from it carries NOTICE attribution (consistency-pass decision). No Unreal source is read.
- **Tests first**
  - `bundle_rejects_schema_invalid_manifest`.
  - `bundle_level_actors_imported_with_stable_ids`.
  - `ue_transforms_normalized_cm_zup_to_engine`.
  - `imported_actor_world_bounds_match_unreal_oracle`: within 1 mm (the key conversion test).
  - `instanced_static_mesh_becomes_instanced_mesh_component`.
  - `ue_light_units_converted`: per light type and unit; rect light reported as approximated.
  - `cine_camera_filmback_to_fov`.
  - `simple_collision_shapes_mapped_from_body_setup`; `complex_as_simple_becomes_trimesh`.
  - `simulated_physics_body_mapped_with_physical_material`.
  - `collision_profile_maps_to_layers`.
  - `engine_content_reference_maps_to_default_and_reports`.
  - `sound_cue_reported_needs_agent`.
  - `material_instance_parameters_map_to_pbr` (snapshot); `material_graph_constant_and_texture_inputs_traced` (snapshot); `material_graph_component_mask_selects_channel`; `material_graph_multiply_constant_becomes_factor`; `complex_material_uses_baked_textures_and_reports_approximated`; `unmappable_material_falls_back_needs_agent`.
  - `ue_normal_map_green_inverted`.
  - `landscape_heightmap_imported_as_terrain_matching_oracle_bounds`.
  - `blueprint_dump_parsed_into_graph_model`: BP_Door has its nodes, pins, links and timeline.
  - `unreal_import_report_has_no_silent_drops`.
  - Python (CI): `test_engine_paths_never_exported`, `test_level_json_is_canonical`, `test_bundle_layout`.
  - Feature `experimental-uasset`:
    - `uasset_reads_package_summary_for_supported_versions`
    - `uasset_unknown_version_returns_unsupported_error`
    - `uasset_name_map_and_exports_match_bundle_inventory`: the cross-check against the plugin's bundle for the same assets.
    - `uasset_material_instance_params_match_bundle`
    - `uasset_reader_never_panics_on_fuzzed_input` (proptest/cargo-fuzz corpus seeded with the fixtures)
    - `uasset_feature_disabled_by_default`: the default build doesn't expose the CLI flag.
- **Implementation notes**
  - The plugin stays a thin "dumper"; all mapping logic lives in Rust, so it's TDD'd in CI. The plugin's pure-Python helpers are pytest-tested against a stub `unreal` module.
  - Exporter workflow for users: install the plugin into `<Project>/Plugins/`, then *Tools → Export to Engine*, or run the commandlet. The user's own Unreal editor does the export.
  - glTF over USD as the default asset carrier, because `concordia-import-gltf` is mature (M1) and the glTF exporter bakes complex materials. USD level layers are optional until an engine USD reader exists (open question).
  - References: Unreal docs for the glTF Exporter, USD Exporter, Python Editor Scripting, Commandlets, Landscape heightmap import/export, and Physical Lighting Units; UAssetAPI docs and source (MIT); `unreal_asset` (MIT).
- **Done criteria:** the sample bundle imports and renders with oracle bounds matching; the plugin's Python tests pass in CI; the experimental reader passes its tests behind the flag, and a CI job builds both with and without the feature.

### Phase 5.7: Logic translation tooling for agents
- **Objective:** Give the user's agents everything needed to translate C# and Blueprints into Rust, WASM or `.graph.ron` and prove the translation with tests, without the engine ever calling an LLM.
- **Deliverables**
  - `concordia-translate` crate (extracting the shared parts of M2's GDScript support **(refine)**):
    - `TranslationUnit { id, language, source_path, symbols, dependencies, usages (scene instances with field values), target: Rust | Wasm | Graph, status: Untranslated | InProgress | Translated | Verified, verification }`, persisted as `port/units/<id>.unit.ron` (text, diffable). Units can be mirrored to the Studio task board (`task.create`).
    - **C# front end:** `tree-sitter` with `tree-sitter-c-sharp` (MIT) → our stable, simplified `CsAst` JSON (types, members, statements, expressions, attributes) and a symbol summary:
      - classes deriving `MonoBehaviour`/`ScriptableObject`
      - serialized fields (`public`, `[SerializeField]`)
      - Unity messages (Awake, OnEnable, Start, Update, FixedUpdate, LateUpdate, OnDisable, OnDestroy, OnTriggerEnter/Exit, OnCollisionEnter/Exit and so on)
      - coroutines
      - Unity API call sites resolved through `using` directives
    - **Blueprint model:** from the 5.6 dump: events, functions, variables, the component tree, timelines, and nodes keyed by member reference.
    - **API map tables** (`maps/unity-api.map.ron`, `maps/unreal-k2.map.ron`; text, reviewable): `{ source, kind, wit_target, rust_target, graph_node, semantics, coordinate_note, confidence }`. Examples: `UnityEngine.Transform.position` → `concordia:game/transform.get-position` (note: space is already normalized by the importer); `Time.deltaTime` → the fixed-step dt; `KismetMathLibrary::Add_VectorVector` → `math.add_vec3`; `Actor::K2_SetActorLocation` → `transform.set_position`.
    - **Mechanical Blueprint skeleton:** for mapped nodes, a deterministic transliteration to `.graph.ron`. Unmapped nodes become `port.unmapped` placeholder nodes carrying the original node JSON, and the graph compiler reports them as errors until an agent replaces them. This is structure conversion, not logic conversion.
    - **Scaffold generator:**
      - For a C# unit targeting WASM: a `cargo component` guest crate skeleton with a component struct for the serialized fields (typed), lifecycle hook signatures wired to `concordia:game` exports with empty bodies, and a `README` listing the mapped API calls.
      - For any unit with a behavior trace: a replay test (`tests/replays/<unit>.replay.ron` + `tests/translation/<unit>.rs`) that replays the trace's input log and asserts the sampled values within the trace's tolerances via `assert.eval`.
    - **Trace converter:** `IxBehaviorTrace` → `.replay.ron` (input log at fixed step) plus an assertion list (frame, entity `IxId` → engine id, property, expected, tolerance).
  - **Engine API / MCP** (every input schema is reflected):
    - `translate.list` (units with status, filters)
    - `translate.inspect` (structure summary, or the AST of one symbol or method, paged to keep agent context small)
    - `translate.map` (look up source API symbols → targets, including "no mapping, see notes")
    - `translate.scaffold` (generate the target skeleton and tests; idempotent)
    - `translate.verify` (build and run the unit's tests and replay; returns pass/fail with per-assertion diffs)
    - `translate.mark` (set status with actor)
    - MCP tools `translate_list`, `translate_inspect`, `translate_map`, `translate_scaffold`, `translate_verify`, `translate_mark`
    - CLI `concordia translate <verb>`
  - **Skills** shipped in `studio/skills/` and compiled by `studio sync`: `port-unity-script`, `port-blueprint` (inspect → map → scaffold → implement → verify → mark, with the rule "never edit generated assertions to pass") and `review-import-report` (triage `NeedsAgent` entries into tasks).
  - The committed translations used by the gate: `examples/unity-sample-port/pickup_spinner/` (Rust → WASM component, translated by an agent through these tools and committed), and `examples/unreal-sample-port/bp_door.graph.ron`.
- **Tests first**
  - `csharp_monobehaviour_symbols_extracted`: PickupSpinner yields the class, 3 serialized fields with types, Update and OnTriggerEnter.
  - `csharp_ast_json_matches_snapshot`.
  - `csharp_unity_api_calls_resolved_via_usings`.
  - `csharp_coroutine_detected_and_flagged`.
  - `csharp_parse_errors_reported_not_fatal`.
  - `unity_api_map_targets_resolve_in_wit`: every `wit_target` exists in `wit/` world `concordia:game/gameplay`, so the map can't rot.
  - `k2_map_targets_resolve_in_graph_node_registry`: every `graph_node` exists in the `concordia-graph` registry.
  - `blueprint_skeleton_transliterates_mapped_nodes`: BP_Door's mapped nodes appear in the snapshot `.graph.ron`.
  - `unmapped_k2_node_becomes_placeholder_with_source_payload`.
  - `graph_with_placeholders_fails_compile_listing_them`.
  - `scaffold_wasm_guest_matches_snapshot`; `scaffold_is_idempotent`.
  - `trace_converts_to_replay_and_assertions_snapshot`.
  - `trace_entity_ids_map_through_import_ids`.
  - `translate_verify_reports_per_assertion_diffs`: a deliberately wrong translation fixture fails with a readable diff.
  - `translate_mark_records_actor_in_command_log`.
  - `translate_tools_need_no_api_key`: the MCP server runs every `translate_*` tool with the environment cleared of `*_API_KEY` variables.
  - `studio_sync_emits_porting_skills`: a snapshot of `.claude/skills/port-*`.
  - `committed_pickup_spinner_translation_passes_replay` (also asserted in the gate).
  - `committed_bp_door_graph_passes_replay`: BP_Door's trace replay (door yaw at sampled frames ± 0.5°).
- **Implementation notes**
  - Keep the AST JSON our own and stable (versioned with the interchange schema), not raw tree-sitter output, so agent skills and snapshots don't break when the grammar updates.
  - Traces from different physics engines diverge, so the sample behaviors are kinematic or trigger-driven, and assertions use tolerances and sampled frames (for example every 10th frame plus event frames), not every frame.
  - Coordinate normalization happens at import, so translated code works in engine space. The map's `coordinate_note` warns where source code hardcodes axes (for example `Vector3.forward`).
  - References: tree-sitter docs; the WIT/component model spec; Unity Scripting API docs (public) for semantics; Unreal Blueprint API reference (public docs) for K2 node semantics.
- **Done criteria:** an agent session in Claude Code (subscription, no key) uses only `translate_*`/`import_*` MCP tools and file edits to produce and verify the PickupSpinner translation; that translation and BP_Door's are committed with passing replays.

### Phase 5.8: License surfacing report & gate assembly
- **Objective:** Tell users where imported content probably came from and what license questions to check (never deciding), and assemble the executable M5 gate.
- **Deliverables**
  - `LicenseReport { schema_version, entries: Vec<LicenseEntry { asset (path/IxId), origin: UserDeclared | UnityAssetStore { package, publisher } | UnityPackage { name, version, license_file } | FabOrMarketplace { hint } | EpicSampleOrStarter | UnrealEngineContent | Unknown, evidence: Vec<Evidence { kind, detail, confidence: High | Medium | Low }>, implications: Vec<ImplicationRef> }> }`. It is written as `license-report.ron` plus a human-readable `license-report.md`, and is available through `import.licenses` / MCP `import_licenses`.
  - **Evidence sources (Unity):**
    - GUID match against the user's local Asset Store cache (`.unitypackage` archives under the platform's Asset Store cache folder; read-only, opt-in with `--scan-asset-store-cache`). Package GUIDs are preserved on import, so this is High confidence.
    - `Packages/manifest.json`/`packages-lock.json` (registry, git or local, plus license files in package folders when present).
    - Publisher-style folder names and LICENSE/README/"Third-Party Notices" files (Low/Medium).
  - **Evidence sources (Unreal):**
    - Package paths and asset-registry tags exported by the plugin, or read by the experimental reader.
    - `AssetImportData` source paths.
    - Megascans metadata.
    - Known Epic sample/starter path patterns.
    - `/Engine` references (always `UnrealEngineContent`: never exported, mapped to engine defaults).
    - Matches against the local Fab/Vault cache when the user opts in.
  - **User declarations:** `<project>/import/licenses.toml` maps paths or packages to the license the user states they hold. These are shown as `UserDeclared` and never validated.
  - **Implications table** (`crates/concordia-interchange/data/license-implications.ron`): neutral, link-backed questions per origin family, for example: "Fab Standard License content is generally usable across engines; content marked UE-Only, legacy Marketplace-licensed content and Epic sample content may be restricted to Unreal Engine. Check the listing and your Fab library." Every entry states that the report is not legal advice. **No field anywhere expresses allowed or forbidden.**
  - CLI/editor: `concordia import` prints a license summary and the report path. Import never blocks on license data; an optional `--require-license-ack` pauses until the user acknowledges.
  - Gate wiring: `tests/gates/m5_*.rs`, `tests/golden/m5/*.png`, `just gate M5`.
- **Tests first**
  - `asset_store_guid_match_is_high_confidence`: uses the synthetic cache fixture built from our own content.
  - `folder_heuristic_is_low_confidence`.
  - `upm_registry_package_listed_with_license_file`.
  - `user_declaration_overrides_display_but_keeps_evidence`.
  - `engine_content_reference_always_listed_as_unreal_engine_content`.
  - `epic_sample_path_pattern_flagged`.
  - `fab_cache_match_requires_opt_in`: no cache scan without the flag.
  - `license_report_schema_has_no_verdict_fields`: the reflected schema contains no field named or typed as a verdict (`allowed`, `permitted`, `legal`, `forbidden`, `ok`), and implications are questions or links only.
  - `license_report_matches_snapshot` (each sample).
  - `import_never_blocks_on_license_without_ack_flag`.
  - `cache_scan_is_read_only`: cache folder mtimes and hashes are unchanged.
- **Implementation notes**
  - `.unitypackage` is a gzip tar of `<guid>/{asset, asset.meta, pathname}`; read it with `flate2` and `tar` (MIT/Apache) and match on GUID plus content hash.
  - Cache paths differ by OS; keep them in config with defaults documented, and treat them as user data that is never uploaded or logged beyond the local report.
  - The license data is local only and never sent anywhere.
- **Done criteria:** both samples (with synthetic evidence fixtures) produce snapshot-matching reports, and the gate passes in CI on the macOS runner.

## Milestone gate
**Command:** `just gate M5`. It runs `cargo nextest run --profile gate -E 'binary_id(concordia-tests::integration) & test(/^m5_/)'` over `tests/gates/m5_*.rs` on the macOS (Metal) CI runner. No Unity or Unreal editor is needed: inputs are `examples/unity-sample/` (YAML project), `tests/fixtures/unity/unity-sample-export/`, `tests/fixtures/unreal/sample.ixbundle/` and the committed translations.

**What it asserts:**
1. `m5_unity_import.rs`
   - `unity_sample_imports_into_playable_scene`: through the Engine API (`import.run`, actor `agent:gate`) into a temp project, then `scene.open` Courtyard. The scene has an active camera, mapped renderers, colliders, bodies, lights and audio, and the PickupSpinner WASM component is attached. `sim.step` runs 600 fixed ticks (10 s at 60 Hz) with zero `error` entries in `log.tail`, no panics, all body transforms finite and above the kill plane, and identical world-state hashes across two runs.
   - `unity_sample_matches_golden_screenshots`: `capture.screenshot` from both scene cameras at tick 120, compared with `tests/golden/m5/unity_courtyard_{main,overview}.png` (FLIP mean ≤ 0.05, per-test tolerance file).
   - `unity_sample_unmapped_report_matches_snapshot`: `import-report.ron` equals the insta snapshot (including the deliberate custom-shader and custom-component entries).
   - `unity_import_is_deterministic`: two imports produce byte-identical output trees.
2. `m5_unreal_import.rs`: the same four assertions for `sample.ixbundle` (`unreal_courtyard_{main,overview}.png`), with BP_Door's committed `.graph.ron` compiled and attached.
3. `m5_translation.rs`: `translated_pickup_spinner_passes_replay_assertion` replays `tests/replays/m5/pickup_spinner.replay.ron` (generated from the Unity trace) in the imported scene. Sampled bob height and yaw match the Unity trace within tolerance, the pickup deactivates within ±2 frames of the traced frame, and the score equals 1.
4. `m5_licenses.rs`: `license_reports_match_snapshots_without_verdicts` covers both samples.

The gate passes only if all of these pass in CI. Goldens are refreshed with `just bless` only by deliberate review. Fidelity against the source editors is checked separately by the non-gating oracle tests: bounds within 1 mm (gating, in 5.4/5.6) and FLIP against the editor reference screenshots (logged only, for tracking).

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Unity YAML and prefab semantics vary by version (2021 → Unity 6: `SceneRoots`, removed/added GameObjects in modifications) | Per-version fixtures; a tolerant splitter; unknowns become report entries; the class-ID registry is data-driven |
| Axis and scale conversion errors (FBX model axes, Unity's model-space flip, UE cm/Z-up) | Oracle bounds exported by our own editor tooling are the ground truth, at 1 mm tolerance; basis-change property tests |
| Material fidelity is poor for custom shaders and complex UE graphs | Layered rules → baked textures → fallback, all reported with agent hints; goldens catch regressions |
| CI can't run the editors, so fixtures go stale | `fixtures.lock.ron` hash check fails CI when exporter sources change; `just export-fixtures` is documented and deterministic |
| Unreal plugin APIs change between UE versions | A thin C++ module, Python for the rest; a supported-version matrix; commandlet smoke run in `just export-fixtures` per installed version |
| Behavior traces diverge across physics engines | Kinematic/trigger-driven sample behaviors; sampled frames with tolerances; event-frame windows |
| `.uasset` format churn and legal ambiguity | Feature flag off by default; supported versions explicit; fuzzing; learn only from MIT sources; legal review before promotion |
| License detection false positives or negatives | Confidence levels, evidence listed, user declarations, and an explicit no-verdict schema test |
| Scope is large | Phases are independently shippable: Unity (5.3–5.5) can ship before Unreal (5.6); the uasset reader is optional |

**Particles (from M11's refinement, V11; approved by the author 2026-11-30; see M11 open question 12):** Godot 4's particle nodes (`GPUParticles3D`, `CPUParticles3D` and their `ParticleProcessMaterial`) map to `.vfx.ron` effects built from Sparx's built-in modules: emission shapes, initial velocity, gravity, damping, and colour and scale curves. Parameters with no module are reported in the port ledger as unmapped, never dropped silently. Niagara and Unity VFX Graph stay out of scope. Depends on M11.

## Open questions
1. **Unreal plugin distribution terms.** Our plugin is our own code against public APIs and is distributed as source under MIT OR Apache-2.0. We believe the UE EULA permits distributing such source plugins (many MIT plugins exist publicly), but we have not confirmed which EULA clauses govern plugins that link against engine modules, nor the separate terms for distribution on Fab. **Needs review before release** (as `docs/clean-room.md` already requires). Until then, distribute source only, no prebuilt binaries.
2. Committing the small `.uasset`/`.umap` files we authored for the Unreal sample and the uasset fixtures: we believe content we create is ours to license MIT, but this needs confirmation alongside question 1. The fallback is to commit only `build_sample.py` and the exported bundle, and keep uasset fixtures local (with those tests `#[ignore]` unless `CONCORDIA_UASSET_FIXTURES` is set).
3. Is the `.uasset` reader legally and ethically fine to ship by default eventually (reading the user's own files for interoperability)? It stays experimental until reviewed.
4. **CUE4Parse is Apache-2.0, not MIT.** Apache-2.0 is allowed by `docs/clean-room.md` and our licenses, but this milestone's brief limits uasset learning to MIT readers. **Resolved in the consistency pass:** CUE4Parse may serve as a reference, with NOTICE attribution for anything derived.
5. Unreal 6 support: target it once its plugin APIs are public; also decide the oldest supported UE 5 version (proposed 5.4).
6. Does the engine have a USD reader by M5 (for example the `openusd` Rust crate)? If not, USD level layers stay optional and glTF plus JSON is the only required path.
7. Does M0's prefab override model support property-path overrides on nested prefab children and removed components? If not, extend `concordia-scene` in 5.1 **(refine)**.
8. Engine coordinate convention and light units: confirm M0/M1 fixed right-handed +Y-up meters and physical light units.
9. Should a dedicated Studio role (`porter`) exist, or are the porting skills on the Gameplay Programmer role enough?
10. Should humanoid (muscle-space) retargeting be in M5, or later? *Note (2026-11-20, ADR-0016):* M12 adds rigs and IK but leaves retargeting out (its open question 13); a same-topology retarget can be written as a rig of constraints. M12 open question 15 also recommends mapping Godot 4's skeleton modifiers to rig units in the Godot importer.
11. *(From M2's open questions, 2026-11-21.)* Grid layers (walkability, terrain type, ground surface, ...) as base64 in `.data.ron`, or as PNG layers beside it (diffable images, editable in tools)?
12. *(From M2.)* Should the port project be its own private git repository (planned) or a private branch of the game repo?
13. *(From M2.)* Do probe scripts run with Godot's `--script` from outside the project reliably for everything we need (terrain sampling is pure; luma harnesses need a window)? Fallback: capture probe values once by hand and commit them to the port project.
14. *(From M2.)* Should the reference port's grid-to-polygon navmesh builder be ported verbatim as an alternative nav source, if Recast reachability ever disagrees with the grid oracle?

## ADRs to write
- ADR: Interchange schema v1, versioning and migration policy (JSON wire format and RON in-repo, generated JSON Schema for external exporters).
- ADR: Deterministic ids for imported entities (name-based UUID from the source id plus a project namespace, alongside UUIDv7 for natively created entities).
- ADR: Unreal exporter plugin (glTF-first bundle, Rust-side mapping, never exporting `/Engine` content, distribution and licensing terms).
- ADR: Experimental `.uasset` reader policy (scope, flag, allowed sources, review gate).
- ADR: Logic translation workflow (`concordia-translate`, translation units, API maps, trace-derived replay tests; the engine never calls an LLM).
- ADR: License surfacing policy (inform, never decide; no-verdict schema; local-only data).
- ADR: Sample projects and fixture regeneration (authored-by-us content, `fixtures.lock.ron`, `just export-fixtures`).

## Effort estimate
| Phase | Estimate |
|---|---|
| 5.1 Interchange v1 | 2 weeks |
| 5.2 Samples & fixture pipeline | 1.5 weeks (needs local Unity/UE installs) |
| 5.3 Unity reader | 1.5 weeks |
| 5.4 Unity scenes/prefabs/components/materials/models | 3 weeks |
| 5.5 Unity animation, exporter, traces | 2 weeks |
| 5.6 Unreal plugin + importer (+1 week uasset reader) | 4.5 weeks |
| 5.7 Translation tooling | 3 weeks |
| 5.8 License report + gate | 1.5 weeks |
| **Total** | **~19 weeks** (16–24), author plus agents; 5.3–5.5 and 5.6 can run in parallel after 5.2 |

## Proposed convention additions
- **Crate:** `concordia-translate` (M5, extracted from M2 GDScript support): translation units, C#/Blueprint front ends, API map tables, scaffolds, trace → replay conversion. It is used by `concordia-import-godot`, `-unity` and `-unreal`.
- **Engine API / MCP:** `import.scan`, `import.run`, `import.report`, `import.licenses` (MCP `import_scan`, `import_run`, `import_report`, `import_licenses`); `translate.list`, `translate.inspect`, `translate.map`, `translate.scaffold`, `translate.verify`, `translate.mark` (MCP `translate_*`). `asset.import` stays for single assets.
- **CLI:** `concordia import unity <dir>`, `concordia import unreal <bundle> [--experimental-uasset]`, `concordia translate <verb>`.
- **Files and extensions:**
  - `.ixbundle/` (exporter bundle directory: `bundle.json`, `levels/*.level.json`, `materials/*.json`, `blueprints/*.json`, `oracle/`, assets)
  - `*.trace.json` (behavior traces from source editors)
  - `import-report.ron`, `license-report.ron` + `license-report.md`
  - `port/units/<id>.unit.ron` (translation units)
  - `<project>/import/licenses.toml` (user license declarations)
  - `crates/concordia-interchange/schema/interchange-v1.schema.json`
  - `tests/fixtures/fixtures.lock.ron`
  - `crates/concordia-translate/maps/*.map.ron`
- **Ids:** imported entities use name-based (UUIDv5-style) ids derived from the source `IxId` and a project import namespace; this is an exception to "UUIDv7 everywhere" that keeps re-import deterministic.
- **just recipes:** `just export-fixtures [unity|unreal|blender|all]` (manual, local editors), `just test-tools` (pytest for `tools/unreal-exporter`).
- **Cargo feature:** `experimental-uasset` on `concordia-import-unreal`.
- **Render:** a `terrain_splat4` built-in material template in `concordia-render` for imported terrains and landscapes.
- **Unity package id:** `com.concordia.exporter`; **Unreal plugin name:** `ConcordiaExporter`. Both are renamed with the engine (ADR-0008).
- **Examples:** `examples/shared-sources/`, `examples/unity-sample/`, `examples/unreal-sample/`, `examples/unity-sample-port/`, `examples/unreal-sample-port/`.
