//! The `rig` engine module (`[rig]`): custom units and the unit catalogue (12.7); `RigInstance`,
//! the processors, the importer, the edit-world pose source and rig fingerprints (12.6b); the
//! `rig.*` methods and play-world hot reload (12.9); live control playback and anim's preview side
//! (12.10b); the viewport's rig views (12.13a); the clip baker and `rig.bake` (12.11).

use std::sync::Arc;

use concordia_api::{
    ApiError, ApiErrorKind, Engine, EngineModule, Fingerprint, MethodInfo, ModuleResource,
    PlaySetup,
};
use concordia_command::DocumentChange;
use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_terra::World;

use crate::unit::{CustomUnit, UnitRegistry, UnitRegistryError, catalogue};

mod baker;
mod clip_controls;
mod clip_player;
mod edit;
mod instance;
mod library;
mod methods;
mod module;
mod play;
mod preview;
mod processors;
mod view;

pub use baker::RigClipBaker;
pub use clip_controls::{ClipControls, control_keys};
pub use clip_player::{
    CLIP, RigClip, RigClipPlayer, RigClips, add_clip_processor, add_reloadable_clip_processor,
};
pub use edit::{EditRigs, RigPoseSource};
pub use instance::{RigInstance, RigMode, register_types};
pub use library::{BoundRig, Evaluated, Problems, RigLibrary, SkeletonSource, rig_hash, rig_pairs};
pub use methods::{
    BakeTo, ControlSummary, PoseClipTarget, RigApply, RigApplyParams, RigApplyResult, RigBake,
    RigBakeParams, RigBakeResult, RigChannel, RigEvaluate, RigEvaluateParams, RigEvaluateResult,
    RigPoseApply, RigPoseApplyParams, RigPoseApplyResult, RigPoseSave, RigPoseSaveParams,
    RigPoseSaveResult, RigRead, RigReadParams, RigReadResult, RigState, RigValidate,
    RigValidateParams, RigValidateResult, SolverSummary, StatsSummary, UnitSummary,
};
pub use play::PlayRigs;
pub use preview::RigClipRig;
pub use processors::{
    POSE, PREPARE, PRESENT, SOLVE, add_processors, add_reloadable_processors, insert_rest_poses,
    prepare_world,
};
pub use view::RigViewer;

/// The module's name (`[rig]`).
pub const MODULE: &str = "rig";

/// The unit catalogue's URI.
pub const UNIT_CATALOGUE_URI: &str = "concordia://rig/units";

/// The rig module: the registered custom units, which every rig of the project may use.
#[derive(Debug, Default)]
pub struct RigModule {
    units: Arc<UnitRegistry>,
    edit: Arc<EditRigs>,
}

impl RigModule {
    /// A rig module with the built-in units only.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds Rust custom units (`<module>/<name>`); a name registered twice is an error.
    pub fn with_units(
        mut self,
        units: impl IntoIterator<Item = CustomUnit>,
    ) -> Result<Self, UnitRegistryError> {
        let registry = Arc::make_mut(&mut self.units);
        for unit in units {
            registry.register(unit)?;
        }
        Ok(self)
    }

    /// The custom units: the `UnitCatalog` to validate and compile this project's rigs with.
    pub fn units(&self) -> &UnitRegistry {
        &self.units
    }

    /// The unit catalogue resource.
    fn catalogue_resource(&self) -> ModuleResource {
        let units = Arc::clone(&self.units);
        ModuleResource::new(
            UNIT_CATALOGUE_URI,
            "rig-units",
            "Every rig unit, built-in and custom: fields, types, outputs, purity and docs.",
            "application/json",
            move |_| {
                serde_json::to_string_pretty(&catalogue(&units))
                    .map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))
            },
        )
    }

    /// One fingerprint per custom unit (built-ins are the engine's own code).
    fn unit_fingerprints(&self) -> impl Iterator<Item = Fingerprint> + '_ {
        self.units.custom_units().map(|u| Fingerprint {
            module: MODULE.into(),
            name: u.name().to_owned(),
            kind: "linked".into(),
            hash: u.fingerprint(),
        })
    }
}

impl EngineModule for RigModule {
    fn name(&self) -> &'static str {
        MODULE
    }

    fn resources(&self) -> Vec<ModuleResource> {
        vec![self.catalogue_resource()]
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        register_types(registry)
    }

    fn methods(&self) -> Vec<MethodInfo> {
        methods::methods()
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(RigState::new(
            Arc::clone(&self.units),
            Arc::clone(&self.edit),
        )))
    }

    fn fingerprints(&self) -> Vec<Fingerprint> {
        self.unit_fingerprints()
            .chain(self.edit.fingerprints())
            .collect()
    }

    fn poll(&self, engine: &mut Engine) {
        self.refresh_edit(engine);
        self.refresh_play(engine);
    }

    fn documents_changed(&self, engine: &mut Engine, changes: &[DocumentChange]) {
        let rigs: Vec<&str> = changes
            .iter()
            .map(|c| c.path.as_str())
            .filter(|p| p.ends_with(module::RIG_EXTENSION))
            .collect();
        self.report_broken(engine, &rigs);
        self.refresh_edit(engine);
        self.refresh_play(engine);
    }

    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        self.play_setup(engine, world)
    }
}
