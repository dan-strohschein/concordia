//! Cyclic coordinate descent: tip-to-root joint rotations (Wang and Chen 1991; Lander 1998).

use std::num::NonZeroU32;

use concordia_core::math::{Quat, Vec3, portable};

use super::chain::{EPSILON, direction_or, limit_at, validate_chain};
use super::{ChainJoint, ChainResult, IkError, JointLimit};
use crate::solve::cone::{clamp_to_cone, within_cone};

/// Bisection steps that find where a limited rotation meets its cone (2^-20 of the step's angle).
const CONE_BISECTION_STEPS: u32 = 20;

/// Solves `chain` toward `target` in place with CCD; stops at `tolerance` or `max_iterations` sweeps.
pub fn ccd(
    chain: &mut [ChainJoint],
    target: Vec3,
    tolerance: f32,
    max_iterations: NonZeroU32,
    limits: &[JointLimit],
) -> Result<ChainResult, IkError> {
    ccd_observed(chain, target, tolerance, max_iterations, limits, |_, _| {})
}

/// `ccd`, calling `on_step(joint, chain)` after each joint step (for debug views and tests).
///
/// One iteration is one sweep from the joint nearest the tip to the root. Each step rotates its joint (and every
/// joint after it) about the joint's position, toward the target, by at most the joint's damping angle and within
/// its cone limit.
pub fn ccd_observed(
    chain: &mut [ChainJoint],
    target: Vec3,
    tolerance: f32,
    max_iterations: NonZeroU32,
    limits: &[JointLimit],
    mut on_step: impl FnMut(usize, &[ChainJoint]),
) -> Result<ChainResult, IkError> {
    validate_chain(chain, target, tolerance, limits)?;
    let root_reference = direction_or(chain[1].position - chain[0].position, Vec3::Y);
    let mut reach_error = tip(chain).distance(target);
    let (mut iterations, mut degenerate) = (0, false);
    while iterations < max_iterations.get() && reach_error > tolerance {
        for joint in (0..chain.len() - 1).rev() {
            let reference = parent_direction(chain, joint, root_reference);
            degenerate |= !step(chain, joint, target, limit_at(limits, joint), reference);
            on_step(joint, chain);
        }
        iterations += 1;
        reach_error = tip(chain).distance(target);
    }
    Ok(ChainResult {
        iterations,
        reach_error,
        converged: reach_error <= tolerance,
        degenerate,
    })
}

fn tip(chain: &[ChainJoint]) -> Vec3 {
    chain[chain.len() - 1].position
}

/// The direction joint `joint`'s cone is measured from: its parent bone, or the root bone's input direction.
fn parent_direction(chain: &[ChainJoint], joint: usize, root_reference: Vec3) -> Vec3 {
    match joint {
        0 => root_reference,
        _ => direction_or(
            chain[joint].position - chain[joint - 1].position,
            root_reference,
        ),
    }
}

/// Rotates `joint` toward the target; returns false when it could not (the tip or target sits on the joint).
fn step(
    chain: &mut [ChainJoint],
    joint: usize,
    target: Vec3,
    limit: JointLimit,
    reference: Vec3,
) -> bool {
    let pivot = chain[joint].position;
    let (to_tip, to_target) = (tip(chain) - pivot, target - pivot);
    if to_tip.length() < EPSILON || to_target.length() < EPSILON {
        return false;
    }
    let (axis, angle) = turn_between(to_tip.normalize(), to_target.normalize());
    let angle = limit.damping.map_or(angle, |damping| angle.min(damping));
    let bone = chain[joint + 1].position - pivot;
    let rotation = match bone.try_normalize() {
        Some(bone) => limited_rotation(axis, angle, bone, reference, limit.max_bend),
        None => Quat::from_axis_angle(axis, angle),
    };
    rotate_from(chain, joint, rotation);
    true
}

/// The axis and angle that turn unit vector `from` onto `to`. The angle is `atan2(|from × to|,
/// from · to)`, exact for tiny turns, where `2·acos(w)` in `f32` rounds anything below about
/// 7e-4 rad to zero and stalls the solve short of tight tolerances.
fn turn_between(from: Vec3, to: Vec3) -> (Vec3, f32) {
    let cross = from.cross(to);
    let angle = portable::atan2f(cross.length(), from.dot(to));
    match cross.try_normalize() {
        Some(axis) => (axis, angle),
        None => (Quat::from_rotation_arc(from, to).to_axis_angle().0, angle),
    }
}

/// The rotation by `angle` about `axis`, shortened so `bone` stays within the cone.
///
/// A bone outside its cone (an input pose past its limit, or rounding at the boundary) first turns back to its
/// nearest point on the cone, so the step never jumps across it.
fn limited_rotation(
    axis: Vec3,
    angle: f32,
    bone: Vec3,
    reference: Vec3,
    max_bend: Option<f32>,
) -> Quat {
    let (start, clamped) = clamp_to_cone(bone, reference, max_bend, None);
    let back = if clamped {
        Quat::from_rotation_arc(bone, start)
    } else {
        Quat::IDENTITY
    };
    shortened_step(axis, angle, start, reference, max_bend) * back
}

/// The rotation by `angle` about `axis`, or the largest part of it that keeps `bone` (inside the cone) within it.
fn shortened_step(
    axis: Vec3,
    angle: f32,
    bone: Vec3,
    reference: Vec3,
    max_bend: Option<f32>,
) -> Quat {
    let full = Quat::from_axis_angle(axis, angle);
    if within_cone(full * bone, reference, max_bend) {
        return full;
    }
    let (mut inside, mut outside) = (0.0, angle);
    for _ in 0..CONE_BISECTION_STEPS {
        let middle = 0.5 * (inside + outside);
        if within_cone(
            Quat::from_axis_angle(axis, middle) * bone,
            reference,
            max_bend,
        ) {
            inside = middle;
        } else {
            outside = middle;
        }
    }
    Quat::from_axis_angle(axis, inside)
}

/// Applies a world rotation about joint `joint` to it and every joint after it.
fn rotate_from(chain: &mut [ChainJoint], joint: usize, rotation: Quat) {
    let pivot = chain[joint].position;
    for later in &mut chain[joint..] {
        later.position = pivot + rotation * (later.position - pivot);
        later.rotation = (rotation * later.rotation).normalize();
    }
}
