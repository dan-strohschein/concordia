//! `RigModule`'s runtime side (12.6b): the importer, the play setup (with 12.10b's clip players),
//! the edit-world refresh, the pose source, anim's `ClipRig` and the clip baker (12.11).

use std::collections::BTreeSet;
use std::sync::Arc;

use concordia_anim::{AnimLibrary, ClipBaker, ClipRig, PoseSource, RigViewSource, load_skeleton};
use concordia_api::{ApiError, Engine, PlaySetup};
use concordia_assets::{AssetDb, AssetRef, Importer};
use concordia_terra::World;

use crate::engine::RigModule;
use crate::engine::baker::RigClipBaker;
use crate::engine::clip_player::{RigClips, add_reloadable_clip_processor};
use crate::engine::edit::RigPoseSource;
use crate::engine::library::{RigLibrary, rig_pairs};
use crate::engine::play::PlayRigs;
use crate::engine::preview::RigClipRig;
use crate::engine::processors::{add_reloadable_processors, prepare_world};
use crate::engine::view::RigViewer;
use crate::import::RigImporter;
use crate::validate::read_rig_with;

impl RigModule {
    /// The `*.rig.ron` importer, validating with this module's units (`[assets]` registers it).
    pub fn importer(&self) -> Arc<dyn Importer> {
        Arc::new(RigImporter::new(self.units.clone()))
    }

    /// The clip baker `[anim]`'s clip importer bakes rig clips with (`ClipImporter::with_baker`).
    pub fn clip_baker(&self) -> Arc<dyn ClipBaker> {
        Arc::new(RigClipBaker::new(Arc::clone(&self.units)))
    }

    /// The edit-world pose source the renderer asks (`RenderModule::with_pose_source`).
    pub fn pose_source(&self) -> Arc<dyn PoseSource> {
        Arc::new(RigPoseSource::new(Arc::clone(&self.edit)))
    }

    /// What anim's keyframe methods and previews ask of rigs (`AnimModule::with_clip_rig`).
    pub fn clip_rig(&self) -> Arc<dyn ClipRig> {
        Arc::new(RigClipRig::new(
            Arc::clone(&self.edit),
            Arc::clone(&self.units),
        ))
    }

    /// The rig views the renderer draws, picks and drags (`RenderModule::with_rig_view_source`).
    pub fn view_source(&self) -> Arc<dyn RigViewSource> {
        Arc::new(RigViewer::new(Arc::clone(&self.edit)))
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
        let rigs = Arc::new(PlayRigs::new(Arc::new(library), db.revision()));
        let mut setup = PlaySetup::default();
        add_reloadable_processors(&mut setup.schedule, Arc::clone(&rigs));
        add_reloadable_clip_processor(&mut setup.schedule, Arc::clone(&rigs), clips);
        setup.state = Some(Box::new(rigs));
        Ok(setup)
    }

    /// Swaps changed rigs into the running play world, if any (the last good program stays when
    /// a new version doesn't bind).
    pub(crate) fn refresh_play(&self, engine: &mut Engine) {
        let Some(rigs) = engine.play_state::<Arc<PlayRigs>>().cloned() else {
            return;
        };
        if let Some(db) = engine.state_mut::<AssetDb>() {
            rigs.reload(db, self.units.as_ref());
        }
    }

    /// Logs every changed rig file that has problems (its last good version keeps running).
    pub(crate) fn report_broken(&self, engine: &Engine, paths: &[&str]) {
        for path in paths {
            let Ok(Some(text)) = engine.read_text(path, RIG_EXTENSION) else {
                continue;
            };
            let Err(problems) = read_rig_with(&text, None, self.units.as_ref()) else {
                continue;
            };
            let first = problems
                .first()
                .map(|d| format!("{}: {}", d.path, d.message))
                .unwrap_or_default();
            tracing::warn!(
                target: "concordia::rig",
                path, problems = problems.len(), first,
                "rig has problems; its last good version keeps running"
            );
        }
    }
}

/// Rig files end in this.
pub(crate) const RIG_EXTENSION: &str = ".rig.ron";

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
