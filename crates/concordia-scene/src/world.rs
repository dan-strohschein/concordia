//! Moving documents into and out of worlds.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_reflect::TypeRegistry;
use concordia_terra::{OpaqueTable, World};

use crate::error::SceneError;
use crate::model::{EntityDoc, FORMAT_VERSION, OpaqueComponent, SceneDoc, SceneMeta};

/// Spawns every entity of `doc` into `world` (loading is not an edit; it is not journaled);
/// opaque components go to the world's `OpaqueTable`.
pub fn load_into_world(
    doc: &SceneDoc,
    world: &mut World,
    registry: &TypeRegistry,
) -> Result<(), SceneError> {
    for entity in &doc.entities {
        world.spawn_with_id(entity.id)?;
        for value in entity.components.values() {
            world.insert_dyn(entity.id, value.clone_dyn(), registry)?;
        }
        for (name, kept) in &entity.opaque {
            let json = kept.to_json()?;
            OpaqueTable::in_world(world).set(entity.id, name, Some(json));
        }
    }
    Ok(())
}

/// Captures `world` as a scene document, entities sorted by id, opaque components included.
pub fn snapshot_world(meta: &SceneMeta, world: &World) -> Result<SceneDoc, SceneError> {
    let entities = world
        .entity_ids_sorted()
        .into_iter()
        .map(|id| {
            let names = world.component_names(id).unwrap_or_default();
            let components = names
                .into_iter()
                .map(|name| Ok((name.to_owned(), world.get_dyn(id, name)?.clone_dyn())))
                .collect::<Result<BTreeMap<_, _>, SceneError>>()?;
            Ok(EntityDoc {
                id,
                components,
                opaque: opaque_components(world, id)?,
            })
        })
        .collect::<Result<Vec<_>, SceneError>>()?;
    Ok(SceneDoc {
        format: FORMAT_VERSION,
        id: meta.id,
        name: meta.name.clone(),
        entities,
    })
}

/// The opaque components `world` keeps for entity `id` (ADR-0142), by name.
pub fn opaque_components(
    world: &World,
    id: EntityId,
) -> Result<BTreeMap<String, OpaqueComponent>, SceneError> {
    let Some(entries) = world.resource::<OpaqueTable>().and_then(|t| t.of(id)) else {
        return Ok(BTreeMap::new());
    };
    entries
        .iter()
        .map(|(name, json)| {
            Ok((
                name.clone(),
                OpaqueComponent::from_json(name, json.clone())?,
            ))
        })
        .collect()
}
