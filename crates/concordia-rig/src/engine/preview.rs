//! The rig side of `anim.preview` and the keyframe methods (12.10b): `RigClipRig`, which anim
//! asks (through its `ClipRig` trait) for a rig's keyable controls and for edit-world poses with
//! a clip's sampled channels on the controls.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use concordia_anim::{ClipRig, SourcedPose, load_skeleton};
use concordia_api::Engine;
use concordia_assets::{AssetDb, AssetKind, AssetRef};
use concordia_core::id::EntityId;
use concordia_terra::World;

use crate::engine::clip_controls::ClipControls;
use crate::engine::edit::EditRigs;
use crate::engine::instance::RigInstance;
use crate::engine::library::{BoundRig, RigLibrary};
use crate::format::Rig;
use crate::unit::UnitRegistry;
use concordia_scene::builtin::Transform;

/// A rig bound to a skin outside any world, with the asset revision it was bound at.
type Detached = BTreeMap<(AssetRef, AssetRef), (u64, Arc<BoundRig>)>;

/// Anim's view of the edit world's rigs, and of rigs bound on demand for `anim.render`.
#[derive(Debug, Clone)]
pub struct RigClipRig {
    rigs: Arc<EditRigs>,
    units: Arc<UnitRegistry>,
    detached: Arc<Mutex<Detached>>,
}

impl RigClipRig {
    /// Poses through `rigs` (the rig module's edit-world rigs), binding others with `units`.
    pub fn new(rigs: Arc<EditRigs>, units: Arc<UnitRegistry>) -> Self {
        Self {
            rigs,
            units,
            detached: Arc::default(),
        }
    }

    /// `rig` bound to `skin`, from the cache while the assets haven't changed.
    fn bound(
        &self,
        engine: &mut Engine,
        rig: &AssetRef,
        skin: &AssetRef,
    ) -> Result<Arc<BoundRig>, String> {
        let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
        let db = db.ok_or("rigs need [assets]")?;
        let key = (rig.clone(), skin.clone());
        let revision = db.revision();
        let mut cache = self.detached.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, bound)) = cache.get(&key)
            && *at == revision
        {
            return Ok(Arc::clone(bound));
        }
        let pairs = BTreeSet::from([key.clone()]);
        let (library, problems) =
            RigLibrary::load(db, &pairs, self.units.as_ref(), &mut |db, skin| {
                load_skeleton(db, registry, skin)
                    .map(Arc::new)
                    .map_err(|e| e.to_string())
            });
        let bound = library
            .get(rig, skin)
            .cloned()
            .ok_or_else(|| problems.join("; "))?;
        cache.insert(key, (revision, Arc::clone(&bound)));
        Ok(bound)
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

    fn pose_rig(
        &self,
        engine: &mut Engine,
        rig: &AssetRef,
        skin: &AssetRef,
        channels: &BTreeMap<String, f32>,
    ) -> Result<SourcedPose, String> {
        let bound = self.bound(engine, rig, skin)?;
        let controls = ClipControls::new(channels.keys().map(String::as_str));
        let mut instance = RigInstance::new(rig.clone());
        instance.controls.extend(controls.values(
            |c| channels.get(c).copied(),
            bound.animatable_controls(),
            1.0,
        ));
        let pose = bound
            .solve(
                &bound.skeleton().rest_pose(),
                &Transform::default(),
                &instance,
                None,
            )
            .map_err(|e| e.to_string())?;
        Ok(SourcedPose {
            skeleton: Arc::clone(bound.skeleton()),
            pose,
        })
    }

    fn rig_skin(&self, engine: &mut Engine, rig: &AssetRef) -> Option<AssetRef> {
        let rig: Rig = engine
            .state_mut::<AssetDb>()?
            .load(rig, AssetKind::Rig)
            .ok()?;
        Some(rig.skeleton)
    }
}
