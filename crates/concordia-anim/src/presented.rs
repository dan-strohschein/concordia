//! `PresentedPose` (M12 12.6a, R2, ADR-0262): the pose a character shows, written in
//! `Presentation` (e.g. by presentation rigs) and skinned by the renderer in place of `Pose`.
//! Presentation-only (ADR-0063): never hashed, and simulation processors can't read it.

use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use crate::pose::Pose;

/// Each joint's local transform as drawn, in the skin's joint order (like [`Pose`]).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation", default, presentation)]
#[serde(deny_unknown_fields)]
pub struct PresentedPose {
    /// Local transforms, one per joint.
    pub bones: Vec<Transform>,
}

impl From<Pose> for PresentedPose {
    fn from(pose: Pose) -> Self {
        Self { bones: pose.bones }
    }
}

impl From<&PresentedPose> for Pose {
    fn from(presented: &PresentedPose) -> Self {
        Pose {
            bones: presented.bones.clone(),
            properties: Vec::new(),
        }
    }
}

/// Declares the animation components that are presentation-only (`PresentedPose`) in `world`,
/// so ADR-0063's schedule check refuses simulation processors that read them.
pub fn register_presentation(world: &mut World) {
    world.register_presentation::<PresentedPose>();
}
