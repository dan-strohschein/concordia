# M24c: Gaussian splats (captured places to walk in)
Status: Planned (author decision, 2026-12-30; ADR-0560 Proposed) · Depends on: M1 (Jolt, glTF), M2 (navigation), M4 (virtual shadow maps, temporal, path tracer), M9 (Photon), M19 (the cook and the pack); M24b only for loading captures with cells · Detail level: **24c.1 refined 2026-12-30; 24c.0, 24c.2 and 24c.3 outline** · Estimated effort: ~6–8 weeks of work (rough until 24c.0)

> Added on 2026-12-30 by the author's decision, and split into three parts the same day, each with its own plan and gate: [M24a characters](M24a-characters.md), [M24b worlds](M24b-worlds.md) and **M24c splats** (this file). ADR block 0560–0579.

## Goal & context
Captures of real places, made with a phone or a camera, become places in a game. Nothing in the engine knows about splats today. This part adds import, clean-up, sorting, drawing, collision and simple light, all usable by an agent over MCP.

## Scope / Non-goals
**In scope:** the feature, its Engine API methods and MCP tools, packaging, and a sample.

**Not in scope**
- Training splats from photos (users bring trained files), moving captures and full relighting.
- Any API-keyed service (rule zero).

## Crates & directories
- **New** (name confirmed at 24c.0): `crates/concordia-splat`: splat import, clean-up, compression and proxies.
- **Touched:** `concordia-render`, `concordia-photon`, `concordia-pathtrace`, `concordia-import-gltf`, `concordia-mcp`, `concordia-package`.
- **Elsewhere:** `tests/gates/m24c.rs`, `examples/m24-capture/` (the sample).

## How M24c is built and tested
The author's loop (2026-12-11, and 2026-12-30 for the parts): build each stream, add its new tests, run them, fix what fails, and re-run only the failed ones. **This part has no full test run.** All of M24 gets one, at the very end (24c.3).

It can run beside M24a and M24b in its own worktree. M24a's morphs and M24b's terrain also touch the renderer, so the lead merges them in turn.

## Phases
### Phase 24c.0: Refinement and ADRs
- **Deliverables:** the steps re-checked against the code as it is by then, the open questions answered, the ADRs confirmed, and a budget for each feature on both reference machines.
- **Done criteria:** the author approves the refined plan.

### Phase 24c.1: Gaussian splats
Detail level: **Refined 2026-12-30** · ADR-0567 · Estimate: 5–6.5 weeks

**Objective.** Photo-real captures of real places that players can walk through, beside ordinary game objects that look as if they belong there.

#### The author's decisions (2026-12-30)
| # | Decision |
|---|---|
| S1 | **Places to walk in**, as well as objects and backdrops. A hidden shape gives collision. No moving captures. |
| S2 | **Tint, shadows and simple light.** A capture keeps its own light, game objects shade it, and lamps brighten it roughly. Each part can be turned off. No full relighting. |
| S3 | **PLY, SPZ and glTF** import. |
| S4 | **Clean-up by AI tools:** crop, remove floaters, turn upright, scale and thin out. Nothing changes the original file. |

#### What the code does today
- Nothing knows about splats.
- Sparx sorts particles on the GPU per emitter (`sparx_sort.slang`). A capture needs millions sorted together.
- The translucent pass, the temporal resolve, fog and depth of field all read scene depth.
- `concordia-gen` turns distance fields into meshes (surface nets), and meshoptimizer simplifies them. `TriMesh` colliders and the navmesh take the result.

#### Decisions
| # | Decision | Why |
|---|---|---|
| D1 | **Work from the paper only** (Kerbl et al. 2023). The authors' own code is non-commercial and is never opened. | Clean-room rule. |
| D2 | **Splats are blended in the colour space they were trained in**, in a target of their own, then turned into scene light and laid over the frame. | Trained colours blend as screen colours. Blending them as linear light looks wrong. |
| D3 | **One sort for all captures in view**, by distance. | Two captures that overlap must mix correctly. |
| D4 | **Every capture can have a proxy:** a plain mesh of its solid parts, made by a tool. | Collision, navigation, shadows, lamps and Photon all need a surface. |
| D5 | **Clean-up is a list of steps in a text file**, applied at import. | Same idea as terrain (ADR-0565): readable, undoable, and the source stays whole. |
| D6 | **A budget of splats per frame**, with coarser levels made at import. | A phone scan has a million; a street can have ten. |

