//! What `rig.pose_save` and `rig.pose_apply` share: the rigged entity, its rig's model and the
//! pose library file.

use concordia_api::{ApiError, Engine, EntityRef, WorldSel};
use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use serde_json::json;

use super::{invalid, rig_path};
use crate::engine::instance::RigInstance;
use crate::engine::module::RIG_EXTENSION;
use crate::format::{Rig, read_rig_shape};
use crate::pose_library::{
    ControlPose, POSE_LIBRARY_EXTENSION, PoseLibrary, initial_values, read_pose_library,
};
use crate::validate::RigDiagnostic;

/// The edit-world entity `entity` and its `RigInstance`.
pub(super) fn rigged(
    engine: &Engine,
    entity: &EntityRef,
) -> Result<(EntityId, RigInstance), ApiError> {
    let world = engine.world(WorldSel::edit)?;
    let id = entity.resolve(world)?;
    let instance = world.get::<RigInstance>(id).cloned().ok_or_else(|| {
        invalid(format!("entity {id} has no RigInstance"))
            .at("/entity")
            .suggest([
                "add one with component.add {\"component\": \"RigInstance\", ...}".to_owned(),
            ])
    })?;
    Ok((id, instance))
}

/// The model of imported rig `rig`, read from its file (its shape only: poses need its controls
/// and symmetry, not its bones).
pub(super) fn rig_model(engine: &Engine, rig: &AssetRef) -> Result<Rig, ApiError> {
    let path = rig_path(engine, rig)?;
    let text = engine
        .read_text(&path, RIG_EXTENSION)?
        .ok_or_else(|| invalid(format!("{path} (rig {rig}) doesn't exist")).at("/rig"))?;
    read_rig_shape(&text).map_err(|d| refused(&format!("rig {path} doesn't read"), "/rig", &d))
}

/// The pose library at `path`, or `None` when the file doesn't exist.
pub(super) fn read_library(engine: &Engine, path: &str) -> Result<Option<PoseLibrary>, ApiError> {
    let Some(text) = engine.read_text(path, POSE_LIBRARY_EXTENSION)? else {
        return Ok(None);
    };
    read_pose_library(&text)
        .map(Some)
        .map_err(|d| refused(&format!("{path} doesn't read"), "/library", &d))
}

/// The library must be for the instance's rig.
pub(super) fn same_rig(library: &PoseLibrary, instance: &RigInstance) -> Result<(), ApiError> {
    if library.rig == instance.rig {
        return Ok(());
    }
    Err(invalid(format!(
        "the library's poses are for rig {}, but the entity runs rig {}",
        library.rig, instance.rig
    ))
    .at("/library")
    .suggest([
        "use a library made for the entity's rig, or rig.pose_save into a new one".to_owned(),
    ]))
}

/// An invalid-params error for `problems`: the first in the message, every one in
/// `data.diagnostics`.
pub(super) fn refused(what: &str, at: &str, problems: &[RigDiagnostic]) -> ApiError {
    let first = problems.first();
    let message = match first {
        Some(d) => format!(
            "{what}: {}: {} ({} problems)",
            d.path,
            d.message,
            problems.len()
        ),
        None => what.to_owned(),
    };
    invalid(message)
        .at(at)
        .suggest(first.and_then(|d| d.suggestion.clone()))
        .with("diagnostics", json!(problems))
}

/// The values `instance`'s unset controls run with: the rig's file initial values.
pub(super) fn initial_controls(
    _engine: &Engine,
    _instance: &RigInstance,
    rig: &Rig,
) -> ControlPose {
    initial_values(rig)
}
