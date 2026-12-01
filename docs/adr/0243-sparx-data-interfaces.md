# ADR-0243: Sparx data interfaces
- Status: Proposed (M11; V1 approved by the author 2026-11-29; V7 approved 2026-11-30; the rest follows the M11 plan's phase 11.10)
- Date: 2026-11-29
- Builds on: ADR-0015 (M11, Sparx), ADR-0240 (module contract and codegen), ADR-0241 (GPU execution), ADR-0242 (gameplay integration), ADR-0063 (presentation state), ADR-0068 (materials and bindless textures)

## Context
Modules are stateless functions that touch only their declared attributes and parameters (ADR-0240 item 4). Effects still need the world: the emitter's transform, the depth buffer to collide with, curves and textures, and gameplay values such as a fire's intensity. Niagara calls these data interfaces; ADR-0015 kept the idea as small typed hooks. M9 added the global signed distance field clipmap (9.2, `concordia-sdf`), which lets particles collide off-screen where depth collision can't. This ADR fixes the contract every interface follows and the six M11 ships; the codegen and the simulation passes don't change per interface.

## Decision
1. **The contract.** `concordia-sparx` defines a `DataInterface` trait: `name`, a version, `slang_api` (the typed Slang declarations codegen includes once per kernel that uses it), `params` (reflected, with docs and ranges, so `vfx.validate` checks them), `requirements` (for example the SDF clipmap), `bind(&FrameInputs) -> InterfaceBinding` (the buffers, textures and constants for one frame, set by `concordia-render::sparx::bind`) and `cpu_mirror` (a Rust implementation of the same API for the CPU reference, a test oracle only). A module names the interfaces it uses in its descriptor's `interfaces`, and reaches them only through `SparxCtx`; the interface's version is part of the kernel cache key (ADR-0240 item 5). A new interface implements the trait and needs no codegen change. *As built (11.10a):* `FrameInputs` is one instance on one frame (the effect, the emitter, the instance's transforms and resolved parameters, and the frame's depth, clipmap and assets); a binding is words and resource references that `bind` turns into bindless indices; the trait also has `fallback` (the interface to suggest when a requirement is unmet). The template includes each API between `#define SPARX_INTERFACE_SLOT <k>` and `#undef`, and `SparxCtx` carries the dispatch's interface buffer and the instance, so an API finds its own record. *As built (11.10b):* `concordia-render::sparx::bind::InterfaceBinder` uploads one interface buffer per kernel and frame (Spawn and Update number their slots separately), from the frame's `InterfaceResources`; curve LUTs are uploaded once per content key.
2. **Deterministic inputs.** Every binding is a function of the frame's extracted inputs (ADR-0242's ticks, last frame's GPU images where named), never of GPU timing or host readbacks. An effect whose interface's requirement is missing fails `vfx.validate` with a diagnostic naming the requirement; nothing silently turns off.
3. **`transform`.** The effect entity's world transform this tick and last tick (for `inherit_velocity`), plus named entity transforms passed as `Param` entity ids. (M11 11.8: version 2 adds `sparx_transform_vector` and `sparx_transform_local_vector`, and every `World` emitter's Spawn kernel binds it, since the glue places spawns through it; ADR-0240 item 8.)
4. **`scene_depth`.** Last frame's depth and view-projection. `collide_depth` reprojects the particle, tests it against depth and reflects it with restitution and friction. Particles off screen or behind occluders don't collide; this is documented, not hidden. It stays the collision path for devices or projects without the clipmap.
5. **`scene_sdf` (V7).** Samples M9's global distance field clipmap: `distance`, `gradient` and `collide_sdf` with restitution and friction, so particles collide with geometry outside the view. It requires the clipmap; without it, validation names the missing requirement and suggests `scene_depth`. *As built:* its Slang API imports `clipmap.slang` (`concordia-render`'s shaders, which the kernel compiler adapter includes) and samples through `clip_distance_at` and `clip_normal`, the path Photon traces with.
6. **`curve`.** 1D curves and gradients from text (`ParamValue::Curve`) or assets, baked to 256-entry LUTs in the DDC and sampled with linear filtering; the bake is deterministic and its error is bounded by a test. *As built:* curve text is `time: value` keys; asset curves resolve through the frame's inputs, and a curve asset importer is still to come.
7. **`texture`.** Samples a 2D texture asset (flipbooks, spawn masks) through the bindless table (ADR-0068).
8. **`game_params`.** An effect parameter bound to a component field on its entity, `Bind("Health/current")`: a JSON Pointer resolved through reflection when the entity's parameter overrides are checked (*as built:* `Bind` and `Entity` live in `VfxEffect.params`, the component, not the effect file, since the binding belongs to the entity), read during extraction and uploaded once per frame. A field changed on tick N is in that tick's frame. It reads simulation state into presentation, never the other way (ADR-0242 item 3); a bad path is a `Schema` diagnostic naming the field. This is how an agent puts gameplay state into VFX without engine internals.
9. **Not in M11.** Skeletal mesh sampling, heightfield queries and the audio spectrum are later interfaces; each is one trait implementation.

## Consequences
- `each_interface_matches_its_cpu_mirror` and `new_interface_needs_no_codegen_change` (a test-only interface plugged in through the trait) keep the contract honest.
- Agents get one place to look: every interface's Slang API, parameters and requirements are reflected and served with the effect schema.
- `scene_depth` collision is one frame late and screen-bound; `scene_sdf` costs a clipmap sample per particle and needs Photon's clipmap (V7). The spark fountain gate scene checks both.
- `game_params` adds one small upload per frame and keeps the binding direction one-way, so the replay policy of ADR-0242 is untouched.

## Alternatives considered
- **Letting modules declare their own buffers and textures.** Flexible, but it reopens hidden state, which ADR-0240's source lint forbids, and makes kernels depend on undeclared resources.
- **Interfaces as codegen special cases.** Fewer types at first, but every new interface would change the template and the cache key for every kernel.
- **Depth collision only.** It is cheap and universal, but the gate's off-screen step shows where it fails; the SDF exists already (V7).
- **Gameplay pushing values with signals each tick.** It would hash presentation inputs and cost a signal per effect per tick; a reflected binding read at extraction costs neither.

## References
- Gareth Thomas, "Compute-Based GPU Particle Systems" (AMD, GDC 2014): screen-space depth-buffer collision.
- John C. Hart, "Sphere Tracing: A Geometric Method for the Antialiased Ray Tracing of Implicit Surfaces" (The Visual Computer, 1996): signed distance fields.
- Robert Bridson, Jim Hourihan, Marcus Nordenstam, "Curl-Noise for Procedural Fluid Flow" (SIGGRAPH 2007).
- RFC 6901, JavaScript Object Notation (JSON) Pointer.
- Epic Games, Niagara public documentation ("Niagara Key Concepts": data interfaces; depth-buffer collision): concepts and vocabulary only (`docs/clean-room.md`). No Unreal source was consulted.
- `plans/M11-sparx-particles.md`: the refinement (V7), phase 11.10, the risks.
