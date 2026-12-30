//! Script prefab spawns (M21 21.41, ADR-0456): a run's `SpawnPrefab` checked when the run is
//! staged, then applied at the end of the phase through the engine's prefab instancing
//! (`fill_prefab`). The root is the run's own spawn;
//! the rest of the hierarchy are spawns of the same command buffer, so their ids come from the
//! phase's deterministic id source in plan order, whatever the thread count.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_core::id::EntityId;
use concordia_reflect::DynReflect;
use concordia_scene::builtin::Transform;
use concordia_scene::{
    PrefabDoc, PrefabLibrary, PrefabPart, SpawnOrigin, SpawnOrigins, fill_prefab,
};
use concordia_script_protocol::prefab::{PrefabSpawn, SpawnTransform};
use concordia_terra::{CommandBuffer, EcsError, ReflectComponent, Target, World};
use serde_json::Value as Json;

use crate::processor::Types;

/// A checked prefab spawn, waiting for its entities' ids.
pub(crate) struct PrefabFill {
    prefab: String,
    doc: Arc<PrefabDoc>,
    at: Option<Transform>,
    parented: bool,
    /// Values by prefab entity, applied last.
    overrides: Vec<(EntityId, ReflectComponent, Box<dyn DynReflect>)>,
    types: Arc<Types>,
}

impl PrefabFill {
    /// Looks `spawn`'s prefab up and checks its components are registered; `overrides` are the
    /// spawn's values, decoded, by node path.
    pub(crate) fn new(
        spawn: &PrefabSpawn,
        library: &PrefabLibrary,
        types: Arc<Types>,
        overrides: Vec<(String, ReflectComponent, Box<dyn DynReflect>)>,
    ) -> Result<Self, String> {
        spawn.check()?;
        let doc = library.prefab(&spawn.prefab)?;
        let unknown = doc
            .entities
            .iter()
            .flat_map(|e| e.components.keys())
            .find(|name| !types.contains_key(name.as_str()));
        if let Some(name) = unknown {
            return Err(format!(
                "prefab {}: component {name} is not registered",
                spawn.prefab
            ));
        }
        let overrides = overrides
            .into_iter()
            .map(|(node, ops, value)| match doc.entity_at(&node) {
                Some(at) => Ok((at, ops, value)),
                None => Err(format!("prefab {} has no node {node:?}", spawn.prefab)),
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            prefab: spawn.prefab.clone(),
            doc,
            at: spawn.transform.as_ref().map(transform_of),
            parented: spawn.parent.is_some(),
            overrides,
            types,
        })
    }

    /// Records the fill: one spawn per non-root prefab entity, then one edit over the root, those
    /// spawns and the parent (if any).
    pub(crate) fn record(self, buffer: &mut CommandBuffer, root: Target, parent: Option<Target>) {
        let mut targets = vec![root];
        targets.extend((1..self.doc.entities.len()).map(|_| Target::Pending(buffer.spawn())));
        targets.extend(parent);
        buffer.edit_group(targets, move |world, ids| self.apply(world, ids));
    }

    /// Instances the prefab onto `ids` (root first, then the spawns, then the parent).
    fn apply(self, world: &mut World, ids: &[EntityId]) -> Result<(), EcsError> {
        let count = self.doc.entities.len();
        debug_assert!(ids.len() == count + usize::from(self.parented));
        let insert = |world: &mut World, id: EntityId, name: &str, json: Json| {
            let codec = self
                .types
                .get(name)
                .copied()
                .ok_or_else(|| EcsError::Dynamic {
                    component: name.to_owned(),
                    message: "not registered".into(),
                })?;
            crate::edits::insert_json(world, id, codec, json)
        };
        let mapping = fill_prefab(world, &self.doc, &ids[..count], self.at, &insert)?;
        let root = mapping[&self.doc.root];
        self.note_origins(world, root, &mapping);
        if let Some(&parent) = ids.get(count) {
            crate::edits::set_parent(world, root, parent)?;
        }
        for (at, ops, value) in self.overrides {
            ops.insert(world, mapping[&at], value)?;
        }
        Ok(())
    }

    /// Records which prefab entity each spawned one is (for network clients).
    fn note_origins(
        &self,
        world: &mut World,
        root: EntityId,
        mapping: &BTreeMap<EntityId, EntityId>,
    ) {
        for (&node, &id) in mapping {
            SpawnOrigins::note(world, id, || {
                SpawnOrigin::Prefab(PrefabPart {
                    prefab: self.prefab.clone(),
                    instance: root,
                    node,
                    at: self.at,
                })
            });
        }
    }
}

fn transform_of(t: &SpawnTransform) -> Transform {
    Transform {
        translation: t.translation,
        rotation: t.rotation.normalize(),
        scale: t.scale,
    }
}
