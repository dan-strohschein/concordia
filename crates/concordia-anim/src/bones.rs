//! Bone transform queries (M21 21.27; Unreal's `USkinnedMeshComponent::GetBoneTransform` and
//! `GetSocketTransform`, Godot's `Skeleton3D.get_bone_global_pose`): `anim.bones`, an exclusive
//! system after `anim.attach`, publishes every posed entity's pose and world matrix; gameplay
//! scripts read a bone from that snapshot. The snapshot changes only while nothing else runs,
//! so every run between two publishes reads the same pose, at any thread count.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use concordia_assets::Skinned;
use concordia_core::id::EntityId;
use concordia_core::math::Mat4;
use concordia_scene::builtin::world_transform;
use concordia_script_protocol::QueryServices;
use concordia_script_protocol::query::{BonePose, BoneService, BoneSpace};
use concordia_terra::{Phase, Schedule, SystemCtx, World, system};

use crate::attach::ATTACH;
use crate::library::AnimLibrary;
use crate::pose::{Pose, matrix_transform};
use crate::skeleton::Skeleton;

/// `anim.bones`: publishes the poses bone queries read, after `anim.attach`.
pub const BONES: &str = "anim.bones";

/// One posed entity as published.
#[derive(Debug, Clone)]
struct Posed {
    skeleton: Arc<Skeleton>,
    pose: Pose,
    world: Mat4,
}

/// The last published poses (a play-world service; cloning shares it).
#[derive(Debug, Clone, Default)]
pub struct BonePoses(Arc<RwLock<BTreeMap<EntityId, Posed>>>);

impl BonePoses {
    /// Replaces the snapshot with every posed entity of `world` whose skeleton `library` has.
    pub fn publish(&self, world: &World, library: &AnimLibrary) {
        let mut posed = BTreeMap::new();
        for (id, pose) in world.iter::<Pose>() {
            let skeleton = world
                .get::<Skinned>(id)
                .and_then(|s| library.shared_skeleton(&s.skin));
            if let Some(skeleton) = skeleton {
                posed.insert(id, (skeleton, pose.clone()));
            }
        }
        let posed = posed
            .into_iter()
            .map(|(id, (skeleton, pose))| {
                let world = world_transform(world, id).unwrap_or(Mat4::IDENTITY);
                (
                    id,
                    Posed {
                        skeleton,
                        pose,
                        world,
                    },
                )
            })
            .collect();
        if let Ok(mut snapshot) = self.0.write() {
            *snapshot = posed;
        }
    }

    /// Bone `bone` of `entity` in `space`, from the snapshot.
    pub fn bone_matrix(
        &self,
        entity: EntityId,
        bone: &str,
        space: BoneSpace,
    ) -> Result<Mat4, String> {
        let snapshot = self
            .0
            .read()
            .map_err(|_| "the bone snapshot's lock is poisoned".to_owned())?;
        let posed = snapshot
            .get(&entity)
            .ok_or_else(|| format!("entity {entity} has no published pose"))?;
        let joint = posed
            .skeleton
            .index_of(bone)
            .ok_or_else(|| format!("entity {entity}'s skeleton has no bone {bone:?}"))?;
        let local = posed
            .skeleton
            .entity_matrix(&posed.pose, joint)
            .ok_or_else(|| format!("entity {entity}'s pose doesn't fit its skeleton"))?;
        Ok(match space {
            BoneSpace::Component => local,
            BoneSpace::World => posed.world * local,
        })
    }
}

impl BoneService for BonePoses {
    fn bone(&self, entity: EntityId, bone: &str, space: BoneSpace) -> Result<BonePose, String> {
        let t = matrix_transform(self.bone_matrix(entity, bone, space)?);
        Ok(BonePose {
            translation: t.translation,
            rotation: t.rotation,
            scale: t.scale,
        })
    }
}

/// Adds `anim.bones` to `FrameEnd` and makes its snapshot `world`'s bone service; returns it.
pub fn add_bones(
    schedule: &mut Schedule,
    world: &mut World,
    library: Arc<AnimLibrary>,
) -> BonePoses {
    let poses = BonePoses::default();
    let mut services = world
        .resource::<QueryServices>()
        .cloned()
        .unwrap_or_default();
    services.bones = Some(Arc::new(poses.clone()));
    world.insert_resource(services);
    let service = poses.clone();
    schedule.add_in(
        Phase::FrameEnd,
        system(BONES, move |world: &mut World, _: &SystemCtx<'_>| {
            poses.publish(world, &library);
        })
        .after_if_present(ATTACH),
    );
    service
}
