# ADR-0440: Content made at run time
- Status: Accepted (M21 gate 21.23, 2026-12-12; proposed M21 21.0, 2026-12-09)
- Date: 2026-12-09
- Builds on: ADR-0062 (scripts and their commands), ADR-0386 (the material shader graph), the asset database and `AssetSource`

## Context
Gameplay scripts can spawn entities, set components and raise signals, but they can't make meshes, materials, lights or instanced scatter while the game runs. Procedural levels, generated dressing, runtime decals and scatter all need this. Unreal answers it with Procedural and Dynamic Mesh components, Dynamic Material Instances, Instanced Static Meshes and Per-Instance Custom Data.

## Decision
1. **Transient assets.** The play world owns a registry of assets made at run time: meshes, material instances and instance buffers.
   - `AssetSource` resolves them beside database assets, so the renderer and physics need no second path.
   - They are never written to the asset database, and they are released with the world.
2. **Script commands.** The WIT's command list gains:
   - mesh create and update (vertex and index arrays, partial updates);
   - material instance create (a parent material and parameter overrides);
   - instance-buffer writes.
   Like every script output, they are journaled and replayed (ADR-0062). Handles are deterministic, keyed by world and command order.
3. **Per-instance parameters.** A component overrides a material's parameter slots per entity, or per instance of an instanced mesh, without a new material. The CPU evaluator honours them too, to keep ADR-0386's parity.
4. **Instanced meshes.** One component draws a mesh for every row of an instance buffer, culled per instance.
5. **Importer.** Godot's MultiMesh maps onto instanced meshes, and `instance uniform` / `INSTANCE_CUSTOM` onto per-instance parameters. The script-translation API map gains these targets.

## Consequences
- Procedural content stays inside the engine's determinism and replay.
- The transient registry is the one seam that decals, generated UI and future runtime content reuse.
