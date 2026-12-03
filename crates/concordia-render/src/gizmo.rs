//! `viewport.gizmo`: Move, Rotate and Scale gizmo drags, engine-side so native input and the page
//! share them. A drag is one transaction (one undo step) on the caller's session, as the caller's
//! actor. It moves an entity's `Transform`, or a rig control's value in `RigInstance.controls`
//! along its space's axes (M12 12.13a, R10). With `auto_key` on and the character previewed at a
//! clip's frame, a control drag keys its changed channels there instead (12.13b).

use std::sync::Arc;

use concordia_anim::{ChannelName, ControlKind, Previews, RigViewSource};
use concordia_api::{ApiError, ApiErrorKind, Audience, CallCtx, Engine, Method};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::module::{RenderState, redraw_viewport};
use crate::{GizmoAxis, GizmoMode};

/// What a `viewport.gizmo` call does.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum GizmoAction {
    /// Press on an axis handle (needs `entity` and `axis`).
    begin,
    /// The pointer moved.
    r#move,
    /// Release: commit the move.
    end,
    /// Abandon the move.
    cancel,
}

/// A drag in progress.
#[derive(Debug, Clone)]
pub(crate) struct GizmoDrag {
    entity: EntityId,
    mode: GizmoMode,
    axis: Vec3,
    start: Transform,
    pointer: [f32; 2],
    txn: Value,
    /// The dragged value now (`start` until the first move).
    now: Transform,
    /// The rig control dragged instead of the entity's `Transform`.
    control: Option<ControlDrag>,
}

/// A rig control being dragged: `start` and `axis` are in its space.
#[derive(Debug, Clone)]
struct ControlDrag {
    name: String,
    kind: ControlKind,
    /// The world matrix of the control's space.
    space: Mat4,
    /// Encodes the control's values for `RigInstance.controls`.
    source: Arc<dyn RigViewSource>,
    /// Where the drag keys instead of patching `RigInstance.controls`, when auto-keying.
    key: Option<AutoKey>,
}

/// An auto-keyed control drag: the clip previewed, the frame keyed and the channels at the start.
#[derive(Debug, Clone)]
struct AutoKey {
    previews: Arc<Previews>,
    path: String,
    frame: u32,
    start: Vec<(ChannelName, f32)>,
}

/// How far a channel must move to count as changed (value units, or degrees).
const CHANGED: f32 = 1e-4;

/// Drag the gizmo (move, rotate or scale): begin on a handle, move with the pointer, end (one undo
/// step) or cancel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportGizmo;

/// `viewport.gizmo` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ViewportGizmoParams {
    /// What to do.
    pub action: GizmoAction,
    /// The entity to move (begin; default: the shown gizmo's entity).
    #[serde(default)]
    pub entity: Option<EntityId>,
    /// A rig control of the entity to drag instead, in its space (begin; default: the shown
    /// gizmo's control when its handle is found under the pointer).
    #[serde(default)]
    pub control: Option<String>,
    /// The handle's axis (begin; default: the shown gizmo's handle under the pointer).
    #[serde(default)]
    pub axis: Option<GizmoAxis>,
    /// Move, rotate or scale (begin; default: the shown gizmo's mode).
    #[serde(default)]
    pub mode: Option<GizmoMode>,
    /// Pointer x in viewport pixels (begin, move).
    #[serde(default)]
    pub x: Option<f32>,
    /// Pointer y in viewport pixels (begin, move).
    #[serde(default)]
    pub y: Option<f32>,
    /// Viewport width in pixels (move).
    #[serde(default)]
    pub width: Option<f32>,
    /// Viewport height in pixels (move).
    #[serde(default)]
    pub height: Option<f32>,
    /// Caller's input tag, echoed in `viewport.stats` for the redrawn frame.
    #[serde(default)]
    pub seq: Option<u64>,
    /// When the input happened (Unix ms).
    #[serde(default)]
    pub input_time_ms: Option<f64>,
    /// Who is dragging (defaults to the session's actor).
    #[serde(default)]
    pub actor: Option<concordia_command::Actor>,
}

/// `viewport.gizmo` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportGizmoResult {
    /// The entity's translation now, or the control's in its space (null after end or cancel,
    /// or a press that missed).
    pub translation: Option<Vec3>,
    /// The handle a begin grabbed (null if the press missed every handle).
    pub axis: Option<GizmoAxis>,
}

