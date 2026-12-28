//! Analytic two-bone IK: law of cosines in the plane the pole sets (Lander 1998).

use std::f32::consts::FRAC_PI_2;

use concordia_core::math::{Quat, Vec3, portable};

use super::chain::{EPSILON, direction_or, validate_joint, validate_point};
use super::{ChainJoint, IkError};

/// A solved two-bone chain: world rotations and the positions that follow from them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TwoBoneResult {
    /// New world rotation of the root joint.
    pub root_rotation: Quat,
    /// New world rotation of the mid joint.
    pub mid_rotation: Quat,
    /// New world rotation of the tip joint (it keeps its rotation relative to the mid joint).
    pub tip_rotation: Quat,
    /// New mid joint position.
    pub mid_position: Vec3,
    /// New tip joint position.
    pub tip_position: Vec3,
    /// Scale applied to both bones (1 without stretch).
    pub stretch: f32,
    /// Distance from the solved tip to the target.
    pub reach_error: f32,
    /// Whether a fallback ran: a target at the root, a pole on the chain's line, or a zero-length bone.
    pub degenerate: bool,
}

/// Solves a two-bone chain toward `target`, bending toward the `pole` point; bones stretch up to `max_stretch` (1 = none).
pub fn two_bone(
    root: ChainJoint,
    mid: ChainJoint,
    tip: ChainJoint,
    target: Vec3,
    pole: Vec3,
    max_stretch: f32,
) -> Result<TwoBoneResult, IkError> {
    validate(&root, &mid, &tip, target, pole, max_stretch)?;
    let upper = mid.position - root.position;
    let lower = tip.position - mid.position;
    let (axis, target_at_root) = aim_axis(root.position, target, upper + lower, upper);
    if upper.length() < EPSILON || lower.length() < EPSILON {
        return Ok(single_bone(root, mid, tip, target, axis, max_stretch));
    }
    let (l1, l2) = (upper.length(), lower.length());
    let stretch = stretch_factor(root.position.distance(target), l1 + l2, max_stretch);
    let (l1, l2) = (l1 * stretch, l2 * stretch);
    let reach = root
        .position
        .distance(target)
        .clamp((l1 - l2).abs(), l1 + l2);
    let (bend, pole_fallback) = bend_direction(axis, pole - root.position, upper);
    let angle = root_angle(l1, l2, reach);
    let mid_position =
        root.position + (axis * portable::cosf(angle) + bend * portable::sinf(angle)) * l1;
    let tip_position = root.position + axis * reach;
    let root_delta = frame_delta(
        upper,
        lower,
        mid_position - root.position,
        tip_position - mid_position,
    );
    let mid_delta = Quat::from_rotation_arc(
        direction_or(root_delta * lower, Vec3::Y),
        direction_or(tip_position - mid_position, Vec3::Y),
    ) * root_delta;
    Ok(TwoBoneResult {
        root_rotation: (root_delta * root.rotation).normalize(),
        mid_rotation: (mid_delta * mid.rotation).normalize(),
        tip_rotation: (mid_delta * tip.rotation).normalize(),
        mid_position,
        tip_position,
        stretch,
        reach_error: tip_position.distance(target),
        degenerate: target_at_root || pole_fallback,
    })
}

fn validate(
    root: &ChainJoint,
    mid: &ChainJoint,
    tip: &ChainJoint,
    target: Vec3,
    pole: Vec3,
    max_stretch: f32,
) -> Result<(), IkError> {
    validate_joint(root, "root", None)?;
    validate_joint(mid, "mid", None)?;
    validate_joint(tip, "tip", None)?;
    validate_point(target, "target")?;
    validate_point(pole, "pole")?;
    if max_stretch.is_finite() && max_stretch >= 1.0 {
        Ok(())
    } else {
        Err(IkError::InvalidMaxStretch { max_stretch })
    }
}

/// The unit direction from the root to the target and whether it fell back (target at the root) to the chain's own direction.
fn aim_axis(root: Vec3, target: Vec3, root_to_tip: Vec3, upper: Vec3) -> (Vec3, bool) {
    let to_target = target - root;
    if to_target.length() > EPSILON {
        return (to_target.normalize(), false);
    }
    (
        direction_or(root_to_tip, direction_or(upper, Vec3::Y)),
        true,
    )
}

