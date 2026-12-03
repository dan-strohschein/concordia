//! `RigViewer` (12.13a, R10): the rig views viewports draw, pick and drag, solved from the
//! edit world's compiled rigs like the pose source (nothing journaled or hashed).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_anim::{
    ChannelName, ControlKind, ControlShape, ControlShapeKind, Pose, RigView, RigViewSource, ViewChain,
    ViewControl,
};
use concordia_assets::Skinned;
use concordia_core::id::EntityId;
use concordia_scene::builtin::Transform;
use concordia_terra::World;

use crate::engine::clip_controls::{ClipControls, channel_values};
use crate::engine::edit::EditRigs;
use crate::engine::instance::RigInstance;
use crate::engine::library::BoundRig;
use crate::format::{ControlValue, PoseSpace, Shape, ShapeKind, Value};
use crate::program::{ControlSlot, RigEvent, RigFrame, SolverStats};

/// Rig views of the characters in a world, from the edit world's compiled rigs.
#[derive(Debug, Clone)]
pub struct RigViewer {
    rigs: Arc<EditRigs>,
}

impl RigViewer {
    /// A viewer reading `rigs`.
    pub fn new(rigs: Arc<EditRigs>) -> Self {
        Self { rigs }
    }
}

impl RigViewSource for RigViewer {
    fn view(
        &self,
        world: &World,
        entity: EntityId,
        channels: &BTreeMap<String, f32>,
    ) -> Option<RigView> {
        let instance = world.get::<RigInstance>(entity)?;
        let skinned = world.get::<Skinned>(entity)?;
        let library = self.rigs.library();
        let bound = library.get(&instance.rig, &skinned.skin)?;
        let instance = with_channels(instance, bound, channels);
        let at = world.get::<Transform>(entity).copied().unwrap_or_default();
        let input = world
            .get::<Pose>(entity)
            .filter(|p| p.bones.len() == bound.skeleton().len())
            .cloned()
            .unwrap_or_else(|| bound.skeleton().rest_pose());
        let mut frame = bound
            .evaluate(RigEvent::Forward, &input, &at, &instance, None)
            .ok()?
            .frame;
        Some(RigView {
            entity,
            controls: controls(bound, &mut frame),
            chains: chains(bound, &mut frame),
        })
    }

    fn encode(&self, kind: ControlKind, value: &Transform) -> Option<serde_json::Value> {
        serde_json::to_value(control_value(kind, value)?).ok()
    }

    fn channels(
        &self,
        control: &str,
        kind: ControlKind,
        value: &Transform,
    ) -> Vec<(ChannelName, f32)> {
        control_value(kind, value).map_or_else(Vec::new, |v| channel_values(control, &v))
    }
}

/// `instance` with the controls `channels` key set from them (the rest as they are).
fn with_channels<'a>(
    instance: &'a RigInstance,
    bound: &BoundRig,
    channels: &BTreeMap<String, f32>,
) -> Cow<'a, RigInstance> {
    if channels.is_empty() {
        return Cow::Borrowed(instance);
    }
    let keyed = ClipControls::new(channels.keys().map(String::as_str)).values(
        |c| channels.get(c).copied(),
        bound.animatable_controls(),
        1.0,
    );
    let mut instance = instance.clone();
    instance.controls.extend(keyed);
    Cow::Owned(instance)
}

/// A `kind` control's value, given as a transform in its space (`None` for a scalar).
fn control_value(kind: ControlKind, value: &Transform) -> Option<Value> {
    match kind {
        ControlKind::Transform => Some(Value::Transform(*value)),
        ControlKind::Vec3 => Some(Value::Vec3(value.translation)),
        ControlKind::Rotation => Some(Value::Rotation(value.rotation)),
        ControlKind::Scalar => None,
    }
}

/// Every control: its space in the world and its value after the solve.
fn controls(bound: &BoundRig, frame: &mut RigFrame) -> Vec<ViewControl> {
    let specs = &bound.program().binding().controls;
    (0..specs.len())
        .map(|c| {
            let spec = &specs[c];
            let value = frame
                .control(ControlSlot(c as u32))
                .map_or_else(Transform::default, as_transform);
            ViewControl {
                name: spec.name.clone(),
                kind: kind(spec.kind),
                space: frame.control_space_world(c),
                value,
                shape: spec.shape.map(shape),
            }
        })
        .collect()
}

/// Every solver that reached for something, in the order they ran.
fn chains(bound: &BoundRig, frame: &mut RigFrame) -> Vec<ViewChain> {
    let solvers: Vec<SolverStats> = frame.stats().solvers.clone();
    let world = frame.world_matrix();
    solvers
        .iter()
        .filter_map(|s| {
            let goal = s.goal?;
            let joints = chain(bound, goal.root as usize, goal.tip as usize)
                .into_iter()
                .map(|j| frame.bone(j, PoseSpace::World).translation)
                .collect();
            Some(ViewChain {
                unit: bound.program().unit_name(s.unit)?.to_owned(),
                joints,
                target: world.transform_point3(goal.target),
                pole: goal.pole.map(|p| world.transform_point3(p)),
                reach_error: s.reach_error,
                converged: s.converged,
            })
        })
        .collect()
}

/// The bones from `root` down to `tip` (just the two when `root` isn't above `tip`).
fn chain(bound: &BoundRig, root: usize, tip: usize) -> Vec<usize> {
    let joints = bound.skeleton().joints();
    let mut up = vec![tip];
    let mut at = tip;
    while at != root {
        match joints.get(at).and_then(|j| j.parent) {
            Some(parent) if up.len() <= joints.len() => {
                up.push(parent);
                at = parent;
            }
            _ => {
                return if root == tip {
                    vec![tip]
                } else {
                    vec![root, tip]
                };
            }
        }
    }
    up.reverse();
    up
}

fn as_transform(value: Value) -> Transform {
    match value {
        Value::Transform(t) => t,
        Value::Vec3(translation) => Transform {
            translation,
            ..Transform::default()
        },
        Value::Rotation(rotation) => Transform {
            rotation,
            ..Transform::default()
        },
        Value::F32(_) | Value::Bool(_) => Transform::default(),
    }
}

fn kind(kind: ControlValue) -> ControlKind {
    match kind {
        ControlValue::Transform => ControlKind::Transform,
        ControlValue::Vec3 => ControlKind::Vec3,
        ControlValue::Rotation => ControlKind::Rotation,
        ControlValue::F32 | ControlValue::Bool => ControlKind::Scalar,
    }
}

fn shape(shape: Shape) -> ControlShape {
    ControlShape {
        kind: match shape.kind {
            ShapeKind::Circle => ControlShapeKind::Circle,
            ShapeKind::Box => ControlShapeKind::Box,
            ShapeKind::Sphere => ControlShapeKind::Sphere,
            ShapeKind::Diamond => ControlShapeKind::Diamond,
            ShapeKind::Arrow => ControlShapeKind::Arrow,
        },
        size: shape.size,
        color: shape.color,
    }
}
