# Later backlog
Status: Backlog · Depends on: varies per item · Detail level: Backlog (one entry per item) · Estimated effort: not estimated

Work that is deliberately outside M-1…M5 but that the design must not block. Each item gives a short rationale and the **earliest milestone it could start after**. "Start after" is a floor, not a schedule. When an item is picked up, it gets its own plan in `plans/` using the milestone template in `plans/README.md`, and an ADR if it changes `docs/design.md`.

Rules that still apply to everything here: subscription-first (no item may *require* an LLM API key), clean room, TDD with an executable gate, text as source of truth, every mutation through `concordia-command` with an `Actor`.


> **Evolve (M6):** items below described as "optional plugin crates" (Steamworks, MetalFX/DLSS, relays, local-model providers) ship as Evolve plugins once M6 lands.

## Urgent bugs (fix before the next port attempt)
*Planned in [M21](M21-port-gaps.md) 21.1–21.3 (2026-12-09).*
Found on 2026-12-08 by a whole-project `concordia import godot` of the reference port (details in `private/`). Each one stops a real Godot project from importing at all.
- **A `.gltf` with an external buffer fails to import.** A text `.gltf` whose data is in a separate file (`"uri": "buffer.bin"`) is copied into `.concordia/import-staging/` without its buffer, so the asset import fails with "No such file or directory". The fix is to stage every file a `.gltf` references (buffers and images, by relative URI). Test: a fixture `.gltf` with an external `.bin` and an external texture imports.
- **A nested Godot project collides with the real one.** A second `project.godot` deeper in the tree (for example a vendored godot-cpp checkout's `test/project/`) is imported as part of the outer project. Its `main.tscn` maps to the same `scenes/main.scene.ron` as the game's own `Main.tscn`, and the import aborts with "changed since it was read". The fix:
  - skip any folder holding its own `project.godot` (and folders with a `.gdignore`, as Godot does), reported as `Info`;
  - make two sources that map to one output path a clear error naming both, never a document conflict.
- **One failing asset aborts the whole import without a report.** Keeping the import all-or-nothing is right, but it must still write `import-report.ron` with the failure as a `Blocked` entry (and everything scanned before it), so the user sees every problem in one run instead of one per attempt.

## 0. Plugins
- **Evolve plugin registry** (after M6). Public index of plugins with signing, yanking, version search and license metadata; `concordia plugin add <id>` resolves through it. Needs ADR-0141 trust rules.
- **Evolve editor panels and render passes** (deferred from M6 6.0, D1, 2026-12-05). Editor panels come after M18 reworks the shell. There is no panel registry today, and `WorkspaceTab` is a closed union, so the recommended design is an isolated iframe with a postMessage capability bridge. Render passes need a public pass hook in `concordia-render`, whose frame graph is private today. Both names are reserved in `evolve.toml` and refused with a pointer here (ADR-0140).
- **Binary native plugin distribution** (after M6). Prebuilt plugins per platform, signed; needs a stable native ABI story beyond M2's C-ABI vtable.
## 1. Large worlds and streaming
- ~~**World partition and cell streaming**~~ (planned as [M24b](M24b-worlds.md) 24b.2, 2026-12-30). Split scenes into spatial cells streamed by distance and budget; `.scene.ron` gains cell references. Needs the asset DDC (M1) and M4's meshlet culling plus meshlet LODs (ADR-0100, M4 phase 4.5) to be worth doing at scale.
- **Large-world coordinates** (after M1). f64 world positions with camera-relative rendering or origin rebasing; decide early because it touches `concordia-core` math types and the scene format.
- ~~**HLOD and proxy-mesh generation**~~ (in M24b 24b.2, 2026-12-30). Automatic merged far-field proxies per cell, cached in `.concordia/ddc`; builds on meshoptimizer simplification and M4's meshlets (phase 4.5 starts it).
- ~~**Streaming-aware physics and navigation**~~ (in M24b 24b.2, 2026-12-30). Jolt bodies and Recast tiles load/unload with cells; navmesh tiles stitched across cell borders.
- **Data layers** (after M3). Toggleable scene layers (e.g. quest states, seasons) as text, scriptable over the Engine API.
- **Procedural zone pipeline at scale** (after M2). the reference port's procedural zones/biomes as a first real large-world consumer.

## 2. Multiplayer and replication
> Replication, prediction, dedicated servers, QUIC transport and the network test harness moved into **M22** (author decision, 2026-12-12; ADR-0460). What remains here comes after it.

- **Player-hosted (listen) servers** (after M22). One player's game is the server; needs NAT traversal or a relay.
- **Linux ARM64 and Windows dedicated servers** (after M22).
- **The 100-bot scale soak, built** (after M22, once the rest of the engine is complete; M22 writes its test plan in `docs/networking/scale-test-plan.md`).
- **Accounts, matchmaking, lobbies and anti-cheat** as optional plugins (after M22).
- ~~**Replication model on top of the ECS and command log**~~ (in M22; after M3). Reflected components (`concordia-reflect`) declare replication; the command log is the natural unit for authoritative updates.
- ~~**Client prediction and rollback**~~ (in M22; after M3). The fixed-step deterministic loop (M0) and replay (M3) make rollback netcode feasible; determinism tests extend across machines.
- ~~**Dedicated headless server builds**~~ (in M22; after M0). The engine already runs headless; package a server target without renderer crates.
- ~~**Transport**~~ (in M22; after M3). QUIC (e.g. `quinn`, MIT/Apache) for reliable/unreliable channels; platform relay (Steam Networking) as an optional plugin.
- ~~**Network test harness**~~ (in M22; after M3). Multiple headless instances in one test with simulated latency/loss, asserted through `replay.run` and `assert.eval`.

## 3. Platforms: D3D12 and consoles
- **Windows on Vulkan** ships with M19 (author decision, 2026-12-11): the engine builds on Windows and renders with the existing Vulkan backend; CI only, with software Vulkan, until the engine reaches Unreal parity.
- **D3D12 RHI backend** (after M1; realistically after M4 when the RHI is stable). `concordia-rhi-d3d12` behind the existing RHI traits; Windows parity tested with golden images.
- **Vulkan backend maturity and Linux/Windows parity** (after M1). `concordia-rhi-vulkan` is M1 stretch / M2; parity CI on Linux and Windows runners with GPU.
- **Console support via a private NDA layer** (after M4). Platform code lives in separate private repositories that implement public platform/RHI traits; nothing NDA-covered ever enters the open repo. Needs a stable platform boundary and governance (section 8).

## 4. Mobile and XR
- **iOS / iPadOS** (after M1). Metal backend reuse; needs touch input in `concordia-input`, mobile-tier render paths, app packaging.
- **Android** (after the Vulkan backend). Vulkan RHI plus Android activity glue; thermal and memory budgets drive a mobile render profile.
- **OpenXR** (after M4). Stereo rendering in the render graph, XR input actions; Vision Pro via visionOS APIs as a separate investigation.

## 5. AA team workflows
- **Multi-user editing** (after M3). Several editors and agents share one session over the Engine API; the command log with actor attribution becomes the sync stream; conflict handling via locks or CRDT/OT on canonical text scenes.
- **Scene diff and merge tooling** (after M0). A git merge driver and semantic diff for `.scene.ron`/`.prefab.ron` using stable UUIDv7 ids, so text-first scenes merge cleanly.
- **Large binary assets: Git LFS** (after M1). LFS rules for `.glb`, `.png`, `.wav` etc.; the importer and DDC must work with LFS pointers and partial checkouts.
- **Perforce (Helix Core) integration** (after M3). Checkout/lock hooks for the editor and agents; many AA studios require it.
- **Shared derived-data cache and build farm** (after M1). Remote content-addressed DDC so teams and CI don't re-import or recompile shaders.
- **Review and approval workflows** (after M3). Studio approval gates extended to human reviewers in a team, with per-folder ownership.

## 6. Localization and accessibility
- **String tables and localization pipeline** (after M2). Text-based string tables, ICU MessageFormat via `icu4x` (Unicode-3.0 license), pseudo-localization for testing, agent-assisted translation through the user's harness.
- **Text shaping, bidi and font fallback** (after M2). `concordia-ui` text via `cosmic-text`/`rustybuzz` (MIT/Apache) for RTL and complex scripts.
- **In-game accessibility** (after M2). Subtitles and captions, full input remapping, colorblind modes, scalable UI, reduced motion; expose as engine settings with tests.
- **Floating editor tabs** (after M18). Drag a viewport tab (a graph, the task board) out into its own window, for example on a second monitor; ADR-0381 left it out of M18 to keep the first pass small. Needs a second Tauri webview window per floating tab, each an Engine API client.
- **Editor accessibility** (after M1). Keyboard navigation and screen-reader support in the React UI; native viewport described via AccessKit where applicable.

## 7. Agent Studio: harnesses and runners
- **Adapters for other MCP-capable harnesses** (after M3). `studio sync` targets beyond Claude Code (e.g. Codex CLI, Gemini CLI, Cursor, opencode) from the same role configs; root `AGENTS.md` is already harness-neutral.
- **Optional direct-API runner** (after M3). Opt-in plugin that orchestrates roles with the user's own API key or a local model; never required, never default (ADR-0002).
- **Local-model provider plugins for generated content** (after M3). `concordia-gen` providers for local image/3D/audio models, opt-in.
- **Studio analytics** (after M3). Per-role throughput, review rejection rates, budget use, visualized in the editor's Studio panel.
- **Embedded terminal in the editor** (author request, M3 phase 3.8, ADR-0083). A full, multi-color terminal inside the editor (a PTY in the shell plus a terminal view in the page), so the Director's interactive session runs in the editor instead of an external terminal app. 3.8 opens Terminal (or the user's choice) on a `.command` file.
- **Live budget usage in the Studio panel** (ADR-0083). `studio.status` reports only the team's limits; per-task call and mutation counts live in `concordia mcp`'s memory. Move the counters into the engine (or the Studio journal) and show usage beside the limits.

