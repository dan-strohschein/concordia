# M24: Advanced Capabilities (morph targets, faces and lip sync, ragdolls, terrain, world partition, Gaussian splats)
Status: Planned (author decision, 2026-12-30; ADR-0560 Proposed) · Depends on: M1 (Jolt, glTF), M2 (animation, FBX, navigation), M4 (meshlets, virtual shadow maps, path tracer), M9 (Photon), M12 (rigs), M13 (animation graphs), M19 (the cook and the pack), M21 (`HeightField` colliders, level streaming), M22 (what a server owns) · Detail level: **Outline; refined at 24.0** · Estimated effort: ~20–28 weeks of work, less in calendar time because four streams run in parallel (rough until 24.0)

> Added on 2026-12-30 by the author's decision: six features the README's comparison table marks as planned, gathered into one milestone. ADR block 0560–0579. **Proposed to run before M25**, because M25a needs its faces. Morph targets and lip sync moved here from M25a (its 25a.5 and 25a.6).

## Goal & context
Close six gaps between Concordia and the large engines, each usable by an agent over MCP and each shown in one sample scene.

| Feature | What exists today | What is missing |
|---|---|---|
| Morph targets | glTF weight channels import (`ChannelPath::Weights`) | Sampling skips them; no mesh deltas, no GPU pass |
| Faces and lip sync | Aim and look-at rig units (M12) | Visemes, expressions, a lip-sync track |
| Ragdolls | Jolt bodies, skeletons, kinematic attachment (M21) | Joints of any kind; the shim wraps none |
| Terrain | `HeightField` colliders; imported landscapes become fixed chunks with up to four paint layers | A terrain asset, levels of detail, sculpting, painting |
| World partition | Scripts stream whole scenes in and out (ADR-0450), loaded in one step | Cells, automatic loading by distance, background loading, budgets |
| Gaussian splats | Nothing | Import, sorting, drawing, depth and lighting rules |

## Scope / Non-goals
**In scope:** the six features, their Engine API methods and MCP tools, importer mappings where a source engine has the same thing, packaging, and a sample.

**Not in scope** (these stay where they are)
- Motion matching, full-body IK and muscle-driven animation (backlog §12).
- Vehicles. The joints built here are a base for them (backlog §12).
- Foliage and water (backlog §12).
- Data layers and merged far-field meshes, HLOD (backlog §1).
- Training splats from photos. Users bring trained files.
- Dialogue lines, subtitles and the cinematic timeline (M25a).
- Any API-keyed service (rule zero).

## Crates & directories
**New** (names confirmed at 24.0)
- `crates/concordia-terrain`: the terrain asset, tiles, levels of detail and edits.
- `crates/concordia-partition`: cells, streaming sources and budgets.
- `crates/concordia-splat`: splat import, compression and sorting.

**Touched**
- `concordia-anim`, `concordia-assets`, `concordia-import-gltf`, `concordia-import-fbx`: morph weights and deltas.
- `concordia-render`, `concordia-pathtrace`, `concordia-photon`: morphs, terrain and splats.
- `jolt-sys`, `concordia-physics`: joints and ragdolls.
- `concordia-nav`: navmesh tiles that load with cells.
- `concordia-scene`, `concordia-api`, `concordia-mcp`, `concordia-package`: cells, tools and the cook.
- `concordia-interchange` and the Godot and Unreal importers: skeleton joints and terrain.

**Elsewhere:** `tests/gates/m24.rs`, `examples/m24-valley/` (the sample).

## How M24 is built and tested
The author's standing loop (2026-12-11): build each stream, then write its new tests and run them suite by suite, re-running only what failed. The full regression runs once, at the milestone's end.

**Streams.** Morphs → faces (A), ragdolls (B), terrain → world partition (C), splats (D). A, B, C and D can run at the same time in their own worktrees. A and D both touch the renderer, so the lead merges them in turn.

## Phases
### Phase 24.0: Refinement and ADRs
- **Deliverables:** refined steps, answers to the open questions, ADR-0560 confirmed, budgets for each feature on both reference machines.
- **Done criteria:** the author approves the refined plan.

### Phase 24.1: Morph targets (was 25a.5)
- **Objective:** shape keys play, render and path-trace.
- **Deliverables:**
  - Position, normal and tangent deltas in the mesh artifact, from glTF and FBX.
  - Weights sampled in `concordia-anim/src/clip.rs`, which skips them today, and blended in animation graphs.
  - A `MorphWeights` component, which scripts can set.
  - GPU deltas applied before skinning, with motion vectors, beside `concordia-render/src/skinning.rs`.
  - The same result in the CPU skinning reference and the path tracer.
