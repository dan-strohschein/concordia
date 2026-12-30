//! Client side: the local entity each networked one is. The client's own scene entity, an entity of
//! a prefab instance or a template it spawns itself, or a bare entity; and putting one away when
//! the server's is gone or out of sight.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_core::id::{EntityId, Uuid, name_based};
use concordia_replication::NetId;
use concordia_scene::builtin::{Inactive, OwnedBy, owned_by, subtree};
use concordia_scene::{PrefabDoc, PrefabLibrary, PrefabPart, SpawnOrigin, fill_prefab};
use concordia_script_protocol::{PrefabSpawn, SpawnTransform, Target};
use concordia_terra::{ComponentCodecs, EcsError, World};
use concordia_terra_sim::TemplateLibrary;

use super::ids::enrols;
use super::origin::{failed, in_scene};
use super::table::PropertyTable;
use crate::{NetEngineError, NetEntity, NetMap, NetSource};

/// The namespace of client entity ids: one name-based id per network id.
const CLIENT_IDS: Uuid = Uuid::from_u128(0x6e65_745f_656e_7469_7479_5f69_645f_7632);

/// The namespace of the ids of prefab instances' entities, by server instance and prefab entity.
const PART_IDS: Uuid = Uuid::from_u128(0x6e65_745f_7072_6566_6162_5f70_6172_7431);

/// What a client's world spawned and put away for the server (a world resource, never hashed).
#[derive(Debug, Clone, Default)]
pub struct ClientSpawns {
    codecs: Arc<ComponentCodecs>,
    /// Prefab instances, by the server's root entity.
    instances: BTreeMap<EntityId, Instance>,
    /// Local entity to its instance.
    part_of: BTreeMap<EntityId, EntityId>,
    /// Entities this client made inactive (not those the scene has inactive).
    put_away: BTreeSet<EntityId>,
    /// Networked entities whose parent hasn't arrived.
    pub(super) orphans: BTreeSet<NetId>,
}

/// One prefab instance.
#[derive(Debug, Clone)]
struct Instance {
    prefab: String,
    /// Prefab entity to local entity.
    nodes: BTreeMap<EntityId, EntityId>,
    /// The local entities the client spawned for it.
    spawned: Vec<EntityId>,
}

impl ClientSpawns {
    /// Readies `world` for a session: what the server spawns is built with `codecs`. What an
    /// earlier session put away is remembered.
    pub(crate) fn prepare(world: &mut World, codecs: &Arc<ComponentCodecs>) {
        let mut spawns = world.remove_resource::<Self>().unwrap_or_default();
        spawns.codecs = Arc::clone(codecs);
        spawns.orphans.clear();
        world.insert_resource(spawns);
    }

    /// Runs `f` with the world's `ClientSpawns` taken out (created when missing).
    pub(super) fn scope<T>(world: &mut World, f: impl FnOnce(&mut World, &mut Self) -> T) -> T {
        let mut spawns = world.remove_resource::<Self>().unwrap_or_default();
        let out = f(world, &mut spawns);
        world.insert_resource(spawns);
        out
    }

    /// The local entity for `net`, which came from `source`; says why there is none.
    pub(super) fn claim(
        &mut self,
        world: &mut World,
        table: &PropertyTable,
        map: &NetMap,
        net: NetId,
        source: &NetSource,
    ) -> Result<EntityId, String> {
        let entity = match source {
            NetSource::Scene(id) => scene_entity(world, *id)?,
            NetSource::Spawned(SpawnOrigin::Template(name)) => {
                return spawn_template(world, net, name);
            }
            NetSource::Spawned(SpawnOrigin::Prefab(part)) => self.part(world, part)?,
        };
        if let Some(other) = map.net(entity) {
            return Err(format!("{entity} is already network entity {}", other.0));
        }
        self.bring_back(world, table, entity)
            .map_err(|e| e.to_string())?;
        Ok(entity)
    }

    /// The local entity of `part`, spawning its instance the first time.
    fn part(&mut self, world: &mut World, part: &PrefabPart) -> Result<EntityId, String> {
        if !self.instances.contains_key(&part.instance) {
            self.spawn_instance(world, part)?;
        }
        let instance = &self.instances[&part.instance];
        if instance.prefab != part.prefab {
            return Err(format!(
                "instance {} is of prefab {:?}, not {:?}",
                part.instance, instance.prefab, part.prefab
            ));
        }
        instance
            .nodes
            .get(&part.node)
            .copied()
            .filter(|e| world.contains(*e))
            .ok_or_else(|| format!("prefab {:?} has no entity {}", part.prefab, part.node))
    }

