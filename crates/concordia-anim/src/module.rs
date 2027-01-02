//! `AnimModule`: the `[anim]` engine module (components, methods, previews, and the play
//! processors).

use std::any::Any;
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, Engine, EngineModule, MethodInfo, PlaySetup};
use concordia_assets::AssetDb;
use concordia_command::DocumentChange;
use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_terra::World;

use crate::library::AnimLibrary;
use crate::preview::{ClipRig, Previews};
use crate::processors::{add_processors, insert_rest_poses};
use crate::source::PoseSource;

/// Registers the animation types and the `anim.*` methods; keeps the edit-world previews; at play
/// start loads the library and adds the tween system, the processors and the property writer.
#[derive(Debug, Default)]
pub struct AnimModule {
    previews: Arc<Previews>,
}

impl AnimModule {
    /// The module.
    pub fn new() -> Self {
        Self::default()
    }

    /// The module, posing control-clip previews and checking keyed controls through `rig` (the
    /// rig module's [`ClipRig`]).
    #[must_use]
    pub fn with_clip_rig(self, rig: Arc<dyn ClipRig>) -> Self {
        Self {
            previews: Arc::new(Previews::new(Some(rig))),
        }
    }

    /// The edit-world pose source showing `anim.preview`s (`RenderModule::with_pose_source`,
    /// before the rig module's, so a preview wins).
    pub fn pose_source(&self) -> Arc<dyn PoseSource> {
        self.previews.clone()
    }
}

impl EngineModule for AnimModule {
    fn name(&self) -> &'static str {
        "anim"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        crate::register_types(registry)
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![
            MethodInfo::of::<crate::methods::AnimInspect>(),
            MethodInfo::of::<crate::key_methods::AnimKeySet>(),
            MethodInfo::of::<crate::key_methods::AnimKeyDelete>(),
            MethodInfo::of::<crate::key_methods::AnimKeyGet>(),
            MethodInfo::of::<crate::preview::AnimPreview>(),
            MethodInfo::of::<crate::reads::AnimClipGet>(),
            MethodInfo::of::<crate::edits::AnimClipApply>(),
            MethodInfo::of::<crate::edits::AnimClipCopy>(),
            MethodInfo::of::<crate::reads::AnimSkeleton>(),
            MethodInfo::of::<crate::reads::AnimClips>(),
            MethodInfo::of::<crate::reads::AnimCurveSample>(),
            MethodInfo::of::<crate::graph_edits::AnimGraphRead>(),
            MethodInfo::of::<crate::graph_edits::AnimGraphValidate>(),
            MethodInfo::of::<crate::graph_edits::AnimGraphApply>(),
        ]
    }

    fn engine_state(&self) -> Option<Box<dyn Any + Send>> {
        Some(Box::new(Arc::clone(&self.previews)))
    }

    fn documents_changed(&self, engine: &mut Engine, changes: &[DocumentChange]) {
        let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
        // A graph preview sees its own graph's edits; anything else may be a clip it plays.
        if paths
            .iter()
            .any(|p| !p.ends_with(crate::graph_edits::ANIMGRAPH_EXTENSION))
        {
            self.previews.graphs().mark_stale();
        }
        self.previews.refresh(engine, &paths);
    }

    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        crate::presented::register_presentation(world);
        let templates = engine.template_library();
        let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
        let Some(db) = db else {
            tracing::warn!(target: "concordia::anim", "no asset database ([assets]); nothing animates");
            return Ok(PlaySetup::default());
        };
        let (library, report) = AnimLibrary::load_with(db, registry, world, &templates)
            .map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))?;
        for problem in &report.problems {
            tracing::warn!(target: "concordia::anim", problem, "animation asset skipped; its players hold their pose");
        }
        insert_rest_poses(&library, world);
        let library = Arc::new(library);
        // The renderer finds skeletons here; resources other than the clock and RNG aren't hashed.
        world.insert_resource(library.clone());
        let mut setup = PlaySetup::default();
        // Tweens first, so a tweened graph parameter is seen by `anim.sample` the same tick.
        crate::tween::add_tweens(&mut setup.schedule, registry);
        add_processors(&mut setup.schedule, library.clone());
        crate::clip_lengths::add_clip_lengths(&mut setup.schedule, library.clone());
        crate::bones::add_bones(&mut setup.schedule, world, library.clone());

        crate::property::add_property_writer(&mut setup.schedule, registry, library);
        Ok(setup)
    }
}