- **Tests:** CPU and GPU agree on a morphed cube; golden stills of a face at three weights; imported weight channels sampled.
- **Done criteria:** a glTF face with shape keys animates in the viewport and in a reference render.

### Phase 24.2: Faces and lip sync (was 25a.6)
- **Objective:** faces that speak and emote, in play as well as in cinematics.
- **Deliverables:**
  - The engine's **viseme set**, from public phoneme→viseme research, and a face map from visemes and expressions to a model's shape keys.
  - A viseme track asset, eye look-at (M12's units) and blinks.
  - `face.lipsync` builds the track offline from a line's audio and text. Better aligners are opt-in plugins.
  - `face.*` tools. M25a's dialogue lines and cinematics play these tracks.
- **Tests:** the same track every time for a fixture line; the face map checked against the model's shape keys.
- **Done criteria:** a fixture line plays with readable lip sync, judged by the author on a still strip.

### Phase 24.3: Joints
- **Objective:** connect two bodies.
- **Deliverables:**
  - Fixed, point, hinge, cone, swing-twist and six-axis joints through `jolt-sys`, with limits, motors and an optional breaking force.
  - A `Joint` component, debug drawing, and script access.
  - Godot's 3D joints and Unreal's physics constraints mapped.
- **Tests:** each joint holds its limits under load; a motor reaches its target; a breaking joint breaks once and raises a signal; two runs give the same hashes.
- **Done criteria:** a hinged door and a hanging chain work in play.

### Phase 24.4: Ragdolls
- **Objective:** a character goes limp and can get up again.
- **Deliverables:**
  - A `.ragdoll.ron` asset (bodies, joints and limits per bone), and `ragdoll.generate`, which drafts one from a skinned mesh.
  - Three states: animated, limp, and **powered** (motors pull toward the animation). Any bone chain can be in its own state, for hit reactions.
  - Going limp keeps the pose and speed of the moment. Getting up blends from the ragdoll's pose into a clip.
  - Sleep and a cap on how many are active, for crowds of dead enemies.
  - Multiplayer: ragdolls are cosmetic on each client; the server owns only the character's position.
  - Godot's physical bones and Unreal's physics assets mapped.
- **Tests:** no jump on the first limp tick; limits hold after a hard hit; the same run gives the same hashes; the cap holds.
- **Done criteria:** a character in the sample is knocked down, settles and gets up.

### Phase 24.5: Terrain
- **Objective:** large sculpted ground.
- **Deliverables:**
  - A tiled terrain asset: small text settings, with heights and layer weights as source images. A canonical text heightmap would be too large to diff.
  - Levels of detail by distance with no cracks between tiles.
  - Paint layers through the existing material system, more than today's four.
  - Colliders and navmesh from the same data, tile by tile; holes for caves.
  - Shadows, Photon, decals and the path tracer all see it.
  - `terrain.*` tools (create, sculpt, paint, import a heightmap), each stroke one undo step with its `Actor`. Editor brushes are clients of those tools.
  - Imported Unreal landscapes and raw heightmaps become this asset.
- **Tests:** no cracks at any level boundary; collider and drawn ground agree within a bound; an edit rebuilds only the tiles it touched; undo restores them exactly.
- **Done criteria:** an agent makes a valley over MCP, and a character walks across it.

### Phase 24.6: World partition
- **Objective:** worlds larger than memory, with no loading screens.
- **Deliverables:**
  - A partitioned scene: entities sorted into grid cells by position, one text file per cell, with always-loaded entities apart.
  - **Streaming sources** (players, cameras, scripts) that load cells by distance. Memory and per-frame time budgets decide the order.
  - Loading in the background, with cells added over several ticks. This extends today's level streaming (ADR-0450), and does not add a second path.
  - Terrain tiles, physics bodies and navmesh tiles that arrive with their cell.
  - Rules for references across cells, for changed or spawned entities in an unloaded cell, and for save games.
  - The server loads the cells every player needs; a client loads its own.
  - `partition.*` tools and an editor view of the cells. The cook lays out packs by cell.
- **Tests:** a scripted flight loads and unloads the expected cells; budgets hold; a changed entity survives an unload; a replay gives the same hashes whatever the disk speed.
- **Done criteria:** the sample is crossed end to end with no hitch above the budget set at 24.0.

### Phase 24.7: Gaussian splats
- **Objective:** captured real-world scenery beside ordinary meshes.
- **Deliverables:**
  - Import of trained `.ply` files, and of a compressed format chosen at 24.0, into a chunked artifact.
  - A GPU sort and draw on Metal and Vulkan, reusing Sparx's sorting where it fits.
  - Correct hiding between splats and meshes, and a stable image under temporal anti-aliasing.
  - A `SplatCloud` component with a crop box, tint and exposure.
  - A stated lighting rule: splats carry their captured light. They are not relit. Optional simple proxy geometry gives them collision, shadows and a place in Photon.
  - `splat.*` tools: import, crop and stats.
- **Tests:** the sort matches a CPU reference; a small cloud matches a CPU-drawn image; a mesh passes in front of and behind a cloud correctly.
- **Done criteria:** a captured backdrop sits in the sample at the budget set at 24.0.

### Phase 24.8: Gate, docs and close-out
- **Deliverables:** the gate, guides for each feature, Studio role scopes for the new tools (within ADR-0073's budgets), the README's comparison rows ticked, the full regression.

## Milestone gate
`tests/gates/m24.rs` (`just gate M24`), on `examples/m24-valley/`:
1. The player crosses a partitioned terrain; cells load and unload within budget.
2. A character's face plays a spoken line through morph targets.
3. A character is knocked into a ragdoll, settles, and gets up.
4. A splat backdrop draws with meshes in front of it and behind it.
5. Golden stills at fixed points on Metal and Vulkan.
6. The replay gives the same hashes twice, and the packaged build plays the same replay.

## Risks & mitigations
| Risk | Mitigation |
|---|---|
| Six features make a long milestone | Independent streams, each merged when ready; M25 needs only 24.1 and 24.2 |
| Background loading breaks deterministic replay | Cells join the world on a recorded tick, never "when the disk is ready" |
| Large worlds lose position precision | Decide the supported size at 24.0 (open question 2) |
| Splats cost too much on the dev Mac | A splat budget with levels of detail; measure early in 24.7 |
| Splat reference code has a non-commercial licence | Work from the papers only, and record it in the crate's `AGENTS.md` (clean-room rule) |
| Lip sync without a trained aligner looks poor | Tracks stay editable; opt-in aligner plugins; judged on still strips |

## Open questions (for 24.0)
1. **One milestone or lettered parts?** Splitting M24 as M23 and M25 are gives each part its own gate. I recommend M24a characters (24.1–24.4), M24b worlds (24.5–24.6) and M24c splats (24.7).
2. **How large a world?** Up to a few kilometres works with today's positions. Beyond that needs large-world coordinates (backlog §1), which touch every crate. I recommend a few kilometres first.
3. **HLOD:** without it, unloaded cells are simply absent in the distance. I recommend terrain's far levels only, then deciding from the sample.
4. **Lip sync without audio** (a scratch line from text only; moved from M25a): timing from the text's word rate. I recommend yes.
5. **Which compressed splat format?** Survey licences and the state of the glTF extension at 24.0.

## ADRs to write (block 0560–0579)
- **0560:** the milestone and its boundaries (written, Proposed).
- **0561:** morph targets. **0562:** the viseme set and face map (M25a had pencilled in 0524, since taken by M21).
- **0563:** joints and ragdolls. **0564:** terrain. **0565:** world partition. **0566:** Gaussian splats.

## Effort estimate
| Phase | Estimate |
|---|---|
| 24.0 Refinement | 2–3 days |
| 24.1 Morph targets | 3–4 days |
| 24.2 Faces and lip sync | 4–6 days |
| 24.3 Joints | 1–2 weeks |
| 24.4 Ragdolls | 2–3 weeks |
| 24.5 Terrain | 5–7 weeks |
| 24.6 World partition | 5–7 weeks |
| 24.7 Gaussian splats | 3–4 weeks |
| 24.8 Gate and close-out | 1–2 weeks |

24.1 and 24.2 keep M25a's estimates. The rest are first guesses for 24.0 to replace.

## As built
(Filled in as each step lands.)

## References (clean room)
- glTF 2.0 specification: morph targets.
- Public phoneme→viseme research (cited in ADR-0562 when written).
- Jolt Physics documentation (MIT): constraints and ragdolls.
- Losasso and Hoppe, "Geometry Clipmaps" (SIGGRAPH 2004); Strugar, "Continuous Distance-Dependent Level of Detail for Rendering Heightmaps" (2009).
- Kerbl et al., "3D Gaussian Splatting for Real-Time Radiance Field Rendering" (SIGGRAPH 2023): the paper only, not its code.
- Epic's and Godot's public user documentation, for behaviour and vocabulary.
