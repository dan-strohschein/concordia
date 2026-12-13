//! Script prefab spawns (M21 21.41, ADR-0456): a run's `SpawnPrefab` checked when the run is
//! staged, then applied at the end of the phase through the engine's prefab instancing
//! (`instantiate_prefab_mapped`, as `prefab.instantiate` uses). The root is the run's own spawn;
//! the rest of the hierarchy are spawns of the same command buffer, so their ids come from the
//! phase's deterministic id source in plan order, whatever the thread count.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_command::EditOp;
use concordia_core::id::{EntityId, IdError, IdSource};
use concordia_core::math::Mat4;
use concordia_reflect::DynReflect;
use concordia_scene::builtin::Transform;
use concordia_scene::{PrefabDoc, PrefabLibrary, instantiate_prefab_mapped};
use concordia_script_protocol::prefab::{PrefabSpawn, SpawnTransform};
use concordia_terra::{CommandBuffer, EcsError, OpaqueTable, ReflectComponent, Target, World};
use serde_json::Value as Json;

use crate::processor::Types;

/// A checked prefab spawn, waiting for its entities' ids.
pub(crate) struct PrefabFill {
    doc: Arc<PrefabDoc>,
    transform: Option<SpawnTransform>,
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
            doc,
            transform: spawn.transform,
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
        let mut fixed = Fixed(ids[..count].iter());
        let (mapping, ops) =
            instantiate_prefab_mapped(&self.doc, &mut fixed).map_err(|e| EcsError::Dynamic {
                component: "prefab".into(),
                message: e.to_string(),
            })?;
        let root = mapping[&self.doc.root];
        let place = self.placement();
        let kept = world.component_names(root).unwrap_or_default();
        for op in ops {
            match op {
                EditOp::Spawn { id, components } if id == root => {
                    let fresh = components
                        .into_iter()
                        .filter(|(name, _)| !kept.contains(&name.as_str()));
                    self.insert_all(world, id, fresh)?;
                }
                EditOp::Spawn { id, mut components } => {
                    if let (Some(place), false) = (&place, components.contains_key("Parent")) {
                        follow(&mut components, place);
                    }
                    self.insert_all(world, id, components)?;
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
        if let Some(t) = self.transform {
            world.insert(root, transform_of(&t))?;
        }
        if let Some(&parent) = ids.get(count) {
            crate::edits::set_parent(world, root, parent)?;
        }
        for (at, ops, value) in self.overrides {
            ops.insert(world, mapping[&at], value)?;
        }
        Ok(())
    }

    /// The matrix that carries the prefab's top-level entities from the root's own transform to
    /// the spawn's (`None` without a spawn transform).
    fn placement(&self) -> Option<Mat4> {
        let target = matrix(&transform_of(&self.transform?));
        let own = self
            .doc
            .entities
            .iter()
            .find(|e| e.id == self.doc.root)
            .and_then(|e| e.components.get("Transform"))
            .and_then(|t| t.to_json().ok())
            .and_then(|j| serde_json::from_value::<Transform>(j).ok())
            .unwrap_or_default();
        Some(target * matrix(&own).inverse())
    }

    /// Stores each JSON value on `id` as its registered component.
    fn insert_all(
        &self,
        world: &mut World,
        id: EntityId,
        components: impl IntoIterator<Item = (String, Json)>,
    ) -> Result<(), EcsError> {
        for (name, json) in components {
            let Some(&(info, ops)) = self.types.get(name.as_str()) else {
                return Err(EcsError::Dynamic {
                    component: name,
                    message: "not registered".into(),
                });
            };
            crate::edits::insert_json(world, id, (info, ops), json)?;
        }
        Ok(())
    }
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

fn transform_of(t: &SpawnTransform) -> Transform {
    Transform {
        translation: t.translation,
        rotation: t.rotation.normalize(),
        scale: t.scale,
    }
}

fn matrix(t: &Transform) -> Mat4 {
    Mat4::from_scale_rotation_translation(t.scale, t.rotation, t.translation)
}

/// Hands out ids already given to the buffer's spawns.
struct Fixed<'a>(std::slice::Iter<'a, EntityId>);

impl IdSource for Fixed<'_> {
    fn next_uuid(&mut self) -> Result<uuid::Uuid, IdError> {
        self.0
            .next()
            .map(EntityId::as_uuid)
            .ok_or(IdError::Exhausted)
    }
}
