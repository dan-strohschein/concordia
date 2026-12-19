# ADR-0507: Blended mesh particles and small Sparx spawn gaps
- Status: Proposed (M21 21.75, 2026-12-19)
- Date: 2026-12-19
- Builds on: ADR-0482 (Sparx Niagara parity for the reference port's effects), M11 11.8.3 (mesh particles)

## Context
The reference port's import review found Sparx mesh particles always drawn opaque (they wrote depth in the opaque list), while the source's hit, muzzle and loot meshes blend (`blend_mix`/`blend_add`, no depth writes); about 200 report entries. Godot particles drawing a `PlaneMesh` or `ArrayMesh` drew camera-facing sprites. A `CurveXYZTexture` scale curve scaled both sprite axes by its X curve, a looping emitter's explosiveness became a steady rate, and a ring's `arc_start`/`arc_end` was ignored. Unreal's forms: Niagara's Mesh Renderer draws with its material's blend mode (translucent meshes in the translucent pass, sorted per the emitter's sort mode), Scale Sprite Size / Scale Mesh Size by a vector curve, Spawn Burst Instantaneous in a looping emitter, and Shape Location's ring with a coverage (U distribution).

## Decision
1. **Mesh blend.** `RendererDesc::Mesh` gains `blend` (default `AlphaClip`: opaque, depth-writing, as before) and `soft_fade` (validated positive). `Additive` and `PremultipliedAlpha` meshes draw among the blended draws with the sprite pipelines' blend, depth tested and never written, colour only (`SpritePipelines::mesh` keyed by blend); `SPRITE_OPAQUE` is set only for `AlphaClip` meshes. `ViewDepth` sorting of premultiplied meshes reads the pool's sorted list (`Particles::drawn_list`, shared with sprites); a soft fade binds the scene depth as sprites do.
2. **Lowering.** The interchange gives a mesh renderer `AlphaClip` when the source draws it opaque (or alpha-clipped), else the sprites' blend, and the particles' soft fade when blended; the `mesh_blend` entry is gone.
3. **Godot draw passes.** A non-`QuadMesh` draw pass the importer reads (`data_mesh`: `ArrayMesh` and primitives) becomes the particle mesh at size 1 × 1; its material (the draw mesh's own, else an `ArrayMesh`'s first surface's) and its proximity fade as the soft fade are 21.73's.
4. **Per-axis scale curve.** A `CurveXYZTexture` scale curve becomes `scale_curve_axes` (its curves keyed together; an unset curve reads 1); the lowering scales a unit per-axis base size by it (`init_size` + `scale_size`).
5. **Looping explosiveness.** A looping emitter with explosiveness `e` spawns its `amount` evenly over each cycle's first `(1 − e) × lifetime`, as Godot does: one `Burst` per particle at its time, repeating every lifetime; particles closer than a 60 Hz frame share a burst, and past 256 bursts a cycle they spawn in 256 even groups (reported).
6. **Ring arc.** `IxEmission::Ring.arc` (`[start, end]` shares of a turn; interchange 1.52) and `spawn_ring`'s `arc` parameter (default `(0, 1)`), on the GPU and in the CPU mirror; the Nova ring and torus shapes fill it.

## Consequences
- Blended mesh particles look like the source; opaque ones are unchanged. The importer's colour check: particles keep their colour whatever `vertex_color_use_as_albedo` says, because Sparx always multiplies the material's colour by the particle's.
- Interchange 1.52 (on 21.73's 1.51). No WIT, codec or Engine API change.

## References
Epic's public Niagara docs: Mesh Renderer (material blend, sort mode), Scale Sprite Size / Scale Mesh Size, Spawn Burst Instantaneous, Shape Location (ring, coverage). Godot's class reference: `GPUParticles3D`/`CPUParticles3D` (`explosiveness`, `draw_pass_1`, `mesh`), `ParticleProcessMaterial.scale_curve`, `CurveXYZTexture`, `BaseMaterial3D.proximity_fade_*`. Docs only (clean room).
