//! Filling spawned entities from a prefab in a play world, for whatever spawns one (scripts, a
//! network client): the instance's hierarchy, its placement and its opaque components.

use std::collections::BTreeMap;

use concordia_command::EditOp;
use concordia_core::id::{EntityId, IdError, IdSource, Uuid};
use concordia_core::math::Mat4;
use concordia_terra::{EcsError, OpaqueTable, World};
use serde_json::Value as Json;

use crate::builtin::Transform;
use crate::model::PrefabDoc;
use crate::prefab::instantiate_prefab_mapped;

/// Stores one component's JSON on an entity, by component name.
pub type InsertJson<'a> = dyn Fn(&mut World, EntityId, &str, Json) -> Result<(), EcsError> + 'a;

/// Fills the live entities `ids` (in [`PrefabDoc::instance_order`]) from `prefab` and returns each
/// prefab entity's id in the world. Components the root already has are kept (the deferred-spawn
/// rule). `at` places the root, and the other top-level entities follow it.
pub fn fill_prefab(
    world: &mut World,
    prefab: &PrefabDoc,
    ids: &[EntityId],
    at: Option<Transform>,
    insert: &InsertJson<'_>,
) -> Result<BTreeMap<EntityId, EntityId>, EcsError> {
    let (mapping, ops) =
        instantiate_prefab_mapped(prefab, &mut Fixed(ids.iter())).map_err(|e| {
            EcsError::Dynamic {
                component: "prefab".into(),
                message: e.to_string(),
            }
        })?;
    let root = mapping[&prefab.root];
    let place = at.map(|at| placement(prefab, &at));
    let kept: Vec<String> = world
        .component_names(root)
        .unwrap_or_default()
        .into_iter()
        .map(str::to_owned)
        .collect();
    for op in ops {
        match op {
            EditOp::Spawn { id, mut components } => {
                if id == root {
                    components.retain(|name, _| !kept.contains(name));
                } else if let (Some(place), false) = (&place, components.contains_key("Parent")) {
                    follow(&mut components, place);
                }
                for (name, json) in components {
                    insert(world, id, &name, json)?;
                }
            }
            EditOp::Opaque {
                id,
                component,
                value,
            } => {
                OpaqueTable::in_world(world).set(id, &component, value);
            }
            other => debug_assert!(false, "a prefab instance made {other:?}"),
        }
    }
    if let Some(at) = at {
        world.insert(root, at)?;
    }
    Ok(mapping)
}

/// The matrix that carries the prefab's top-level entities from the root's own transform to `at`.
fn placement(prefab: &PrefabDoc, at: &Transform) -> Mat4 {
    let own = prefab
        .entities
        .iter()
        .find(|e| e.id == prefab.root)
        .and_then(|e| e.components.get("Transform"))
        .and_then(|t| t.to_json().ok())
        .and_then(|j| serde_json::from_value::<Transform>(j).ok())
        .unwrap_or_default();
    matrix(at) * matrix(&own).inverse()
}

/// Moves a top-level entity's `Transform` by `place` (it stays where it was relative to the root).
fn follow(components: &mut BTreeMap<String, Json>, place: &Mat4) {
    let Some(json) = components.get_mut("Transform") else {
        return;
    };
    let Ok(own) = serde_json::from_value::<Transform>(json.clone()) else {
        return;
    };
    let (scale, rotation, translation) = (*place * matrix(&own)).to_scale_rotation_translation();
    let moved = Transform {
        translation,
        rotation: rotation.normalize(),
        scale,
    };
    if let Ok(value) = serde_json::to_value(moved) {
        *json = value;
    }
}

fn matrix(t: &Transform) -> Mat4 {
    Mat4::from_scale_rotation_translation(t.scale, t.rotation, t.translation)
}

/// Hands out ids already given to spawned entities.
struct Fixed<'a>(std::slice::Iter<'a, EntityId>);

impl IdSource for Fixed<'_> {
    fn next_uuid(&mut self) -> Result<Uuid, IdError> {
        self.0
            .next()
            .map(EntityId::as_uuid)
            .ok_or(IdError::Exhausted)
    }
}