    fn spawn_instance(&mut self, world: &mut World, part: &PrefabPart) -> Result<(), String> {
        let doc = self.prefab(world, part)?;
        let ids = local_ids(world, &doc, part.instance)?;
        let spawned: Vec<EntityId> = ids
            .iter()
            .copied()
            .filter(|e| !world.contains(*e))
            .collect();
        let filled = self.fill(world, &doc, &ids, &spawned, part);
        let nodes = filled.inspect_err(|_| despawn_all(world, &spawned))?;
        self.part_of
            .extend(nodes.values().map(|local| (*local, part.instance)));
        self.instances.insert(
            part.instance,
            Instance {
                prefab: part.prefab.clone(),
                nodes,
                spawned,
            },
        );
        Ok(())
    }

    /// The prefab `part` names, checked before anything is spawned.
    fn prefab(&self, world: &World, part: &PrefabPart) -> Result<Arc<PrefabDoc>, String> {
        let request = PrefabSpawn {
            transform: part.at.map(|at| SpawnTransform {
                translation: at.translation,
                rotation: at.rotation,
                scale: at.scale,
            }),
            ..PrefabSpawn::new(Target::Pending(0), part.prefab.clone())
        };
        request.check()?;
        let library = world.resource::<PrefabLibrary>().cloned();
        let doc = library.unwrap_or_default().prefab(&part.prefab)?;
        if !doc.entities.iter().any(|e| e.id == part.node) {
            return Err(format!(
                "prefab {:?} has no entity {}",
                part.prefab, part.node
            ));
        }
        let unknown = doc
            .entities
            .iter()
            .flat_map(|e| e.components.keys())
            .find(|name| self.codecs.get(name).is_none());
        match unknown {
            Some(name) => Err(format!(
                "prefab {:?}: component {name} is not registered",
                part.prefab
            )),
            None => Ok(doc),
        }
    }

    fn fill(
        &self,
        world: &mut World,
        doc: &PrefabDoc,
        ids: &[EntityId],
        spawned: &[EntityId],
        part: &PrefabPart,
    ) -> Result<BTreeMap<EntityId, EntityId>, String> {
        for &id in spawned {
            world.spawn_with_id(id).map_err(|e| e.to_string())?;
        }
        let insert = |world: &mut World, id: EntityId, name: &str, json: serde_json::Value| {
            let codec = self.codecs.get(name);
            let codec = codec.ok_or_else(|| EcsError::ComponentNotRegistered {
                name: name.to_owned(),
            })?;
            codec.set(world, id, json).map(drop)
        };
        fill_prefab(world, doc, ids, part.at, &insert).map_err(|e| e.to_string())
    }

    /// The server no longer shows `entity` (already unlinked in `map`): a scene entity, or one of
    /// a prefab instance others still live in, is put away whole; anything else is despawned.
    pub(super) fn lose(
        &mut self,
        world: &mut World,
        table: &PropertyTable,
        map: &NetMap,
        entity: EntityId,
    ) -> Result<(), NetEngineError> {
        self.drop_empty_instance(world, map, entity);
        if !world.contains(entity) {
            return Ok(());
        }
        if in_scene(world, entity) || self.part_of.contains_key(&entity) {
            return self.put_away(world, table, entity);
        }
        despawn_all(world, &local_subtree(world, table, entity));
        Ok(())
    }

    /// Despawns `entity`'s prefab instance once no entity of it is linked.
    fn drop_empty_instance(&mut self, world: &mut World, map: &NetMap, entity: EntityId) {
        let Some(&key) = self.part_of.get(&entity) else {
            return;
        };
        let linked = |i: &Instance| i.nodes.values().any(|e| map.net(*e).is_some());
        if self.instances.get(&key).is_some_and(linked) {
            return;
        }
        if let Some(instance) = self.instances.remove(&key) {
            despawn_all(world, &instance.spawned);
            for local in instance.nodes.values() {
                self.part_of.remove(local);
            }
            for local in &instance.spawned {
                self.put_away.remove(local);
            }
        }
    }

