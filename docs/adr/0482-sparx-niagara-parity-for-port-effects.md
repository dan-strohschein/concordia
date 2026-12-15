# ADR-0482: Sparx Niagara parity for the reference port's effects
- Status: Proposed (M21 21.47, 2026-12-15)
- Date: 2026-12-15
- Builds on: ADR-0386 (shader graphs on every pass, the GPU path and its CPU oracle), ADR-0449 (data assets at run time), ADR-0454 (`asset_ref`), ADR-0455 (script particles), the Sparx effect format (M11)

## Context
The reference port's effects come from a Niagara-style Godot addon. Its import report listed Sparx shortfalls by count:

| Count | Shortfall |
|---|---|
| 214 | meshes drawn unturned |
| 198 | no per-particle material parameters |
| 184 | no draw order among one effect's emitters |
| 177 | sprites turning about their centre |
| 177 | no velocity rescaled over life |
| 165 | renderer textures without a material |
| 135 | mesh scale taken from X alone |
| 78 | no fixed facing vector |
| 60 | no circle placement over time |
| 42 | meshes not facing the camera |
| 42 | spawning over the whole sphere |
| 12 | no repeating burst |
| 12 | the plane bouncing particle centres |

Gap 49: a system saved as its own `.tres` was imported only as a data document, so a script could not play it by path.

## Decision
Each feature follows Epic's public Niagara documentation and goes through the whole stack:
- the effect format;
- validation;
- the GPU path and the CPU oracle;
- interchange;
- the importer's mappings.

1. **Warmup (Niagara's Warmup Time).**
   - `Effect.warmup` is a number of seconds, run in 1/30 s steps (at most 300; past that, the steps are longer).
   - A fresh instance's slice runs those steps before its first frame step. The steps stand still, and their ticks count back from the first frame step's tick. Other slices hold, with paused records.
   - `ReferenceSim::warm_up` mirrors this.
   - `VfxEffect.prewarm` (default on) lets a spawn opt out.
   - The finish clock counts the warmup.
2. **Repeating bursts.** `SpawnRule::Burst { every }` fires at `at + k·every` inside the duration. An emitter that repeats one and has no duration never ends.
3. **Sprites.**
   - `pivot`: the point on the particle, in UV with v down.
   - `Facing::Custom { up, normal }`: Custom Alignment plus Custom Facing Vector, turned by the rotation in its plane.
   - `sort_order`: the Sort Order Hint. An instance whose blended draws set one draws them at one shared depth, ordered by it.
   - `param_attr`: the dynamic parameter attribute.
4. **Mesh poses.**
   - `rotation` is a unit quaternion and `scale` is per axis. Both apply before the particle's spin, which turns about `spin_axis`.
   - `Orient::Camera` lays the mesh's axes along the camera's.
   - The importer maps the addon's −Z velocity alignment onto Sparx's +Y by pre-rotating +90° about X.
5. **New modules.**
   - `keep_velocity` and `scale_velocity` (Scale Velocity: the spawn velocity times a factor curve, not compounding).
   - `orbit` (Rotate Around Point).
   - `dynamic_parameter` (Dynamic Material Parameters). It writes a `Float4`; with `life_channels`, x is the rotation and y the life fraction, which is the addon's custom-data layout.
6. **Extended modules.** `spawn_sphere` takes `coverage` (the hemisphere distribution) and `surface`. `collide_plane` takes `size_reach` (the particle radius).
7. **Material graphs on particles.**
   - A particle material with a graph runs it in the sprite fragment stage, compiled per graph like the sky and fog-volume stages.
   - The graph's instance custom data (`input.instance_custom`, Godot's `INSTANCE_CUSTOM`) is the particle's dynamic parameter.
   - Only the first closure's drives apply; normal and occlusion drives don't.
8. **Interchange 1.36.**
   - `IxParticles` gains `warmup`, `pivot`, `sort_order`, `facing_custom`, `mesh_pose`, `velocity_scale`, `orbit` and `material_params`.
   - The sphere emission gains `surface` and `coverage`. The plane force gains `size_reach`.
   - `IxDocument.effects` lists systems saved as resources. Each one lowers to `effects/<name>.vfx.ron` with a sidecar, registered as `VfxEffect` under its source path. So `ctx.asset_ref("res://….tres")` resolves it and `VfxEffect::new(...)` plays it.
9. **Textures without a material.** A renderer texture with no custom material gets a material of its own: an unlit, blended material whose base colour is the image. This is Niagara's default sprite material with its texture parameter.
10. **Godot's `GPUParticles3D`.** `preprocess` maps to the warmup, and a sphere-surface emission to `surface`.

## Consequences
- These report messages are gone: all of the shortfalls in the table, and the addon's warm-up message.
- One message is narrowed: a camera-facing mesh with an uneven scale and a turn is reported, because the addon scales after the turn and Sparx scales before it.
- Open:
  - emitters spawning from another emitter's particles or location events, and the addon's ribbon trails behind each particle (40 + 27);
  - velocity stretch on meshes;
  - binary `.res` meshes.
