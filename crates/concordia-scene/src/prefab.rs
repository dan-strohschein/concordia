//! Prefab instantiation: flattened copies with fresh ids (no instance links in M0).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use concordia_command::EditOp;
use concordia_core::id::{EntityId, IdSource, PrefabId};
use concordia_reflect::Reflect;
use serde_json::Value;

use crate::builtin::{AUTOLOAD_TAG, HOISTED_TAG, Name, OwnedBy, Parent, Tags};
use crate::error::SceneError;
use crate::model::{EntityDoc, PrefabDoc, SceneDoc};

/// Spawn ops for a fresh copy of `prefab` (root first), then its opaque components' ops, with
/// every reference to a prefab entity remapped.
pub fn instantiate_prefab(
    prefab: &PrefabDoc,
    ids: &mut impl IdSource,
) -> Result<(EntityId, Vec<EditOp>), SceneError> {
    let (mapping, ops) = instantiate_prefab_mapped(prefab, ids)?;
    Ok((mapping[&prefab.root], ops))
}

/// [`instantiate_prefab`], returning each prefab entity's new id (a script's prefab spawn places
/// and overrides entities by their prefab id, M21 21.41). Ids are taken root first, then in
/// prefab id order.
pub fn instantiate_prefab_mapped(
    prefab: &PrefabDoc,
    ids: &mut impl IdSource,
) -> Result<(BTreeMap<EntityId, EntityId>, Vec<EditOp>), SceneError> {
    let order = prefab.instance_order();
    let new_ids: BTreeMap<EntityId, EntityId> = order
        .iter()
        .map(|e| Ok((e.id, ids.next_id()?)))
        .collect::<Result<_, SceneError>>()?;
    let mapping: HashMap<String, EntityId> = new_ids
        .iter()
        .map(|(old, new)| (old.to_string(), *new))
        .collect();
    let mut ops = order
        .iter()
        .map(|entity| {
            let components = entity
                .components
                .iter()
                .map(|(name, value)| Ok((name.clone(), remap(value.to_json()?, &mapping))))
                .collect::<Result<BTreeMap<_, _>, SceneError>>()?;
            Ok(EditOp::Spawn {
                id: mapping[&entity.id.to_string()],
                components,
            })
        })
        .collect::<Result<Vec<_>, SceneError>>()?;
    for entity in &order {
        let id = mapping[&entity.id.to_string()];
        for kept in entity.opaque.values() {
            ops.push(kept.remapped(&mapping).store_op(id)?);
        }
    }
    Ok((new_ids, ops))
}

/// Replaces every string in `value` equal to an old id (a key of `mapping`) with its new id.
pub fn remap(value: Value, mapping: &HashMap<String, EntityId>) -> Value {
    match value {
        Value::String(s) => match mapping.get(&s) {
            Some(new) => Value::String(new.to_string()),
            None => Value::String(s),
        },
        Value::Array(items) => Value::Array(items.into_iter().map(|v| remap(v, mapping)).collect()),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (k, remap(v, mapping)))
                .collect(),
        ),
        other => other,
    }
}

/// Prefab content a play world spawns by reference (M21 21.41; Unreal's `SpawnActor` of a soft
/// class path, Godot's `load(path).instantiate()`): a module that knows the project fills it.
pub trait PrefabSource: Send + Sync {
    /// The prefab `reference` names (a project path or a path it was imported from); a scene
    /// document is offered through [`PrefabDoc::from_scene`].
    fn prefab(&self, reference: &str) -> Result<Arc<PrefabDoc>, String>;
}

/// The play world's prefab source (a resource; empty when no module serves prefabs).
#[derive(Clone, Default)]
pub struct PrefabLibrary(pub Option<Arc<dyn PrefabSource>>);

impl std::fmt::Debug for PrefabLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PrefabLibrary")
            .field(&self.0.is_some())
            .finish()
    }
}

