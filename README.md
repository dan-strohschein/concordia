<div align="center">

# ✦ Concordia

### The game engine your AI team already knows how to use.

**Open source · Written from scratch in Rust · AI-first · Aiming for Unreal-class results**

[![CI](https://github.com/dan-strohschein/concordia/actions/workflows/ci.yml/badge.svg)](https://github.com/dan-strohschein/concordia/actions/workflows/ci.yml)
![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)
![Rust](https://img.shields.io/badge/rust-1.100-orange)
![macOS](https://img.shields.io/badge/macOS-available-success)
![Linux](https://img.shields.io/badge/Linux-Vulkan%2C%20from%20source-yellowgreen)
![Windows](https://img.shields.io/badge/Windows-mid--2027-lightgrey)
![No API key](https://img.shields.io/badge/LLM%20API%20key-not%20required-brightgreen)

</div>

> [!NOTE]
> **"Concordia" is a code name.** The engine gets its real name at launch. Commands, crates and
> paths that say `concordia` will be renamed then, and this README will tell you how to migrate.

> [!WARNING]
> **Pre-alpha.** Concordia is under heavy, test-driven development. The headless core, the renderer
> (Metal and Vulkan, with meshlets, virtual shadow maps, temporal upscaling and Photon's dynamic GI
> and reflections), destruction and cloth, the editor with its animation and behavior editors, Agent
> Studio, visual gameplay graphs, runtime AI, networking, plugins, and Godot and Unreal import work today (see [Capabilities](#-capabilities-available-today)
> and [Roadmap](#-roadmap)). `concordia package` exports a game for macOS and Linux that runs
> without the engine installed ([M19](plans/M19-ship-it.md)), but the engine is not ready for a
> commercial release. It is ready to explore, break and help build.

---

## What is it?

Most engines were designed for a person clicking around an editor. AI agents were added later, if at
all, and they have to squint at screenshots and guess at menus.

Concordia starts from the other end. **Every part of the engine can be driven, seen and checked by an
AI agent**, through the same typed API the editor uses. Scenes are text you can diff. Every change is
an undoable transaction that records *who* made it, human or agent. Agents can run the game headless,
take screenshots, press buttons, and prove that a bug is fixed with a deterministic replay.

Then it goes one step further: you can direct a whole **studio of specialist AI agents** (a Director,
gameplay programmer, tech artist, animator, sound designer, QA and more) that build your game
together, each one limited to its own tools and folders.

And it runs on the AI subscription you already have.

<table>
<tr>
<td width="33%" valign="top">

### 🧠 AI-first
An MCP server, a CLI and generated Claude Code agents, skills and hooks. Your agent gets the whole
engine as tools.

</td>
<td width="33%" valign="top">

### 🔑 No API keys
The engine never calls an LLM. Your own agent harness does the thinking. Claude Code on a regular
subscription is the first target.

</td>
<td width="33%" valign="top">

### 🚀 Unreal-class ambition
Meshlet geometry, virtual shadow maps, fully dynamic GI, Mass-style crowds, GPU particles, procedural
rigs: rebuilt clean-room from public papers and talks.

</td>
</tr>
</table>

---

## ✨ Features

### Built for agents (and the humans who direct them)

- **One API, many clients.** The editor, the CLI, tests and agents all use the same Engine API. There
  is no editor-only logic, so anything you can do with a mouse, an agent can do too.
- **MCP server built in.** Register it in `.mcp.json` and your agent can create scenes, spawn entities,
  import models, step the simulation, take screenshots and read render stats.
- **Self-describing.** Every component and method publishes a JSON Schema with documentation, so an
  agent can find out what exists without reading the source.
- **Closed loop.** Run headless, see the result (screenshots, debug views, telemetry), act (input
  injection, pointer rays) and verify (deterministic replays, playtest assertions).
- **Every change is a transaction.** A single command log gives you undo/redo across restarts, a full
  history, and attribution of every edit to a person or an agent role.

### 🎬 Agent Studio: your configurable game-dev team

- **Roles are text files.** Each role has its own prompt, tool allowlist, model hint, the folders it
  may write to, and its review rules. Add, remove, duplicate or rewrite any of them.
- **A default roster** of Director/Producer, Gameplay Programmer, Shader/Tech Artist, 3D Modeler,
  Animator (rigs, keyframes, poses and graphs), VFX Artist, Sound Designer, Composer, Writer, Level Designer, UI/UX and QA/Playtester.
- **`concordia studio sync`** compiles your team into native Claude Code files: subagents, skills,
  project rules, MCP registration and enforcement hooks.
- **A task board in plain text**, with claims, comments, approvals and rejections, plus questions
  agents can ask the team (and you).
- **Guardrails that hold.** Hooks block writes outside a role's folders, and the engine checks every
  mutation against the role that made it.

### 🧱 Engine core

- **Terra**, a data-oriented archetype ECS with a Mass-style framework on top: processors with access
  declarations, deterministic parallel scheduling, shared and chunk components, tags, command buffers,
  signals and observers, templates and traits, spawners, and simulation plus representation LOD.
- **Deterministic by design.** A fixed-step simulation whose world hash is identical across thread
  counts and replays.
- **Text is the source of truth.** Scenes, prefabs, materials, animation graphs and team configs are
  canonical RON with stable IDs. Binary data lives only in a content-addressed build cache.
- **Gameplay in three tiers:** native Rust with hot reload; sandboxed WASM components (AOT-compiled
  on Wasmtime, API defined once in WIT, so you can write gameplay in Rust, C/C++, Zig, Go, Swift or
  AssemblyScript); and **visual graphs stored as text**, compiled to sandboxed WebAssembly and edited
  by agents and humans side by side.

### 🎨 Rendering, physics and the rest

- **A custom RHI and render graph** on **Metal and Vulkan** (one backend-neutral renderer; the Vulkan
  backend runs the whole render suite on Mesa's software Vulkan in CI and on an NVIDIA RTX 3090),
  **Slang** shaders, clustered forward PBR and image-based lighting.
- **Meshlet geometry with GPU culling:** meshes split into meshlets offline, drawn with mesh shaders
  where the GPU has them (indirect compute elsewhere), culled on the GPU by frustum, normal cone and
  two-pass hierarchical-Z occlusion.
- **Virtual shadow maps** for the sun, spot and point lights, cached page by page and per view, with
  soft contact-hardening shadows, **translucent and coloured shadows** (glass, foliage, smoke and
  particles tint the light through them), opt-in ray-marched soft shadows for sized lights (SMRT),
  and temporal rejection that keeps shadows from trailing behind moving objects; cascaded shadow maps
  remain as a fallback.
- **Temporal anti-aliasing and upscaling:** our own TAA/TAAU on every backend, and MetalFX on Apple
  GPUs, from motion vectors for rigid and skinned meshes.
- **Photon, fully dynamic global illumination and reflections:** distance fields, a surface cache, a
  radiance cache and traced reflections, on hardware ray queries where the GPU has them and on
  distance fields elsewhere, with GI in fog and translucent surfaces, scalable tiers and camera-following
  probe GI as the low tier; all measured against path-traced references.
- **A reference path tracer** (GPU, with a CPU fallback that cross-checks it) that renders the ground
  truth the real-time renderer is measured against, plus per-pass GPU timing and perf budgets.
- **Substrate-style layered materials:** slabs with haze, fuzz, subsurface and thin film, combined by
  layering, mixing and coverage under a per-pixel closure budget.
- **Jolt physics** with character controllers, sensors, contact events and raycasts.
- **Destruction and garments:** meshes fractured offline into breakable pieces that break at runtime
  under strain, impacts and fields, with debris and replayable destruction caches; cloth on an XPBD
  solver in Slang compute on the GPU, with a CPU reference it is checked against.
- **Animation and rigging:** GPU skinning, clips, blend trees and state machines with Godot
  `AnimationTree` semantics, and retargeting by bone name; **procedural rigs** in the style of
  Control Rig, as text (`.rig.ron`): two-bone, FABRIK and CCD IK, aim, look-at, constraints and
  ground probes, compiled once per skeleton and evaluated with no allocation, deterministic in
  simulation or presentation-only; **in-engine keyframing** (`.clip.ron` keyed control curves,
  previews, auto-key on gizmo drags), baking to plain skeleton clips, and a mirrored pose library.
- **Navigation:** Recast/Detour navmeshes, click-to-move, crowds with avoidance and LOD, and lane traffic.
- **Bring your game:** glTF and FBX import, Godot 4 projects, and Unreal 5.4+ levels through an
  exporter plugin. Agents translate GDScript to Rust and Blueprints to gameplay graphs, checked
  against the source engine's own results. Unity import is planned (M17).
- **Runtime AI without an LLM:** behavior trees, utility scoring and perception (sight, hearing,
  damage, memory), deterministic and replayable, with an optional, sandboxed LLM planning hook.
- **Actor Intelligence:** enemies, allies or animals, each described by a short text profile and a brain that
  several kinds can share. They pick where to stand, take turns attacking, call for help, dodge, flee and
  protect each other. Build brains in a visual editor, watch them decide while the game runs, and change
  one without stopping it.
- **Sparx GPU particles:** effects as declarative text (`.vfx.ron`) whose emitters stack small Slang
  modules, compiled to Spawn and Update compute kernels; sprites, ribbons and meshes drawn indirectly,
  collision against depth and the global distance field, lit by Photon, casting shadows, deterministic
  and replayable, authored by a Studio VFX artist.
- **Audio:** our own mixer and spatial audio.
- **Editor:** React panels around a native viewport in a Tauri shell, laid out like Godot (Metal on
  macOS; Vulkan in an X11 window on Linux). It edits the same live scene your agents do.
- **Plugins:** WebAssembly, native or external programs that add components, importers, generators and
  MCP tools, trusted only by a person's approval.
- **Standalone builds:** one command, one MCP call or File → Export… turns a project into a game that
  runs on its own: a `.app` for macOS or a folder for Linux, with cooked assets, precompiled shaders
  and licence notices.

---

## ✅ Capabilities available today

What is built, tested and usable on `main` (macOS on Metal; Linux on Vulkan, built from source).
Each item is covered by tests in its crate, and each milestone by an executable gate.

<details open>
<summary><b>🤖 Agents and tools</b></summary>

- **Engine API** with a JSON Schema for every method and component, served to agents as an **MCP
  server** (`concordia-mcp`), the `concordia` CLI and the editor alike.
- **Headless runs** with screenshots, render stats, debug views, log tailing and input injection.
- **Command log:** every change is an undoable transaction with its actor (human or agent role),
  persisted across restarts; text files (graphs, rigs, clips, pose libraries, garments, fracture
  recipes) are undoable byte for byte too, all-or-nothing across files and entities.
- **Deterministic replays** (format 2) that verify tick by tick at any thread count, with
  checkpoints, field-level diffs, re-blessing and **playtest assertions** (`within 300 ticks: …`).
- **Agent Studio:** a configurable team of role agents compiled to Claude Code subagents, skills,
  rules and enforcement hooks; a text task board, questions, per-role tool and path scopes and
  per-role tool budgets.

</details>

<details>
<summary><b>🧱 Core and simulation</b></summary>

- **Terra ECS** (archetypes, Mass-style processors with declared access, deterministic parallel
  scheduling, shared and chunk components, tags, command buffers, signals and observers, templates
  and traits, spawners, simulation and representation LOD).
- **Reflection** for every type (schemas, defaults, ranges, canonical hashing, a compact wire format).
- **Canonical text formats** (RON) for scenes, prefabs, materials, animation graphs, gameplay graphs,
  behavior trees and team configs; binary data only in a content-addressed cache.
- **Scripting:** native Rust modules and sandboxed WASM components (fuel limits, NaN
  canonicalization, AOT cache), hot reload with migration of changed components.
- **What scripts can do (M21):** spawn prefabs and scenes by path, travel between levels or stream them,
  trace and overlap the world, hear overlap events, drive animation, sounds, effects, materials, lights
  and runtime meshes, build and paint UI, run timelines and tweens, slow or pause game time, keep
  game-wide state in subsystems, and read data assets and noise.
- **Input:** Enhanced Input-style actions with triggers, gamepads with dead zones and remapping, pinch
  gestures, and listeners that can consume an event.
- **Save games and settings:** save slots and user settings after Unreal's model, written atomically and
  recorded in replays.
- **Physics:** Jolt (rigid bodies, characters, sensors, contacts, raycasts, hull and compound
  colliders, impact events, bodies added mid-play), deterministic.
- **Destruction:** offline fracture (`concordia-fracture`: a Manifold-based cutter with five
  patterns, convex hulls, `.breakable.ron` recipes and `fracture.generate`), a connection graph with
  cluster levels, breaking on Jolt from strain and impacts, fields (strain, crumble, anchor, kill,
  force, impulse, sleep, disable), a debris budget, pieces drawn as instanced draws, and destruction
  caches that record, play back, rebuild from a replay and export as `.dcache` files. Fractured
  pieces don't yet keep the source mesh's UVs and normals (planned).
- **Garments:** `.garment.ron` assets (`concordia-cloth`) on an XPBD solver with a CPU reference and
  a GPU solver in Slang compute (with a deterministic mode); collision with body proxies, friction,
  wind and fields, simulation LOD, painted backstop, stiffness and damping maps, garments worn by
  animated characters. Self-collision runs on the CPU only for now.
- **Destruction and cloth tools:** Studio roles get the fracture, destruction and cloth tools; the
  editor has Fracture and Garment paint panels and debug layers for bonds, clusters, strain, fields
  and constraints. The `examples/m8-quarry` scene shows both.
- **Animation:** GPU skinning, clips, blend trees and state machines, retargeting, animation events,
  bone attachments and property tweens.
- **Animation graphs, version 2 (M13):** the Godot AnimationTree features M2 left out, with Unreal's
  semantics where the engines differ (ADR-0282): curved and split one-shot fades, abort and fade-out
  requests, deterministic autorestart with a seeded random delay, additive one-shots
  (`mix: Add`), transition auto-advance and self-transitions, loop-end breaks, state-machine
  advance expressions (ADR-0280), several transitions per tick, and a TimeSeek node. Version 1
  files migrate on read with their poses unchanged, and each feature is checked against the
  output of a headless Godot 4.7 oracle.
- **Rigging (`concordia-rig`):** `.rig.ron` rigs of named units with setup, forward and backward
  events; core and math units, two-bone/FABRIK/CCD IK, aim, look-at, parent/position/rotation/scale
  constraints, swing-twist limits, distributed rotation and physics ground probes; custom units in
  Rust; a unit catalogue for agents (`concordia://rig/units`). Rigs run as Simulation (hashed,
  replay-fingerprinted) or Presentation (render-only) and pose edit-world views live.
- **Keyframing and baking:** `.clip.ron` control curves (Hermite with clamped auto tangents),
  `anim.key_set/get/delete`, `anim.preview`, live control playback, `rig.bake` to bones or back to
  controls with key reduction, baking at import so shipped games play plain clips, and
  `.poselib.ron` pose libraries with mirroring. Agents build and check rigs with `rig.validate`,
  `rig.apply` and `rig.evaluate`; the Studio animator owns rigs, clips and poses.
- **Navigation and crowds:** Recast/Detour navmeshes, path following, click-to-move, crowds with
  avoidance, lane traffic.
- **Audio:** an own mixer, buses, spatial emitters and cues, with pitch and bus per sound.
- **In-game UI:** controls, rich text, fonts, style boxes, tabs, dropdowns, custom painting, UI materials
  and render targets.
- **Import:** glTF, FBX and OBJ models and textures, optional levels of detail, procedural content
  generators.
- **Bring your game (M5):** `concordia import godot <project>` and `concordia import unreal <bundle>`
  (`import.scan`, `import.run`, `import.report`, `import.licenses`) map scenes, materials, physics,
  animation, navigation, UI, audio, particles and environment as one undoable transaction, with an
  import report, a provenance sidecar and a licence report that informs and never decides. The
  `translate.*` tools take GDScript to Rust and Blueprints to gameplay graphs, one verified
  translation unit at a time, verified against the source engine's tests and traces. The MIT
  Godot sample (`examples/godot-sample`) imports and plays with its translated scripts
  (`examples/godot-sample-port`), deterministic at any thread count, and its Unreal counterpart's
  BP_Door runs as a gameplay graph (`examples/unreal-sample-port`). Guides:
  [`porting-from-godot.md`](docs/guides/porting-from-godot.md),
  [`importing-from-unreal.md`](docs/guides/importing-from-unreal.md) and
  [`porting-from-unreal.md`](docs/guides/porting-from-unreal.md).
- **A deeper Godot import (M21):** binary `.res` files, `.gdshader` and VisualShader materials, decals,
  particles, property tracks, themes, signal connections, collision groups and environments, with
  shading, light units and tonemapping fitted to Godot's own measured output.

</details>

<details>
<summary><b>🎨 Rendering</b></summary>

- **Backends:** Metal (macOS) and Vulkan (Linux; the full render suite runs under Mesa lavapipe with
  validation in CI and on an NVIDIA RTX 3090, with acceleration structures and ray queries on
  hardware), behind one RHI with bindless resources, 3D textures, a render graph and per-pass GPU
  timing.
- **Materials:** clustered forward PBR, image-based lighting, Substrate-style layered materials
  (haze, fuzz, subsurface, thin film); two UV sets with a set and a texture transform per slot
  (`KHR_texture_transform`, FBX's second set), triplanar projection in world or object space, and
  `uv`, `uv1` and `texel_density` view modes.
- **Material graphs and Slang materials (M21):** a node-based material editor, plus hand-written Slang as
  a checked escape hatch; World Position Offset, pixel depth offset, scene colour and depth, additive
  and premultiplied blending, toon and custom lighting, sky and fog materials, and per-instance
  parameters.
- **In the scene (M21):** clustered decals, billboards and 3D text, scriptable instanced meshes, and
  materials drawn into render targets.
- **Automatic UVs:** our own deterministic unwrapper in Rust (chart growth, LSCM with an exact sparse
  solve, chart merging and a hole-filling packer) gives a mesh without UVs a `uv0` and, on request,
  any mesh a unique `uv1` for baking and painting: 0 flips and 0 overlaps, bounded stretch and
  identical output at any thread count. It runs at import (`uvs` and `uv1` sidecar settings, cached),
  for OBJ files, generated rocks and canyon tiles, and Godot's static-lightmap meshes; agents call
  `asset.unwrap` (one undo step), `asset.uv_stats` and `asset.uv_layout`, a chart-mask PNG to paint
  over.
- **Geometry:** offline meshlets, GPU scene buffers, mesh-shader and compute/indirect meshlet paths,
  GPU frustum, normal-cone and two-pass HZB occlusion culling; a 22-million-triangle canyon test scene.
- **Shadows:** virtual shadow maps for directional, spot and point lights with page caching (per view)
  and a static/dynamic split, soft shadows from sized lights (PCSS, or SMRT opt-in), translucent and
  coloured shadows through glass, foliage, fog and particles, stable under TAA; cascaded shadow maps
  as fallback; a shadow transmittance view and shadow counters in `render.stats`.
- **Particles (Sparx):** `.vfx.ron` effects with 23 built-in modules and custom Slang modules,
  data interfaces (transforms, depth and distance-field collision, curves, textures, gameplay
  parameters), GPU sorting, sprites, ribbons and meshes, effects in fog and translucency,
  `vfx.validate`/`vfx.stats`, deterministic replays, and a CPU reference simulator for tests.
- **Anti-aliasing and upscaling:** own TAA and TAAU (jitter, history, exposure, motion vectors for
  rigid and skinned meshes), on by default; MetalFX on Apple GPUs.
- **Post-processing (M16):** bloom and auto-exposure (both on by default), white balance and grading with
  LUTs, depth of field, motion blur, lens effects and post-process materials.
- **Photon global illumination** (`[render] gi = "photon"`, on by default; DDGI probes where the
  device can't run Photon):
  - mesh distance fields built offline (`concordia-sdf`) and a global distance-field clipmap on the GPU;
  - a surface cache of cards, captured, lit directly and by radiosity, and recaptured as the scene
    changes;
  - tracing through hardware ray queries where the GPU has them, distance fields elsewhere, and the
    screen, with a far field past the clipmap and sky occlusion;
  - a final gather from the screen with a spatial filter and a two-cascade radiance cache around the
    camera, following moving lights, objects and the camera;
  - traced reflections with a lobe per material closure;
  - tiers (`low`, `medium`, `high`; `[render] gi_tier`, `render.set_gi`) chosen by the GPU's
    features, with DDGI-style probes as the low tier, a GI report and per-pass timing in
    `render.stats`, and view modes for the surface cache, cards, distance fields, screen gather, radiance
    cache and indirect light alone. The Studio tech artist has a skill for tuning it.
  - Measured against path-traced references; the views that still miss their quality bars (some
    indirect views, contact GI and mirror reflections) are recorded as known gaps, and GI's frame
    budgets are not set yet.
- **Translucency and fog:** a sorted translucent pass whose surfaces are shadowed too; a froxel fog
  volume (`[render.fog]`, `render.set_fog`) lit by the sun, lights and Photon's GI, which also lights
  translucent surfaces.
- **Reference path tracer** (GPU, on ray-tracing hardware where present, with a CPU cross-check;
  full or indirect-only light, fog and transmission) and FLIP-based image tests against it.

</details>

<details>
<summary><b>🕸️ Visual gameplay graphs</b></summary>

- **`.graph.ron`** graphs (Event, Function, Behavior, Utility kinds) as diffable text, with UUIDv7
  node ids and a semantic hash that ignores layout.
- **A node library generated from the engine:** get/set for every component and field, raise/receive
  for every signal, math, logic, vectors, flow control and `#[graph_node]` Rust functions.
- **A type checker** whose diagnostics name the node and pin to fix, with suggestions.
- **Compiled to sandboxed WebAssembly** that reads and writes component columns in place, with an
  interpreter that matches it bit for bit; graphs run as script modules with fuel limits and hot
  reload that keeps their variables.
- **Authoring over MCP** (`graph_list_nodes`, `graph_apply`, `graph_check`, `graph_compile`,
  `graph_read`, `graph_trace`) and a **Graph panel** in the editor (React Flow), live as agents edit,
  with every edit attributed and undoable. Studio skills teach agent roles to author graphs.
- Today a graph works on its own entity; reading other entities, queries and loops come later.

</details>

<details>
<summary><b>🧠 Runtime AI</b></summary>

- **Brains:** behavior trees from `.bt.ron` files over a typed blackboard: sequences, selectors,
  parallels, utility and random selectors, conditions that interrupt (abort modes), cooldowns, loops,
  time limits; tasks for movement (navigation), animation, facing, casting and running graphs.
- **Actors in the game's hands (M23a):** scripts switch an actor's brain on, off or to another tree, tell
  it things, and carry out the actions it asks for.
- **Where to stand (M23a):** `.query.ron` position queries generate, filter and score points (distance,
  line of sight, path length, angle), and `ai.query_run` shows agents every point's score.
- **Acting together (M23a):** groups with roles and a shared noticeboard, turn-taking pools (such as two
  attackers at a time), shared places around a target, and calls for help.
- **Behavior profiles (M23a):** one text file says who an actor is, what it cares about and what it may do;
  stackable variants such as `hard` or `frightened` change it in play.
- **Watching actors (M23a):** `ai.history` tells what an actor chose lately, each option's score and why
  its tasks ended, without stepping the game; debug layers draw senses, memory, turns, places and queries.
- **The behavior editor (M23b):** brains as trees you build by hand, profiles and position queries as forms,
  score curves you drag. Watch an actor's running steps light up, step back through what it decided, and
  Apply a changed brain without stopping the game. Agents make the same edits through the same API.
- **Moves (M23a):** strafe, keep distance, dodge, flee, patrol, wander, investigate and stay near.
- **A playable test arena (M23c):** `just arena` opens fights against swarmers, a brute, archers and a
  caller, one beside a guard who protects you, a mixed fight, a three-phase boss and a crowd of fifty. All
  its combat lives in the game's own script, as an example to copy; `just arena ai_turns,ai_senses` draws
  whose turn it is and what each actor senses. Fifty enemies hold 60 fps on an M3 Pro.
- **Utility scoring:** response curves (linear, polynomial, logistic, logit, piecewise), IAUS
  compensation, momentum, seeded top-N selection.
- **Perception:** sight cones with line of sight through physics, hearing with falloff, damage,
  factions and a decaying memory that feeds the blackboard.
- **Deterministic:** every choice is an `ai.Decision` signal (assertable in playtests); 500 agents give
  the same world hash at any thread count; time slicing keeps the per-tick cost bounded
  (about 0.5 ms for 500 agents in a debug build). `ai.inspect` and `ai.trace` show what a brain is doing.
- **Optional LLM planning:** a `Plan` task can ask a model *the game ships with* to choose among
  actions, validated against a schema and falling back to the tree; answers are recorded so replays
  need no model. The default build contains no model runtime or network client, and a developer's
  Claude subscription is never used at runtime.

</details>

<details>
<summary><b>🖥️ Editor</b></summary>

- A Tauri shell with React panels around a native viewport (Metal on macOS; Vulkan in an X11 window on
  Linux): scene tree, inspector with generated widgets, file system, material inspector, gizmos,
  output, agent activity, team questions, the Studio board and the Graph panel; rig control gizmos
  with a rig overlay and debug view, a RigInstance inspector, `.rig.ron` editing and auto-key. It edits the same live
  scene as your agents, through the same API.
- **A tabbed workspace (M18):** scenes, code, graphs, materials, animations and the task board open as
  full-size tabs, with separate colours for your work and your agents', icons, sounds and a status bar.
- **Animation editors (M20):** a Sequence editor (skeleton tree, preview, timeline, notifies, curves and
  bone layers) and an Animation Blueprint editor (blend graphs, state machines, transition rules and a
  live preview), laid out as in Unreal. Agents make the same edits with `anim.*` and `animgraph.*`.
- **Import and Export** from the File menu.

</details>

<details>
<summary><b>🔌 Plugins</b></summary>

- **Extend the engine without forking it (M6):** plugins add components, systems, importers, generators
  and API methods, and their methods become MCP tools as soon as they are enabled.
- **Three kinds:** sandboxed WebAssembly, native Rust, and external programs run per request.
- **Trust is a person's decision:** native and external code runs only after a human approves its exact
  hash; a WebAssembly plugin gets only the capabilities a human grants.
- **Pinned and safe to remove:** plugins come from a folder or a pinned git commit, are locked in
  `evolve.lock`, and a scene keeps a missing plugin's data byte for byte.
- `concordia plugin new` writes a tested template. Guide: [`plugins.md`](docs/guides/plugins.md).

</details>

<details>
<summary><b>🌐 Networking</b></summary>

- **The basics (M22):** encrypted QUIC sessions with join mid-game and reconnect, a server
  in charge, replicated fields and RPCs declared with one attribute, ownership, relevance by distance,
  dormancy and a byte budget per player.
- **Hiding the distance:** a player's own movement and actions show at once and are corrected if the server
  disagrees; others move smoothly; shots are checked against what the shooter saw. All of it is configurable,
  and `just coop 2 75 10 0.01` plays the co-op sample at a 150 ms round trip.
- **Play with friends you don't have:** choose 1 to 4 client windows beside Play. The editor becomes the
  server, and each client's lag, jitter and loss can be changed while it plays.
- **For agents:** `net.session.start`, `net.session.stop`, `net.inspect` (what each client sees, and why)
  `net.stats` and `net.playtest.*` (the same play-tests, without windows if you like). A server's replay reproduces the session, and hash checks name the first component
  that differs.
- **Dedicated servers:** `concordia package --server` packs your game with a server that needs no GPU or window.
- **Not yet:** a full-scale run with 100 players.

</details>

<details>
<summary><b>📦 Shipping a game</b></summary>

- **`concordia package`** builds the game for the machine it runs on (macOS on Apple silicon, Linux
  x86-64), with an archive to hand out and a report. Agents use `package_build` and `package_report` over
  MCP; the editor has File → Export….
- **Nothing to install for players:** no Rust, shader compiler, Node or source assets. Shaders are
  compiled ahead of time and native scripts are linked into the game's own player.
- **One pack:** only what the game's scenes reach is cooked in, compressed and with editor-only data
  removed. Packaging the same project twice gives byte-identical packs.
- **Saves, settings and logs** go to the player's own folder. Players can set quality, resolution
  scale, a frame-rate limit and volumes; a Mac starts at low quality.
- **Even frames:** on a fast screen, a game that can't reach its full rate is held to a steady one
  (Metal only so far). The Lamplight sample plays at a steady 60 fps at low quality on an M3 Pro
  MacBook.
- **The same game everywhere:** a replay gives the same world hashes in the editor's engine and in
  the package, on macOS and on Linux.
- **Licences:** each build carries third-party notices and its assets' licence report.
- **Not yet:** Windows builds (after Unity import), Apple signing and notarization (macOS asks players
  to confirm the first launch), and packaging for one platform from another.

</details>

---

## ⚖️ How it compares

Unreal, Unity and Godot are excellent, mature engines with huge communities, and today they can do far
more than Concordia can. Here is where we are going differently.

| | **Concordia** | **Unreal** | **Unity** | **Godot** |
|---|---|---|---|---|
| **License** | MIT or Apache-2.0 | Source-available, proprietary EULA | Proprietary | MIT |
| **Royalties / fees** | None, ever | Royalty above a revenue threshold | Paid tiers above a revenue threshold | None |
| **Core language** | Rust | C++ | C++ (closed) | C++ |
| **Gameplay code** | Rust, WASM (many languages), visual graphs | C++, Blueprints | C# | GDScript, C#, GDExtension |
| **Designed for AI agents** | ✅ From day one: MCP, schemas, headless, replay, attribution | ➖ Built-in MCP and agent assistant since 5.8–5.9 (experimental) | ➖ Via plugins | ➖ Via plugins |
| **AI dev team built in** | ✅ Agent Studio | ❌ | ❌ | ❌ |
| **Needs an LLM API key** | ❌ Never | n/a | n/a | n/a |
| **Scenes as diffable text** | ✅ Always (canonical RON) | ❌ Binary `.umap` | ➖ YAML with "Force Text" | ✅ `.tscn` |
| **Every edit attributed and undoable** | ✅ Command log | ➖ Editor undo | ➖ Editor undo | ➖ Editor undo |
| **Deterministic replay** | ✅ Across thread counts | ➖ Replay system, not deterministic | ❌ | ❌ |
| **High-end rendering** | 🛠️ Largely in (meshlets with GPU culling, virtual shadow maps, TAAU, Photon GI and reflections, froxel fog); meshlet LODs, GI performance and quality gaps next | ✅ Nanite, Lumen | ✅ HDRP | ➖ Improving |
| **Game AI** | ✅ Behavior trees, utility, perception, position queries, groups; deterministic and replayable | ✅ Behavior trees, EQS | ➖ Packages | ➖ Add-ons |
| **Large-scale simulation** | 🛠️ Terra (Mass-style), in progress | ✅ Mass | ✅ DOTS/ECS | ➖ |
| **Platforms** | macOS now; Linux from source (Vulkan); Windows game builds after Unity import (Vulkan) | Everything | Everything | Everything |
| **Maturity** | Pre-alpha | Decades | Decades | 10+ years |

✅ yes · ➖ partly · ❌ no · 🛠️ being built

---

## 🧩 Feature matrix: Unreal, Godot and Concordia

What each engine has built in. ✅ supported · ❌ not built in · 🗓️ planned for Concordia (in a milestone plan or the backlog).

| Feature | Unreal 5.9 | Godot 4.x | Concordia |
|---|:---:|:---:|:---:|
| **Rendering** | | | |
| Physically based materials | ✅ | ✅ | ✅ |
| Node-based shader graph | ✅ | ✅ | ✅ |
| Virtualized geometry (Nanite / meshlets with GPU culling) | ✅ | ❌ | ✅ |
| Dynamic global illumination | ✅ Lumen | ✅ SDFGI, VoxelGI | ✅ Photon |
| Virtual shadow maps | ✅ | ❌ | ✅ |
| Hardware ray tracing and a path tracer | ✅ | ❌ | ✅ |
| Volumetric fog | ✅ | ✅ | ✅ |
| Post-processing (bloom, auto exposure, depth of field, grading) | ✅ | ✅ | ✅ |
| Decals | ✅ | ✅ | ✅ |
| GPU particles | ✅ Niagara | ✅ | ✅ Sparx |
| Temporal anti-aliasing and upscaling | ✅ | ✅ | ✅ |
| Gaussian splats | ✅ experimental | ❌ | 🗓️ |
| **Animation** | | | |
| Skeletal animation, blend trees and state machines | ✅ | ✅ | ✅ |
| Rigging and inverse kinematics | ✅ Control Rig | ✅ | ✅ |
| Animation editors | ✅ | ✅ | ✅ |
| Retargeting | ✅ | ✅ | ✅ |
| Morph targets (blend shapes) | ✅ | ✅ | 🗓️ |
| Motion matching | ✅ | ❌ | 🗓️ |
| Cinematic sequencer | ✅ Sequencer | ❌ | 🗓️ |
| Facial animation and lip sync | ✅ | ❌ | 🗓️ |
| **Physics** | | | |
| Rigid bodies, characters, sensors | ✅ Chaos | ✅ | ✅ Jolt |
| Destruction (fracture) | ✅ | ❌ | ✅ |
| Cloth | ✅ | ✅ soft bodies | ✅ |
| Ragdolls | ✅ | ✅ | 🗓️ |
| Vehicles | ✅ | ✅ | 🗓️ |
| **World** | | | |
| Terrain | ✅ Landscape | ❌ | 🗓️ |
| Procedural content generation | ✅ PCG | ❌ | ✅ |
| Navigation meshes and crowds | ✅ | ✅ | ✅ |
| Level streaming | ✅ | ❌ | ✅ |
| World partition (automatic cell streaming) | ✅ | ❌ | 🗓️ |
| **Gameplay** | | | |
| Visual scripting | ✅ Blueprints | ❌ | ✅ graphs |
| Behaviour trees | ✅ | ❌ | ✅ |
| Environment queries (EQS) | ✅ | ❌ | ✅ |
| Visual behaviour tree editor with live debugging | ✅ | ❌ | ✅ |
| Large-scale ECS simulation | ✅ Mass | ❌ | ✅ Terra |
| In-game UI | ✅ | ✅ | ✅ |
| Audio mixer and spatial audio | ✅ | ✅ | ✅ |
| Save games and user settings | ✅ | ✅ | ✅ |
| **Networking** | | | |
| Replication and RPCs | ✅ | ✅ | ✅ |
| Client prediction | ✅ | ❌ | ✅ |
| Dedicated servers | ✅ | ✅ | ✅ |
| **Tools and workflow** | | | |
| Visual editor | ✅ | ✅ | ✅ |
| Scenes as diffable text | ❌ | ✅ | ✅ |
| Imports other engines' projects | ❌ | ❌ | ✅ Godot, Unreal |
| MCP and AI agents in the editor | ✅ experimental | ❌ | ✅ |
| A built-in AI dev team | ❌ | ❌ | ✅ Agent Studio |
| Deterministic replay | ❌ | ❌ | ✅ |
| Every edit attributed and undoable | ❌ | ❌ | ✅ |
| **Shipping** | | | |
| Standalone game export | ✅ | ✅ | ✅ macOS, Linux |
| macOS | ✅ | ✅ | ✅ |
| Linux | ✅ | ✅ | ✅ |
| Windows | ✅ | ✅ | 🗓️ |
| Mobile | ✅ | ✅ | 🗓️ |
| Consoles | ✅ | ❌ | 🗓️ |
| Web | ✅ experimental | ✅ | 🗓️ |

Built-in features only: add-ons and marketplace plugins don't count. Godot's console ports, for example, come from third parties. Unreal 5.9 and Godot 4.x were checked on 2026-12-12; Concordia's column was updated on 2026-12-29.

---

## 💡 Why choose Concordia?

- **You build games with AI agents, or want to.** Concordia is the only engine where agents are
  first-class users rather than an afterthought. They don't guess; they query schemas, take
  screenshots, run replays and prove their work.
- **You want to own your engine.** MIT or Apache-2.0, no royalties, no runtime fees, no license that
  can change under you. Fork it, ship it, sell it.
- **You want a codebase you (and your agents) can actually read.** Small crates, strong types, an
  `AGENTS.md` in every crate, tests for everything. Changing the engine is as approachable as making
  the game.
- **You care about reviewable work.** Text scenes, a full command log and per-role attribution mean
  every change made by every agent can be diffed, reviewed and rolled back.
- **You want high-end results without high-end lock-in.** The roadmap aims at Unreal-class geometry,
  lighting, shadows, particles and destruction, all in the open.
- **You're bringing a game with you.** Godot and Unreal content imports today (Unity is planned), and
  agents translate the logic, verified with tests and replays.

---

## 📦 Install

> [!TIP]
> **Our goal: one command to install, one command to build, one command to test.** The installers are
> still being written. Until they land, the "build from source" steps below are what works today, and
> `just doctor` tells you exactly what is missing.

### 🍎 macOS (available now)

**Requirements:** a Mac with Apple Silicon running macOS 26 or later, and Xcode with the Metal toolchain.

<details open>
<summary><b>Coming soon: the one-line install</b></summary>

```sh
# Planned, not yet available
curl -fsSL https://<launch-domain>/install.sh | sh     # or: brew install concordia
concordia new my-game && cd my-game && concordia run
```

</details>

<details open>
<summary><b>Build from source (works today)</b></summary>

**1. Install the prerequisites** (one time):

```sh
xcode-select --install                     # command-line tools (install full Xcode for Metal)
brew install rustup just node git
rustup-init -y                             # the repo pins its exact Rust version for you
corepack enable pnpm                       # pnpm for the editor UI
cargo install --locked cargo-nextest cargo-deny cargo-insta wasm-tools wasmtime-cli cargo-component
```

**2. Get the code and check your setup:**

```sh
git clone https://github.com/dan-strohschein/concordia.git
cd concordia
just doctor                                # lists anything missing and how to fix it
```

**3. Build:**

```sh
cargo build --workspace                    # the engine, the CLI and the MCP server
just slang-fetch                           # the pinned Slang shader compiler
```

**4. Test:**

```sh
just test                                  # every test and doc test
just lint                                  # rustfmt + clippy, warnings are errors
just ci                                    # everything CI runs
just gate M1                               # a full milestone gate
```

**5. Install the `concordia` CLI** on your `PATH`:

```sh
cargo install --path crates/concordia-cli
```

**6. Make something:**

```sh
concordia new my-game                      # project, scene, .mcp.json and Agent Studio
cd my-game
concordia run                              # open the window and play
concordia studio sync                      # generate your Claude Code agent team
claude                                     # start Claude Code: it sees the engine as tools
```

Or open the editor on a sample project, from the repo:

```sh
just editor examples/m1-physics-stack
```

</details>

### 🐧 Linux (Vulkan, build from source)

The engine, its Vulkan renderer, `concordia run` windows (X11 and Wayland) and the editor's native
viewport (X11) build from source on Linux. CI tests them on Mesa's software Vulkan (lavapipe) under
the Khronos validation layers, and every suite, the gates included, also runs on an NVIDIA RTX 3090
(a self-hosted runner, started by hand), where the editor's viewport presents on the GPU. Packages
and an installer arrive in mid-2027.

**Requirements:** a Vulkan 1.3 driver (Mesa, NVIDIA or AMD), Rust (pinned by the repo), Node and pnpm
for the editor. On Ubuntu 24.04:

```sh
sudo apt-get install libvulkan1 mesa-vulkan-drivers vulkan-validationlayers libasound2-dev libudev-dev
# the editor (Tauri on WebKitGTK):
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev \
  libjavascriptcoregtk-4.1-dev librsvg2-dev libxdo-dev libssl-dev
```

**Build, test and run:**

```sh
git clone https://github.com/dan-strohschein/concordia.git && cd concordia
just doctor                                # checks Rust, Node and the rest
just slang-fetch                           # the pinned Slang shader compiler
cargo build --workspace
just test
cargo install --path crates/concordia-cli
concordia gpu-probe --backend vulkan       # what your GPU offers
concordia run --project examples/m1-physics-stack
just editor examples/m1-physics-stack      # under Wayland: GDK_BACKEND=x11 for the native viewport
```

`CONCORDIA_BACKEND=vulkan` (or `[render] backend = "vulkan"` in a project) picks Vulkan explicitly;
`auto`, the default, is Metal on macOS and Vulkan elsewhere. `CONCORDIA_VULKAN_VALIDATION=strict`
turns on the validation layers and fails on any error they report.

<details>
<summary><b>Coming in mid-2027: packages</b></summary>

```sh
# Planned, not yet available
curl -fsSL https://<launch-domain>/install.sh | sh     # plus .deb, .rpm and Flatpak packages
```

</details>

### 🪟 Windows (game builds after Unity import; the editor in mid-2027)

Windows game builds come after Unity import (on Vulkan). The editor, an installer and Direct3D 12 follow in mid-2027. The plan:

```powershell
# Planned, not yet available
winget install Concordia                             # or the .msi installer

# Build from source
git clone https://github.com/dan-strohschein/concordia.git; cd concordia
just doctor
cargo build --workspace
just test
cargo install --path crates/concordia-cli
```

---

## 🤖 Use it with Claude Code

No API key, no extra billing: Concordia is a tool provider, and your subscription does the thinking.

1. `concordia new my-game` writes a `.mcp.json` that registers the engine's MCP server.
2. `concordia studio sync` turns `studio/` into `.claude/agents/`, skills, rules and hooks.
3. Start `claude` in the project. Your session is the **Director**; it hands work to the role
   subagents, and they act only through the engine's API.

Then ask for things like *"Build an arena with a physics stack of crates, take a screenshot, and save
the scene"*, and watch it happen live in the editor.

> [!IMPORTANT]
> If `ANTHROPIC_API_KEY` is set in your shell, Claude Code bills the API instead of your subscription.
> `just doctor` warns you about it.

The agent guide to the Engine API is at [`docs/guides/agents-engine-api.md`](docs/guides/agents-engine-api.md).
Bringing a game? See [`docs/guides/porting-from-godot.md`](docs/guides/porting-from-godot.md) and
[`docs/guides/importing-from-unreal.md`](docs/guides/importing-from-unreal.md).

Ready to share it? Build a standalone game for your own platform:

```sh
just players                                      # once: builds the player that games ship with
concordia package --project my-game               # writes the game to my-game/dist
```

---

## 🗺️ Roadmap

Every milestone ends in an executable gate test.

| Milestone | What it brings | Status |
|---|---|---|
| **M-1** Toolchain & scaffold | Pinned toolchain, CI, WASM components | ✅ Gate passed |
| **M0** Headless core | ECS, reflection, command log, text scenes, Engine API, MCP | ✅ Gate passed |
| **M1** See it | Metal RHI, render graph, PBR, glTF, Jolt, input, editor v1 | ✅ Gate passed |
| **M3s** Agent Studio | Team config, task board, `studio sync`, enforcement, Studio panel | ✅ Checkpoint passed |
| **M2** Engine breadth | Terra Mass core, scripting, replay, materials, FBX, animation, navigation, crowds, traffic, audio, UI | ✅ Gate passed |
| **M3** Closed loop & Studio v1 | Replays with playtest assertions, generated-content plugins, Studio v1 | ✅ Gates passed (closing once the author rechecks the windowed items) |
| **M4** Unreal-class visuals | Path-traced references, **Vulkan**, meshlets with GPU culling, virtual shadow maps, dynamic GI, visual graphs, runtime AI | ✅ Done. Meshlet LODs and perf budgets moved to M7; Vulkan ray tracing and the new defaults landed in M9 |
| **M5** Bring your game | Godot import and GDScript translation, Unreal exporter plugin and import with Blueprint translation, licence reports, UV sets and triplanar materials | ✅ Done (2026-12-04). Gate green on Linux/Vulkan; known gaps moved to M7 (7.0k), the Mac and real-Unreal checks and the private port gate to the pre-release list; Unity moved to M17 |
| **M6** Evolve | Native, WebAssembly and external-program plugins whose APIs become MCP tools, with human approval and capability grants | ✅ Done (2026-12-06). Gate green on Linux/Vulkan; known gaps moved to M7 (7.0p) |
| **M7** Terra at scale, performance and quality | 100,000 crowd agents at 60 Hz, deterministic; the engine's perf budgets and the quality and cost gaps M5 and M8–M12 recorded | 🛠️ In progress, and next up (7.0, the Terra rename, done; 7.0d started). Holds the known gaps from M9 (lighting, 7.0d), M10 (shadows, 7.0g–h), M11 (particle budgets, 7.0b/7.0b2) M12 (rig evaluation, 7.0i) and M5 (import and translation, 7.0k), plus shader hot reload (7.0e) and per-piece GI for fractured bodies (7.0f) |
| **M8** Advanced physics | Destruction and GPU garments, plus Vulkan on real GPUs | ✅ Done. Fractured pieces keeping the source's UVs (8.15) is still planned; the agent demo and the perf budgets moved to M7 |
| **M9** Photon | Fully dynamic GI and reflections, translucency and fog | ✅ Done (2026-11-30). Photon is the default GI; its frame cost and known quality gaps moved to M7 (7.0d), a few Mac-only checks to pre-release testing |
| **M10** Advanced shadows | Translucent and coloured shadows, SMRT for sized lights, the TAA trail behind moving shadows, per-view VSM caching | ✅ Done (2026-12-02). SMRT stays opt-in; quality gaps moved to M7 |
| **M11** Sparx | GPU particles written in Slang, from declarative effect files | ✅ Done (2026-12-01). Perf budgets and the live gate deferred to the perf-tuning stage |
| **M12** Rigging | Procedural rigs (IK, constraints), in-engine keyframing, baking, pose library, rig gizmos | ✅ Done (2026-12-03). Rig perf budgets moved to M7 (7.0i) |
| **M13** Advanced Godot features | The AnimationTree features M2 left out (one-shot fades, transition options, advance expressions, curves) | ✅ Done (2026-12-03). Gate 8 of 8 on Linux/Vulkan, no known gaps; Mac checks on the pre-release list |
| **M16** Post-processing | Bloom, auto-exposure, white balance and grading with LUTs, depth of field, motion blur, lens effects; view modes, `render.stats` and a Studio skill; Godot and Unreal post settings import | ✅ Done (2026-12-05). Bloom and auto-exposure on by default; known gaps moved to M7 (7.0l), Mac checks on the pre-release list |
| **M15** Automatic UVs | Our own deterministic unwrapper: `uv0` for meshes without UVs and a unique `uv1` on request, at import and over MCP (`asset.unwrap`, `asset.uv_stats`, `asset.uv_layout`); an OBJ importer; a `uv1` view | ✅ Done (2026-12-05). Gate green on Linux/Vulkan; speed misses on the largest meshes and other known gaps moved to M7 (7.0m), Mac checks on the pre-release list |
| **M17** Unity import | Unity projects through M5's interchange and translation, with licence reports | Planned (split from M5, ADR-0127) |
| **M18** Nightfall editor | The editor's look and workspace: ion cyan for you, synapse violet for agents, icons, sound, graphs and the task board as full-size tabs, a status bar | ✅ Done (2026-12-06) |
| **M19** Ship it | Export a game as a standalone build: a lean player, cooked assets in one pack, precompiled shaders, a macOS app and a Linux build with licence notices; `concordia package` and over MCP | ✅ Done (2026-12-29). Gate green; Lamplight played from a clean macOS account at a steady 60 fps on an M3 Pro. Windows builds come after M17 |
| **M20** Animation editors | Unreal-style Sequence and Animation Blueprint editors: timeline, notifies, curves, bone layers, blend graphs, state machines, live preview | ✅ Built (2026-12-08). The Blueprint editor's gate test is deferred to the backlog |
| **M21** Port gaps | What porting a full Godot game showed was missing: material graphs and Slang materials, decals, script access to the whole engine, saves and settings, input, UI, and a far more faithful Godot import | ✅ Done (2026-12-26). Full regression green on Linux and Metal |
| **M22** Networking | Dedicated servers, replication, RPCs, configurable prediction; 4 players first, growing to 100+ | ✅ Done |
| **M23** Actor Intelligence | Smarter actors of any kind: behavior profiles, position queries, groups, turn-taking and richer moves (M23a), a behavior editor with live debugging (M23b), a small playable test arena (M23c) | ✅ Done (2026-12-31). Every fight played and approved; 50 enemies hold 60 fps on an M3 Pro. Try it with `just arena` |
| **M24** Advanced Capabilities | Characters with morph targets, facial animation, lip sync and ragdolls (M24a), terrain and world partition (M24b), Gaussian splats (M24c) | Planned |
| **M25** Cinematics | A cinematics engine with dialogue and capture (M25a), a script room for screenplays (M25b), a cinematics crew of agents (M25c) | Planned |
| **M14** CPU-only games | Games that render on the CPU, from M4's path-tracing core | Planned |
| **Mid-2027** | **Linux packages and Windows** | Planned |

The full design is in [`docs/design.md`](docs/design.md), the decisions behind it in
[`docs/adr/`](docs/adr/), and each milestone's plan in [`plans/`](plans/).

---

## 🤝 Contributing

Humans and AI-assisted workflows are equally welcome, under the same rules:

- **Test-first, always.** Write the tests, watch them fail, then make them pass.
- **Clean room.** Never contribute code copied, ported or translated from Unreal or any other
  non-open-source engine. Learn from papers, talks and permissively licensed code. See
  [`docs/clean-room.md`](docs/clean-room.md).
- **Subscription-first.** No change may require an LLM API key.
- **Sign off your commits** (`git commit -s`) under the Developer Certificate of Origin.

Start with [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`AGENTS.md`](AGENTS.md).

## 📜 License

Dual-licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option.

---

## 🏛️ Standing on the shoulders of giants

Concordia is fully inspired by **Unreal**, **Unity** and **Godot**. Their teams showed the world what a
game engine can be, and shared an enormous amount of what they learned in public talks, papers and
documentation. We're grateful to every one of them.

**And it's built in a clean room.** We learn from what they've published, never from their code. Not
one line of Concordia is copied, ported or translated from another engine's source. Every idea is
rebuilt from scratch, in the open, so the engine is free for everyone to use, forever. See
[`docs/clean-room.md`](docs/clean-room.md) for the rules we follow.

We also build on outstanding open-source work, including [Jolt Physics](https://github.com/jrouwe/JoltPhysics),
[Recast & Detour](https://github.com/recastnavigation/recastnavigation),
[Wasmtime](https://github.com/bytecodealliance/wasmtime), [Slang](https://github.com/shader-slang/slang), [ufbx](https://github.com/ufbx/ufbx) and [Tauri](https://github.com/tauri-apps/tauri). Thank you.

<div align="center">

**Built in the open by humans and AI agents, in concord.** ✦

</div>
