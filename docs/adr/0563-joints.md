# ADR-0563: Physics joints
- Status: Proposed (M24 24.3, the author's decision 2026-12-30)
- Date: 2026-12-30
- Builds on: ADR-0041 (Jolt), ADR-0460 (the server steps physics), ADR-0560 (M24)

## Context
Jolt has every constraint a game needs, but the engine wraps none. Ragdolls need them, and so do doors, chains, lifts and imported scenes.

## Decision
1. **A joint is a `Joint` component on its own entity.** It names body A and an optional body B, and its `Transform` is the anchor.
2. **One component with a `kind`:** fixed, point, hinge, slider, distance, cone, swing-twist, six-axis, gear, rack and pinion, pulley and rail. Gears and racks name two other joints.
3. **Joints are simulation state**, created in entity order after the bodies, and included in the physics hash. Clients don't create them.
4. **Joints can break** past a force or torque. A broken joint keeps its component, marked broken, and raises `JointBroke` once.
5. **Chains are tools' output**, made of ordinary entities.

## Consequences
- Godot's five 3D joints and Unreal's physics constraints import.
- Restoring a saved physics world needs the same joints as well as the same bodies.
- Vehicles can build on this later.