impl Method for ViewportGizmo {
    const NAME: &'static str = "viewport.gizmo";
    const MUTATES: bool = true;
    const AUDIENCE: Audience = Audience::editor;
    type Params = ViewportGizmoParams;
    type Result = ViewportGizmoResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ViewportGizmoParams,
    ) -> Result<ViewportGizmoResult, ApiError> {
        let (translation, axis) = match p.action {
            GizmoAction::begin => match grabbed(engine, &p)? {
                Some(grab) => {
                    let axis = grab.axis;
                    (Some(begin(engine, ctx, &p, grab)?), Some(axis))
                }
                None => (None, None),
            },
            GizmoAction::r#move => (Some(drag(engine, ctx, &p)?), None),
            GizmoAction::end => (finish(engine, ctx, true).map(|_| None)?, None),
            GizmoAction::cancel => (finish(engine, ctx, false).map(|_| None)?, None),
        };
        if p.action != GizmoAction::begin {
            redraw_viewport(engine, p.seq, p.input_time_ms)?;
        }
        Ok(ViewportGizmoResult { translation, axis })
    }
}

fn invalid(message: &str, at: &str) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message).at(at)
}

fn state(engine: &mut Engine) -> Result<&mut RenderState, ApiError> {
    engine
        .state_mut::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))
}

fn pointer(p: &ViewportGizmoParams) -> Result<[f32; 2], ApiError> {
    match (p.x, p.y) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() => Ok([x, y]),
        _ => Err(invalid("x and y must be finite pixel coordinates", "/x")),
    }
}

/// What a begin grabs.
struct Grab {
    entity: EntityId,
    axis: GizmoAxis,
    mode: GizmoMode,
    control: Option<String>,
}

/// The entity (or control), handle and mode a begin grabs: as given, or the handle of the shown
/// gizmo under the pointer (`None` when the press misses every handle).
fn grabbed(engine: &mut Engine, p: &ViewportGizmoParams) -> Result<Option<Grab>, ApiError> {
    let shown = engine.state::<RenderState>().and_then(|s| {
        s.overlays
            .gizmo
            .as_ref()
            .map(|g| (g.mode, g.control.clone()))
    });
    let (shown_mode, shown_control) = shown.unzip();
    if let (Some(entity), Some(axis)) = (p.entity, p.axis) {
        return Ok(Some(Grab {
            entity,
            axis,
            mode: p.mode.or(shown_mode).unwrap_or_default(),
            control: p.control.clone(),
        }));
    }
    let [x, y] = pointer(p)?;
    let size = match (p.width, p.height) {
        (Some(w), Some(h)) if w >= 1.0 && h >= 1.0 => [w, h],
        _ => {
            return Err(invalid(
                "finding the handle needs the viewport width and height (≥ 1)",
                "/width",
            ));
        }
    };
    crate::module::refresh_anchor(engine);
    let state = state(engine)?;
    let anchor = *state
        .anchor
        .lock()
        .map_err(|_| ApiError::new(ApiErrorKind::Internal, "gizmo anchor poisoned"))?;
    let Some(anchor) = anchor.filter(|a| p.entity.is_none_or(|want| want == a.entity)) else {
        return Ok(None);
    };
    let mode = p.mode.unwrap_or(anchor.mode);
    let view = state.camera.view();
    let control = p.control.clone().or(shown_control.flatten());
    let hit = crate::gizmo_pick_in(
        mode,
        &view,
        anchor.at,
        &anchor.basis,
        [x, y],
        (size[0], size[1]),
    );
    Ok(hit.map(|axis| Grab {
        entity: anchor.entity,
        axis,
        mode,
        control,
    }))
}

fn begin(
    engine: &mut Engine,
    ctx: &CallCtx,
    p: &ViewportGizmoParams,
    grab: Grab,
) -> Result<Vec3, ApiError> {
    let Grab {
        entity,
        axis,
        mode,
        control,
    } = grab;
    let pointer = pointer(p)?;
    if state(engine)?.gizmo.is_some() {
        finish(engine, ctx, false)?;
    }
    let (start, control) = match control {
        Some(name) => {
            let (start, drag) = control_start(engine, entity, name, mode)?;
            (start, Some(drag))
        }
        None => (entity_start(engine, ctx, entity)?, None),
    };
    let txn = engine.call(
        ctx.session,
        "txn.begin",
        json!({"label": label(mode), "actor": actor(ctx)}),
    )?["txn"]
        .clone();
    state(engine)?.gizmo = Some(GizmoDrag {
        entity,
        mode,
        axis: axis.vector(),
        start,
        pointer,
        txn,
        now: start,
        control,
    });
    Ok(start.translation)
}

/// The entity's `Transform` as a drag starts.
fn entity_start(
    engine: &mut Engine,
    ctx: &CallCtx,
    entity: EntityId,
) -> Result<Transform, ApiError> {
    let value = engine.call(
        ctx.session,
        "component.get",
        json!({"entity": entity, "component": "Transform"}),
    )?;
    serde_json::from_value(value["value"].clone()).map_err(|e| {
        ApiError::new(
            ApiErrorKind::ValueInvalid,
            format!("entity {entity} has no usable Transform: {e}"),
        )
    })
}

