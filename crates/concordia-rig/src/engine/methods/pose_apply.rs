//! `rig.pose_apply` (12.12): a named pose blended onto an entity's controls, or keyed at one
//! frame of a clip, mirrored if asked.

use std::collections::BTreeMap;

use concordia_anim::{ClipCurves, KeySetParams, KeySpec, read_clip_file, set_keys};
use concordia_api::{ApiError, CallCtx, Engine, EntityRef, Method};
use concordia_command::{Actor, EditOp};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::invalid;
use super::poses::{initial_controls, read_library, refused, rig_model, rigged, same_rig};
use crate::engine::clip_controls::{ClipControls, control_keys};
use crate::engine::instance::RigInstance;
use crate::format::{Rig, Value};
use crate::pose_library::{
    ControlPose, PoseError, PoseLibrary, Weight, blend_pose, current_values, initial_values,
    mirror_pose, select, validate_pose,
};
use crate::validate::ptr;

/// Apply a named pose from a `.poselib.ron` library to a rigged entity's controls, or key it at
/// one frame of a control clip, e.g. {"entity": "Hero", "library":
/// "assets/anim/poses/hand.poselib.ron", "pose": "fist", "weight": 0.5, "mirror": true} or
/// {"clip": {"path": "assets/anim/clips/wave.clip.ron", "frame": 12}, ...}. `weight` blends from
/// the current values (the clip's, sampled at that frame); lerp, slerp for rotations, flags
/// switch at half. `controls` limits it to some of the pose's controls. `mirror` swaps left and
/// right by the rig's `symmetry` first. One undo step by your actor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigPoseApply;

/// Where `rig.pose_apply` keys a pose: one frame of a clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PoseClipTarget {
    /// Project-relative `.clip.ron` file (created for the library's rig if absent).
    pub path: String,
    /// The frame keyed.
    pub frame: u32,
}

/// `rig.pose_apply` params: an `entity` or a `clip`, one of the two.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RigPoseApplyParams {
    /// The edit-world entity with the `RigInstance` to pose.
    #[serde(default)]
    pub entity: Option<EntityRef>,
    /// The clip frame to key the pose at, instead of an entity.
    #[serde(default)]
    pub clip: Option<PoseClipTarget>,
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
    /// Whether anything changed (one undo step).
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
        let library = library(engine, &p.library)?;
        match (&p.entity, &p.clip) {
            (Some(entity), None) => onto_entity(engine, ctx, entity, &library, weight, &p),
            (None, Some(clip)) => into_clip(engine, ctx, clip, &library, weight, &p),
            _ => Err(invalid("pass exactly one of `entity` and `clip`")),
        }
    }
}

/// The pose blended onto `entity`'s `RigInstance.controls`, one `SetComponent`.
fn onto_entity(
    engine: &mut Engine,
    ctx: &CallCtx,
    entity: &EntityRef,
    library: &PoseLibrary,
    weight: Weight,
    p: &RigPoseApplyParams,
) -> Result<RigPoseApplyResult, ApiError> {
    let (id, instance) = rigged(engine, entity)?;
    same_rig(library, &instance.rig, "entity")?;
    let rig = rig_model(engine, &instance.rig)?;
    let pose = chosen_pose(library, &rig, p)?;
    let initial = initial_controls(engine, id, &instance, &rig);
    let values = blend_pose(&current_values(&initial, &instance.controls), &pose, weight);
    let mut posed = instance.clone();
    posed.controls.extend(values.clone());
    let changed = posed != instance;
    if changed {
        let op = EditOp::SetComponent {
            id,
            component: RigInstance::type_info().name.to_owned(),
            value: serde_json::to_value(&posed).map_err(|e| invalid(e.to_string()))?,
        };
        engine.commit_edits(ctx, RigPoseApply::NAME, vec![op])?;
    }
    Ok(RigPoseApplyResult { values, changed })
}

/// The pose keyed at one frame of a clip: every field of each control, one document edit
/// through `anim.key_set`'s code.
fn into_clip(
    engine: &mut Engine,
    ctx: &CallCtx,
    target: &PoseClipTarget,
    library: &PoseLibrary,
    weight: Weight,
    p: &RigPoseApplyParams,
) -> Result<RigPoseApplyResult, ApiError> {
    let rig = rig_model(engine, &library.rig)?;
    let pose = chosen_pose(library, &rig, p)?;
    let current = clip_values(engine, target, library, &rig)?;
    let values = blend_pose(&current, &pose, weight);
    let keys = values
        .iter()
        .flat_map(|(name, value)| control_keys(name, *value))
        .map(|(channel, value)| KeySpec {
            channel,
            frame: target.frame,
            value,
            interp: None,
            tangent: None,
        })
        .collect();
    let params = KeySetParams {
        path: target.path.clone(),
        keys,
        target: None,
        rig: Some(library.rig.clone()),
        rate: None,
        frames: None,
        looping: None,
        actor: None,
    };
    let result = set_keys(engine, ctx, RigPoseApply::NAME, params).map_err(|e| e.at("/clip"))?;
    Ok(RigPoseApplyResult {
        values,
        changed: result.changed,
    })
}

/// Every control's value at the target frame: the clip's keyed channels sampled there over the
/// rig's initial values (all initial when the clip doesn't exist yet).
fn clip_values(
    engine: &Engine,
    target: &PoseClipTarget,
    library: &PoseLibrary,
    rig: &Rig,
) -> Result<ControlPose, ApiError> {
    let initial = initial_values(rig);
    let Some(clip) = read_clip_file(engine, &target.path).map_err(|e| e.at("/clip/path"))? else {
        return Ok(initial);
    };
    if let Some(clip_rig) = &clip.rig {
        same_rig(library, clip_rig, "clip")?;
    }
    let curves = ClipCurves::new(&clip).map_err(|_| {
        invalid(format!(
            "{} doesn't validate; see anim.key_get",
            target.path
        ))
        .at("/clip/path")
    })?;
    let frame = target.frame as f32;
    let keyed = ClipControls::new(clip.curves.keys().map(String::as_str)).values(
        |c| curves.sample_frame(c, frame),
        &initial,
        1.0,
    );
    Ok(current_values(&initial, &keyed.into_iter().collect()))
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
            invalid(PoseError::NoSymmetry.to_string())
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
