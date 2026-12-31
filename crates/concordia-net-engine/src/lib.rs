//! The `[net]` engine module (M22 wave 2, ADR-0460): a server-authoritative session over
//! `concordia-net`, replicating `#[reflect(replicated)]` fields through `concordia-replication`,
//! dispatching `#[reflect(rpc(..))]` signals as validated commands under `player:<n>`, with
//! relevance, the `net.*` tools, network replays and world-hash checks. Without `[net]` (or with
//! `role = "standalone"`) nothing here runs and world hashes are unchanged.

pub mod bridge;
pub mod checks;
pub mod config;
pub mod driver;
mod error;
pub mod interp;
pub mod methods;
pub mod module;
pub mod predict;
pub mod record;
pub mod relevance;
pub mod rewind;
pub mod roles;
pub mod rpc;
pub mod simulate;
pub mod stats;
pub mod types;

pub use config::{NetRole, NetSection, PredictionSection};
pub use error::NetEngineError;
pub use module::NetModule;
pub use predict::NetPredicted;
pub use simulate::SimulateSection;
pub use types::{
    ConnectionState, NetConnection, NetEntity, NetMap, NetOrigin, NetOwner, NetParent,
    NetParentLink, NetReplicated, NetSource,
};

pub use concordia_script_protocol::action::{ActionRejected, PredictedActions, StartAction};

use concordia_reflect::{RegistryError, TypeRegistry};

/// Registers the module's component and signal types.
pub fn register_types(registry: &mut TypeRegistry) -> Result<(), RegistryError> {
    concordia_terra::register_component::<NetOwner>(registry)?;
    concordia_terra::register_component::<NetEntity>(registry)?;
    concordia_terra::register_component::<NetReplicated>(registry)?;
    concordia_terra::register_component::<NetOrigin>(registry)?;
    concordia_terra::register_component::<NetParent>(registry)?;
    concordia_terra::register_component::<NetPredicted>(registry)?;
    concordia_terra::register_component::<StartAction>(registry)?;
    concordia_terra::register_component::<PredictedActions>(registry)?;
    concordia_terra::register_component::<ActionRejected>(registry)?;
    concordia_terra::register_component::<concordia_terra::Predicted>(registry)?;
    concordia_terra::register_component::<concordia_scene::builtin::PresentedOffset>(registry)?;
    concordia_terra::register_component::<relevance::NetViewer>(registry)?;
    concordia_terra::register_component::<record::NetSession>(registry)?;
    concordia_terra::register_component::<NetConnection>(registry)?;
    concordia_terra::register_component::<record::NetPlayerJoined>(registry)?;
    concordia_terra::register_component::<record::NetPlayerLeft>(registry)?;
    Ok(())
}
