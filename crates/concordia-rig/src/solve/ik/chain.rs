//! Chain types shared by FABRIK and CCD, input validation and the cone clamp.

use std::f32::consts::PI;

use concordia_core::math::{Quat, Vec3};

use super::IkError;

/// The most joints a chain may have: the solvers' scratch space lives on the stack.
pub const MAX_CHAIN_JOINTS: usize = 64;

/// Lengths below this are treated as zero (degenerate) by every solver.
pub(super) const EPSILON: f32 = 1e-6;

/// How far a rotation's length may stray from 1 before it is refused.
const NORMALIZED_TOLERANCE: f32 = 1e-3;

/// One joint of a chain in world space; joint `i` and `i + 1` bound bone `i`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChainJoint {
    /// World position.
    pub position: Vec3,
    /// World rotation.
    pub rotation: Quat,
}

/// Per-joint limits for the iterative solvers; joint `i`'s limit applies to bone `i`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct JointLimit {
    /// Largest angle (radians, 0..=π) between bone `i` and its parent bone; bone 0 is measured from its input direction.
    pub max_bend: Option<f32>,
    /// CCD only: the largest rotation (radians, > 0..=π) one joint step may apply.
    pub damping: Option<f32>,
}

impl JointLimit {
    /// No limit.
    pub const FREE: Self = Self {
        max_bend: None,
        damping: None,
    };
}

/// What an iterative solve did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChainResult {
    /// Iterations run (0 when the tip started within tolerance).
    pub iterations: u32,
    /// Distance from the solved tip to the target.
    pub reach_error: f32,
    /// Whether `reach_error <= tolerance`.
    pub converged: bool,
    /// Whether a fallback ran (a zero-length bone, or a target on a joint).
    pub degenerate: bool,
}

/// Checks a chain, its limits and the tolerance before an iterative solve.
pub(super) fn validate_chain(
    chain: &[ChainJoint],
    target: Vec3,
    tolerance: f32,
    limits: &[JointLimit],
) -> Result<(), IkError> {
    if chain.len() < 2 {
        return Err(IkError::ChainTooShort {
            joints: chain.len(),
        });
    }
    if chain.len() > MAX_CHAIN_JOINTS {
        return Err(IkError::ChainTooLong {
            joints: chain.len(),
            max: MAX_CHAIN_JOINTS,
        });
    }
    for (index, joint) in chain.iter().enumerate() {
        validate_joint(joint, "chain joint", Some(index))?;
    }
    validate_point(target, "target")?;
    if !(tolerance.is_finite() && tolerance > 0.0) {
        return Err(IkError::InvalidTolerance { tolerance });
    }
    validate_limits(chain.len(), limits)
}

/// Checks a joint's position is finite and its rotation finite and unit length.
pub(super) fn validate_joint(
    joint: &ChainJoint,
    what: &'static str,
    index: Option<usize>,
) -> Result<(), IkError> {
    if !joint.position.is_finite() || !joint.rotation.is_finite() {
        return Err(IkError::NonFinite { what, joint: index });
    }
    let length = joint.rotation.length();
    if (length - 1.0).abs() > NORMALIZED_TOLERANCE {
        return Err(IkError::NotNormalized {
            what,
            joint: index,
            length,
        });
    }
    Ok(())
}

/// Checks a point is finite.
pub(super) fn validate_point(point: Vec3, what: &'static str) -> Result<(), IkError> {
    if point.is_finite() {
        Ok(())
    } else {
        Err(IkError::NonFinite { what, joint: None })
    }
}

fn validate_limits(joints: usize, limits: &[JointLimit]) -> Result<(), IkError> {
    if !limits.is_empty() && limits.len() != joints {
        return Err(IkError::LimitCount {
            joints,
            limits: limits.len(),
        });
    }
    for (joint, limit) in limits.iter().enumerate() {
        check_angle(joint, "max_bend", limit.max_bend, 0.0)?;
        check_angle(joint, "damping", limit.damping, EPSILON)?;
    }
    Ok(())
}

fn check_angle(
    joint: usize,
    field: &'static str,
    value: Option<f32>,
    min: f32,
) -> Result<(), IkError> {
    match value {
        Some(value) if !(value.is_finite() && (min..=PI).contains(&value)) => {
            Err(IkError::InvalidLimit {
                joint,
                field,
                value,
                min,
                max: PI,
            })
        }
        _ => Ok(()),
    }
}

/// The limit for joint `index`, `FREE` when no limits were given.
pub(super) fn limit_at(limits: &[JointLimit], index: usize) -> JointLimit {
    limits.get(index).copied().unwrap_or(JointLimit::FREE)
}

/// Whether unit `dir` lies within `max_bend` of unit `reference` (with a small slack for rounding).
pub(super) fn within_cone(dir: Vec3, reference: Vec3, max_bend: Option<f32>) -> bool {
    max_bend.is_none_or(|max| dir.dot(reference).clamp(-1.0, 1.0).acos() <= max + 1e-5)
}

/// Rotates unit `dir` back onto the cone of half-angle `max_bend` about unit `reference`, if outside it.
pub(super) fn clamp_to_cone(dir: Vec3, reference: Vec3, max_bend: Option<f32>) -> Vec3 {
    let Some(max) = max_bend else { return dir };
    if within_cone(dir, reference, Some(max)) {
        return dir;
    }
    let axis = reference
        .cross(dir)
        .try_normalize()
        .unwrap_or_else(|| reference.any_orthonormal_vector());
    Quat::from_axis_angle(axis, max) * reference
}

/// `v` normalized, or `fallback` when `v` is (near) zero.
pub(super) fn direction_or(v: Vec3, fallback: Vec3) -> Vec3 {
    if v.length_squared() > EPSILON * EPSILON {
        v.normalize()
    } else {
        fallback
    }
}
