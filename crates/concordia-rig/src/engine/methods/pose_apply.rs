//! `rig.pose_apply` (12.12): a named pose blended onto an entity's controls, mirrored if asked.

use std::collections::BTreeMap;

use concordia_api::{ApiError, CallCtx, Engine, EntityRef, Method};
use concordia_command::{Actor, EditOp};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::invalid;
use super::poses::{initial_controls, read_library, refused, rig_model, rigged, same_rig};
use crate::engine::instance::RigInstance;
use crate::format::{Rig, Value};
use crate::pose_library::{
    ControlPose, PoseLibrary, Weight, blend_pose, current_values, mirror_pose, select,
    validate_pose,
};
use crate::validate::ptr;

/// Apply a named pose from a `.poselib.ron` library to a rigged entity's controls, e.g.
/// {"entity": "Hero", "library": "assets/anim/poses/hand.poselib.ron", "pose": "fist",
/// "weight": 0.5, "mirror": true}. `weight` blends from the current values (lerp; slerp for
/// rotations; flags switch at half). `controls` limits it to some of the pose's controls.
/// `mirror` swaps left and right by the rig's `symmetry` first. One undo step by your actor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigPoseApply;

/// `rig.pose_apply` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RigPoseApplyParams {
    /// The edit-world entity with the `RigInstance` to pose.
    pub entity: EntityRef,
    /// Project-relative `.poselib.ron` file.
    pub library: String,
    /// The pose's name.
    pub pose: String,
    /// How much of the pose replaces the current values, 0..=1 (default 1).
    #[serde(default)]
    pub weight: Option<f32>,
    /// The pose's controls to apply (default: all of them; after mirroring, the mirrored names).
    #[serde(default)]
    pub controls: Option<Vec<String>>,
    /// Swap left and right by the rig's `symmetry` (default false).
    #[serde(default)]
    pub mirror: bool,
    /// Who is posing (default: the session's actor).
    #[serde(default)]
    pub actor: Option<Actor>,
}

/// `rig.pose_apply` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigPoseApplyResult {
    /// The control values written, by name, each in its control's space.
    pub values: BTreeMap<String, Value>,
    /// Whether any control changed (one undo step).
    pub changed: bool,
}

impl Method for RigPoseApply {
    const NAME: &'static str = "rig.pose_apply";
    const MUTATES: bool = true;
    type Params = RigPoseApplyParams;
    type Result = RigPoseApplyResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: RigPoseApplyParams,
    ) -> Result<RigPoseApplyResult, ApiError> {
        let weight = weight(p.weight)?;
        let (id, instance) = rigged(engine, &p.entity)?;
        let library = library(engine, &p.library)?;
        same_rig(&library, &instance)?;
        let rig = rig_model(engine, &instance.rig)?;
        let pose = chosen_pose(&library, &rig, &p)?;
        let values = blend_pose(
            &current_values(
                &initial_controls(engine, &instance, &rig),
                &instance.controls,
            ),
            &pose,
            weight,
        );
        let mut posed = instance.clone();
        posed.controls.extend(values.clone());
        let changed = posed != instance;
        if changed {
            let op = EditOp::SetComponent {
                id,
                component: RigInstance::type_info().name.to_owned(),
                value: serde_json::to_value(&posed).map_err(|e| invalid(e.to_string()))?,
            };
            engine.commit_edits(ctx, Self::NAME, vec![op])?;
        }
        Ok(RigPoseApplyResult { values, changed })
    }
}

/// The weight, 1 by default.
fn weight(w: Option<f32>) -> Result<Weight, ApiError> {
    w.map_or(Ok(Weight::FULL), Weight::new)
        .map_err(|e| invalid(e.to_string()).at("/weight"))
}

/// The library at `path`, which must exist.
fn library(engine: &Engine, path: &str) -> Result<PoseLibrary, ApiError> {
    read_library(engine, path)?.ok_or_else(|| {
        invalid(format!("no pose library at {path}"))
            .at("/library")
            .suggest(["save a pose into it with rig.pose_save".to_owned()])
    })
}

/// The pose asked for: mirrored if asked, narrowed to `controls`, and checked against the rig.
fn chosen_pose(
    library: &PoseLibrary,
    rig: &Rig,
    p: &RigPoseApplyParams,
) -> Result<ControlPose, ApiError> {
    let mut pose = library
        .pose(&p.pose)
        .map_err(|e| invalid(e.to_string()).at("/pose"))?
        .clone();
    if p.mirror {
        let symmetry = rig.symmetry.as_ref().ok_or_else(|| {
            invalid("the rig has no `symmetry`, so its poses can't be mirrored")
                .at("/mirror")
                .suggest([
                    "add `symmetry: Some((left: \"_l\", right: \"_r\", axis: X))` to the rig"
                        .to_owned(),
                ])
        })?;
        pose = mirror_pose(&pose, symmetry).map_err(|e| invalid(e.to_string()).at("/mirror"))?;
    }
    let pose = select(&pose, p.controls.as_deref())
        .map_err(|d| refused("the pose has no such control", "/controls", &d))?;
    let problems = validate_pose(&pose, rig, &ptr("/poses", &p.pose));
    if !problems.is_empty() {
        return Err(refused("the pose doesn't fit the rig", "/pose", &problems));
    }
    Ok(pose)
}
