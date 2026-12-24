---
name: concordia-author-vfx
description: "Authors Sparx particle effects: .vfx.ron effects built from emitters, spawn rules, module stacks and renderers; project modules (a .vfxmod.ron descriptor plus Slang); the built-in module library and the six data interfaces; VfxEffect and VfxBurst on entities; and the edit, vfx_validate, sim_step, capture_screenshot, vfx_stats loop with its budgets (GPU time per pass, dropped spawns, overdraw)."
when_to_use: "Use when making or changing a particle effect (sparks, smoke, fire, magic, pickups, trails), placing one on an entity, writing a particle module, or when an effect is invalid, invisible, drops particles or costs too much."
user-invocable: false
---
# Authoring effects (Sparx)

Effects are text: `assets/vfx/<name>.vfx.ron`, checked by `vfx_validate` before anything runs, imported as `asset:<id>`, and played by a `VfxEffect` component on an entity. Particles live on the GPU; the simulation never reads them back, so an effect never changes gameplay.

## The effect format
An effect is a map of named **emitters** plus optional named **params**:

```ron
Effect(
    version: 1,
    params: {
        "rate": F32(60.0),
    },
    emitters: {
        "sparkle": (
            capacity: 128,
            sim_space: World,
            bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 2.0, 1.0)),
            spawn: [Rate(per_second: Param(name: "rate", scale: 1.0))],
            spawn_stack: [
                (module: "builtin:vfx-module/spawn_sphere", args: { "radius": Lit(F32(0.3)) }),
                (module: "builtin:vfx-module/init_lifetime", args: {
                    "shortest": Lit(F32(0.6)),
                    "longest": Random(min: F32(0.8), max: F32(1.0)),
                }),
                (module: "builtin:vfx-module/init_velocity_cone", args: {
                    "slowest": Lit(F32(0.3)),
                    "fastest": Lit(F32(0.8)),
                }),
            ],
            update_stack: [
                (module: "builtin:vfx-module/gravity", args: { "acceleration": Lit(Float3((0.0, 0.5, 0.0))) }),
                (module: "builtin:vfx-module/color_over_life", args: {
                    "start": Lit(Float4((1.0, 0.9, 0.4, 1.0))),
                    "end": Curve("0.0: (1.0, 0.9, 0.4, 1.0), 0.6: (1.0, 0.6, 0.1, 0.8), 1.0: (1.0, 0.3, 0.0, 0.0)"),
                }),
                (module: "builtin:vfx-module/size_over_life", args: {
                    "start": Lit(Float2((0.12, 0.12))),
                    "end": Lit(Float2((0.02, 0.02))),
                }),
                (module: "builtin:vfx-module/kill_by_age"),
            ],
            renderers: [
                Sprite(
                    material: "builtin:material/default",
                    blend: Additive,
                    lighting: Unlit,
                    facing: Camera,
                    sort: None,
                ),
            ],
        ),
    },
)
```

