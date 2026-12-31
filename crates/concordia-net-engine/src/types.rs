//! Components and maps every part of the module shares.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_replication::NetId;
use concordia_scene::SpawnOrigin;
use serde::{Deserialize, Serialize};

/// The player that owns an entity: only that player's server RPCs may target it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(category = "Networking")]
pub struct NetOwner {
    /// The owning player's number.
    #[reflect(replicated)]
    pub player: u16,
}

/// An entity's network id, the same on the server and every client. The server assigns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(category = "Networking")]
pub struct NetEntity {
    /// The id.
    pub id: u32,
}

/// Networks an entity that has no other replicated component: clients get it with its `Transform`
/// and its place in the hierarchy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(category = "Networking")]
pub struct NetReplicated;

/// Where a networked entity came from, so a client finds or spawns the same one. The server sets it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[reflect(category = "Networking")]
pub struct NetOrigin {
    /// Its source.
    #[reflect(replicated(initial_only))]
    pub from: NetSource,
}

/// What a networked entity came from.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub enum NetSource {
    /// An entity of a scene both sides loaded, by its id there.
    Scene(EntityId),
    /// Spawned in play from a prefab or a template.
    Spawned(SpawnOrigin),
}

/// A networked entity's `Parent`, in terms both sides share. The server sets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(category = "Networking")]
pub struct NetParent {
    /// The parent.
    #[reflect(replicated)]
    pub link: NetParentLink,
}

/// What a networked entity is parented to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize)]
pub enum NetParentLink {
    /// Nothing.
    Root,
    /// Another networked entity, by network id.
    Networked(u32),
    /// An entity of a scene both sides loaded that isn't networked itself.
    Scene(EntityId),
    /// Something clients aren't told about; they keep the parent they have.
    Local,
}

/// A client's connection to its server, on the session entity of the client's own world, for a HUD
/// or a menu. Only clients have it, and it never replicates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reflect, Serialize, Deserialize)]
#[reflect(category = "Networking", default)]
pub struct NetConnection {
    /// How it stands.
    pub state: ConnectionState,
    /// This client's player number, once it joined.
    pub player: Option<u16>,
}

/// How a client's connection stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reflect, Serialize, Deserialize)]
pub enum ConnectionState {
    /// Not in the game yet.
    #[default]
    Connecting,
    /// In the game.
    Joined,
    /// The server refused the join.
    Refused,
    /// The connection ended.
    Lost,
}

/// Both directions between local entities and network ids (one per world).
#[derive(Debug, Clone, Default)]
pub struct NetMap {
    by_net: BTreeMap<NetId, EntityId>,
    by_entity: BTreeMap<EntityId, NetId>,
}

impl NetMap {
    /// Links `entity` and `net`, replacing older links of either.
    pub fn insert(&mut self, net: NetId, entity: EntityId) {
        self.remove_net(net);
        self.remove_entity(entity);
        self.by_net.insert(net, entity);
        self.by_entity.insert(entity, net);
    }

    /// The local entity for `net`.
    pub fn entity(&self, net: NetId) -> Option<EntityId> {
        self.by_net.get(&net).copied()
    }

    /// The network id of `entity`.
    pub fn net(&self, entity: EntityId) -> Option<NetId> {
        self.by_entity.get(&entity).copied()
    }

    /// Unlinks `net`; returns its entity.
    pub fn remove_net(&mut self, net: NetId) -> Option<EntityId> {
        let entity = self.by_net.remove(&net)?;
        self.by_entity.remove(&entity);
        Some(entity)
    }

    /// Unlinks `entity`; returns its id.
    pub fn remove_entity(&mut self, entity: EntityId) -> Option<NetId> {
        let net = self.by_entity.remove(&entity)?;
        self.by_net.remove(&net);
        Some(net)
    }

    /// Every link, in `NetId` order.
    pub fn iter(&self) -> impl Iterator<Item = (NetId, EntityId)> + '_ {
        self.by_net.iter().map(|(n, e)| (*n, *e))
    }

    /// Number of links.
    pub fn len(&self) -> usize {
        self.by_net.len()
    }

    /// True with no links.
    pub fn is_empty(&self) -> bool {
        self.by_net.is_empty()
    }
}
