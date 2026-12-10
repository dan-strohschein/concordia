//! Script asset commands in the play world (M21 21.9, ADR-0440): applied at the end of their
//! phase in plan order, each joins the world's [`AssetQueue`], which the play world's asset owner
//! (the assets module) drains into its transient assets.

use concordia_script_protocol::{AssetQueue, QueuedAsset};
use concordia_terra::World;

/// Appends `asset` to `world`'s queue (made on first use).
pub(crate) fn enqueue(world: &mut World, asset: QueuedAsset) {
    match world.resource_mut::<AssetQueue>() {
        Some(queue) => queue.0.push(asset),
        None => {
            world.insert_resource(AssetQueue(vec![asset]));
        }
    }
}
