//! A script's `position.y` and `rotation.y` writes on another node (the pickup's gem, the door's
//! hinge): a [`Pose`] inserted on that entity, which `grove.pose` applies to its `Transform`
//! before the physics step, changing only those axes, as Godot's property setters do.

use concordia_core::math::Quat;
use concordia_reflect::Reflect;
use concordia_script_guest::RunCtx;
use serde::{Deserialize, Serialize};

use crate::engine::Transform;

/// The axes a script set this tick; `None` keeps the node's own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "grove.Pose", default)]
pub struct Pose {
    /// `position.y`, in meters.
    pub y: Option<f64>,
    /// `rotation.y` (Godot's YXZ Euler yaw), in radians.
    pub yaw: Option<f64>,
}

impl Pose {
    /// `transform` with `position.y` and `rotation.y` set; the rest of it kept.
    pub fn apply(&self, transform: Transform) -> Transform {
        let mut out = transform;
        if let Some(y) = self.y {
            out.translation.y = y as f32;
        }
        if let Some(yaw) = self.yaw {
            let (_, pitch, roll) = yxz(transform.rotation);
            out.rotation = from_yxz(yaw, pitch, roll);
        }
        out
    }
}

/// A rotation's YXZ Euler angles (yaw, pitch, roll), as Godot's `Basis.get_euler` reads them.
fn yxz(q: Quat) -> (f64, f64, f64) {
    use concordia_script_guest::math::{asin, atan2};
    let (x, y, z, w) = (
        f64::from(q.x),
        f64::from(q.y),
        f64::from(q.z),
        f64::from(q.w),
    );
    let m12 = 2.0 * (y * z - w * x);
    if m12.abs() < 1.0 - 1e-7 {
        let yaw = atan2(2.0 * (x * z + w * y), 1.0 - 2.0 * (x * x + y * y));
        let roll = atan2(2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z));
        (yaw, asin(-m12), roll)
    } else {
        // Pitch at ±90°: yaw and roll share an axis, so roll is taken as 0.
        let yaw = atan2(-2.0 * (x * z - w * y), 1.0 - 2.0 * (y * y + z * z));
        (yaw, -m12.signum() * core::f64::consts::FRAC_PI_2, 0.0)
    }
}

/// The rotation `Ry(yaw) · Rx(pitch) · Rz(roll)`.
fn from_yxz(yaw: f64, pitch: f64, roll: f64) -> Quat {
    use concordia_script_guest::math::{cos, sin};
    let half = |a: f64| (sin(a * 0.5), cos(a * 0.5));
    let ((sy, cy), (sx, cx), (sz, cz)) = (half(yaw), half(pitch), half(roll));
    // (0, sy, 0, cy) · (sx, 0, 0, cx) · (0, 0, sz, cz), Hamilton products.
    let (x, y, z, w) = (cy * sx, sy * cx, -sy * sx, cy * cx);
    Quat::from_xyzw(
        (x * cz + y * sz) as f32,
        (y * cz - x * sz) as f32,
        (w * sz + z * cz) as f32,
        (w * cz - z * sz) as f32,
    )
}

/// `grove.pose`: applies each entity's [`Pose`], then removes it.
pub(crate) fn run(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let ids = ctx.ids().to_vec();
    let poses: Vec<Pose> = ctx.read()?;
    let mut transforms: Vec<Transform> = ctx.read()?;
    for ((id, pose), transform) in ids.into_iter().zip(&poses).zip(&mut transforms) {
        *transform = pose.apply(*transform);
        ctx.remove::<Pose>(id);
    }
    ctx.write(&transforms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::math::Vec3;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    /// Godot's `rotation` (YXZ Euler: yaw, pitch, roll) of a quaternion.
    fn euler(q: Quat) -> (f32, f32, f32) {
        let (y, x, z) = q.to_euler(concordia_core::math::EulerRot::YXZ);
        (y, x, z)
    }

    #[test]
    fn only_the_axes_godot_writes_change() {
        let rest = Transform {
            translation: Vec3::new(1.0, 2.0, 3.0),
            rotation: Quat::from_euler(concordia_core::math::EulerRot::YXZ, 0.7, 0.3, -0.2),
            scale: Vec3::new(2.0, 1.5, 0.5),
        };
        let posed = Pose {
            y: Some(0.25),
            yaw: Some(-1.2),
        }
        .apply(rest);
        assert_eq!(posed.translation, Vec3::new(1.0, 0.25, 3.0));
        assert_eq!(posed.scale, rest.scale);
        let (yaw, pitch, roll) = euler(posed.rotation);
        assert!(close(yaw, -1.2) && close(pitch, 0.3) && close(roll, -0.2));

        let yaw_only = Pose {
            y: None,
            yaw: Some(0.5),
        }
        .apply(rest);
        assert_eq!(yaw_only.translation, rest.translation);
        let (yaw, pitch, roll) = euler(yaw_only.rotation);
        assert!(close(yaw, 0.5) && close(pitch, 0.3) && close(roll, -0.2));
        assert_eq!(
            Pose::default().apply(rest),
            rest,
            "nothing set, nothing changes"
        );
    }

    #[test]
    fn an_unrotated_node_gets_exactly_the_yaw() {
        let posed = Pose {
            y: Some(0.1),
            yaw: Some(0.9),
        }
        .apply(Transform::default());
        assert_eq!(posed, Transform::yawed(Vec3::new(0.0, 0.1, 0.0), 0.9));
        let again = Pose {
            y: Some(0.1),
            yaw: Some(0.9),
        }
        .apply(posed);
        assert_eq!(again, posed, "re-posing a posed node is exact");
    }
}
