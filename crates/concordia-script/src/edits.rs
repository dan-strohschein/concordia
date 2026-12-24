//! Applying M21 21.37's script edits at the end of a phase: body changes queued for the physics
//! step, parenting, subtree despawns and component patches (and M21 21.109's sibling moves). A failed edit is logged and skipped
//! (the command buffer counts it), as a command on a vanished entity is.

use concordia_core::id::EntityId;
use concordia_reflect::TypeInfo;
use concordia_reflect::wire::WireColumn;
use concordia_scene::builtin::{Parent, is_self_or_ancestor, owned_by, subtree};
use concordia_script_protocol::body::{BodyOp, BodyQueue};
use concordia_script_protocol::edit::merge_patch;
use concordia_script_protocol::ui::UiNode;
use concordia_terra::{EcsError, ReflectComponent, World};

/// Queues a body change for the next physics step.
pub(crate) fn queue_body(world: &mut World, op: BodyOp) {
    if world.resource::<BodyQueue>().is_none() {
        world.insert_resource(BodyQueue::default());
    }
    if let Some(queue) = world.resource_mut::<BodyQueue>() {
        queue.0.push(op);
    }
}

/// Parents `child` under `parent`, refusing a cycle (`parent` under `child`).
pub(crate) fn set_parent(
    world: &mut World,
    child: EntityId,
    parent: EntityId,
) -> Result<(), EcsError> {
    if is_self_or_ancestor(world, child, parent) {
        tracing::warn!(target: "concordia::script", %child, %parent, "set-parent refused: it would make a cycle");
        return Err(EcsError::InvalidValue {
            what: "parent",
            expected: "not the entity or one of its descendants",
            value: parent.to_string(),
        });
    }
    if !world.contains(parent) {
        return Err(EcsError::NoSuchEntity(parent));
    }
    world.insert(child, Parent(parent)).map(drop)
}

/// Moves UI node `child` to place `index` among the UI nodes sharing its parent (negative from
/// the end, clamped), renumbering their `UiNode.order` 0.. in that order (Godot's `move_child`).
pub(crate) fn move_child(world: &mut World, child: EntityId, index: i32) -> Result<(), EcsError> {
    if world.get::<UiNode>(child).is_none() {
        return Err(EcsError::ComponentMissing {
            entity: child,
            component: "UiNode".into(),
        });
    }
    let parent = |world: &World, id: EntityId| world.get::<Parent>(id).map(|p| p.0);
    let home = parent(world, child);
    let mut siblings: Vec<(i32, EntityId)> = world
        .iter::<UiNode>()
        .filter(|(id, _)| *id != child && parent(world, *id) == home)
        .map(|(id, node)| (node.order, id))
        .collect();
    siblings.sort_unstable();
    let mut order: Vec<EntityId> = siblings.into_iter().map(|(_, id)| id).collect();
    order.insert(sibling_slot(index, order.len()), child);
    for (i, id) in order.into_iter().enumerate() {
        let to = i32::try_from(i).unwrap_or(i32::MAX);
        if world.get::<UiNode>(id).is_some_and(|n| n.order != to)
            && let Some(node) = world.get_mut::<UiNode>(id)
        {
            node.order = to;
        }
    }
    Ok(())
}

/// Where `index` puts a child among `others` other siblings: negative counts from the end of
/// the `others + 1` places (-1 last), out of range clamps.
fn sibling_slot(index: i32, others: usize) -> usize {
    let places = i64::try_from(others).unwrap_or(i64::MAX) + 1;
    let at = match index < 0 {
        true => i64::from(index) + places,
        false => i64::from(index),
    };
    usize::try_from(at.clamp(0, places - 1)).unwrap_or(others)
}

/// Despawns what `owner` owned (`OwnedBy`, M21 21.45) after `owner` itself went (a plain despawn
/// takes its owned entities, not its children).
pub(crate) fn despawn_owned(world: &mut World, owner: EntityId) {
    for id in owned_by(world, &[owner]) {
        let _ = world.despawn(id);
    }
}

/// Despawns `root`, every descendant and what they own.
pub(crate) fn despawn_tree(world: &mut World, root: EntityId) -> Result<(), EcsError> {
    if !world.contains(root) {
        return Err(EcsError::NoSuchEntity(root));
    }
    for id in subtree(world, root) {
        world.despawn(id)?;
    }
    Ok(())
}

