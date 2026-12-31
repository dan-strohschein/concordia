# AI-First Open-Source Game Engine: Design & Plan (v0.2)

## Context
Unreal 6 is pushing engineers away. Goal: an open-source engine with Unreal-class *ambition* (results on the level of Nanite, Lumen and Jolt) that is **AI-first** and **easy to work in**. We aren't breaking new research ground. We're bringing game development to the AI world in a way that feels natural. It's built from scratch in Rust, using published techniques and permissively licensed libraries. Makers should be able to bring existing Unreal and Unity content over with little fuss, and direct a configurable **team of specialist AI agents** to build their game. The first proving ground is porting the author's 3D GDScript Godot game. Development is test-driven, long-horizon and ambitious: the author plus AI agents.

## Guiding principles
0. **Works with the agent you already have, with no API keys required (top-tier principle).** The engine never needs to call an LLM API itself. It is a *tool provider* (an MCP server, CLI, skills and agent definitions), and the user's existing agent harness does the thinking: Claude Code on a regular subscription first, other MCP-capable harnesses too. Direct API or local-model backends are optional plugins, never a requirement for building games.
1. **One API, many clients.** The editor, CLI, tests, the agent team and external agents all drive the engine through the same Engine API. No editor-only logic.
2. **Text is the source of truth.** Scenes, prefabs, materials, graphs, settings and agent-team configs are diffable text with stable IDs. Binary files exist only in the build cache.
3. **Closed loop.** Agents can run the engine headless, see results (screenshots, telemetry), act (input injection) and verify (deterministic replay, playtest assertions).
4. **Every mutation is a transaction.** A single command log provides undo/redo, review, rollback and attribution of each change to a person or agent role.
5. **Learn, don't copy.** Clean-room rule: implement from papers and talks, and never port Unreal source. Use MIT/Apache/zlib libraries where they're best in class.
6. **AI-legible codebase.** Small crates, strong types, per-crate AGENTS.md, doc tests and golden-image tests.
7. **TDD everywhere.** Tests are written first, then code to make them pass. Every milestone gate is an executable test.

## Architecture (bottom → top)
| Layer | Approach |
|---|---|
| Platform | Rust; macOS (Metal) first, then Windows/Linux. Consoles later, behind a private NDA layer. |
| Core | Job system, **Terra** (data-oriented archetype ECS growing into a Mass-class large-scale simulation framework, ADR-0010), fixed-step deterministic simulation, **reflection/type registry** (every type self-describes its schema and docs). |
| World & Commands | Command log and transactions, stable entity UUIDs, actor attribution. |
| Engine API | Typed RPC (IPC/WebSocket) plus an **MCP adapter**: query, mutate, run, capture, assert. |
| Assets | Importers → content-addressed derived-data cache; hot reload. Native formats: glTF, USD, images, audio. |
| Rendering | Thin custom RHI over Metal + Vulkan (D3D12 later), render graph, **Slang** shaders. Roadmap: clustered PBR → meshlets with GPU culling, drawn into Forward+ (meshoptimizer; ADR-0100) → a tiled shadow atlas for local lights (M10) → virtual shadow maps → dynamic GI (DDGI-style probes in M4, Photon in M9). |
| Physics / Nav / Anim / Audio | Jolt (C bindings with a safe wrapper); Recast/Detour; own animation system, with procedural rigs, IK and in-engine keyframing in M12 (motion matching later); own mixer and spatial audio (integrating the sound-catalog tool). |
| Scripting | (1) Rust native with hot reload; (2) WASM components on Wasmtime, with the API defined once in WIT so bindings exist for Rust, C/C++, Zig, AssemblyScript, Swift and Go, and batch-oriented APIs; (3) visual graphs stored as text (Blueprint-like), compiled to fast code. |
| Editor | TypeScript/React panels around a native Rust viewport; both are clients of the Engine API. |
| Plugins | **Evolve** (ADR-0011): `evolve.toml` manifests, native (trusted) and WASM (sandboxed) plugins, versioned extension points; plugin API methods become MCP tools automatically. |
| AI modules | Agent Studio (below), generated-content provider interface (pluggable local/cloud models), runtime AI (behavior trees, utility AI, optional LLM planner/dialogue). |

