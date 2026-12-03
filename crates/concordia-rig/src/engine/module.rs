//! `RigModule`'s runtime side (12.6b): the importer, the play setup (with 12.10b's clip players),
//! the edit-world refresh, the pose source and anim's `ClipRig`.

use std::collections::BTreeSet;
use std::sync::Arc;

use concordia_anim::{AnimLibrary, ClipRig, PoseSource, load_skeleton};
use concordia_api::{ApiError, Engine, PlaySetup};
use concordia_assets::{AssetDb, AssetRef, Importer};
use concordia_terra::World;

use crate::engine::RigModule;
use crate::engine::clip_player::{RigClips, add_clip_processor};
use crate::engine::edit::RigPoseSource;
use crate::engine::library::{RigLibrary, rig_pairs};
use crate::engine::preview::RigClipRig;
use crate::engine::processors::{add_processors, prepare_world};
use crate::import::RigImporter;

impl RigModule {
    /// The `*.rig.ron` importer, validating with this module's units (`[assets]` registers it).
    pub fn importer(&self) -> Arc<dyn Importer> {
        Arc::new(RigImporter::new(self.units.clone()))
    }

    /// The edit-world pose source the renderer asks (`RenderModule::with_pose_source`).
    pub fn pose_source(&self) -> Arc<dyn PoseSource> {
        Arc::new(RigPoseSource::new(Arc::clone(&self.edit)))
    }

    /// What anim's keyframe methods and previews ask of rigs (`AnimModule::with_clip_rig`).
    pub fn clip_rig(&self) -> Arc<dyn ClipRig> {
        Arc::new(RigClipRig::new(Arc::clone(&self.edit)))
    }

    /// Recompiles the edit world's rigs when they or the assets changed.
    pub(crate) fn refresh_edit(&self, engine: &mut Engine) {
        self.edit.refresh(engine, self.units.as_ref());
    }

    /// Loads the play world's rigs (fixed while it plays), gives Simulation rigs a rest pose and
    /// adds the processors; without `[assets]` nothing is rigged.
    pub(crate) fn play_setup(
        &self,
        engine: &mut Engine,
        world: &mut World,
    ) -> Result<PlaySetup, ApiError> {
        let clips = Arc::new(RigClips::load(engine, world));
        let pairs: BTreeSet<(AssetRef, AssetRef)> = rig_pairs(world).into_keys().collect();
        let anim = world.resource::<Arc<AnimLibrary>>().cloned();
        let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
        let Some(db) = db else {
            tracing::warn!(target: "concordia::rig", "no asset database ([assets]); no rig runs");
            return Ok(PlaySetup::default());
        };
        let (library, problems) =
            RigLibrary::load(db, &pairs, self.units.as_ref(), &mut |db, skin| match anim
                .as_ref()
                .and_then(|a| a.shared_skeleton(skin))
            {
                Some(skeleton) => Ok(skeleton),
                None => load_skeleton(db, registry, skin)
                    .map(Arc::new)
                    .map_err(|e| e.to_string()),
            });
        for problem in &problems {
            tracing::warn!(target: "concordia::rig", problem, "rig skipped; its characters keep their pose");
        }
        let mut library = library;
        library.set_world(physics_world(world));
        prepare_world(&library, world);
        let library = Arc::new(library);
        let mut setup = PlaySetup::default();
        add_processors(&mut setup.schedule, library.clone());
        add_clip_processor(&mut setup.schedule, library, clips);
        Ok(setup)
    }
}

/// The play session's physics as the rigs' world, when `[physics]` runs (R11).
#[cfg(feature = "physics")]
fn physics_world(world: &World) -> Option<Arc<dyn crate::world::RigWorld>> {
    let queries = world
        .resource::<concordia_physics::PhysicsQueries>()?
        .clone();
    Some(Arc::new(crate::world::PhysicsRigWorld::new(queries)))
}

/// Without the `physics` feature, probes never hit.
#[cfg(not(feature = "physics"))]
fn physics_world(_: &World) -> Option<Arc<dyn crate::world::RigWorld>> {
    None
}