/// Merges `patch` into `id`'s component of type `info` and stores the result, validated as the
/// type.
pub(crate) fn patch(
    world: &mut World,
    id: EntityId,
    (info, ops): (&'static TypeInfo, ReflectComponent),
    patch: &serde_json::Value,
) -> Result<(), EcsError> {
    let refuse = |message: String| {
        tracing::warn!(target: "concordia::script", entity = %id, component = info.name, %message, "patch refused");
        EcsError::Dynamic {
            component: info.name.to_owned(),
            message,
        }
    };
    let mut json = match world.get_json(id, info.name) {
        Err(EcsError::ComponentMissing { .. }) if is_map(info) => serde_json::json!({}),
        other => other?,
    };
    merge_patch(&mut json, patch);
    insert_json(world, id, (info, ops), json).map_err(|e| refuse(e.to_string()))
}

/// Whether `info` is a map (through a newtype): a patch of one an entity lacks starts empty,
/// as Godot's `set_meta` on a node without metadata (M21 21.50).
fn is_map(info: &'static TypeInfo) -> bool {
    match &info.shape {
        concordia_reflect::Shape::Map { .. } => true,
        concordia_reflect::Shape::Newtype { inner, .. } => is_map(inner.info()),
        _ => false,
    }
}

/// Stores `json`, validated as component type `info`, on `id` (inserting or replacing it).
pub(crate) fn insert_json(
    world: &mut World,
    id: EntityId,
    (info, ops): (&'static TypeInfo, ReflectComponent),
    json: serde_json::Value,
) -> Result<(), EcsError> {
    let invalid = |message: String| EcsError::Dynamic {
        component: info.name.to_owned(),
        message,
    };
    let value = concordia_reflect::DynamicValue::from_json(info, json)
        .map_err(|e| invalid(e.to_string()))?;
    let column = WireColumn::from_bytes(info, 1, value.bytes().to_vec())
        .map_err(|e| invalid(e.to_string()))?;
    let built = ops
        .from_wire(&column, 0)
        .map_err(|e| invalid(e.to_string()))?;
    ops.insert(world, id, built).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::id::DeterministicIdGen;
    use concordia_reflect::TypeRegistry;
    use concordia_scene::builtin::NodeMeta;
    use serde_json::json;

    /// A patch of a map component an entity lacks starts empty and inserts it; a non-map one is
    /// still refused as missing (M21 21.50, `set_meta` on a node without metadata).
    #[test]
    fn sibling_slots_count_from_the_end_and_clamp() {
        assert_eq!(sibling_slot(0, 3), 0);
        assert_eq!(sibling_slot(2, 3), 2);
        assert_eq!(sibling_slot(-1, 3), 3);
        assert_eq!(sibling_slot(-4, 3), 0);
        assert_eq!(sibling_slot(9, 3), 3);
        assert_eq!(sibling_slot(-9, 3), 0);
        assert_eq!(sibling_slot(i32::MIN, 0), 0);
    }

    #[test]
    fn a_patch_of_a_missing_map_component_inserts_it() {
        let mut registry = TypeRegistry::new();
        concordia_scene::builtin::register(&mut registry).unwrap();
        let of = |name: &str| {
            let reg = registry.get_by_name(name).unwrap();
            (reg.info(), *reg.data::<ReflectComponent>().unwrap())
        };
        let mut world = World::new();
        let id = world.spawn(&mut DeterministicIdGen::new(1)).unwrap();
        patch(&mut world, id, of("NodeMeta"), &json!({"hp": 3})).unwrap();
        let meta = world.get::<NodeMeta>(id).unwrap();
        assert_eq!(meta.get("hp"), Some(&json!(3)));
        patch(
            &mut world,
            id,
            of("NodeMeta"),
            &json!({"hp": null, "k": "v"}),
        )
        .unwrap();
        let names: Vec<&str> = world.get::<NodeMeta>(id).unwrap().names().collect();
        assert_eq!(names, ["k"], "null removes a value");
        let missing = patch(&mut world, id, of("Parent"), &json!(null));
        assert!(matches!(missing, Err(EcsError::ComponentMissing { .. })));
    }
}