#### The file and the component
```ron
// chapel.splat.ron           beside the source file, chapel.spz
(
    version: 1,
    source: "chapel.spz",
    steps: [
        Upright(up: (0.02, 0.99, -0.05)),
        Scale(from: 1.37, to_metres: 2.0),       // a known length in the capture
        CropBox(min: (-6.0, -0.2, -9.0), max: (6.0, 8.0, 9.0)),
        RemoveFloaters(neighbours: 8, distance: 0.3, min_opacity: 0.05),
        Thin(keep: 0.7),
    ],
    colour_detail: 2,                            // 0 to 3: how much colour shifts with the view
    proxy: (voxel: 0.08, solid_above: 0.5, max_triangles: 60000),
)
```
```rust
pub struct SplatCloud {
    pub asset: AssetRef,
    pub tint: [f32; 3],
    pub brightness: f32,          // how bright the capture is in scene light
    pub receive_shadows: f32,     // 0 to 1; 0 turns it off
    pub receive_lights: f32,      // 0 to 1
    pub cast_shadows: bool,       // the proxy casts
    pub light_others: bool,       // Photon bounces the capture's colours onto game objects
}
```
- **Tools:** `splat.import`, `splat.edit` (steps), `splat.proxy`, `splat.stats` (counts, memory, size, floaters, what each step removed), `splat.preview` (overhead and side pictures, with a metre grid).
- **Settings:** `[render.splats] budget = 2000000`, `memory_mb = 512`.

#### Steps
**24c.1a: Reading and cleaning (5–6 days)**
1. `crates/concordia-splat`: readers for PLY and SPZ in Rust, and glTF's splat extension in the glTF importer. Bad numbers, wrong counts and huge files are refused with a reason.
2. Each format's axes and units become ours. Captures rarely know their real size, so the stats say so until `Scale` is set.
3. The clean-up steps run in order, the same on every platform, and the result is cached.
4. The artifact: splats in groups of 256 by position, packed small, with coarser levels made by merging near ones.
5. **Tests:** one per format from files the tests generate; `the_same_steps_give_the_same_bytes`, `a_floater_goes_and_the_wall_stays`, `a_broken_file_is_refused_with_a_reason`, `spz_and_ply_of_one_capture_agree`.

**24c.1b: Drawing (8–10 days)**
1. The GPU drops groups out of view, picks levels to fit the budget, sorts by distance with a radix sort, and draws one quad per splat with an indirect draw. Works on Metal and Vulkan.
2. Blending as in D2. Meshes in front hide splats by depth, and splats cover meshes behind them by their opacity.
3. A depth is written where a capture is mostly solid, so fog, depth of field, picking and the temporal resolve work.
4. **Limit, stated in the guide:** glass and particles sort against a capture as a whole, by the depth above, and not against single splats.
5. **Measure at the end of this step.** If two million splats cost over 5 ms on the M3 Pro at 1440p, lower the default budget before going on.
6. **Tests:** `the_sort_matches_the_cpu`, `a_small_cloud_matches_a_cpu_drawn_picture`, `a_mesh_passes_in_front_and_behind`, `two_clouds_mix_in_order`, `a_still_camera_gives_a_still_picture`, `the_budget_holds`.

**24c.1c: The proxy (4–5 days)**
1. `splat.proxy` adds up how solid each small cube is, makes a surface from that, simplifies it, and keeps the capture's average colours on its corners.
2. It becomes a static collider and feeds the navmesh. It is an ordinary mesh asset, so a person or an AI can replace it with a better one.
3. The preview draws the proxy over the capture, so holes in a floor are easy to see. `splat.stats` reports gaps in walkable ground.
4. **Tests:** `a_character_walks_through_a_captured_room`, `the_proxy_stays_within_two_cubes_of_the_surface`, `a_path_crosses_a_captured_floor`.