    /// Makes `entity` inactive (so not drawn either) with its subtree and what it owns, until
    /// [`ClientSpawns::bring_back`].
    pub(super) fn put_away(
        &mut self,
        world: &mut World,
        table: &PropertyTable,
        entity: EntityId,
    ) -> Result<(), NetEngineError> {
        world
            .remove::<NetEntity>(entity)
            .map_err(|e| failed(entity, &e))?;
        for id in with_owned(world, table, entity) {
            if world.get::<Inactive>(id).is_none() {
                super::origin::put(world, id, Inactive {})?;
                self.put_away.insert(id);
            }
        }
        Ok(())
    }

    /// Undoes [`ClientSpawns::put_away`]; what the scene itself has inactive stays so.
    fn bring_back(
        &mut self,
        world: &mut World,
        table: &PropertyTable,
        entity: EntityId,
    ) -> Result<(), NetEngineError> {
        for id in with_owned(world, table, entity) {
            if self.put_away.remove(&id) {
                world.remove::<Inactive>(id).map_err(|e| failed(id, &e))?;
            }
        }
        Ok(())
    }
}

/// `entity` and what it owns (ownership doesn't carry `Inactive`), except what is networked itself.
fn with_owned(world: &World, table: &PropertyTable, entity: EntityId) -> Vec<EntityId> {
    let mut out = owned_by(world, &[entity]);
    out.retain(|e| world.get::<OwnedBy>(*e).is_some() && !enrols(world, table, *e));
    out.push(entity);
    out
}

/// `entity` with all that hangs on it here (shapes a client-only system gave it, say), except what
/// is networked itself, which comes and goes by its own.
fn local_subtree(world: &World, table: &PropertyTable, entity: EntityId) -> Vec<EntityId> {
    let mut all = subtree(world, entity);
    let networked = |e: &EntityId| *e != entity && enrols(world, table, *e);
    let kept: BTreeSet<EntityId> = all
        .iter()
        .filter(|e| networked(e))
        .flat_map(|e| subtree(world, *e))
        .collect();
    all.retain(|e| !kept.contains(e));
    all
}

/// The client's own copy of scene entity `id`.
fn scene_entity(world: &World, id: EntityId) -> Result<EntityId, String> {
    match in_scene(world, id) && world.contains(id) {
        true => Ok(id),
        false => Err(format!("no scene loaded here has entity {id}")),
    }
}

/// Spawns `net`'s entity from template `name`.
fn spawn_template(world: &mut World, net: NetId, name: &str) -> Result<EntityId, String> {
    let library = world.resource::<TemplateLibrary>().cloned();
    let library = library.unwrap_or_default();
    let template = library
        .0
        .get(name)
        .ok_or_else(|| format!("no template {name:?} here"))?;
    let id = bare_id(net).map_err(|e| e.to_string())?;
    if world.contains(id) {
        return Ok(id);
    }
    template.spawn(world, id).map_err(|e| {
        despawn_all(world, &[id]);
        e.to_string()
    })?;
    Ok(id)
}

/// Spawns `net`'s entity with nothing on it (or returns the one there is).
pub(super) fn spawn_bare(world: &mut World, net: NetId) -> Result<EntityId, NetEngineError> {
    let id = bare_id(net)?;
    if !world.contains(id) {
        world.spawn_with_id(id).map_err(|e| failed(id, &e))?;
    }
    Ok(id)
}

fn bare_id(net: NetId) -> Result<EntityId, NetEngineError> {
    name_based(CLIENT_IDS, &net.0.to_le_bytes())
        .map_err(|e| NetEngineError::World(format!("entity id for {net:?}: {e}")))
}

/// The local ids of `instance`'s entities, in instance order. A root the scene already has (a
/// prefab spawned onto it) is that entity.
fn local_ids(world: &World, doc: &PrefabDoc, instance: EntityId) -> Result<Vec<EntityId>, String> {
    let scene_root = scene_entity(world, instance).ok();
    doc.instance_order()
        .iter()
        .map(|node| match scene_root {
            Some(root) if node.id == doc.root => Ok(root),
            _ => part_id(instance, node.id),
        })
        .collect()
}

fn part_id(instance: EntityId, node: EntityId) -> Result<EntityId, String> {
    let mut name = [0u8; 32];
    name[..16].copy_from_slice(instance.as_uuid().as_bytes());
    name[16..].copy_from_slice(node.as_uuid().as_bytes());
    name_based(PART_IDS, &name).map_err(|e| e.to_string())
}

fn despawn_all(world: &mut World, ids: &[EntityId]) {
    for &id in ids {
        if world.contains(id) {
            let _ = world.despawn(id);
        }
    }
}
