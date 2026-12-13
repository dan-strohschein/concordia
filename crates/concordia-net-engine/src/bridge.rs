//! 22.2a: the Terra bridge. The property table (every `#[reflect(replicated)]` field, shared by
//! the server and its clients), `ReplicationSource` over a Terra world, client-side apply, and the
//! check that presentation-only components never replicate.

use concordia_reflect::TypeRegistry;
use concordia_replication::snapshot::{AppliedPacket, ClientReplica};
use concordia_replication::{ReplicatedEntity, ReplicationSource};
use concordia_terra::World;

use crate::{NetEngineError, NetMap};

/// Every replicated field of every registered component, with a stable `PropertyId` each.
#[derive(Debug, Clone, Default)]
pub struct PropertyTable {}

impl PropertyTable {
    /// Builds the table from `registry`; errors on a replicated presentation component.
    pub fn build(_registry: &TypeRegistry) -> Result<Self, NetEngineError> {
        todo!("22.2a")
    }
}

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
        todo!("22.2a")
    }

    fn entities(&self) -> Vec<ReplicatedEntity> {
        todo!("22.2a")
    }
}

/// Server: gives every entity with a replicated component a `NetEntity` id (and drops the ids of
/// despawned ones).
pub fn assign_net_ids(
    _world: &mut World,
    _table: &PropertyTable,
    _map: &mut NetMap,
) -> Result<(), NetEngineError> {
    todo!("22.2a")
}

/// Client: writes what `applied` changed in `replica` into `world` (spawns, updates, despawns).
pub fn apply_to_world(
    _world: &mut World,
    _table: &PropertyTable,
    _replica: &ClientReplica,
    _applied: &AppliedPacket,
    _map: &mut NetMap,
) -> Result<(), NetEngineError> {
    todo!("22.2a")
}

/// Errors if any presentation-only component (including runtime-described ones in `world`) has
/// a replicated field.
pub fn check_presentation(_registry: &TypeRegistry, _world: &World) -> Result<(), NetEngineError> {
    todo!("22.2a")
}