**24c.1d: Light (5–6 days)**
1. **Shadows on it:** the sun's and lamps' shadows from game objects darken the capture, using the depth from 24c.1b and the proxy's normals. The proxy itself never shadows the capture, since the photo already has those shadows.
2. **Lamps:** a lamp adds the capture's colour times its light, by distance and the proxy's normal.
3. **Onto others:** the proxy casts shadows on game objects, and Photon treats its colours as a faint light, so a character in a red room picks up red.
4. The path tracer draws the proxy with its colours and says so. It doesn't draw splats.
5. **Tests:** `feet_cast_a_shadow_on_a_captured_floor`, `the_capture_never_shadows_itself`, `each_part_turns_off`, and goldens for each.

**24c.1e: Tools, sample and docs (3–4 days)**
1. The five tools, their role scopes, and captures inside 24b.2's cells and regions, loaded and dropped by the memory budget.
2. The cook ships the cleaned artifact, never the original, and lists the capture's licence with the other assets.
3. A sample room with a character, a lamp and thrown boxes. The capture must be the author's own or openly licensed.
4. Guide: `docs/guides/gaussian-splats.md`: how to capture, clean up and set the size, and what splats can't do.

**Done when** a character walks through a captured room, casts a shadow, is lit by it, and the author approves the pictures.

**Risks**
| Risk | Mitigation |
|---|---|
| Too slow on the dev Mac, with many soft layers over each pixel | The measure in 24c.1b; levels, the budget and dropping nearly invisible splats |
| Popping as the sort or the levels change | Sort every frame; fade between levels |
| Shiny or thin things leave holes in the proxy | Reported gaps; replaceable proxy |
| Private things in real captures (faces, papers, plates) | The guide says to check, and the crop removes them from what ships |
| glTF's compressed splat extension was still a draft when this was planned | Read the registry at the start; take the base extension first |

**Order.** 24c.1a → 24c.1b. 24c.1c needs only 24c.1a. 24c.1d needs both. Only the last tie-in in 24c.1e needs another part: M24b's cells (24b.2).

**References (documents and permissive code only)**
- Kerbl, Kopanas, Leimkühler and Drettakis, "3D Gaussian Splatting for Real-Time Radiance Field Rendering" (SIGGRAPH 2023): the paper, not its code.
- [SPZ](https://github.com/nianticlabs/spz), Niantic's compressed format (MIT, by Niantic's statement).
- `KHR_gaussian_splatting`: reported as ratified on 2026-09-03 by [one secondary source](https://radiancefields.com/platforms/the-khronos-group), with SPZ compression a separate draft. Confirm in Khronos' registry.

### Phase 24c.2: Gate, docs and close-out
- **Deliverables:** the gate, the guides, Studio role scopes for the new tools (within ADR-0073's budgets), the README's comparison rows ticked. New tests only; no full regression.

### Phase 24c.3: The end of M24
Runs once, after the last of M24a, M24b and M24c is done, whichever that is.
- **Deliverables:** one full test run over everything (`just ci`, all three parts' gates, and the goldens on Metal and Vulkan). Fix what fails and re-run only the failed tests. Then close the milestone and clean up the disk.
- **Done criteria:** every test in that run has passed, in the run itself or after its fix.

## Milestone gate
`tests/gates/m24c.rs` (`just gate-tests M24c`, which runs only these tests), on `examples/m24-capture/`:
1. PLY, SPZ and glTF files of one capture import and agree.
2. The player walks through a captured room, casts a shadow in it and is lit by it.
3. Meshes pass in front of and behind a capture correctly.
4. The splat budget holds.
5. Golden stills at fixed points on Metal and Vulkan.
6. The replay gives the same hashes twice, and the packaged build plays the same replay.

## Risks & mitigations
Listed in 24c.1. The largest is speed on the dev Mac, measured at the end of 24c.1b.

## Open questions (for 24c.0)
1. **Is the glTF splat extension final?** Read Khronos' registry.

## ADRs (block 0560–0579, shared by M24)
- **0560:** the milestone and its parts. **0567:** Gaussian splats. Both written, Proposed.

## Effort estimate
| Phase | Estimate |
|---|---|
| 24c.0 Refinement | 1 day |
| 24c.1 Gaussian splats | 5–6.5 weeks |
| 24c.2 Gate and close-out | 2–3 days |
| 24c.3 The end of M24 | 3–5 days |

Nothing has been measured yet.

## As built
(Filled in as each step lands.)

## References (clean room)
Listed in 24c.1: papers, format documents and permissive code only.