## 8. Name and governance
- **Engine rename** (after M3, before the first public release). Pick a name, check trademarks and crate/domain availability, then do the mechanical rename from ADR-0008 (`concordia-` prefix, `concordia` binary, `concordia:game` WIT package, `concordia.toml`).
- **Foundation governance** (once there are outside maintainers). Choose a home (e.g. an existing open-source foundation or fiscal host), write a charter, maintainers file, RFC process, code of conduct and security policy.
- **Public release readiness** (after M3). Contributor docs, issue templates, security disclosure process, Unreal plugin-terms review for `tools/unreal-exporter` (see `docs/clean-room.md`).

## 9. Tool integrations from the author's ecosystem
- **sound-catalog export target** (after M2). Add an "concordia" exporter to the Swift sound-catalog app: copies audio and writes `<file>.import.ron` sidecars with stable asset ids and catalog metadata, consumed by `concordia-assets` / `concordia-audio`.
- **Level-editor equivalent** (after M2). Replace the reference port's Godot level-editor plugin (grid painting of navmesh levels) with an editor panel over the Engine API plus an importer for its level resources; agents can paint levels through the same API.
- **Blender bridge** (after M1). A Blender add-on (Python; GPL-licensed add-on code stays a separate optional tool per the clean-room policy) or MCP-driven workflow to export straight into a project with sidecars.

