//! Mirroring a pose by the rig's symmetry: left and right controls swap, and every value is
//! reflected across the mirror axis in its control's own space.

use concordia_core::math::{Quat, Vec3};
use concordia_scene::builtin::Transform;

use super::{ControlPose, PoseError};
use crate::format::{MirrorAxis, Symmetry, Value};

/// `pose` mirrored by `symmetry`: each control takes its counterpart's name (names without a
/// side keep theirs) and its value reflected across `symmetry.axis`.
pub fn mirror_pose(pose: &ControlPose, symmetry: &Symmetry) -> Result<ControlPose, PoseError> {
    check_symmetry(symmetry)?;
    Ok(pose
        .iter()
        .map(|(name, value)| {
            (
                mirror_name(name, symmetry),
                mirror_value(*value, symmetry.axis),
            )
        })
        .collect())
}

/// The counterpart of control `name`: its last side marker swapped, when it ends the name or is
/// followed by `_` or `-` (`hand_l` ↔ `hand_r`, `foot_l_ik` ↔ `foot_r_ik`); otherwise `name`.
pub fn mirror_name(name: &str, symmetry: &Symmetry) -> String {
    let left = last_marker(name, &symmetry.left);
    let right = last_marker(name, &symmetry.right);
    let (at, from, to) = match (left, right) {
        (Some(l), Some(r)) if r > l => (r, &symmetry.right, &symmetry.left),
        (Some(l), _) => (l, &symmetry.left, &symmetry.right),
        (None, Some(r)) => (r, &symmetry.right, &symmetry.left),
        (None, None) => return name.to_owned(),
    };
    format!("{}{to}{}", &name[..at], &name[at + from.len()..])
}

/// `value` reflected across the plane normal to `axis`: positions flip that component,
/// rotations keep it and negate the other two (and so reverse their turn), scales and numbers
/// are unchanged.
pub fn mirror_value(value: Value, axis: MirrorAxis) -> Value {
    match value {
        Value::Transform(t) => Value::Transform(Transform {
            translation: reflect(t.translation, axis),
            rotation: reflect_rotation(t.rotation, axis),
            scale: t.scale,
        }),
        Value::Vec3(v) => Value::Vec3(reflect(v, axis)),
        Value::Rotation(q) => Value::Rotation(reflect_rotation(q, axis)),
        other @ (Value::F32(_) | Value::Bool(_)) => other,
    }
}

/// Side markers must be non-empty and differ, or names wouldn't swap back.
fn check_symmetry(symmetry: &Symmetry) -> Result<(), PoseError> {
    if symmetry.left.is_empty() || symmetry.right.is_empty() || symmetry.left == symmetry.right {
        return Err(PoseError::BadSymmetry {
            left: symmetry.left.clone(),
            right: symmetry.right.clone(),
        });
    }
    Ok(())
}

/// The byte offset of the last `marker` in `name` that ends it or is followed by `_` or `-`.
fn last_marker(name: &str, marker: &str) -> Option<usize> {
    name.rmatch_indices(marker).map(|(at, _)| at).find(|at| {
        matches!(
            name[at + marker.len()..].chars().next(),
            None | Some('_' | '-')
        )
    })
}

/// `v` with its `axis` component negated.
fn reflect(v: Vec3, axis: MirrorAxis) -> Vec3 {
    match axis {
        MirrorAxis::X => Vec3::new(-v.x, v.y, v.z),
        MirrorAxis::Y => Vec3::new(v.x, -v.y, v.z),
        MirrorAxis::Z => Vec3::new(v.x, v.y, -v.z),
    }
}

/// The rotation `M q M` for the reflection `M` across `axis`: the vector part's other two
/// components negate.
fn reflect_rotation(q: Quat, axis: MirrorAxis) -> Quat {
    match axis {
        MirrorAxis::X => Quat::from_xyzw(q.x, -q.y, -q.z, q.w),
        MirrorAxis::Y => Quat::from_xyzw(-q.x, q.y, -q.z, q.w),
        MirrorAxis::Z => Quat::from_xyzw(-q.x, -q.y, q.z, q.w),
    }
}
