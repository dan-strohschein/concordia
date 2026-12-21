# ADR-0528: Per-object collision groups, character offsets, attached bodies and picking filters
- Status: Proposed (M21 21.95, 2026-12-21)
- Date: 2026-12-21
- Builds on: ADR-0041 (Jolt physics), ADR-0526 and ADR-0527 (cursor-over on the input tick)

## Context
Four physics gaps came out of the reference port's import.
- **Layers and masks.** Each engine collider is on one layer, and layers collide by pairs from the project's matrix. A Godot object, by contrast, is on a set of 32 layers and scans a 32-bit mask. Godot's class reference (`CollisionObject3D.collision_mask`): a contact is detected if A is in a layer B scans, or B is in a layer A scans. The importer used to keep the lowest layer, put objects on no layer onto layer 0, and merge the masks of objects sharing a layer into layer pairs. Unreal's model can't express this either: each primitive has one object channel and a response per channel.
- **Character offset.** A `CharacterController` had its feet at the entity origin. A Godot `CharacterBody3D` has its capsule wherever its `CollisionShape3D` puts it, relative to the body origin. Unreal has the same idea: the capsule's relative location, with the mesh offset under it.
- **Nested bodies.** Every body was lifted to the root, so an area under a moving node no longer followed that node. In Unreal, attached components move with their parent and simulating components detach. In Godot, static, animatable and area nodes follow their parent's transform, and a rigid body simulates in world space.
- **Picking filters.** `input_ray_pickable = false` was dropped, and the cursor trace picked through the UI. In Godot, a control with `MOUSE_FILTER_STOP` takes the event, so no physics picking happens. In Unreal, a hit-test-visible widget gets the cursor before the world trace does.

## Decision
1. **`CollisionGroups { member, mask }`** goes on `Collider.groups` and `CharacterController.groups` (an `Option`; none means every group). Two objects with groups interact when either one's mask has a bit of the other one's member set (Godot's rule). This check comes on top of the layer pairs. The Jolt shim implements it as a `GroupFilter`: the group id holds the member bits and the sub-group id the mask bits. Jolt's invalid group (all ones) stands for "no groups". The same check applies to a character's moves, to its inner body, and to the overlap lists. The shim now builds without RTTI, as Jolt does, so it can subclass `GroupFilter`.
2. **`CharacterController.offset`**: the capsule's feet relative to the entity origin, in world axes. The runtime moves the Jolt character to `translation + offset` and writes `position − offset` back.
3. **Attached bodies.** A static or kinematic body with a `Parent` is posed at its world transform (`world_transform`): kinematic bodies sweep there and static ones are rebuilt when it changes. Dynamic bodies and characters still simulate from their own `Transform`. Lowering lifts only dynamic and character bodies to the root.
4. **`NotPickable {}`** (script protocol): the cursor trace now hits every body and takes the nearest one without it. `physics.cursor_over` runs after `ui.interact` and finds nothing under the cursor while `ConsumedActions` says the UI took the pointer.
5. **Interchange 1.62** adds `IxNode.collision` (`IxCollisionBits { layers, mask }`) and `IxNode.pickable`. The Godot importer fills them in, writes no layer pairs, and no longer reports layers or masks.

## Consequences
- Measured on the reference port's five objects: before, all ten pairs collided, three of them wrongly (chest, enemy and pickup against the pickup's area). Now all ten pairs follow Godot.
- The player's origin stands 0.0529 m above the floor and the enemy's 1 m, as in Godot. Both stood at 0 before.
- An area under a moving node follows it one step behind its parent's write-back, the order Unreal uses for attached components.
- Ray, trace and overlap queries still filter by layer (the lowest bit). A Godot query mask is checked against the object's lowest layer only.
- The offset doesn't turn with the body. A sideways offset is reported as Approximated.
- `Collider` gains a field, so guest mirrors gain `groups`. `CharacterController` isn't mirrored.