## Content compatibility: Unreal & Unity
- **Unity:** scenes and prefabs are YAML text when "Force Text" serialization is on, and `.meta` files hold GUIDs. Two routes: (a) a direct importer for project folders (YAML, GUID graph, FBX/textures/audio, materials mapped to our PBR); (b) an optional Unity editor package that exports to our interchange format for anything the YAML misses.
- **Unreal:** `.uasset`/`.umap` files are binary, version-specific and proprietary. Primary route: an **exporter plugin that runs inside the user's Unreal editor**, using Unreal's own USD/glTF export plus JSON for levels, materials and metadata, producing our interchange format. Secondary route (experimental): direct `.uasset` reading, learning from MIT-licensed community readers.
- **Logic can't be auto-converted.** Blueprints, Unity C# and GDScript are translated by agents into Rust, WASM or our graphs, then verified with tests and replay.
- **Licensing guardrail:** the importer moves *the maker's own or licensed* content. Whether marketplace content (Fab, Unity Asset Store) may be used in another engine depends on each license; the importer shows this to the user.
- **Interchange format:** USD and glTF for geometry and materials, plus our text scene format. All three importers (Godot, Unity, Unreal) target it.

## Agent Studio: configurable agentic game-dev teams
- **Roles as config files:** a text file per role (e.g. `studio/agents/shader-dev.md`, with frontmatter and a prompt), holding the role, instructions, custom prompts, model/provider, tool and API permission scopes, asset folders it may touch, and review requirements.
- **Default roster** (all editable, removable or duplicated): Director/Producer (orchestrates), Gameplay Programmer, Shader/Tech Artist, 3D Modeler, Animator, VFX Artist, Sound Designer, Composer, Writer/Narrative, Level Designer, UI/UX, QA/Playtester.
- **Team config** (`studio/team.toml`): how many instances of each role, concurrency limits, budgets (tokens/cost), approval gates (which changes need a human or reviewer agent), and escalation rules.
- **Runs inside Claude Code (subscription, no API key):**
  - The engine ships an **MCP server** (`concordia-mcp`) that exposes the Engine API: scene query/mutate, run headless, screenshot, replay, assert, import, and task-board operations.
  - `studio sync` **compiles** the role configs into Claude Code native files: `.claude/agents/<role>.md` (subagents with prompts, tool allowlists and model hints), `.claude/skills/` (engine workflows such as "add a material" or "write a playtest"), `CLAUDE.md` project rules, `.mcp.json` registration, and hooks (e.g. block writes outside a role's folders, run tests after edits).
  - The **main Claude Code session acts as the Director**, sending work to role subagents with Claude Code's own Agent tool and workflows. Team size, roles and prompts all come from the user's config.
  - The editor's Studio panel *visualizes* the task board, command log and agent attribution, and stays in sync over the Engine API. Optionally it launches the user's locally installed, logged-in Claude Code CLI; it never holds credentials.
- **Mechanics:** a task board in text form, so it can be diffed; agents act only through the Engine API/MCP; every change goes through the command log with role attribution; QA agents verify with replay and playtest assertions; the human can approve, reject or redirect from the editor's "Studio" panel or the CLI.
- **Harness-portable:** the role configs are the source of truth. Claude Code is the first compile target; adapters for other MCP-capable harnesses, or an optional direct-API runner, can be added later without changing the configs.
- **Generated content without APIs:** by default agents create content through code: procedural meshes, Slang shaders, Sparx particle effects (text effect files and Slang modules; ADR-0015), synthesized audio, text and dialogue, and driving tools like Blender through their scripting or MCP. Image, 3D and audio generation models are opt-in provider plugins.
- **Runtime AI in shipped games** is separate: players won't have the developer's subscription. Runtime AI therefore uses behavior trees and utility AI by default, with local models or a provider the game developer chooses as opt-in.

## Licensing & governance
Dual MIT/Apache-2.0. Written clean-room policy and DCO sign-off from day one. Foundation governance once there are outside contributors.

## Milestones (each gate is an executable test)
- **M-1: Toolchain & scaffold.** Install rustup and stable Rust, plus clippy, rustfmt, cargo-nextest, the `wasm32-wasip2` target, wasmtime-cli, wasm-tools and cargo-component. Also Node (for the editor UI), Slang (later), and the Xcode command-line tools (Metal). Create the project directory with: `docs/` (design doc, ADRs, clean-room policy), `CLAUDE.md`, `AGENTS.md`, `crates/` (engine), `tests/` (integration/golden), `tools/`, `editor/`, `studio/`, plus CI config and a `justfile`. *Gate:* `cargo nextest run` passes on a seed test, and a WASM component builds and runs under wasmtime from a test.
- **M0: Headless core.** ECS, reflection, command log, text scene format, Engine API and MCP. *Gate:* **this Claude Code session**, with `concordia-mcp` registered in `.mcp.json` and no API key, creates, edits, saves and queries a scene over MCP, with no renderer.
- **M1: See it.** RHI (Metal first), render graph, PBR, glTF import, Jolt, input, and an agent-first editor v1 (files, full MCP coverage, scene tree, component discovery, an agent activity view, renderer debug views; ADR-0048, ADR-0049). *Gate:* golden-image test of a physics scene; an agent captures a screenshot; a live agent builds and runs a scene from nothing through MCP only.
- **Agent Studio first** (ADR-0049). Right after M1's gate, M3's Studio phases (team config, task board, `studio sync`, attribution and enforcement, roster, the Studio panel) run, with a Studio checkpoint gate; the rest of M3 follows M2.
- **M2: Engine breadth** (formerly 'Port begins'; ADR-0048, restructured by ADR-0067). Terra's Mass-style core (processors and phases, command buffers, signals and observers, templates and traits, LOD, spawners), scripting tiers (native and WASM; no ability system), minimal replay, Substrate-style materials and FBX import, animation, navigation with crowds and traffic, audio and in-game UI. The Godot importer, GDScript translation, Godot mappings and the first playable level move to M5. *Gate:* an original sample game in `examples/` uses every M2 subsystem; a headless scripted playthrough, a replay across thread counts and golden screenshots pass in public CI. *Passed 2026-11-23:* the sample game Lamplight (`examples/m2-lamplight`) uses every M2 subsystem, and the author accepted the gate by playing it; the scripted CI playthrough, replay and goldens are deferred to M3.
- **M3: Closed loop & Studio v1.** Record/replay, playtest assertions, Agent Studio with configurable roles, generated-content plugin. *Gate:* `studio sync` generates `.claude/agents/*` from the team config; in Claude Code (subscription only), the Director session assigns a bug to the Gameplay subagent, which fixes it; the QA subagent proves the fix via replay. *Status (2026-11-24):* the scripted gate (`just gate-tests M3`, a seeded-bug fixture) is green, and the live gate passed on its first attempt with Claude Code on a subscription; M3 closes once CI's regression run and the author's windowed recheck are done.
- **M4: Unreal-class visuals.** Meshlet geometry with GPU culling (ADR-0100), virtual shadow maps, dynamic GI; visual graphs; runtime AI.
- **M5: Bring your game.** The interchange format (v1), the Unreal exporter plugin and importer, and the Godot port (importer, agent GDScript translation, the first level of the reference game; moved from M2 by ADR-0048). Unity moved to M17 (ADR-0127). *Gate:* a sample Godot project and a sample Unreal project import into playable scenes, and the first Godot level is playable with its replay test passing (CI uses our own Godot sample; the reference port's level 1 passes a private gate).
- **M6: Evolve (plugins).** After M2, in parallel with M3. Manifest, resolution and lockfile; native and WASM plugin hosts; extension points; unknown-component preservation. *Gate:* sample native and WASM plugins add components, systems and MCP tools; an agent uses them; disabling them keeps scenes intact.
- **M7: Terra (large-scale simulation).** The M0 ECS was renamed `concordia-terra` right after M0 (Phase 7.0); its Mass-style core moved to M2 (ADR-0067), and M7 keeps the large scale and AI-driven crowds after M4. *Gate:* 100,000 crowd agents from text templates at 60 Hz on the reference machine, deterministic across thread counts.
- **M8: Advanced physics** (ADR-0012). Chaos-class physics on top of Jolt: fracture authoring, clusters and connection graphs, strain, fields, debris and caches; a GPU garment solver (XPBD on `concordia-rhi`) with painted constraints, tethers, body and self collision. Destruction may start after M1; garments need M2 skinning. *Gate:* a fractured wall breaks deterministically at any thread count, and a walking character's cape and skirt simulate on the GPU at ≥ 60 fps matching the CPU reference.
- **M9: Advanced lighting** (ADR-0013). **Photon**, fully dynamic global illumination and reflections in the class of Lumen, rebuilt from Epic's public talks (clean room): mesh and global distance fields, a surface cache of material cards with radiosity, screen-space then distance-field or hardware ray tracing, screen probes with a world-space radiance cache, denoised reflections, and a translucency and fog volume. It is M4's GI stage B; DDGI stays the low tier. *Gate:* indirect light within mean FLIP 0.08 of the path tracer, convergence within 8 frames after a door opens, no leaks through 20 cm walls, and the high tier within 4 ms on the reference machine.
- **M10: Advanced shadows** (ADR-0014, superseded by ADR-0220). The shadow gaps M4–M9 left, all under virtual shadow maps (the tiled atlas is dropped; CSM stays the sun's fallback, and local lights it leaves unshadowed are counted and logged): translucent and coloured shadows through transmittance layers (also shadowing the fog), particle shadows, shadow-map ray tracing for sized lights, the TAA trail behind moving shadows, VSM caching per view, and Photon's card shadows past the clipmap. *Gate:* cached and uncached frames byte-identical with translucent casters, no page redrawn for still casters with two views alternating, coloured, translucent, particle and sized-light shadows against the path tracer (misses are known gaps for M7), the moving-shadow trail within 3× a control's, perf reported, and no silent loss of shadows.
- **M11: Advanced particles** (ADR-0015). **Sparx**, a Niagara-style GPU particle runtime without a node-graph editor, timeline or visual debugger: effects of emitters with Spawn and Update stacks of small pure Slang modules over typed Struct-of-Arrays attributes, declared in canonical RON; template codegen into one compute kernel per stage; alive and dead lists with indirect dispatches and draws for sprites, ribbons and meshes; five typed data interfaces; and a hot-reload loop with diagnostics for agents. Particles are presentation, never simulation state. *Gate:* GPU results match a CPU reference, codegen is byte-identical, world hashes ignore particles, a broken module is reported by file and line while the last good kernels keep running, and 1M particles update within budget on the reference machine.
- **M12: Rigging v1.0** (ADR-0016). Procedural rigs and in-engine animation in the spirit of Control Rig, as text: a `.rig.ron` rig is a flat map of named units (controls, get and set transform, two-bone, FABRIK and CCD IK, aim, look-at, constraints, math) with setup, forward and backward events, compiled to an allocation-free CPU program. Simulation rigs are hashed and replayed; Presentation rigs are excluded from the world hash. Agents key control curves into `.clip.ron` clips, preview, bake (at import, to bones or back to controls) and use a pose library, through `rig.*` and `anim.key_*` methods whose edits are undoable transactions; the viewport draws and drags controls. No visual rig editor or timeline panel. *Gate:* analytic and property-tested IK, forward and backward round trips, bit-identical poses across thread counts and replays, a baked clip equal to live evaluation, an MCP-authored rig and wave fully undoable, and 2,000 biped rigs per ms on the reference machine.
- **M13: Advanced Godot features** (ADR-0017). The Godot 4 `AnimationTree` features M2 2.4.3 left out, added to `.animgraph.ron` (version 2) with Godot's documented behavior and a headless Godot oracle:
  - one-shot abort and fade-out requests, autorestart with a deterministic random delay, and additive mix;
  - the transition node's auto-advance, transition to self and break loop at end;
  - advance expressions in a small fixed grammar, and break loop at end on state machine transitions;
  - `Curve` fades.

  M5's AnimationTree import maps onto them. *Gate:* sampled poses match the Godot oracle within 1e-4, version 1 graphs keep their behavior, and a crowd using random restarts and expressions has identical hashes at 1, 3 and 8 threads and under replay.
- **M16: Post-processing** (ADR-0018). The post stack in a camera's order, after the pre-exposed HDR image: physically based bloom first (an energy-conserving mip chain, an optional soft threshold), then auto-exposure that drives pre-exposure, colour grading with 3D LUTs, depth of field, motion blur, and vignette and lens effects. Settings live on the `Camera`, every effect is bit for bit transparent when off, each has a CPU reference, and the defaults flip at the gate. *Gate:* each effect matches its CPU reference, is unchanged when off, conserves energy and stays stable under camera motion; auto-exposure converges without overshoot; a new project renders with bloom and auto-exposure on; post costs are reported on both reference machines.
- **M17: Unity import** (ADR-0127). Split from M5: a Force Text Unity project reader, prefabs and materials onto interchange v1, an optional Unity editor package, C# translation tooling and Unity licence evidence. *Gate:* a sample Unity project imports into a playable scene, and a translated script passes its replay.
- **M18: Nightfall, the editor's look and workspace** (ADR-0380, ADR-0381). The editor's dedicated look-and-feel pass: design tokens with ion cyan for the human and synapse violet for agents, bundled type and icons, hover effects with one job each, quiet synthesized sound, and a tabbed viewport in which every drag-and-drop editor opens as a full-size tab beside the scene. *Gate:* no colour literal outside the theme, every text pair meets WCAG AA, and graphs and the task board open, switch and close as tabs with the native viewport hidden while they show.
- **M19: Ship it** (ADR-0400, Proposed). Export a game as a standalone build: a run-time-only player binary, assets cooked from the DDC into one read-only pack, every shader variant precompiled (no `slangc` on the player's machine), native gameplay modules linked in, user data outside the install folder, a macOS app and a Linux folder with third-party notices and the asset licence report. `concordia package` and `package.build` over MCP. *Gate:* packaged Lamplight plays from a clean folder with no Rust, `slangc` or sources, its replay hashes and a frame match `concordia run`, and two packages are byte-identical.
- **M20: Animation editors** (ADR-0420–0422, Proposed). Unreal-style animation editors, built clean-room from Epic's public docs in the Nightfall style. They are the Animation Sequence editor (a timeline with Notifies, Curves and additive bone Tracks, an engine-rendered preview, and Create Editable Copy for imported clips) and the Animation Blueprint editor for animgraphs (graph and state machine editing, with a live preview). *Gate:* copying, notifying and layer-keying a clip changes its render and undoes cleanly, and an animgraph edit plus a fired trigger reach the new state in preview.
- **M22: Networking and multiplayer** (ADR-0460; done 2026-12-31). A dedicated server is in charge: QUIC transport, replicated properties and Unreal-style RPCs (server RPCs run as validated commands under a `player:<n>` actor), relevance and bandwidth budgets built to grow from 4 players to 100+, prediction the game configures (movement, ability starts, projectiles), join mid-game and reconnect, multi-client play-testing in the editor, and a Linux `concordia-server`. *Gate:* four headless clients play an original co-op sample under simulated lag and loss, agree with the server at every acknowledged tick, rejoin and reconnect, have forged RPCs refused, and the session replays with the same hashes.
- **M24: Advanced Capabilities** (ADR-0560, Proposed; three lettered parts). **M24a** gives characters morph targets, faces, lip sync, joints and ragdolls. **M24b** adds terrain written as a text list of steps, and world partition (cells that load by distance within a budget). **M24c** adds Gaussian splats. *Gates:* a face speaks a line, and a character falls as a ragdoll and gets up (M24a); the player crosses a partitioned terrain within budget (M24b); the player walks through a captured place drawn as splats (M24c). In each, the packaged build plays the same replay.
- **M25: Cinematics** (ADR-0520–0522, Proposed; four lettered parts). Player-triggered, high-fidelity cutscenes made by a human with an AI film crew. **M25a** adds the engine: a `.cinematic.ron` asset bound to live game entities, played live by default with pre-rendered shots as an opt-in, plus dialogue, capture and a Blender round-trip (Concordia owns the film; Blender is an optional workshop). **M25b** is the script room, a `@flag` screenplay editor where agents suggest as ghost text (Tab accepts, Esc or typing dismisses), plus Dailies for timecoded review. **M25c** is the crew, a second Studio team profile with production stages and locks. **M25d** makes a first original short film end to end. *Gate:* the author triggers and watches the film in-game.
- **Later:** player-hosted servers, consoles, AA team workflows.

## Plan hierarchy
This document is the **top-level design**. Each level of planning produces the next:
1. **This plan, executed** → a detailed implementation plan per milestone in `<project root>/plans/`. No engine code yet.
2. **Each milestone plan, executed** → phases of code, built test-first.


## Execution of this plan: produce the milestone plans
1. **Seed the project root** with planning artifacts only:
   - `docs/design.md`: this high-level design.
   - `docs/clean-room.md`: the clean-room policy.
   - `docs/adr/`: first ADRs for the decisions already made (Rust, subscription-first/MCP, scripting tiers, web editor plus native viewport, interchange formats, licensing).
   - `CLAUDE.md`: project rules (TDD, the plan hierarchy, crate conventions, the clean-room rule, principle #0).
   - `plans/README.md`: an index of milestones with their status, dependencies, and the plan template below.
2. **Write one plan per milestone** in `plans/`:
   - `M-1-toolchain-and-scaffold.md`
   - `M0-headless-core.md`
   - `M1-see-it.md`
   - `M2-port-begins.md`
   - `M3-closed-loop-and-studio.md`
   - `M4-unreal-class-visuals.md`
   - `M5-bring-your-game.md`
   - `later-backlog.md`
3. **Milestone plan template.** Each plan contains:
   - Goal and context, scope and non-goals, dependencies on earlier milestones.
   - Crates, modules and directories created or touched.
   - **Phases** (typically 3–8). Each phase has:
     - an objective;
     - deliverables;
     - **tests written first**: specific unit, integration, golden-image and replay tests, with names and the behavior each asserts;
     - implementation notes: key types, APIs, algorithms, and libraries or references (papers/talks);
     - done criteria.
   - **Milestone gate:** the executable acceptance test.
   - Risks and mitigations, open questions, ADRs needed, and a rough effort estimate.
4. **Level of detail:** M-1, M0 and M1 are written at full, ready-to-execute detail. M2–M5 get full phase breakdowns and test lists, flagged for a refinement pass when their predecessor milestone completes, because what we learn earlier will change them.
5. **Consistency pass:** check that crate names, the Engine API and MCP surface, the scene format and test conventions agree across all milestone plans, and that each gate is reachable from its phases.
6. Save project and preference memories: TDD, the plan hierarchy, subscription-first, ambitious long-horizon scope, and the Godot port target.

Writing the plans may use parallel subagents (one per milestone, sharing this design and the template), followed by my own consistency pass. No toolchain installs or engine code happen in this step; those begin when `M-1-toolchain-and-scaffold.md` is executed.

## Verification
**For this plan's execution:**
- `plans/` contains all eight files, and each follows the template.
- Every phase lists its tests before its implementation notes.
- Every milestone gate is an executable test.
- Crate and API names are consistent across plans.
- `CLAUDE.md` and `docs/` exist.

**For later milestones:** the milestone gates above. CI runs: fmt, clippy, nextest, doc tests, WASM component tests; golden-image tests from M1; deterministic replay tests from M3.

## Reference port
The first proving ground is the author's Godot 4.7 isometric ARPG (4.6 when this was written; the author confirmed 4.7.2 at M5's refinement): hundreds of GDScript files, hundreds of scenes, custom shaders, glTF/FBX models, procedural zones, a C++ GDExtension and a headless test suite. The test suite is the oracle for the port. Specifics are private (`private/port-target.md`, git-ignored).

## Dev machine facts (2026-11-17)
macOS 26.2 on Apple Silicon (arm64). Installed: rustup 1.27 with **rustc 1.77.2 (outdated; must update)**, Node 24.12, npm 11, git 2.45, Homebrew, Xcode with the Metal toolchain, Python 3.12, Blender 5.2.1 LTS. Missing: pnpm, just, wasmtime, wasm-tools, cargo-component, cargo-nextest, Slang.