- **Emitter:** `capacity` (1 to 4,194,304; the pool never grows, so spawns beyond it are dropped and counted), `sim_space` (`World`: particles stay behind when the entity moves; `Local`: they move with it), `bounds` (a box holding every particle, in that space), `spawn`, `attributes` (extra ones by name and type: `F32`, `Float2`, `Float3`, `Float4`, `U32`, `I32`), `spawn_stack` (run once per new particle), `update_stack` (run every tick per live particle), `renderers`, `duration` (seconds it spawns for; none: until stopped), `delay` (`Some(0.5)`: seconds before it starts spawning; spawn times count from then) and `cull` (`Some((distance: 40.0))`: stop simulating beyond that many metres).
- **Spawn rules:** `Rate(per_second: ..)`, `Burst(at: 0.0, count: 24)` (seconds after the emitter starts) and `PerDistance(per_metre: ..)` (per metre the entity moves: trails).
- **Arguments** (`args`, and rates): `Lit(F32(1.0))` (also `Float2((..))`, `Float3((..))`, `Float4((..))`, `U32(..)`, `I32(..)`), `Param(name: "rate", scale: 1.0)` (an effect param, scaled), `Random(min: .., max: ..)` (drawn once per particle, for its whole life), `Curve("0.0: 1.0, 1.0: 0.0")` (floats over the particle's normalized age; vectors as `(r, g, b, a)`; never a rate) and `Texture("asset:<id>")` (only a `U32` parameter of a module using `texture`).
- **Built-in attributes:** `position`, `velocity` (`Float3`), `age`, `lifetime` (`F32`, seconds) and `id` (`U32`) always exist; `color` (`Float4`), `size` (`Float2`, metres), `rotation` (`F32`, radians), `mass` (`F32`), `ribbon_id` and `spawn_index` (`U32`) exist when a module writes them. Every particle needs a lifetime and a killer (`init_lifetime` plus `kill_by_age`), or the pool fills and stays full.
- **Renderers** (each emitter picks its `lighting`: `Unlit` or `Lit`; there is no default):
  - `Sprite(material, blend, lighting, facing, sort, size_attr: "size", color_attr: "color", flipbook: None, soft_fade: None, cast_shadows: false)`: a quad per particle. `blend` is `Additive` (adds light; never sorted), `PremultipliedAlpha` (sorted when `sort: ViewDepth`) or `AlphaClip`; `facing` is `Camera` (turned by `rotation`), `Velocity` (streaks) or `Axis((0.0, 1.0, 0.0))`; `flipbook: Some((columns: 4, rows: 4))` with `flipbook_frame`; `soft_fade: Some(0.3)` fades it in front of opaque surfaces; `cast_shadows: true` (an `Additive` sprite casts its whole quad) lets smoke or dust shade what lies behind it from the sun and shadowed lights, tinted by its colour (each light in range then keeps a transmittance layer and the pages under the emitter's `bounds` are redrawn every frame, so keep it for dense effects and keep their bounds tight).
  - `Ribbon(material, blend, lighting, uv: Stretch, facing: Camera, max_segments: 256, max_gap: 0.5, width_attr: "size", color_attr: "color")`: a strip through each ribbon's particles in spawn order, usually with `PerDistance` spawning. `max_gap` is required: neighbours farther apart than that many metres aren't joined. `uv` is `Stretch` or `Tile(1.0)` (metres); `facing` is `Camera` or `Axis((..))`.
  - `Mesh(mesh: "asset:<id>", material: None, lighting, orient: Rotation, sort: None)`: a mesh per particle (`orient`: `None`, `Velocity` or `Rotation`, about +Y by the `rotation` attribute: write it with `init_rotation`, spin it with `rotate`). Mesh particles are opaque (they write depth), scaled by the size attribute's x (1 when no module writes `size`), and cost one draw per effect instance however many particles there are; with `material: None` they use the default material.
- **Materials:** particles have a closure budget of 1: a material with more closures is merged down to one (mixes, then layers) for particles only, with a warning, so prefer one-slab materials. Use materials that exist (`mcp__concordia__asset_list {}`; `builtin:material/default` is always there, white). New materials are the tech artist's: ask with `mcp__concordia__studio_ask`, naming the look (emissive, soft alpha, a flipbook texture).

## Built-in modules
Name them `builtin:vfx-module/<name>`. Spawn stage:
- `spawn_point` (`location`), `spawn_sphere` (`center`, `radius`), `spawn_box` (`center`, `extent`), `spawn_cone` (`apex`, `angle`, `height`; opens along +Y), `spawn_ring` (`center`, `axis`, `radius`, `inner_radius`, `height`), `spawn_torus` (`center`, `axis`, `radius`, `tube_radius`): where new particles start; sphere, ring and torus take a per-axis `scale`.
- `init_lifetime` (`shortest`, `longest`), `init_velocity_cone` (`direction`, `angle`, `slowest`, `fastest`), `init_rotation` (`smallest`, `largest`), `inherit_velocity` (`factor`; uses `transform`), `inherit_motion` (`linear`, `angular`: a body's velocity at the spawn point, `linear + angular × position`; pass a moving body's motion through effect parameters).
- Added velocity (after the position): `init_velocity_box` (`low`, `high`: drawn per axis), `init_velocity_from_point` (`origin`, `slowest`, `fastest`: away from a point).
- Base looks: `init_color` (`low`, `high`; the emitter declares `base_color: Float4`), `init_size` (`smallest`, `largest`, `per_axis`; declares `base_size: Float2`), `init_frame` (`frames`: a random flipbook cell; declares `frame: U32`).

Update stage:
- Forces: `gravity` (`acceleration`), `drag` (`coefficient`), `curl_noise_force` (`frequency`, `strength`, `scroll`, `by_speed`: steer without starting motion; swirling smoke and embers), `vortex_force` (`axis`, `center`, `strength`, `pull`), `point_attractor` (`target`, `strength`, `radius`), `limit_speed` (`limit`, a curve over life is fine), `radial_velocity` (`pivot`, `speed`, `scale`, `follow`: moves straight away from the pivot without building up velocity).
- Looks: `color_over_life` (`start`, `end`), `size_over_life` (`start`, `end`), `rotate` (`rate`; a random spin is `rate: Random(..)`), `flipbook_frame` (`frames`, `rate`, `passes` over each life; the emitter declares `frame: U32`), `scale_color` (`factor`: the drawn base colour times a curve), `scale_size` (`factor`: the drawn base size times a curve).
- Velocity over life: `keep_velocity` (`world`; after the spawn stack's velocity modules, it keeps each new particle's velocity as `base_velocity: Float3`), then `scale_velocity` (`factor`: that base velocity times a per-axis curve, never compounding; Niagara's Scale Velocity).
- Motion on a circle: `orbit` (`center`, `radius`, `rate` in turns per second, `phase` in turns, `x_axis`, `y_axis`, `follow`: 1 for World emitters; Niagara's Rotate Around Point).
- Material data: `dynamic_parameter` (`value`: four values, a curve over life, say; `life_channels`: 1 puts rotation and life share in x and y, as Godot's CUSTOM); the emitter declares `dynamic_param: Float4` and the sprite renderer's `param_attr` passes it to the material.
- Collisions: `collide_plane` (`origin`, `normal`, `restitution`, `friction`), `collide_depth` (`thickness`, `restitution`, `friction`; uses `scene_depth`), `collide_sdf` (`radius`, `restitution`, `friction`; uses `scene_sdf`). Each takes `kill: U32(1)` to kill on contact. Another emitter spawns at each contact with `FromParticles(emitter: "<name>", count: n, on: Collision)` (`on: Death` spawns at each death; the default, every live particle).
- `follow_emitter` (`strength`, `offset`, `follow`: 1 for World emitters; uses `transform`): pulls particles towards the emitter each step, so a World ribbon traces its path. Put it last in the Update stack.
- Killers: `kill_by_age`, `kill_in_box` (`center`, `extent`, `invert`).

`mcp__concordia__schema_get {"name": "VfxEffect"}` shows the component; a module's parameters, ranges and defaults come back in `vfx_validate`'s diagnostics when an argument is wrong.

## Data interfaces
Modules reach the world through six interfaces:
- `transform`: the entity's transform this tick and last tick, and entities passed as `Entity(..)` params (`inherit_velocity`; world-space emitters place spawns with it).
- `scene_depth`: last frame's depth buffer and camera; on screen only (`collide_depth`).
- `scene_sdf`: the global distance field clipmap, off screen too (`collide_sdf`). It requires `SdfClipmap`, which exists only with Photon's GI on. Without it `vfx_validate` reports a `Contract` diagnostic naming `scene_depth` as the fallback: use `collide_depth` instead.
- `curve`: curves and gradients over a particle's age (every `Curve(..)` argument).
- `texture`: textures in modules (`Texture(..)` arguments).
- `game_params`: the instance's params this frame, including `Bind(..)` values.

## Playing an effect on an entity
Import the effect for its id, then put a `VfxEffect` on an entity in one transaction:
- `mcp__concordia__asset_import {"path": "assets/vfx/pickup_sparkle.vfx.ron"}` returns `"id"`.
- New entity: `mcp__concordia__entity_spawn {"components": {"Name": "Pickup", "Transform": {"translation": [0.0, 1.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]}, "VfxEffect": {"effect": "asset:01a2f0c4-0000-7000-8000-000000000001"}}}`.
- An entity someone else placed: `mcp__concordia__component_set {"entity": "<id>", "component": "VfxEffect", "value": {"effect": "asset:01a2f0c4-0000-7000-8000-000000000001", "params": {"rate": {"Lit": {"F32": 90.0}}}}}`.
- Later changes: `mcp__concordia__component_patch {"entity": "<id>", "component": "VfxEffect", "patch": {"playing": false}}` (turning `playing` back on restarts it).

`VfxEffect` fields: `effect`, `playing` (default true), `params` (overrides by name), `seed` (none: from the session and entity), `cull` (`Simulate` or `PauseWhenHidden`). An override may be `Bind("PointLight/intensity_lumens")` (a field of a component on the same entity, read every tick, e.g. a fire's heat following its light) or `Entity(<id>)` (for a `U32` param, an entity whose transform `transform` passes). `Bind(..)` and `Entity(..)` belong only in `VfxEffect.params`, never in the effect file.

**Bursts on demand:** gameplay raises the `VfxBurst` signal (`{ emitter, count }`) on the entity; it spawns on the next particle update. Scripts raise it (the gameplay programmer's); to try a burst yourself, use a `Burst(at: .., count: ..)` spawn rule and restart the effect.

## Project modules
Write a module only when no built-in does it (a custom force, a look over life the built-ins can't make). A module is `assets/vfx/modules/<name>.vfxmod.ron` beside `assets/vfx/modules/<name>.slang`:

```ron
ModuleDescriptor(
    doc: "Pulses each particle's alpha at a rate from its own phase.",
    stages: [Update],
    reads: { "age": F32 },
    writes: { "color": Float4 },
    params: {
        "rate": (ty: F32, default: F32(12.0), doc: "Radians per second.", range: Some((min: 0.0, max: 100.0))),
        "phase": (ty: F32, default: F32(0.0), doc: "Radians; pass Random(..) for one per particle.", range: Some((min: 0.0, max: 7.0))),
    },
    interfaces: [],
)
```

```slang
// Pulses each particle's alpha at `rate` from its own `phase` (after color_over_life sets it).
void twinkle(in TwinkleReads r, inout TwinkleWrites w, TwinkleParams p, SparxCtx ctx)
{
    float pulse = 0.5 + 0.5 * sin(p.phase + p.rate * r.age);
    w.color = float4(w.color.rgb, w.color.a * pulse);
}
```

The contract:
- One function named after the file, with the generated signature: `<Name>Reads` (what it `reads`), `<Name>Writes` (what it `writes`; inout, starting at the current value, so writing only sometimes is fine), `<Name>Params` and `SparxCtx`. Declare every attribute you touch, with the type the others use; a read needs an earlier writer.
- Positions are **emitter-relative**: a spawn module places particles around the emitter's origin and never adds the entity's position (the engine does).
- Randomness: `sparx_random(ctx, k)` gives [0, 1), a different stream for each `k`, new every tick. For a value fixed for a particle's life, take it as a parameter and pass `Random(min, max)`: `Random` arguments are drawn once per particle.
- Pure functions only: no `static` variables, no textures or buffers of your own (use a data interface), no other includes.
- Use it as `(module: "asset:<id>", args: { "phase": Random(min: F32(0.0), max: F32(6.28)) })` after importing the descriptor (`asset_import`). An edit to the `.slang` reloads every effect using it.

## The loop
1. Edit the effect (or module) file.
2. `mcp__concordia__vfx_validate {"path": "assets/vfx/pickup_sparkle.vfx.ron"}`. It needs no GPU and checks everything: the file's shape, module arguments, the contract, data interface requirements and the generated kernels. Each diagnostic has `kind` (`Schema`, `Contract` or `Compile`), a JSON Pointer `path`, a `message`, a `suggestion` and `location` (file, line and column; a module's own Slang line for `Compile`). Fix them all until `"ok": true`; `emitters` lists each emitter's bytes per particle and capacity. `{"effect": "asset:<id>"}` checks an imported one.
3. Play it: `mcp__concordia__sim_step {"ticks": 1}`, then `mcp__concordia__capture_screenshot {"width": 384, "height": 216, "world": "play"}`. The edit world never simulates particles. Each rendered frame simulates at most `max_catch_up_ticks` (4) particle steps and skips older ones, so step 1 to 4 ticks per capture, not 120 at once. Capture at the moments that matter (start, peak, fade) and from where the player sees it.
4. Overdraw: capture with `"view_mode": "vfx_overdraw"`: only particles show, each covering particle adding one step of orange (brighter: more layers; the scene adds nothing). The plain `overdraw` view counts particles and surfaces together. Bright, wide areas are where to trim size, count or lifetime.
5. Measure: `mcp__concordia__vfx_stats {"effect": "asset:01a2f0c4-0000-7000-8000-000000000001"}` (or `{}` for every effect, `{"entity": "<id>"}` for one). Counts are read back two frames late: `counts_frame` says which frame, and they are null until three frames with the effect have been captured. Per emitter: `alive`, `capacity`, `spawned`, `killed`, `dropped`; per instance `kernel_generation` and `reload` (`loaded`, `reloaded` or `failed` with its diagnostics: a failed edit keeps the last good kernels running).
6. Stop the play world when done: `mcp__concordia__sim_stop {}`.

Saving a file reloads it in a running engine: kernels swap under the live particles, and a layout change restarts that emitter's pool.

## Budgets
- **GPU time, per pass:** `vfx_stats` `gpu_us.simulate` (the `sparx.simulate` pass: every emitter's spawn and update) and `gpu_us.sort` (`sparx.sort`: view-depth sorting), and `gpu_us.draw` (the sprite, ribbon and mesh draws inside the forward pass, summed; often the biggest part for large or many overlapping sprites) when `gpu_us.draw_timing` is `measured`; on GPUs that can't time draws inside a pass (Apple's) the draws are replayed in a timed pass of their own and `draw_timing` is `replayed` (close, but without the glass in between). These are filled only when the project's `[render] perf_mode` is on (a human's setting); otherwise compare `mcp__concordia__render_stats {}` `frame.gpu_ms` with and without the effect (`playing: false`), and read `frame.vfx` for the frame's totals. The time is for all effects together, so measure yours alone in a test scene.
- **Dropped spawns:** `dropped` must stay 0. A drop means the pool was full: raise `capacity` to at least rate × longest lifetime plus any burst, or spawn fewer. Drops are also logged under `concordia::vfx`.
- **Overdraw:** big alpha sprites over the screen cost the most. Prefer many small additive sprites to few large blended ones, fade size and alpha out with life, keep `PremultipliedAlpha` with `sort: ViewDepth` for smoke that needs it, and use `cull` for effects seen only nearby. Sorting is the `sparx.sort` pass, whose cost barely depends on the count (about 0.5 ms for 32 sprites in a debug build), so a small effect on a tight budget stays additive and unsorted.

## Module or built-in?
Use built-ins first; they are tested against a CPU reference and cost nothing to compile. Combine them: a `Curve(..)` instead of a module for a non-linear fade, `Random(..)` arguments for variety, two emitters instead of one complex one. Write a module only for behaviour no combination gives, keep it small, and validate it before use.
