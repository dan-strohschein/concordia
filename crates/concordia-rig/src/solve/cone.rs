//! The cone test and clamp shared by the IK joint limits and look-at.

use concordia_core::math::{Quat, Vec3, portable};

/// Slack in radians for rounding: a direction this far past the cone still counts as inside.
const CONE_SLACK: f32 = 1e-5;

/// A cross product of unit vectors shorter than this means they are (anti)parallel.
const PARALLEL: f32 = 1e-6;

/// The smallest share of the fallback turn axis left after removing its part along the reference.
const AXIS_MIN: f32 = 1e-4;

/// Whether unit `dir` lies within `max` radians of unit `reference` (always, when `max` is `None`).
pub(crate) fn within_cone(dir: Vec3, reference: Vec3, max: Option<f32>) -> bool {
    max.is_none_or(|max| angle_between(dir, reference) <= max + CONE_SLACK)
}

/// Unit `dir`, or `reference` turned toward it by `max` radians when it lies outside the cone; and whether it was clamped.
///
/// A `dir` opposite `reference` turns about `turn_axis` (made perpendicular), else about a fixed perpendicular.
pub(crate) fn clamp_to_cone(
    dir: Vec3,
    reference: Vec3,
    max: Option<f32>,
    turn_axis: Option<Vec3>,
) -> (Vec3, bool) {
    let Some(max) = max else {
        return (dir, false);
    };
    if within_cone(dir, reference, Some(max)) {
        return (dir, false);
    }
    let axis = turning_axis(reference, dir, turn_axis);
    (
        (Quat::from_axis_angle(axis, max) * reference).normalize(),
        true,
    )
}

/// The unit axis that turns `reference` toward `dir`.
fn turning_axis(reference: Vec3, dir: Vec3, turn_axis: Option<Vec3>) -> Vec3 {
    let cross = reference.cross(dir);
    if cross.length() > PARALLEL {
        return cross.normalize();
    }
    turn_axis
        .map(|t| t - reference * t.dot(reference))
        .filter(|p| p.is_finite() && p.length() > AXIS_MIN)
        .map_or_else(|| reference.any_orthonormal_vector(), Vec3::normalize)
}

/// The angle in radians between two unit vectors (stable near 0 and π).
fn angle_between(a: Vec3, b: Vec3) -> f32 {
    portable::atan2f(a.cross(b).length(), a.dot(b))
}
