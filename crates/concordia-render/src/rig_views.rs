//! Rig views on the engine thread (M12 12.13a, R10): the characters a frame's rig overlay or
//! control gizmo shows, `viewport.pick`'s control hits and `viewport.gizmo`'s control, all asked
//! of the render module's `RigViewSource`. Without a source or a rig overlay there are none.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_anim::{ControlKind, Previews, RigView, RigViewSource, ViewControl};
use concordia_api::{ApiError, ApiErrorKind, Engine, WorldSel};
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;

use crate::module::RenderState;
use crate::rig_overlay::ControlHit;
use crate::{GizmoBasis, Overlays, RigPart, View};

fn source(engine: &Engine) -> Option<Arc<dyn RigViewSource>> {
    engine.state::<RenderState>()?.rig_views.clone()
}

/// The clip channels `anim.preview` shows on edit-world `entity` (none in the play world).
fn previewed(engine: &Engine, world: WorldSel, entity: EntityId) -> BTreeMap<String, f32> {
    match (world, engine.state::<Arc<Previews>>()) {
        (WorldSel::edit, Some(previews)) => previews.channels(entity),
        _ => BTreeMap::new(),
    }
}

/// `entity`'s rig view in `world`, as shown: with a preview's channels on its controls.
fn view_of(
    engine: &Engine,
    source: &dyn RigViewSource,
    world: WorldSel,
    entity: EntityId,
) -> Option<RigView> {
    let channels = previewed(engine, world, entity);
    source.view(engine.world(world).ok()?, entity, &channels)
}

/// The rig views a frame with `overlays` draws: the rig overlay's characters (when it shows any
/// part) and the control gizmo's character.
pub(crate) fn for_overlays(
    engine: &Engine,
    overlays: Option<&Overlays>,
    world: Option<WorldSel>,
) -> Vec<RigView> {
    let Some(overlays) = overlays else {
        return Vec::new();
    };
    let rig = overlays.rig.as_ref().filter(|r| !r.show.is_empty());
    let gizmo = overlays
        .gizmo
        .as_ref()
        .filter(|g| g.control.is_some())
        .map(|g| g.entity);
    if rig.is_none() && gizmo.is_none() {
        return Vec::new();
    }
    views(engine, world, |entity| {
        rig.is_some_and(|r| r.covers(entity)) || gizmo == Some(entity)
    })
}

/// Every view `source` gives of the entities of `world` that `wanted` keeps, in id order.
fn views(
    engine: &Engine,
    world: Option<WorldSel>,
    wanted: impl Fn(EntityId) -> bool,
) -> Vec<RigView> {
    let sel = world.unwrap_or_default();
    let (Some(source), Ok(world)) = (source(engine), engine.world(sel)) else {
        return Vec::new();
    };
    world
        .entity_ids_sorted()
        .into_iter()
        .filter(|e| wanted(*e))
        .filter_map(|e| view_of(engine, source.as_ref(), sel, e))
        .collect()
}

/// The nearest control the viewport's rig overlay draws under pixel (x, y), if any.
pub(crate) fn pick(
    engine: &Engine,
    view: &View,
    pixel: (u32, u32),
    size: (u32, u32),
    world: Option<WorldSel>,
) -> Option<ControlHit> {
    let overlays = &engine.state::<RenderState>()?.overlays;
    let rig = overlays
        .rig
        .as_ref()
        .filter(|r| r.shows(RigPart::controls))?;
    let scale = overlays
        .scale
        .filter(|s| s.is_finite())
        .unwrap_or(1.0)
        .clamp(0.5, 4.0);
    let rigs = views(engine, world, |e| rig.covers(e));
    crate::rig_overlay::pick_control(&rigs, view, pixel, size, scale)
}

/// Where control `name` of `entity` is and its space's axes, for its gizmo.
pub(crate) fn control_frame(
    engine: &Engine,
    world: WorldSel,
    entity: EntityId,
    name: &str,
) -> Option<(Vec3, GizmoBasis)> {
    let view = view_of(engine, source(engine)?.as_ref(), world, entity)?;
    view.control(name).map(crate::rig_overlay::control_frame)
}

/// Control `name` of `entity`'s rig in the edit world, with the source that encodes its values;
/// an error when there is no rig, no such control, or it holds a number or a flag.
pub(crate) fn draggable(
    engine: &Engine,
    entity: EntityId,
    name: &str,
) -> Result<(ViewControl, Arc<dyn RigViewSource>), ApiError> {
    let invalid =
        |message: String| ApiError::new(ApiErrorKind::InvalidParams, message).at("/control");
    let source = source(engine)
        .ok_or_else(|| invalid("controls need the rig module ([rig] in concordia.toml)".into()))?;
    engine.world(WorldSel::edit)?;
    let view = view_of(engine, source.as_ref(), WorldSel::edit, entity).ok_or_else(|| {
        invalid(format!(
            "entity {entity} has no rig to drag (a RigInstance on a skinned entity whose rig loaded)"
        ))
    })?;
    let Some(control) = view.control(name).cloned() else {
        let names: Vec<String> = view.controls.iter().map(|c| c.name.clone()).collect();
        return Err(
            invalid(format!("entity {entity}'s rig has no control {name:?}")).suggest(names),
        );
    };
    if control.kind == ControlKind::Scalar {
        return Err(invalid(format!(
            "control {name:?} holds a number or a flag, which has no gizmo; set it with component.patch"
        )));
    }
    Ok((control, source))
}
