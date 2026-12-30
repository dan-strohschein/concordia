//! 22.2a: the Terra bridge. The property table (every `#[reflect(replicated)]` field, shared by
//! the server and its clients), `ReplicationSource` over a Terra world, client-side apply, and the
//! check that presentation-only components never replicate.

mod apply;
mod ids;
mod local;
mod origin;
mod source;
mod spawns;
mod table;
mod value;

pub(crate) use apply::awaits_origin;
pub use apply::{apply_to_world, settle_join};
pub use ids::{NetIdCounter, assign_net_ids};
pub use local::LocalValues;
pub(crate) use local::kept_here;
pub use origin::note_scene;
pub(crate) use source::TRANSFORM;
pub use source::{TerraSource, TickSource};
pub use spawns::ClientSpawns;
pub(crate) use table::ComponentEntry;
pub use table::{Property, PropertyTable};
pub(crate) use value::{encode_fields, write_fields};

use concordia_reflect::TypeRegistry;
use concordia_terra::World;

use crate::NetEngineError;

/// Errors if any presentation-only component (including runtime-described ones in `world`) has
/// a replicated field.
pub fn check_presentation(registry: &TypeRegistry, world: &World) -> Result<(), NetEngineError> {
    for registration in table::replicated_components(registry) {
        let info = registration.info();
        if info.presentation || world.is_presentation(info.name) {
            return Err(table::presentation_error(info));
        }
    }
    Ok(())
}
