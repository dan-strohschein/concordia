//! The `rig.*` methods (12.9, 12.11, 12.12, 12.13b): `rig.validate`, `rig.apply`,
//! `rig.evaluate`, `rig.bake`, `rig.pose_save`, `rig.pose_apply` and the editor-only `rig.read`,
//! one per file, and
//! what they share: the module's state, finding a rig's file and checking its text.

use std::sync::Arc;

use concordia_anim::load_skeleton;
use concordia_api::{ApiError, ApiErrorKind, Engine, MethodInfo};
use concordia_assets::{AssetDb, AssetRef};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::engine::edit::EditRigs;
use crate::format::{ControlValue, Rig, Space, read_rig_shape};
use crate::unit::UnitRegistry;
use crate::validate::{BoneSet, RigDiagnostic, validate_with, warnings};

mod apply;
mod bake;
mod evaluate;
mod pose_apply;
mod pose_save;
mod poses;
mod read;
mod validate;

pub use apply::{RigApply, RigApplyParams, RigApplyResult};
pub use bake::{BakeTo, RigBake, RigBakeParams, RigBakeResult};
pub use evaluate::{
    RigEvaluate, RigEvaluateParams, RigEvaluateResult, SolverSummary, StatsSummary,
};
pub use pose_apply::{PoseClipTarget, RigPoseApply, RigPoseApplyParams, RigPoseApplyResult};
pub use pose_save::{RigPoseSave, RigPoseSaveParams, RigPoseSaveResult};
pub use read::{RigChannel, RigRead, RigReadParams, RigReadResult};
pub use validate::{RigValidate, RigValidateParams, RigValidateResult};

/// Every `rig.*` method.
pub(crate) fn methods() -> Vec<MethodInfo> {
    vec![
        MethodInfo::of::<RigValidate>(),
        MethodInfo::of::<RigApply>(),
        MethodInfo::of::<RigEvaluate>(),
        MethodInfo::of::<RigPoseSave>(),
        MethodInfo::of::<RigPoseApply>(),
        MethodInfo::of::<RigBake>(),
        MethodInfo::of::<RigRead>(),
    ]
}

/// The rig module's engine state: its units and the edit world's compiled rigs.
#[derive(Debug, Clone)]
pub struct RigState {
    units: Arc<UnitRegistry>,
    edit: Arc<EditRigs>,
}

impl RigState {
    /// The state over `units` and `edit`.
    pub(crate) fn new(units: Arc<UnitRegistry>, edit: Arc<EditRigs>) -> Self {
        Self { units, edit }
    }

    /// The units this project's rigs may use.
    pub fn units(&self) -> &UnitRegistry {
        &self.units
    }

    /// The edit world's compiled rigs.
    pub fn edit(&self) -> &Arc<EditRigs> {
        &self.edit
    }
}

/// The rig module's state (it is there whenever the methods are).
fn rig_state(engine: &Engine) -> Result<RigState, ApiError> {
    engine
        .state::<RigState>()
        .cloned()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the [rig] module isn't running"))
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message)
}

/// The project-relative source path of imported rig `rig`.
fn rig_path(engine: &Engine, rig: &AssetRef) -> Result<String, ApiError> {
    let AssetRef::Asset { id, .. } = rig else {
        return Err(invalid(format!("{rig} is built in; there are no built-in rigs")).at("/rig"));
    };
    engine
        .state::<AssetDb>()
        .and_then(|db| db.path_of(*id))
        .map(|p| p.display().to_string().replace('\\', "/"))
        .ok_or_else(|| {
            invalid(format!("asset:{id} is not an imported asset"))
                .at("/rig")
                .suggest([
                    "pass the rig's file as `path`, or import it with asset.import".to_owned(),
                ])
        })
}

/// A rig's text checked against its skeleton (when it loads) and the module's units.
struct Checked {
    rig: Option<Rig>,
    diagnostics: Vec<RigDiagnostic>,
    warnings: Vec<RigDiagnostic>,
    note: Option<String>,
}

/// Checks `text`: its shape, then every rule, with bones when `rig.skeleton` loads.
fn check_text(engine: &mut Engine, units: &UnitRegistry, text: &str) -> Checked {
    let rig = match read_rig_shape(text) {
        Ok(rig) => rig,
        Err(diagnostics) => {
            return Checked {
                rig: None,
                diagnostics,
                warnings: Vec::new(),
                note: None,
            };
        }
    };
    let (bones, note) = match skeleton_bones(engine, &rig.skeleton) {
        Ok(bones) => (Some(bones), None),
        Err(why) => (None, Some(format!("bones not checked: {why}"))),
    };
    Checked {
        diagnostics: validate_with(&rig, bones.as_ref(), units),
        warnings: warnings(&rig, units),
        rig: Some(rig),
        note,
    }
}

/// The bone names of `skin`'s skeleton, from the asset database.
fn skeleton_bones(engine: &mut Engine, skin: &AssetRef) -> Result<BoneSet, String> {
    let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
    let db = db.ok_or("there is no [assets] module")?;
    let skeleton = load_skeleton(db, registry, skin).map_err(|e| e.to_string())?;
    Ok(BoneSet::new(
        skeleton.joints().iter().map(|j| j.name.as_str()),
    ))
}

/// One unit of a rig.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct UnitSummary {
    /// Its name.
    pub name: String,
    /// Its type: a built-in unit, or a custom unit's `<module>/<name>`.
    pub unit: String,
}

/// One control of a rig.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ControlSummary {
    /// Its name.
    pub name: String,
    /// The kind of value it holds.
    pub value: ControlValue,
    /// The space its value is in.
    pub space: Space,
}

/// The units and controls of `rig`, in name order (none for no rig).
fn summaries(rig: Option<&Rig>) -> (Vec<UnitSummary>, Vec<ControlSummary>) {
    let Some(rig) = rig else {
        return (Vec::new(), Vec::new());
    };
    let units = rig
        .units
        .iter()
        .map(|(name, unit)| UnitSummary {
            name: name.clone(),
            unit: unit.type_name().to_owned(),
        })
        .collect();
    let controls = rig
        .controls
        .iter()
        .map(|(name, c)| ControlSummary {
            name: name.clone(),
            value: c.value,
            space: c.space.clone(),
        })
        .collect();
    (units, controls)
}