/// How much both bones stretch to reach `distance`, capped at `max_stretch`.
fn stretch_factor(distance: f32, length: f32, max_stretch: f32) -> f32 {
    if distance > length {
        (distance / length).min(max_stretch)
    } else {
        1.0
    }
}

/// The unit bend direction, perpendicular to `axis` toward the pole; falls back to the current bend, then to any perpendicular.
fn bend_direction(axis: Vec3, to_pole: Vec3, upper: Vec3) -> (Vec3, bool) {
    // Relative to the vector's length: a rounding residue along the axis is no direction.
    let off_axis = |v: Vec3| {
        let off = v - axis * v.dot(axis);
        (off.length() > EPSILON * v.length().max(1.0))
            .then(|| off.try_normalize())
            .flatten()
    };
    match off_axis(to_pole) {
        Some(bend) => (bend, false),
        None => (
            off_axis(upper).unwrap_or_else(|| axis.any_orthonormal_vector()),
            true,
        ),
    }
}

/// The angle at the root between the target axis and the upper bone (law of cosines).
fn root_angle(l1: f32, l2: f32, reach: f32) -> f32 {
    if reach < EPSILON {
        return FRAC_PI_2;
    }
    let cos = (l1 * l1 + reach * reach - l2 * l2) / (2.0 * l1 * reach);
    portable::acosf(cos.clamp(-1.0, 1.0))
}

/// The rotation taking the old upper bone and bend plane onto the new ones (twist follows the plane).
fn frame_delta(old_upper: Vec3, old_lower: Vec3, new_upper: Vec3, new_lower: Vec3) -> Quat {
    let (from, to) = (
        direction_or(old_upper, Vec3::Y),
        direction_or(new_upper, Vec3::Y),
    );
    let swing = Quat::from_rotation_arc(from, to);
    let normals = (
        plane_normal(old_upper, old_lower),
        plane_normal(new_upper, new_lower),
    );
    let (Some(old_normal), Some(new_normal)) = normals else {
        return swing;
    };
    let carried = swing * old_normal;
    let twist = portable::atan2f(to.dot(carried.cross(new_normal)), carried.dot(new_normal));
    Quat::from_axis_angle(to, twist) * swing
}

/// The unit normal of the plane two bones span; none for a straight chain, where the cross is
/// only a rounding residue (relative to the bones' lengths).
fn plane_normal(upper: Vec3, lower: Vec3) -> Option<Vec3> {
    let cross = upper.cross(lower);
    (cross.length() > EPSILON * upper.length() * lower.length())
        .then(|| cross.try_normalize())
        .flatten()
}

/// The fallback for a zero-length bone: the other bone points at the target from where it starts.
fn single_bone(
    root: ChainJoint,
    mid: ChainJoint,
    tip: ChainJoint,
    target: Vec3,
    axis: Vec3,
    max_stretch: f32,
) -> TwoBoneResult {
    let upper = mid.position - root.position;
    let lower = tip.position - mid.position;
    let upper_moves = upper.length() >= EPSILON;
    let (bone, pivot) = if upper_moves {
        (upper, root.position)
    } else {
        (lower, mid.position)
    };
    let length = bone.length();
    let (delta, stretch) = if length < EPSILON {
        (Quat::IDENTITY, 1.0)
    } else {
        let aim = direction_or(target - pivot, axis);
        let stretch = stretch_factor(pivot.distance(target), length, max_stretch);
        (Quat::from_rotation_arc(bone / length, aim), stretch)
    };
    let root_delta = if upper_moves { delta } else { Quat::IDENTITY };
    let mid_position = root.position + root_delta * upper * stretch;
    let tip_position = mid_position + delta * lower * stretch;
    TwoBoneResult {
        root_rotation: (root_delta * root.rotation).normalize(),
        mid_rotation: (delta * mid.rotation).normalize(),
        tip_rotation: (delta * tip.rotation).normalize(),
        mid_position,
        tip_position,
        stretch,
        reach_error: tip_position.distance(target),
        degenerate: true,
    }
}
