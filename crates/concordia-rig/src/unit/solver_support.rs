//! What the solver units share (12.4b): reports, bone readings and angle errors.

use concordia_core::math::{Quat, Vec3, portable};

use crate::format::{Axis, PoseSpace};
use crate::program::{RigFrame, SolverGoal, SolverReport};
use crate::solve::ik::ChainJoint;

/// How close an aim or look-at must come to count as converged, in radians.
pub(crate) const AIM_TOLERANCE: f32 = 1e-4;

/// How close the two-bone tip must come to count as converged, in metres.
pub(crate) const TWO_BONE_TOLERANCE: f32 = 1e-4;

/// The report of a solver that refused its inputs: nothing written, `reach_error` left.
pub(crate) fn refused(reach_error: f32) -> SolverReport {
    SolverReport {
        reach_error,
        degenerate: true,
        ..SolverReport::default()
    }
}

/// The report of a closed-form unit with nothing left to reach.
pub(crate) fn done(degenerate: bool, clamped: bool) -> SolverReport {
    SolverReport {
        converged: true,
        degenerate,
        clamped,
        ..SolverReport::default()
    }
}

/// What a chain from bone `root` to bone `tip` reached for.
pub(crate) fn goal(
    root: usize,
    tip: usize,
    target: Vec3,
    pole: Option<Vec3>,
) -> Option<SolverGoal> {
    Some(SolverGoal {
        root: u32::try_from(root).ok()?,
        tip: u32::try_from(tip).ok()?,
        target,
        pole,
    })
}

/// Bone `j`'s component position and rotation, as a solver joint.
pub(crate) fn joint(frame: &mut RigFrame, j: usize) -> ChainJoint {
    let t = frame.bone(j, PoseSpace::Component);
    ChainJoint {
        position: t.translation,
        rotation: t.rotation,
    }
}

/// The unit vector of a signed axis.
pub(crate) fn axis_vector(axis: Axis) -> Vec3 {
    match axis {
        Axis::PosX => Vec3::X,
        Axis::NegX => Vec3::NEG_X,
        Axis::PosY => Vec3::Y,
        Axis::NegY => Vec3::NEG_Y,
        Axis::PosZ => Vec3::Z,
        Axis::NegZ => Vec3::NEG_Z,
    }
}

/// The angle between bone `j`'s `axis` and the direction to `target`, in radians (0 for a
/// target at the bone); accurate near 0 and π, finite for any finite input.
pub(crate) fn aim_error(frame: &mut RigFrame, j: usize, axis: Vec3, target: Vec3) -> f32 {
    let bone = frame.bone(j, PoseSpace::Component);
    let to = target - bone.translation;
    let scale = to.abs().max_element();
    if !(scale.is_finite() && scale > 1e-6) {
        return 0.0;
    }
    let to = (to / scale).normalize();
    let along = rotate(bone.rotation, axis);
    portable::atan2f(along.cross(to).length(), along.dot(to))
}

fn rotate(q: Quat, v: Vec3) -> Vec3 {
    (q * v).normalize_or(v)
}
