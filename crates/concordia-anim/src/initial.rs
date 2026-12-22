//! `InitialPose` (M21 21.98, ADR-0533): the pose a skinned entity shows until a player drives its
//! bones. Unreal's skeletal mesh initial pose (a pose applied as the reference-pose override),
//! Godot's saved `Skeleton3D` `bones/N/position|rotation|scale`.

use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use serde::{Deserialize, Serialize};

use crate::pose::Pose;
use crate::skeleton::Skeleton;

/// Bones posed away from their rest, by name; the others stay at rest.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation", default)]
#[serde(default, deny_unknown_fields)]
pub struct InitialPose {
    /// The posed bones.
    pub bones: Vec<PosedBone>,
}

/// One bone's local transform (relative to its parent bone).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default, deny_unknown_fields)]
pub struct PosedBone {
    /// The bone's name.
    pub bone: String,
    /// Its local transform.
    pub transform: Transform,
}

impl InitialPose {
    /// `skeleton`'s rest pose with these bones posed (a name it lacks is skipped).
    pub fn on(&self, skeleton: &Skeleton) -> Pose {
        let mut pose = skeleton.rest_pose();
        for b in &self.bones {
            if let Some(j) = skeleton.index_of(&b.bone) {
                pose.bones[j] = b.transform;
            }
        }
        pose
    }
}

/// The pose a new player or a posed entity starts from: `initial` on `skeleton`, else its rest.
pub(crate) fn start_pose(skeleton: &Skeleton, initial: Option<&InitialPose>) -> Pose {
    initial.map_or_else(|| skeleton.rest_pose(), |i| i.on(skeleton))
}
