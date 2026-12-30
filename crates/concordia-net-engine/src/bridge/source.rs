//! A Terra world as replication sees it.

use concordia_core::id::EntityId;
use concordia_net_wire::{Quantize, codec};
use concordia_replication::{
    ConnectionId, NetId, ReplicatedEntity, ReplicatedProperty, ReplicationSource,
};
use concordia_scene::builtin::lod_position;
use concordia_terra::{SimClock, World};

use super::table::{ComponentEntry, Property, PropertyTable};
use super::value::read_fields;
use crate::{NetMap, NetOwner};

/// The engine's transform component.
pub(crate) const TRANSFORM: &str = "Transform";

/// A Terra world as replication sees it.
pub struct TerraSource<'a> {
    /// The world.
    pub world: &'a World,
    /// The shared property table.
    pub table: &'a PropertyTable,
    /// The world's network ids.
    pub map: &'a NetMap,
}

impl ReplicationSource for TerraSource<'_> {
    fn tick(&self) -> u64 {
        self.world.resource::<SimClock>().map_or(0, |c| c.tick.0)
    }

    fn entities(&self) -> Vec<ReplicatedEntity> {
        self.map
            .iter()
            .filter(|(_, e)| self.world.contains(*e))
            .map(|(net, e)| self.entity(net, e))
            .collect()
    }
}

/// One tick of a [`TerraSource`], read once and shared by every connection's packet.
pub struct TickSource {
    tick: u64,
    entities: Vec<ReplicatedEntity>,
}

impl TickSource {
    /// The linked entities, in `NetId` order.
    pub fn as_slice(&self) -> &[ReplicatedEntity] {
        &self.entities
    }
}

impl ReplicationSource for TickSource {
    fn tick(&self) -> u64 {
        self.tick
    }

    fn entities(&self) -> Vec<ReplicatedEntity> {
        self.entities.clone()
    }
}

impl TerraSource<'_> {
    /// Reads the world once, for every connection to use.
    pub fn read(&self) -> TickSource {
        TickSource {
            tick: self.tick(),
            entities: self.entities(),
        }
    }

    /// One linked entity's replicated state.
    fn entity(&self, net: NetId, entity: EntityId) -> ReplicatedEntity {
        let mut present = Vec::new();
        let mut properties = Vec::new();
        for (index, entry) in self.table.components().iter().enumerate() {
            if self.push_component(entity, entry, &mut properties) {
                present.push(index);
            }
        }
        ReplicatedEntity {
            id: net,
            owner: self
                .world
                .get::<NetOwner>(entity)
                .map(|o| ConnectionId(u32::from(o.player))),
            position: lod_position(self.world, entity).unwrap_or([0.0; 3]),
            archetype: PropertyTable::archetype_of(&present),
            properties,
        }
    }

    /// Appends `entry`'s properties on `entity`; false if it lacks the component or its
    /// values can't be read (clients then aren't told of it).
    fn push_component(
        &self,
        entity: EntityId,
        entry: &ComponentEntry,
        out: &mut Vec<ReplicatedProperty>,
    ) -> bool {
        let props = &self.table.properties()[entry.first..entry.end];
        let values = match read_fields(self.world, entity, entry, props) {
            None => return false,
            Some(Ok(values)) => values,
            Some(Err(e)) => {
                tracing::warn!(%entity, component = entry.info.name, "not replicated: {e}");
                return false;
            }
        };
        let changed_tick = self
            .world
            .component_change_tick(entity, entry.info.name)
            .unwrap_or(0);
        out.extend(
            props
                .iter()
                .zip(values)
                .filter(|(p, value)| representable(entity, p, value))
                .map(|(p, value)| ReplicatedProperty {
                    id: p.id,
                    value,
                    changed_tick,
                    condition: p.condition,
                    quantize: p.quantize,
                }),
        );
        true
    }
}

/// Whether `p`'s rule can carry `value` (not a NaN or a zero rotation, say). One that can't is left
/// out, so clients keep the last good value and the rest of the world still replicates.
fn representable(entity: EntityId, p: &Property, value: &[u8]) -> bool {
    if p.quantize == Quantize::Exact {
        return true;
    }
    match codec::round_trip(value, p.quantize) {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(target: "concordia::net", %entity, component = p.component, field = p.field, "value not sent: {e}");
            false
        }
    }
}
