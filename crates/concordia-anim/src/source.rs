//! `PoseSource` (M12 12.6a, R3, ADR-0262): poses for edit-world views, which have no
//! `AnimLibrary` and no `Pose`s (ADR-0074). The renderer asks it for edit views only; nothing it
//! answers is journaled or hashed.

use std::fmt;
use std::sync::Arc;

use concordia_core::id::EntityId;
use concordia_terra::World;

use crate::pose::Pose;
use crate::skeleton::Skeleton;

/// A posed character as a source sees it: its skeleton and its pose.
#[derive(Debug, Clone, PartialEq)]
pub struct SourcedPose {
    /// The skeleton of the entity's `Skinned` skin.
    pub skeleton: Arc<Skeleton>,
    /// Each joint's local transform, in the skeleton's joint order.
    pub pose: Pose,
}

/// Supplies the poses edit views draw (e.g. solved rigs); `None` leaves an entity at its bind
/// pose.
pub trait PoseSource: Send + Sync + fmt::Debug {
    /// The pose `entity` of the edit `world` shows, if this source poses it.
    fn pose(&self, world: &World, entity: EntityId) -> Option<SourcedPose>;

    /// Changes whenever answers change for a reason the world's change log doesn't show (e.g. a
    /// skeleton finished loading); renderers then extract the whole world again.
    fn generation(&self) -> u64 {
        0
    }
}

/// Several sources asked in order: the first that poses an entity wins.
#[derive(Debug, Clone, Default)]
pub struct PoseSources(Vec<Arc<dyn PoseSource>>);

impl PoseSources {
    /// These sources and then `source`.
    pub fn with(mut self, source: Arc<dyn PoseSource>) -> Self {
        self.0.push(source);
        self
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl PoseSource for PoseSources {
    fn pose(&self, world: &World, entity: EntityId) -> Option<SourcedPose> {
        self.0.iter().find_map(|s| s.pose(world, entity))
    }

    fn generation(&self) -> u64 {
        self.0
            .iter()
            .fold(0u64, |sum, s| sum.wrapping_add(s.generation()))
    }
}
