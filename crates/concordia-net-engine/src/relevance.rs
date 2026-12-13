//! 22.2d: relevance in the engine. Distance relevance on the XZ plane (the replicator buckets
//! entities in a uniform grid of the same radius, so each connection checks only nearby cells),
//! dormancy for still entities, and where each player views the world from.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_replication::snapshot::{ClientReplica, Replicator};
use concordia_replication::{ConnectionId, Relevance, ReplicatedEntity};
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use crate::bridge::PropertyTable;
use crate::{NetEngineError, NetMap, NetSection};

/// The component whose presence makes an owned entity a usable view point.
const TRANSFORM: &str = "Transform";

/// Marks the entity a player views the world from (a camera rig or its character). Without
/// one, the player's lowest-id owned entity with a transform is its view point.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(category = "Networking")]
pub struct NetViewer;

/// An entity is relevant within `radius` metres of the viewer on the XZ plane (height is
/// ignored), and always to its owner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridRelevance {
    radius: f32,
}

impl GridRelevance {
    /// A rule of `radius` metres; errors unless it is finite and above zero.
    pub fn new(radius: f32) -> Result<Self, NetEngineError> {
        if !(radius.is_finite() && radius > 0.0) {
            return Err(NetEngineError::Config(format!(
                "relevance_radius must be a positive number, got {radius}"
            )));
        }
        Ok(Self { radius })
    }

    /// The rule `[net] relevance_radius` describes.
    pub fn from_section(section: &NetSection) -> Result<Self, NetEngineError> {
        Self::new(section.relevance_radius)
    }

    /// The radius in metres.
    pub fn radius_m(&self) -> f32 {
        self.radius
    }
}

impl Relevance for GridRelevance {
    fn is_relevant(
        &self,
        connection: ConnectionId,
        viewer: [f32; 3],
        entity: &ReplicatedEntity,
    ) -> bool {
        if entity.owner == Some(connection) {
            return true;
        }
        let d = planar_distance(viewer, entity.position);
        d.is_finite() && d <= self.radius
    }

    fn radius(&self) -> Option<f32> {
        Some(self.radius)
    }

    fn distance(&self, viewer: [f32; 3], position: [f32; 3]) -> f32 {
        planar_distance(viewer, position)
    }
}

/// Distance on the XZ plane.
fn planar_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dz = a[2] - b[2];
    (dx * dx + dz * dz).sqrt()
}

/// The server's replicator for `section`: dormancy from `dormant_after_ticks`, values
/// bit-packed by the property table's rules.
pub fn replicator_for(
    section: &NetSection,
    table: &PropertyTable,
) -> Result<Replicator, NetEngineError> {
    Ok(Replicator::new()
        .with_rules(table.rules())?
        .with_dormancy(section.dormant_after_ticks))
}

/// A client's replica, unpacking values by the property table's rules.
pub fn replica_for(table: &PropertyTable) -> Result<ClientReplica, NetEngineError> {
    Ok(ClientReplica::new().with_rules(table.rules())?)
}

/// Where `connection` views from: its `NetViewer` entity if it owns one, else its lowest-id
/// owned entity with a transform (`entities` from `bridge::TerraSource`, in `NetId` order).
pub fn viewer_of(
    world: &World,
    map: &NetMap,
    entities: &[ReplicatedEntity],
    connection: ConnectionId,
) -> Option<[f32; 3]> {
    let owned = || {
        entities
            .iter()
            .filter(move |e| e.owner == Some(connection))
            .filter_map(|e| map.entity(e.id).map(|local| (local, e.position)))
    };
    let marked = owned().find(|(local, _)| world.get::<NetViewer>(*local).is_some());
    marked
        .or_else(|| owned().find(|(local, _)| has_transform(world, *local)))
        .map(|(_, position)| position)
        .filter(|p| p.iter().all(|c| c.is_finite()))
}

/// Points every connection's viewer at [`viewer_of`]; a connection without one keeps its last.
pub fn update_viewers(
    replicator: &mut Replicator,
    world: &World,
    map: &NetMap,
    entities: &[ReplicatedEntity],
) -> Result<(), NetEngineError> {
    for connection in replicator.connections() {
        if let Some(viewer) = viewer_of(world, map, entities, connection) {
            replicator.set_viewer(connection, viewer)?;
        }
    }
    Ok(())
}

fn has_transform(world: &World, entity: EntityId) -> bool {
    world.get_dyn(entity, TRANSFORM).is_ok()
}
