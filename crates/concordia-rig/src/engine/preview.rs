//! The rig side of `anim.preview` and the keyframe methods (12.10b): `RigClipRig`, which anim
//! asks (through its `ClipRig` trait) for a rig's keyable controls and for edit-world poses with
//! a clip's sampled channels on the controls.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_anim::{ClipRig, SourcedPose};
use concordia_api::Engine;
use concordia_assets::{AssetDb, AssetKind, AssetRef};
use concordia_core::id::EntityId;
use concordia_terra::World;

use crate::engine::clip_controls::ClipControls;
use crate::engine::edit::EditRigs;
use crate::format::Rig;

/// Anim's view of the edit world's rigs.
#[derive(Debug, Clone)]
pub struct RigClipRig {
    rigs: Arc<EditRigs>,
}

impl RigClipRig {
    /// Poses through `rigs` (the rig module's edit-world rigs).
    pub fn new(rigs: Arc<EditRigs>) -> Self {
        Self { rigs }
    }
}

impl ClipRig for RigClipRig {
    fn controls(&self, engine: &mut Engine, rig: &AssetRef) -> Option<Vec<String>> {
        let rig: Rig = engine
            .state_mut::<AssetDb>()?
            .load(rig, AssetKind::Rig)
            .ok()?;
        Some(
            rig.controls
                .into_iter()
                .filter(|(_, control)| control.animatable)
                .map(|(name, _)| name)
                .collect(),
        )
    }

    fn pose(
        &self,
        world: &World,
        entity: EntityId,
        channels: &BTreeMap<String, f32>,
    ) -> Option<SourcedPose> {
        let controls = ClipControls::new(channels.keys().map(String::as_str));
        self.rigs.pose(world, entity, |bound| {
            controls.values(
                |c| channels.get(c).copied(),
                bound.animatable_controls(),
                1.0,
            )
        })
    }
}