## 10. Performance and profiling tools
- **CPU profiling** (after M0). `tracing` spans exported to Tracy (`tracing-tracy`) and Chrome trace JSON; `profile.capture` Engine API method so agents can read profiles.
- **GPU profiling** (after M1). Timestamp queries per render-graph pass, Metal frame-capture hooks, per-pass budgets shown in the editor.
- **Memory profiling** (after M1). Allocation tracking per subsystem and asset; leak checks in CI for headless runs.
- **Performance regression CI** (after M1). Benchmarks (`criterion` or `divan`) and frame-time captures of reference scenes, with thresholds; agents get structured reports when a change regresses.
- **Lit-scene cost at scale in the editor** (after M1; author priority: large scenes must not destroy performance). The M1 gate scene (16 point lights, an HDRI sky, materials) drops the 10k-entity browser-style orbit from 107 to 92 fps median (CPU p50 1.49 → 1.90 ms, GPU p50 4.44 → 4.88 ms, about twice the missed 120 Hz refreshes; measured 2026-11-19, see the M1 plan, 1.16 As built). Profile where the time goes (light culling, the shadow and IBL passes, CPU extraction per frame), set a budget for a large lit scene and add it to the bench and perf CI.

- ~~**Fewer test binaries**~~ (closed 2026-11-27, `m4/disk-trim`): `concordia-tests`, `concordia-app` and `concordia-mcp` each build one `integration` test binary (only `bless_reference` stays separate); `concordia-render`'s 39 and the other crates' are still to fold.