impl PrefabLibrary {
    /// The prefab `reference` names.
    pub fn prefab(&self, reference: &str) -> Result<Arc<PrefabDoc>, String> {
        match &self.0 {
            Some(source) => source.prefab(reference),
            None => Err(format!(
                "spawning {reference:?} needs a prefab library ([assets] in concordia.toml)"
            )),
        }
    }
}

impl PrefabDoc {
    /// The entities in the order an instance takes its ids: root first, then by id.
    pub fn instance_order(&self) -> Vec<&EntityDoc> {
        let mut order: Vec<_> = self.entities.iter().collect();
        order.sort_by_key(|e| (e.id != self.root, e.id));
        order
    }

    /// A scene as a prefab (a Godot `PackedScene` is a scene): its autoload entities left out
    /// (they exist once per game), the one top-level entity that isn't a hoisted body as the
    /// root. Hoisted bodies stay as further top-level entities.
    pub fn from_scene(scene: SceneDoc) -> Result<Self, String> {
        let entities: Vec<EntityDoc> = scene
            .entities
            .into_iter()
            .filter(|e| !tagged(e, AUTOLOAD_TAG))
            .collect();
        let ids: BTreeSet<EntityId> = entities.iter().map(|e| e.id).collect();
        let roots: Vec<EntityId> = entities
            .iter()
            .filter(|e| parent_of(e).is_none_or(|p| !ids.contains(&p)))
            .filter(|e| !tagged(e, HOISTED_TAG))
            .map(|e| e.id)
            .collect();
        match roots.as_slice() {
            [root] => Ok(Self {
                format: scene.format,
                id: PrefabId::try_from(scene.id.as_uuid()).map_err(|e| e.to_string())?,
                name: scene.name,
                root: *root,
                entities: owned_hoisted(entities, *root),
            }),
            _ => Err(format!(
                "scene {} has {} top-level entities that aren't autoloads or hoisted bodies; a \
                 scene spawned as a prefab has one root",
                scene.name,
                roots.len()
            )),
        }
    }

    /// The entity at `path` below the root: names (`Name`) joined by `/`; empty is the root.
    pub fn entity_at(&self, path: &str) -> Option<EntityId> {
        let mut at = self.root;
        for name in path.split('/').filter(|p| !p.is_empty()) {
            at = self
                .entities
                .iter()
                .find(|e| parent_of(e) == Some(at) && name_of(e).as_deref() == Some(name))?
                .id;
        }
        Some(at)
    }
}

/// `entities` with each hoisted body that names no owner (imported before M21 21.45) owned by
/// the instance `root`, so despawning an instance takes its bodies (ADR-0480).
fn owned_hoisted(mut entities: Vec<EntityDoc>, root: EntityId) -> Vec<EntityDoc> {
    let name = OwnedBy::type_info().name;
    for e in entities
        .iter_mut()
        .filter(|e| tagged(e, HOISTED_TAG) && !e.components.contains_key(name))
    {
        e.components
            .insert(name.to_owned(), Box::new(OwnedBy(root)));
    }
    entities
}

/// An entity document's component `name` as `T`, if it has one that reads as `T`.
fn component_of<T: serde::de::DeserializeOwned>(e: &EntityDoc, name: &str) -> Option<T> {
    let json = e.components.get(name)?.to_json().ok()?;
    serde_json::from_value(json).ok()
}

/// An entity document's `Parent`.
fn parent_of(e: &EntityDoc) -> Option<EntityId> {
    component_of::<Parent>(e, "Parent").map(|p| p.0)
}

/// An entity document's `Name`.
fn name_of(e: &EntityDoc) -> Option<String> {
    component_of::<Name>(e, "Name").map(|n| n.0)
}

/// Whether an entity document's `Tags` has `tag`.
fn tagged(e: &EntityDoc, tag: &str) -> bool {
    component_of::<Tags>(e, "Tags").is_some_and(|t| t.has(tag))
}