/// Control `name`'s value (in its space) as a `mode` drag starts; a position only moves and a
/// rotation only rotates.
fn control_start(
    engine: &Engine,
    entity: EntityId,
    name: String,
    mode: GizmoMode,
) -> Result<(Transform, ControlDrag), ApiError> {
    let (control, source) = crate::rig_views::draggable(engine, entity, &name)?;
    let fits = match control.kind {
        ControlKind::Vec3 => mode == GizmoMode::r#move,
        ControlKind::Rotation => mode == GizmoMode::rotate,
        ControlKind::Transform | ControlKind::Scalar => true,
    };
    if !fits {
        return Err(invalid(
            &format!(
                "control {name:?} holds a {:?}, which a {} drag can't change",
                control.kind,
                label(mode).to_lowercase()
            ),
            "/mode",
        ));
    }
    let key = auto_key(engine, entity, &name, control.kind, &control.value, &source);
    let drag = ControlDrag {
        name,
        kind: control.kind,
        space: control.space,
        source,
        key,
    };
    Ok((control.value, drag))
}

/// Where a drag of control `name` (starting at `value`) keys, when the overlays auto-key and
/// `anim.preview` shows `entity`: the frame shown, to the nearest whole frame.
fn auto_key(
    engine: &Engine,
    entity: EntityId,
    name: &str,
    kind: ControlKind,
    value: &Transform,
    source: &Arc<dyn RigViewSource>,
) -> Option<AutoKey> {
    if !engine.state::<RenderState>()?.overlays.auto_key {
        return None;
    }
    let previews = Arc::clone(engine.state::<Arc<Previews>>()?);
    let (path, at) = previews.shown(entity)?;
    Some(AutoKey {
        previews,
        path,
        frame: at.round().max(0.0) as u32,
        start: source.channels(name, kind, value),
    })
}

fn drag(engine: &mut Engine, ctx: &CallCtx, p: &ViewportGizmoParams) -> Result<Vec3, ApiError> {
    let [x, y] = pointer(p)?;
    let size = match (p.width, p.height) {
        (Some(w), Some(h)) if w >= 1.0 && h >= 1.0 => [w, h],
        _ => {
            return Err(invalid(
                "move needs the viewport width and height (≥ 1)",
                "/width",
            ));
        }
    };
    let state = state(engine)?;
    let drag = state.gizmo.clone().ok_or_else(|| {
        ApiError::new(ApiErrorKind::InvalidRequest, "no gizmo drag in progress")
            .suggest(["call viewport.gizmo with action begin first".to_owned()])
    })?;
    let moved = dragged(&drag, &state.camera.view(), [x, y], size);
    if let Some(g) = state.gizmo.as_mut() {
        g.now = moved;
    }
    match &drag.control {
        Some(ControlDrag {
            key: Some(key),
            name,
            kind,
            source,
            ..
        }) => {
            let shown = source
                .channels(name, *kind, &moved)
                .into_iter()
                .map(|(c, v)| (c.to_string(), v));
            key.previews.show_channels(drag.entity, shown);
            Value::Null
        }
        None => engine.call(
            ctx.session,
            "component.set",
            json!({"entity": drag.entity, "component": "Transform", "value": moved, "actor": actor(ctx)}),
        )?,
        Some(c) => {
            let value = c.source.encode(c.kind, &moved).ok_or_else(|| {
                ApiError::new(ApiErrorKind::Internal, format!("control {:?} can't be encoded", c.name))
            })?;
            engine.call(
                ctx.session,
                "component.patch",
                json!({"entity": drag.entity, "component": "RigInstance",
                       "patch": {"controls": {c.name.as_str(): value}}, "actor": actor(ctx)}),
            )?
        }
    };
    Ok(moved.translation)
}

/// The transaction label for a drag.
fn label(mode: GizmoMode) -> &'static str {
    match mode {
        GizmoMode::r#move => "Move",
        GizmoMode::rotate => "Rotate",
        GizmoMode::scale => "Scale",
    }
}

/// Where a drag's screen math happens: the dragged thing's world position and the world vector
/// of its axis (a control's are carried by its space).
fn screen_frame(drag: &GizmoDrag) -> (Vec3, Vec3) {
    match &drag.control {
        None => (drag.start.translation, drag.axis),
        Some(c) => (
            c.space.transform_point3(drag.start.translation),
            c.space.transform_vector3(drag.axis),
        ),
    }
}

