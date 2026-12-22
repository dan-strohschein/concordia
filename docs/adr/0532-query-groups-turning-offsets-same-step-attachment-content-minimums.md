# ADR-0532: Query groups, turning character offsets, same-step attached bodies and content minimums
- Status: Proposed (M21 21.97, 2026-12-21)
- Date: 2026-12-21
- Builds on: ADR-0528 (per-object collision groups, character offsets, attached bodies), ADR-0530 (UI minimum sizes)

## Context
ADR-0528 and ADR-0530 left four gaps open.
- **Query masks.** Godot's query `collision_mask` (rays, shape casts, `intersect_shape`) is a 32-bit set, and a query hits any object whose `collision_layer` has one of its bits. The translation map sent that mask to `query-filter.layers`, which is checked against each object's one engine layer (its lowest Godot layer). Godot's physics picking also needs an object with at least one layer bit (`CollisionObject3D.input_ray_pickable`). Unreal's object-type query parameters take several channels, but each object is still on one.
- **Character offsets.** A `CollisionShape3D`'s local transform turns with its `CharacterBody3D`, and Unreal's capsule relative location turns with its actor. `CharacterController.offset` was in world axes.
- **Attached bodies.** A static or kinematic body under a parent was posed from the parent's pose before the step. A parent written back by the step (a dynamic body or a character) carried it one step late. Godot's `AnimatableBody3D.sync_to_physics` and Unreal's attached components are in place on the same tick.
- **Content minimums.** Godot clamps every `Control` to max(`custom_minimum_size`, `_get_minimum_size()`). A `Label`, `Button` or container's own minimum comes from its text and style or its children (UMG: desired size). ADR-0530 clamped anchored boxes to a picture's minimum only.

## Decision
1. **`QueryFilter.groups: u32`** (physics, script protocol, WIT `query-filter.groups`; default all). An object with `CollisionGroups` is seen when one of its `member` bits is in `groups`. An object without groups is in every group, as for contacts. The Jolt shim's `QueryBodies` filter tests the body's group id, which holds the member bits; an ungrouped body's id is all ones. `layers` still filters engine layers. The translation map now sends Godot's `collision_mask` to `groups`. The cursor trace uses the default (all groups), so an object with no layer bit isn't picked.
2. **`CharacterController.offset` is in the body's local axes.** The runtime places the Jolt character at `translation + rotation · offset` and writes back `position − rotation · offset`. The capsule itself stays upright. Lowering no longer reports a sideways offset.
3. **Attached bodies are carried after the write-back.** After the step writes dynamic bodies and characters back, every static or kinematic body with a `Parent` whose world pose moved is teleported there, keeping its velocity. Overlap lists are then raised from the carried pose. A parent moved before the step (by a script, or any non-physics write) is unchanged: the kinematic body still sweeps there during the step.
4. **An anchored box's content minimum** is the largest of its custom minimum, its picture's expand-mode minimum (ADR-0530) and its in-flow content. The content is laid out on its own: its min-content width, then its height at the box's width or that width if wider. That covers a label's text, a button's text plus padding, and a container's children, gaps and padding. Text that clips or ellipsizes adds no width.

## Consequences
- The reference port's chest (layer 0b101) is hit by a mask-0b100 ray, as in Godot; before, it was missed. Its pickup (layer 0) is no longer hit by any query or picked by the cursor.
- A character yawed 90° with a sideways offset stands its capsule where Godot does.
- Attached areas, kinematic bodies and static bodies under a falling or walking parent are in place on the same step (they lagged 0.082 m after 30 steps of free fall). A kinematic body carried by a dynamic parent moves by teleports, so its contacts push only by depenetration during the step.
- A wrapping label's least width is its longest word, where Godot's autowrap label allows less. Plain `Control`s and `Panel`s add no content minimum, as in Godot.
- The WIT `query-filter` record gains a field, so guests rebuild. Guest code built with `..QueryFilter::default()` keeps compiling.