## 11. Packaging and shipping
- ~~**Cooking and packaging**~~ (moved to M19, "Ship it", by the author's decision, 2026-12-06; ADR-0400). `concordia package`: cook assets from the DDC into platform packs, strip editor-only data, produce a runnable build per platform.
- **Steam distribution** (after the packaging item). Steamworks (achievements, cloud saves, overlay, depots) as an optional plugin crate, because the SDK is proprietary and must not be a core dependency; SteamPipe upload scripts.
- **Code signing and notarization** (after the packaging item). macOS notarization, Windows signing, reproducible build manifests.
- **Cross-compiled packaging** (after M19). Package for macOS, Linux and Windows from one machine; M19 packages on each platform's own CI runner instead.
- **A real-GPU Windows check** (after M19, once the engine reaches Unreal parity; author decision, 2026-12-11). M19 tests Windows on CI with software Vulkan only.
- **Crash reporting** (after the packaging item). Minidumps plus symbol upload; backend pluggable and opt-in.
- **Mod packaging** (after M2). WASM components plus content packs, sandboxed by the M2 scripting host; mod manifests as text.

Left by M19's close (2026-12-29):
- **Quality 1 shimmers on a Mac.** Its light probes don't take turns, so they keep the adaptive blend that took ray noise for real changes; low quality's fix (`GI_NEAREST_LIGHT`, even averaging) should reach it.
- **Even frame pacing on Vulkan.** `Present::min_display` does nothing there, so a Linux game between 60 and 120 fps on a fast screen shows uneven frames. Look at `VK_EXT_present_timing`.
- **The inspector's 500 ms budget on GitHub's Mac.** `agent_edit_appears_live_in_inspector` fails there and on `main`; M18's plan logged it first.
- **The forward key's stopwatch test on GitHub's Linux runner** (`the_per_draw_key_costs_what_the_flags_did`): it failed there on `main` before M19's close (2026-12-28) and still does, at about three times the old key's time. Inlining the depth helpers took it from 2.4 to 1.7 ms on the reference PC, inside its limit; the runner didn't follow.
- **The full Mac gate on GitHub's virtual Mac is red, on `main` too.** On M19's branch (654a2a88, 2026-12-29) 7,913 of 8,013 passed and 100 did not; `main` had 121 on 2026-12-28, and 85 are the same tests. The largest group is Metal failing to compile the path tracer ("Compilation failed", about 40 times in each run, not always in the same tests); others are missing GPU timings, pictures that differ and timeouts. 14 failed only on the branch: 10 of them the path tracer, 2 timeouts, a GPU timeout, and one to look at on a real Mac: `gpu_matches_cpu_with_painted_backstop_stiffness_and_damping`, 1.4% over its bound. Give these tests a real Mac, or a profile like `no-gpu`.

## 12. Rendering and simulation beyond M4
- **GPU texture bake from Slang shaders** (deferred from M3 3.7b, my recommendation under the author's standing approval). `concordia-gen`'s textures are CPU noise and patterns, deterministic on every platform. A shader bake (an offscreen compute pass through the RHI and `slangc`, golden-tested with FLIP) would tie a content tool to the GPU and the Slang toolchain. Revisit when a role needs procedural materials baked to images.
- **Replay: restore mid-stream** (author decision R2 in the M3 refinement, 2026-11-23). M3's replays start every run at tick 0 and keep only component stills for diffs. Restoring needs every module that keeps play state outside the world (the Detour crowd's C++ state among them) to save and restore it. Revisit with M7's long sessions, as part of the author's planned full record and replay test system ("a Playwright for games").
- **Replay: raw device events behind a flag** (ADR-0072; deferred by the M3 refinement). Action-level input survives rebinding, and nothing consumes raw events yet.
- **Hardware ray tracing and a reference path tracer** (after M4). Ground truth for golden images and GI validation.
- **Upscaling and frame generation** (after M4). FSR (MIT) in core; MetalFX and DLSS as optional platform plugins.
- **Foliage and water** (after M24). Each a separate plan; both build on M24b's terrain (24b.1). Terrain itself is planned there, and volumetric fog is done.
- **Terrain brushes in the editor** (author, 2026-12-30; after M24). Sculpt and paint the ground by hand in the viewport. M24's terrain is a text list of steps (ADR-0565); a brush would write a height or paint image that one more step reads. About 1–1.5 weeks on top of 24b.1.
- **Real ragdolls** (author, 2026-12-30; after M24). M24's ragdolls only look right (ADR-0564). Let a game mark one as real, so that it can block, be hit, be carried and push gameplay props. It would live in the game's physics, and the server would send each part's pose. About a week on top of 24a.4.
- **Vehicles** (after M24). Wheeled vehicles over Jolt, on M24a's joints (24a.3).
- **Motion matching, full-body IK, physics-based animation** (after M2, realistically after M4). Extends `concordia-anim`. *Note (2026-11-20, ADR-0016):* M12 brings the rig runtime and limb IK (two-bone, FABRIK, CCD); full-body IK would extend `concordia-rig`.
- **Rig follow-ups** (after M12). Retargeting between skeletons (now planned in M25a 25a.8), stateful units (springs, secondary motion), WASM rig units, a visual rig view in M4's graph panel, and a timeline or dope-sheet panel (M12 open questions 1, 9, 12–14).
- **Control clips blended inside animation graphs** (after M13's `.animgraph.ron` version 2; M12 R18, 2026-12-02). M12 plays control clips through a rig-side `RigClipPlayer` and layers rigs after `anim.sample`; a graph clip node that samples control channels (blending them with bone clips in one tree) waits until M13 has changed the format, so it changes once. *M13 refinement (2026-12-03):* version 2 reserves no clip-node variant; M13 13.6a re-assesses this row once version 2 has landed. *Re-assessed in M13 13.6a (2026-12-03):* still open, and M13 did not make it harder. What version 2 changed: a top-level `version` with an in-memory migration from older text (ADR-0281), `deny_unknown_fields` on every node, and new fields and one new node (`TimeSeek`) added the same way; `Clip` is unchanged (one `AssetRef` bound by bone name). So a control-channel clip node is a new `AnimNode` variant (or a `Clip` field) refused in older text, exactly as `TimeSeek` is, with no format break; it needs no version 3 unless an existing field's meaning changes. Meanwhile a rigged `.clip.ron` imports as baked bone `ClipData` through the rig's `ClipBaker`, so a graph `Clip` node can already play it; what stays open is blending control channels *before* the rig solves (graph-side channel poses, then one `rig.solve`), which needs `concordia-anim` to carry channel values beside `Pose` without depending on `concordia-rig`.
- **Godot `AnimationTree` nodes M13 left out** *(M5 5.5 reports them as unmapped)* (M13 refinement OQ2, 2026-12-03; after M13). M13 took `TimeSeek` (13.7); these stay out until a port or import needs them, and M5's AnimationTree import reports them unmapped: blend spaces (`AnimationNodeBlendSpace1D`, `AnimationNodeBlendSpace2D`); `Add2`, `Add3` and `Sub2` (M13's additive op, `Pose::add_offset`, and `OneShot.mix: Add` are the base for them); `Sync` (Godot's `sync` on blend nodes; graphs always advance every blend input); end states; nested and grouped state machine types (`STATE_MACHINE_TYPE_NESTED`, `STATE_MACHINE_TYPE_GROUPED`); and the playback calls `start`, `stop` and `next` (graphs are steered by parameters, triggers and `travel` through `component.patch` with `"world": "play"`). If the author's class counts from the port show one in use, it becomes an M13-style step (format field or node with a version 2 migration rule, oracle case, docs).
- ~~**Cinematic sequencer** (after M12).~~ Planned as M25 (2026-12-08): [M25a](M25a-cinematics-engine.md) (engine), [M25b](M25b-script-room.md) (script room and timeline view), [M25c](M25c-cinematics-crew.md) (crew) and [M25d](M25d-first-film.md) (first film).
- **Web export via WebGPU** (after M1). Investigate a `wgpu`-style backend or WebGPU RHI for browser demos; WASM host already exists.
- **Jolt GPU strand hair** (after M8). Wrap Jolt's Cosserat-rod hair (v5.6, work in progress upstream) once stable, bridging its compute interface to `concordia-rhi`.
- **Flesh, muscles and panel-sewn garments** (after M8). Volumetric soft tissue and 2D-pattern garment authoring.
- **Networked destruction** (with multiplayer). Replicate breaks and debris.
- **Asynchronous browser-viewport captures** (after M1). `capture.screenshot` renders and reads back on the engine thread, so in the browser path the editor's other calls wait behind viewport frames (seconds each on a virtual GPU). Queue the readback on the render thread and reply when it lands, as `viewport.present` already does.
- **GPU-decided draw counts** (author note, M4 4.3a, 2026-11-25; after M4 4.4). 4.3a's indirect draws are one draw each, and the CPU decides how many to issue; the GPU decides only each draw's size. GPU-driven rendering eventually needs the GPU to decide the number of draws too: count-buffer draws on Vulkan (`vkCmdDrawIndirectCount`, core since 1.2) and indirect command buffers on Metal (`MTLIndirectCommandBuffer`), behind one RHI command. Not needed in 4.4 (author-approved, 2026-11-25): the buckets stay CPU-known and the GPU already decides each bucket's survivors through the instance count, and mesh-task groups with no survivors emit nothing. **The author wants this mode added later** (planned work, not optional): it is needed once buckets themselves become GPU-decided (material binning) or many empty buckets are a measured cost.
- ~~**VSM caching per view**~~ (M4 4.7b Q7, 2026-11-26; **done in M10 10.6**, 2026-12-01: per-view page tables over the shared pool, bounded by `[render.vsm] views`).
- **Skip VSM culling and binning when nothing is due** (found in M4 4.7b's timings, 2026-11-27). Cached, the canyon's `vsm.render` is under 0.4 ms, but `vsm.cull` (1.7–2.6 ms) and `vsm.bin` (2.2–2.7 ms) still walk every caster on frames where no page is due. An indirect dispatch sized by the draw list (or a GPU flag the cull tests first) would skip them.
- **Probe GI's rest** (deferred from M4 4.8, ADR-0104): a second, finer cascade near the camera so small rooms get density without a hand-placed volume; the stage B screen-space radiance cache (entry criteria: the port's art review flags missing contact or glossy GI, or `iso_arena` can't get under 0.08) (its `gi::Technique` seam landed in M9 9.0b2; Photon replaces the stage B skeleton); texture means in GI's material looks; a DDC cache for proxies (the canyon's 22 M triangles) (relocating probes after geometry moves landed in M9 9.0b5, Vulkan's acceleration structures in 9.0b1).
- **Probe GI's budget** (found in M4 4.8c, 2026-11-27). The canyon's update is 15.6 ms (trace 8.2, blend 7.1) plus 2.8 ms of sampling on the M3 Pro's hardware ray queries, against M4's 2.0 ms target. Measured levers: a round-robin of 4 → 4.9 ms but a thin-wall leak of 2.25% (bound 2%; cause not found). To try: round-robin with the leak fixed, half-resolution sampling with upsampling, the atlases as filtered textures (hardware bilinear), adaptive rays per probe, a coarser default lattice with the fine cascade (4.8d) near the camera.
- **Large local lights under-soften** (found in M4 4.7d, 2026-11-27; **moved to M10 10.4** on 2026-12-01). PCSS over the VSM estimates a sized light's penumbra from the blockers' average depth; for 0.4 m lights near short occluders (the spell arena's rubble) the path tracer's shadows nearly vanish while ours stay firmer (FLIP 0.0068 against the hard render's 0.0069). Candidates: SMRT with depth extrapolation (Epic's public talks), several blocker clusters, or a wider search at a coarser mip. Also SMRT itself for M9.
- **TAA trail behind moving shadows** (found in M4 4.7b, 2026-11-26; for M4's end temporal pass; **moved to M10 10.5** on 2026-12-01). With 4.6's own TAA, a box's shadow sliding over a still floor leaves a trail: four frames after the box stops, the error along the swept path against the converged image is about 21 (CSM 22.5, VSM 21.0) against 0.5 for a control run that never moved, and about 15 after eight frames. Neighbourhood clipping isn't removing the stale history where the floor's motion vectors are zero. `moving_shadow_does_not_ghost_under_taa` checks only that VSM adds nothing to it.
- **Texture copies beyond one 2D region** (author note, M4 4.3a, 2026-11-25; **3D volumes done in M9 9.0b3**: whole-mip uploads and readback of every slice, one box per `CopyTexture`). 4.3a's `CopyTexture` copies one rectangle of one mip between single-sample textures of the same format. It must evolve with its users: array and cube slices, 3D volumes, depth and compressed formats, several regions per command, and MSAA. Each lands with the phase that first needs it (VSM pages 4.7, the M10 atlas, M9's volumes).
- **Graphs beyond their own entity** (deferred from M4 4.10, J4/J15). Compiled graphs read and write only their own entity: another entity's components, `query.each`, `for_each`, exec loops, raising on another entity and `#[graph_node]` functions without a WASM lowering report `unsupported_node`. Needs entity values in the IR (16-byte ids), host lookups across the column protocol, and loop lowering (structured `loop` in the emitter, a step budget in the interpreter).
- **Graph call overhead bench** (deferred from M4 4.10, J11, defer-heavy-perf). The plan's `graph_call_overhead_within_1_5x_of_equivalent_rust_wasm` needs a hand-written Rust guest doing the same work as a bench graph; 4.10 recorded only compile time (500 nodes in 5.4 ms, debug).
- **npm licence check** (found in M4 4.11, 2026-11-27). ADR-0022 allows permissive licences only, but nothing checks the editor's npm dependencies (`cargo deny` covers Rust); 4.11 checked `@xyflow/react` and `@dagrejs/dagre` by hand (`third_party/README.md`). A CI step over `pnpm licenses list --json` against an allowlist would enforce it.
- **LLM providers** (deferred from M4 4.12d, M9). The `LlmProvider` trait, the mock and the replay path are in; still to do: the WASM provider interface (`concordia:ai-plugin/llm-provider`, a WIT world for sandboxed providers) and `concordia-ai-llm-local` (a local model through a permissively licensed runtime, behind its own feature so the default build stays free of it), and `DialogueRequest` consumers (no task uses dialogue yet).
- **Utility graphs on the AI runtime** (deferred from M4 4.12e, M10; *now part of §14, Enemy AI round two*). Behavior graphs compile to behavior trees; Utility-kind graphs as scorers (a utility selector option scored by a compiled Function graph) need a scorer seam in the pure runtime, and utility selectors as graph nodes need per-option considerations as pins. Until then utility selectors are written in `.bt.ron`.
- **Fracture: convex decomposition and faster Voronoi** (deferred from M8 8.1, ADR-0180). A concave piece collides as its convex hull; a decomposition (CoACD, MIT, or V-HACD, BSD-3) into a `ColliderShape::Compound` waits until a test or scene needs tighter collision. Voronoi cells clip against every other site's bisector (O(n²) planes); pruning sites beyond the cell's current reach would make large cell counts cheap.
- **VSM texel remainders** (found in M8 8.12b). `forward.slang`'s `t % int(VSM_PAGE_TEXELS)` (four sites) takes a signed remainder of a world texel coordinate; a negative `t` would read the wrong texel on every driver (and NVIDIA miscomputes negative `OpSRem` besides). The VSM goldens pass, so `t` stays non-negative in practice; switch to `wrap` with a test that puts a lit caster at negative world pages.
- **Particles casting shadows** (M11 V8, approved 2026-11-30; after M10 10.3; **moved to M10 10.3b** on 2026-12-01; **done for sprites in 10.3b**, see its As built; ribbons, mesh particles and volumetric self-shadowing are the next entry). M11's lit particles receive shadows but cast none. M10's translucent-shadow transmittance layers (M10 S5) are the seam: particles would write their coverage into those layers as other blended casters do. Needs M10 10.3 first.
- **Particle shadows beyond sprites, and smoke shading itself** (found in M10 10.3b, 2026-12-01). Sprites cast into the transmittance layers; ribbons and mesh particles cast nothing yet (a ribbon's strip would face the light per segment; mesh particles would draw their meshes into the layer or, opaque, into depth). And a particle inside a casting volume takes the whole volume's optical depth, since the layer keeps one depth per texel: lit casting smoke shades itself as if every particle stood in front of it. Opacity shadow maps or deep shadow maps (a few depth slices per texel) would give each particle only what lies between it and the light.
- **Reproducible guest modules** (found in M8 8.12d, 2026-11-28). WASM guests embed the build machine's absolute paths (panic locations under `~/.cargo/registry/src/...`), so a module's hash, and with it every replay's `modules` header, differs between any two machines, not only across platforms. Build guests with `--remap-path-prefix` for the cargo home and the repository (or cargo's `trim-paths`), then re-record the committed replays once on the reference Mac.
- **Engine shader hot reload in the renderer** (found after M11 11.11, 2026-12-01): **planned as M7 Phase 7.0e (ADR-0162)**; not an open item here. Measured on `main` at f865a4af, for the record: `ShaderLibrary::on_files_changed` has no caller; the renderer compiles through `ShaderCompiler` and keeps handles in fixed fields (39 pipeline creation sites in 15 files, 113 `Pipeline`-typed fields or map values, no map from source file to pipeline), and engine shaders sit outside 11.11's project watcher. `Device::destroy_pipeline` (M11's post-11.11 fixes) retires rebuilt pipelines.
- **Compiled graphs raising signals with `u32` or string fields** (found in M11 11.13, 2026-12-01). Event graphs can't raise `VfxBurst`: graphs have no `u32` pins or literals (its `count` is a type mismatch, `i32` to `u32`), and `signal_fields` refuses string payloads (its `emitter`; `scalars` holds only numbers, bools and vectors). The fix needs `u32` values and string payloads in compiled raises. Until then the M11 sample's shard timer is a gameplay module (`examples/m11-sparx/scripts/shard-timer`), not a graph.
- **Curve assets and their importer** (found in M11 11.13, 2026-12-01; after M11). The `curve` data interface reads only inline curves: an effect's `Curve` argument is text in its `.vfx.ron` (`parse_curve`, `bake_curve`), and `asset:` curve references have no resolver but `NoCurveAssets` (which knows none), so no curve can be shared between effects or edited as its own file. Add a curve asset format and an importer (registered as `EffectImporter` and `VfxModuleImporter` are), a `CurveResolver` over the asset store, and effect dependencies on curve assets so a curve edit hot-reloads its effects (11.11a's dependency path). The M11 sample's curves stay inline until then. *M13 refinement (2026-12-03, OQ3):* animation graphs keep inline fade curves in M13; when curve assets come, one curve asset format serves both effects and animation graphs.
- **Wrapped or two-sided lighting for lit particles** (found in M11 11.8.2, 2026-12-01; after M11). Lit sprites take a camera-facing normal, so smoke lit from behind (the sun or a fire beyond it) comes out dark where real smoke glows. Add a per-emitter wrapped or two-sided diffuse term to `sparx_draw.slang`'s lit path (as ADR-0068's subsurface wrap does for surfaces), with a test of a back-lit column against a front-lit one.
- **Post-process volumes** (M16 16.0; after M16). Per-region looks with Unreal's blending semantics: unbound or bounded volumes, priority, blend radius, blend weight and the camera's override weight. Scalars lerp, LUTs blend by weight, enums take the higher priority. The volumes hold the same per-effect structs as `Camera`; importers report bounded Unreal volumes as `NeedsAgent` naming this item until then.
- **Per-channel grading curves** (M16 16.0; after M16). Red, green, blue and master curves beside the grading set; Unreal's basic grading has none.
- **A metering mask texture for auto-exposure** (M16 16.0; after M16). A texture that weights the histogram per pixel, beyond the average, centre-weighted and spot modes.
- **Particle motion vectors** (M16 16.0; after M16). Sparx particles write zero motion, so motion blur and TAA treat them as still; writing their velocity would let them blur.
- **Image LUTs: strips and `Texture3D`** (found in M16 16.7c, 2026-12-05; after M16). Only `.cube` LUTs import (16.3a). Unreal's Color Grading LUT is a 256×16 strip (a 16³ LUT unrolled) and Godot's `adjustment_color_correction` takes a strip, a `Texture3D` or a gradient, so the importers report them `NeedsAgent`. Add an image-LUT importer kind with settings (which image is a LUT, its layout) that converts the image into `LutData` at import, then map both engines' LUTs onto `Camera::grading`.
- **Physical camera exposure, live, and the Cine Camera's presets** (author request, 2026-12-09; after M21). M16 (ADR-0343) kept exposure in EV100 and depth of field on a physical camera (aperture, focus distance, sensor), with no third exposure mode: `ev100_from_camera(aperture, shutter, iso)` converts physical settings once, at import, and the aperture never changes the exposure. Unreal's Manual metering has **Apply Physical Camera Exposure**: shutter speed, ISO and aperture set the exposure every frame, so one aperture drives both depth of field and brightness. Add it as an option of `ExposureMode::Manual` (not a new mode) that evaluates the same helper each frame, with shutter and ISO on the camera and exposure compensation on top; Godot's `CameraAttributesPhysical` and Unreal's flag then map onto it live instead of baking EV100. Then the Cine Camera's extras: filmback presets (Super 35, Full Frame, ...), lens presets (focal-length and f-stop ranges), and a diaphragm blade count shaping the bokeh in depth of field. Needs an ADR-0343 amendment, the CPU oracle, and a test that aperture, shutter and ISO move the image's brightness as EV100 predicts.

## 13. Animation editors beyond M20
Follow-ups from M20 (ADR-0420–0422, 2026-12-08). Each comes with the engine work it needs; the details are in `M20-animation-editors.md` under Follow-ups.
- **Pose Asset editor:** a poselib read and apply method (`rig.pose_*` exists).
- **Notify States:** event durations, and begin and end signals.
- **Anim Curves at runtime:** named float curves in `ClipData`, readable from scripts and materials.
- **Skeleton editor:** sockets and virtual bones (a skeleton sidecar), `anim.skeleton_apply`, and a bone gizmo on preview images.
- **Blend Space, Blend Space 1D and Aim Offset:** a `.blendspace.ron` format, a BlendSpace `AnimNode`, and the Godot BlendSpace mapping.
- **Montage and the Anim Slot Manager:** a `.montage.ron` format with sections and slots, a Slot node, and a slot-group registry.
- **Root Motion and Additive Anim Type.**
- **Apply Compression** (key reduction).
- **Record, and Create Animation from Current Pose.**
- **The Debug filter and Pose Watch** on play-world entities.
- **Retargeting, Edit In Sequencer, the Mesh editor and the Physics asset editor.**
- **Resample, crop and insert frames.**
- **A second native viewport slot,** if streamed playback is too slow.
- **TODO: M20 20.15, the Phase 2 close** (deferred by the author, 2026-12-08): the gate `tests/gates/m20_blueprint.rs` (an agent builds a state machine through `animgraph.apply`; `animgraph.validate` refuses a bad expression with its column; the preview gives Idle, Walk once speed rises, Idle again on a trigger; undo restores the file), ADR-0422 Accepted, and the README. Also give the animator role the animgraph tools if its 50k budget allows.

## 14. Enemy AI, round two (after M21)
**Planned as M23, Actor Intelligence (2026-12-29), widened to any actor:** [M23a](M23a-actor-intelligence.md), [M23b](M23b-behavior-editor.md) and [M23c](M23c-arena.md) replace this entry.

**Left for after M23:** rewinding the whole scene while watching an actor, everyone moving back like an instant replay (author, 2026-12-29). M23b steps back through decisions only (ADR-0304). It belongs with record and replay.

**Left out of the lean arena (author, 2026-12-30):** original models, animations, particles and sound for `examples/m23-arena`, a long wave mode, a third difficulty level, a gamepad, and a packaged build.

The author's decision (2026-12-08): this is the next task once M20 is done, so the two never overlap. It builds on `concordia-ai` (M4 4.12: behavior trees, blackboard, utility, perception, Behavior graphs) and gets its own plan and ADR block when it starts.
- **Environment queries (EQS-style):**
  - Generate candidate points (a grid, a ring, navmesh samples, cover points), filter them, then score them with tests (distance, line of sight to the target, path length, on the navmesh, a dot product).
  - The result goes to a blackboard key.
  - Uses: flanking, cover, kiting and searching.
  - The queries are deterministic and time-sliced, like `ai.think`.
- **Group tactics:**
  - Squads with shared blackboards and roles.
  - **Attack tokens**, so enemies take turns instead of all attacking at once.
  - Coordinated flanks and surrounds.
  - Calls for help, propagated through perception (`ai.Noise`) or squad signals.
- **Utility selectors as graph nodes:** §12's "Utility graphs on the AI runtime": per-option considerations as pins, curve editing, and a scorer seam so Function graphs can score.
- **Richer task kinds:** strafe, dodge, take cover (from an EQS result), call for help, flee, patrol routes, and investigate a noise. Each one is added to `TaskKind`, `EngineHost` and the `behavior.*` graph library, as `concordia-ai`'s AGENTS.md says.
- **A behavior tree editor** (M20-style, clean-room from Epic's public Behavior Tree docs, in the Nightfall look):
  - a top-down tree view with numbered execution order
  - decorators and services on nodes
  - a blackboard panel
  - **live debugging** while playing, built on `ai.inspect` and `ai.trace`: the running branch lit up, blackboard values, the reasons for aborts, and utility scores shown as bars
  - viewport gizmos for perception: sight cones, hearing radii, memory and the last-known position
  - an EQS overlay showing the scored points

## 15. Engine gaps found by porting a full Godot game
*Planned as [M21](M21-port-gaps.md) (2026-12-09): 1 → 21.8–21.11; 2 → 21.12–21.17 (with decals' domain in 21.18); 3 → 21.20; 4 → 21.18; 5 → 21.19; 6 → 21.7; 7 → 21.6; 8 → 21.4, 21.5, 21.21; 9 → 21.22 (redefined: the port's effects come from Niagara exports, so the answer is a Niagara → Sparx importer).*
Found on 2026-12-08 by importing a large Godot 4 action RPG. These are generic engine features; the game is named only in `private/`. They are listed in the order the author recommends building them. Together they are a candidate milestone.
1. **Runtime content creation from gameplay scripts.** Scripts can spawn entities, set components and raise signals, but cannot create new meshes, materials, lights or instanced (multi-mesh) scatter while the game runs. Procedural levels, runtime decals, generated UI and scatter all need this. This is the biggest gap.
   - Add script commands that make transient assets (a mesh from vertex and index arrays, a material from parameters, an instance buffer).
   - Release them with the world, never through the asset database.
2. **Material features** (each buildable on Substrate plus the ADR-0386 shader graph):
   - **Vertex offset** (world position offset): wind, waves, wobble. Shadows, velocity and meshlet culling bounds must follow it.
   - **Additive and premultiplied blending**, beside Opaque, Mask and Blend.
   - **Scene colour and scene depth reads** for translucent materials: refraction, water, outlines, soft edges.
   - **Per-instance parameters**, set per entity without a new material.
   - **Material domains for sky and fog volumes**, so a shader graph can drive the sky and volumetric fog.
   - **A custom-lighting or toon shading slab**, the clean answer to Godot's `light()` functions.
   - **An escape hatch:** a hand-written Slang material behind a checked interface.
3. **Animation tracks that aren't bones:** clips that key any reflected property, such as visibility, material colour, emitter on and off, or a node's transform. The keys are sampled by the shared curves; M20's clip format would grow a property-track section. The importer then maps Godot value, position and rotation tracks on non-bone nodes.
4. **Decals:** projected decals (base colour, normal, roughness, emission) with fade and sort order; blood, scorch marks and ground marks.
5. **Billboards and 3D text:** camera-facing sprites (Sprite3D), and 3D text (Label3D) using the in-game UI's text stack.
6. **Gamepad input:** buttons, axes, dead zones and remapping in the input map. The importer then keeps Godot's gamepad bindings, which it drops today.
7. **An inactive state for entities:** present but neither simulated nor drawn (Godot's hidden or disabled nodes), toggled at run time.
8. **Importer mappings:**
   - primitive meshes placed in scenes (Box, Capsule, Quad, Sphere, Cylinder, Plane, and inline ArrayMesh)
   - skinned meshes and AnimationPlayer / AnimationTree players wired for playback (today they're kept in provenance only)
   - GPUParticles3D scale and alpha curves, and ring emission
   - BBCode rich text
   - StyleBoxFlat border blend
9. **A converter for script-built particle systems:** effects authored as GDScript module graphs, such as an addon that compiles graphs to GPUParticles3D, translated into Sparx effects.

> **Note: every gap but one has an Unreal-class answer** (2026-12-08). The author's goal is for the reference port to reach modern AAA isometric-ARPG fidelity, beyond what it has in Godot. So these gaps are built the Unreal way, clean room as always:
>
> | Gap | Unreal's equivalent |
> |---|---|
> | Runtime meshes, materials, scatter | Procedural / Dynamic Mesh components, Dynamic Material Instances, Instanced Static Meshes |
> | Vertex offset | World Position Offset |
> | Additive blending | Additive blend mode |
> | Scene colour and depth reads | SceneColor and SceneDepth nodes |
> | Per-instance values | Per-Instance Custom Data |
> | Sky and fog shaders | Sky Atmosphere and volumetric-fog materials |
> | Property animation | Timelines and Sequencer property tracks, curve assets |
> | Decals | Deferred decals |
> | Billboards and 3D text | Billboard and Text Render components |
> | Gamepad | Enhanced Input |
> | Inactive state | Hidden and tick-disabled actors |
> | Scripted particles | Niagara (our Sparx) |
> | **Custom lighting functions** (Godot's `light()`) | **None:** Unreal fakes it with unlit materials, post-process cel shading or engine edits. Concordia goes beyond Unreal here with a toon / custom shading slab inside Substrate |
>
> Two more points:
> - **Shader source built at run time:** when a script embeds constant shader source and builds the shader at run time, the importer extracts it so it can be precompiled. Neither Unreal nor M19's player compiles shaders on the player's machine.
> - **An exact Godot look is a non-goal:** Photon, physical light units and the M16 post stack aim past Godot's look. A "Godot look" compatibility mode (screen-space AO and reflections, Godot's fog and falloff) is built only if the author asks for it.

## 16. Checks that need Godot or the Mac (author, from M21 21.82–21.90)
Each needs the Godot editor or Metal, which the Linux build machine lacks; details in `private/`.
- **Godot `animation/fps` baking of a linear glTF track keyed above the import rate.** A reference-port model is keyed at 60 fps and left at Godot's default 30. If Godot bakes linear tracks at 30, the engine (which keeps source keys) differs visibly; if Godot keeps the keys, it matches. Check in the editor, then let 21.90's import-time measurement resample or report it. Start after: M21.
- **Light intensity unit.** Local lights may be about 1250× too dim relative to the sun; confirm with a side-by-side screenshot before changing the conversion (also Godot's default `omni_attenuation`). Start after: M21.
- **Subtract-blend UI slots (21.82).** Confirm the luminance-scaled darkening on screen. Start after: M21.
- **m5 Unreal courtyard golden.** Re-bless on Metal (it fails on this Linux machine by FLIP 0.081). Start after: M21.

## 17. Engine API transport
- **Connecting to a host that is shutting down can hang.** `connect_fails_for_a_wrong_token_or_a_closed_port` timed out in both nextest runs and in 1 of 40 direct runs on a Mac (found in M23b 23b.2). It drops the server and connects at once; the likely cause is that `WsServer`'s drop only aborts the accept task, so the listener is briefly still open, and `RemoteEngine::connect` has no time limit. Confirm the cause, then fix it (a limit on connecting, for example). Start after: M23.

## 18. Networking (from M22)
- **Predicted projectiles** (M22 22.3b, decision R6). A predicted action can't spawn on a client, so an arrow appears a round trip late. Needed: a client-only stand-in spawned under the action's key, handed over to the server's entity when that arrives, and removed on `ActionRejected`. Until then a game plays the muzzle cue and flash at once (they are cosmetics) and lets the server spawn the projectile. Start after: M22.
- **Predicted moving platforms** (M22 22.3b). A client moves its character against platforms as the server had them a trip ago, so riding one is corrected nearly every tick. Needed: platforms whose place is a function of a shared tick, moved to the predicted tick during the prediction pass. Start after: M22.

## 19. After M7: fixes and tests moved out of it (author, 2026-12-31)
M7 keeps performance, picture quality and the plugin security findings. These are neither; each is described, with its tests and done criteria, under its phase in [M7-terra.md](M7-terra.md). Start after: M7.
- **Rig evaluation budgets** (7.0i): the mannequin rig and the 12-joint FABRIK solve miss M12's CPU bars.
- **Test robustness** (7.0j): the M9 gate's shared journal, and the editor's end-to-end tests from a cold shader cache.
- **M5's import and translation gaps** (7.0k).
- **M15's unwrap gaps** (7.0m).
- **C# gameplay modules start .NET on every run** (7.0o).
- **M6's gaps** (7.0p): the gate binaries' nested build, plugin conveniences.
- **The M6 code review's other findings** (7.0q, all but S7 to S10).