/// The dragged transform (in the control's space for a control) with the pointer at `to` in a
/// `size` viewport.
fn dragged(drag: &GizmoDrag, view: &crate::View, to: [f32; 2], size: [f32; 2]) -> Transform {
    let start = drag.start;
    let delta = [to[0] - drag.pointer[0], to[1] - drag.pointer[1]];
    let (at, world_axis) = screen_frame(drag);
    match drag.mode {
        GizmoMode::r#move => {
            let t = crate::axis_delta(view, at, world_axis, delta, size[0], size[1]);
            Transform {
                translation: start.translation + drag.axis * t,
                ..start
            }
        }
        GizmoMode::rotate => {
            let angle =
                crate::rotate_angle(view, at, world_axis, drag.pointer, to, size[0], size[1]);
            Transform {
                rotation: (Quat::from_axis_angle(drag.axis, angle) * start.rotation).normalize(),
                ..start
            }
        }
        GizmoMode::scale => {
            let f = crate::scale_factor(view, at, world_axis, delta, size[0], size[1]);
            Transform {
                scale: start.scale * (Vec3::ONE + drag.axis * (f - 1.0)),
                ..start
            }
        }
    }
}

/// Commits (keying an auto-keyed drag's changes first) or aborts the drag's transaction.
fn finish(engine: &mut Engine, ctx: &CallCtx, commit: bool) -> Result<(), ApiError> {
    let drag = state(engine)?
        .gizmo
        .take()
        .ok_or_else(|| ApiError::new(ApiErrorKind::InvalidRequest, "no gizmo drag in progress"))?;
    let key = drag.control.as_ref().and_then(|c| c.key.as_ref());
    let keyed = match (commit, key) {
        (true, Some(key)) => set_keys(engine, ctx, &drag, key),
        _ => Ok(()),
    };
    let method = match (commit, &keyed) {
        (true, Ok(())) => "txn.commit",
        _ => "txn.abort",
    };
    let closed = engine.call(
        ctx.session,
        method,
        json!({"txn": drag.txn, "actor": actor(ctx)}),
    );
    if let Some(key) = key {
        // Drop the values the drag showed: the preview shows the clip again.
        key.previews.refresh(engine, &[key.path.as_str()]);
    }
    keyed?;
    closed.map(|_| ())
}

/// Keys the channels an auto-keyed drag changed at its frame, inside the drag's transaction;
/// a key already on that frame keeps its interpolation and tangents.
fn set_keys(
    engine: &mut Engine,
    ctx: &CallCtx,
    drag: &GizmoDrag,
    key: &AutoKey,
) -> Result<(), ApiError> {
    let Some(c) = &drag.control else {
        return Ok(());
    };
    let changed = changed_channels(&key.start, &c.source.channels(&c.name, c.kind, &drag.now));
    if changed.is_empty() {
        return Ok(());
    }
    let existing = keys_at(engine, ctx, &key.path, key.frame)?;
    let keys: Vec<Value> = changed
        .into_iter()
        .map(|(channel, value)| {
            let mut spec = json!({"channel": channel, "frame": key.frame, "value": value});
            if let Some(old) = existing.get(&channel) {
                spec["interp"] = old["interp"].clone();
                spec["tangent"] = old["tangent"].clone();
            }
            spec
        })
        .collect();
    engine.call(
        ctx.session,
        "anim.key_set",
        json!({"path": key.path, "keys": keys, "actor": actor(ctx)}),
    )?;
    Ok(())
}

/// The channels of `now` that moved from `start`, by name.
fn changed_channels(
    start: &[(ChannelName, f32)],
    now: &[(ChannelName, f32)],
) -> Vec<(String, f32)> {
    now.iter()
        .filter(|(channel, value)| {
            start
                .iter()
                .find(|(c, _)| c == channel)
                .is_none_or(|(_, was)| (value - was).abs() > CHANGED)
        })
        .map(|(c, v)| (c.to_string(), *v))
        .collect()
}

/// The clip's keys on `frame`, by channel.
fn keys_at(
    engine: &mut Engine,
    ctx: &CallCtx,
    path: &str,
    frame: u32,
) -> Result<serde_json::Map<String, Value>, ApiError> {
    let got = engine.call(
        ctx.session,
        "anim.key_get",
        json!({"path": path, "from": frame, "to": frame}),
    )?;
    let channels = got["channels"].as_array().cloned().unwrap_or_default();
    Ok(channels
        .into_iter()
        .filter_map(|c| Some((c["channel"].as_str()?.to_owned(), c["keys"].get(0)?.clone())))
        .collect())
}

/// The caller's actor, for the edits made on its behalf.
fn actor(ctx: &CallCtx) -> Value {
    ctx.actor
        .as_ref()
        .map_or(Value::Null, |a| json!(a.to_string()))
}
