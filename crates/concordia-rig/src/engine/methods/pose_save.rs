//! `rig.pose_save` (12.12): an entity's control values stored as a named pose, one undoable
//! document edit.

use concordia_api::{ApiError, CallCtx, Engine, EntityRef, Method};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::invalid;
use super::poses::{initial_controls, read_library, refused, rig_model, rigged, same_rig};
use crate::pose_library::{
    POSE_LIBRARY_EXTENSION, PoseLibrary, current_values, select, validate_pose, write_pose_library,
};
use crate::validate::{check_name, ptr};

/// Save a rigged entity's current control values (all, or the listed `controls`) as pose `pose`
/// in a `.poselib.ron` library, e.g. {"entity": "Hero", "library":
/// "assets/anim/poses/hand.poselib.ron", "pose": "fist", "controls": ["index_l", "thumb_l"]}.
/// Unset controls save their initial value. A missing library is created for the entity's rig;
/// a pose of the same name is replaced. One undo step by your actor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigPoseSave;

/// `rig.pose_save` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RigPoseSaveParams {
    /// The edit-world entity with the `RigInstance` whose controls are saved.
    pub entity: EntityRef,
    /// Project-relative `.poselib.ron` file, e.g. "assets/anim/poses/hand.poselib.ron".
    pub library: String,
    /// The pose's name ([A-Za-z0-9_-]+).
    pub pose: String,
    /// The controls to save (default: every control of the rig).
    #[serde(default)]
    pub controls: Option<Vec<String>>,
    /// Who is saving (default: the session's actor).
    #[serde(default)]
    pub actor: Option<Actor>,
}

/// `rig.pose_save` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigPoseSaveResult {
    /// The controls saved, sorted.
    pub controls: Vec<String>,
    /// The library file didn't exist before.
    pub created: bool,
    /// The file's text changed (one undo step).
    pub written: bool,
}

impl Method for RigPoseSave {
    const NAME: &'static str = "rig.pose_save";
    const MUTATES: bool = true;
    type Params = RigPoseSaveParams;
    type Result = RigPoseSaveResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: RigPoseSaveParams,
    ) -> Result<RigPoseSaveResult, ApiError> {
        check_pose_name(&p.pose)?;
        let (id, instance) = rigged(engine, &p.entity)?;
        let rig = rig_model(engine, &instance.rig)?;
        let existing = read_library(engine, &p.library)?;
        let created = existing.is_none();
        let mut library = existing.unwrap_or_else(|| PoseLibrary::new(instance.rig.clone()));
        same_rig(&library, &instance.rig, "entity")?;
        let current = current_values(
            &initial_controls(engine, id, &instance, &rig),
            &instance.controls,
        );
        let pose = select(&current, p.controls.as_deref())
            .map_err(|d| refused("the rig has no such control", "/controls", &d))?;
        let problems = validate_pose(&pose, &rig, &ptr("/poses", &p.pose));
        if !problems.is_empty() {
            return Err(refused(
                "the entity's values don't fit the rig",
                "/entity",
                &problems,
            ));
        }
        let controls = pose.keys().cloned().collect();
        library.poses.insert(p.pose, pose);
        let text = write_pose_library(&library).map_err(|e| invalid(e.to_string()))?;
        let written =
            engine.write_text(ctx, Self::NAME, &p.library, POSE_LIBRARY_EXTENSION, &text)?;
        Ok(RigPoseSaveResult {
            controls,
            created,
            written,
        })
    }
}

/// Pose names follow the rig's name rule.
fn check_pose_name(name: &str) -> Result<(), ApiError> {
    let mut problems = Vec::new();
    check_name(name, "/pose", &mut problems);
    match problems.is_empty() {
        true => Ok(()),
        false => Err(refused("bad pose name", "/pose", &problems)),
    }
}
