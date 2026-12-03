//! Blending a pose over current control values by a weight: lerp, and slerp for rotations.

use super::{ControlPose, PoseError};
use crate::format::{Rig, Value};
use crate::program::binding::zero;
use crate::unit::lerp;
use crate::validate::{RigDiagnostic, ptr, unknown};

/// How much of a pose replaces the current values: finite, in 0..=1.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Weight(f32);

impl Weight {
    /// The whole pose.
    pub const FULL: Self = Self(1.0);

    /// `w`, when finite and in 0..=1.
    pub fn new(w: f32) -> Result<Self, PoseError> {
        if (0.0..=1.0).contains(&w) {
            Ok(Self(w))
        } else {
            Err(PoseError::Weight(w))
        }
    }

    /// The weight as a number.
    pub fn get(self) -> f32 {
        self.0
    }
}

/// Every control of `rig` at its file's initial value (identity or zero when it has none).
pub fn initial_values(rig: &Rig) -> ControlPose {
    rig.controls
        .iter()
        .map(|(name, control)| {
            let value = control.initial.unwrap_or_else(|| zero(control.value));
            (name.clone(), value)
        })
        .collect()
}

/// Every control of `initial`, at its value in `set` when there is one.
pub fn current_values(initial: &ControlPose, set: &ControlPose) -> ControlPose {
    initial
        .iter()
        .map(|(name, value)| (name.clone(), set.get(name).copied().unwrap_or(*value)))
        .collect()
}

/// The entries of `pose` named in `names` (all of them for `None`); a name the pose lacks is a
/// diagnostic at `/controls/<i>` with the nearest name.
pub fn select(
    pose: &ControlPose,
    names: Option<&[String]>,
) -> Result<ControlPose, Vec<RigDiagnostic>> {
    let Some(names) = names else {
        return Ok(pose.clone());
    };
    let mut out = ControlPose::new();
    let mut problems = Vec::new();
    for (i, name) in names.iter().enumerate() {
        match pose.get(name) {
            Some(value) => {
                out.insert(name.clone(), *value);
            }
            None => problems.push(unknown(
                "control in the pose",
                name,
                pose.keys().map(String::as_str),
                &ptr("/controls", &i.to_string()),
            )),
        }
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(problems)
    }
}

/// `pose` blended over `current` by `weight`: one value per control of `pose`. Weight 0 keeps
/// the current value and 1 gives the pose's exactly; between, numbers, vectors and transforms
/// lerp, rotations slerp, and flags take the pose's value from half weight.
pub fn blend_pose(current: &ControlPose, pose: &ControlPose, weight: Weight) -> ControlPose {
    pose.iter()
        .map(|(name, target)| {
            let value = match current.get(name) {
                Some(from) => blend_value(*from, *target, weight.get()),
                None => *target,
            };
            (name.clone(), value)
        })
        .collect()
}

/// `from` toward `to` by `w` (in 0..=1), exact at both ends; flags switch at half.
pub(crate) fn blend_value(from: Value, to: Value, w: f32) -> Value {
    match (from, to) {
        _ if w == 0.0 => from,
        _ if w == 1.0 => to,
        (Value::Bool(_), Value::Bool(_)) => {
            if w >= 0.5 {
                to
            } else {
                from
            }
        }
        _ => lerp(from, to, w),
    }
}
