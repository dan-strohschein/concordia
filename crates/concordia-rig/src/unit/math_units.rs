//! Math units (12.2): pure arithmetic over numbers, vectors, rotations and transforms. Each
//! gives one `result`; operands of an unexpected kind give the first operand unchanged (the
//! validator rules them out). Degenerate inputs have defined results, never NaN.

use concordia_anim::{blend_transform, matrix_transform, transform_matrix};
use concordia_core::math::{Quat, Vec3};
use concordia_scene::builtin::Transform;

use crate::format::{EulerOrder, Value};
use crate::program::values::{clamp, inverse};
use crate::program::{Operand, Register, RigFrame};
use crate::unit::rig_unit::{give, pin};
use crate::unit::{RigUnit, UnitDescriptor};

/// Declares a math unit with no settings, whose result is `$body` over the frame and its pins.
macro_rules! math_unit {
    ($(#[$doc:meta] $name:ident => |$f:ident, $i:ident| $body:expr;)*) => {$(
        #[$doc]
        pub(crate) struct $name {
            pub(crate) desc: &'static UnitDescriptor,
        }

        impl RigUnit for $name {
            fn descriptor(&self) -> &UnitDescriptor {
                self.desc
            }

            fn evaluate(&self, $i: &[Operand], outputs: &[Register], $f: &mut RigFrame) {
                let result = $body;
                give($f, outputs, result);
            }
        }
    )*};
}

math_unit! {
    /// `Add`: `a + b`.
    Add => |f, i| add(value(f, i, 0), value(f, i, 1));
    /// `Sub`: `a − b`.
    Sub => |f, i| sub(value(f, i, 0), value(f, i, 1));
    /// `Mul`: product, component-wise product, rotation or transform composition.
    Mul => |f, i| mul(value(f, i, 0), value(f, i, 1));
    /// `Lerp`: `a` toward `b` by `t` (slerp for rotations).
    Lerp => |f, i| {
        let t = f.f32(pin(i, 2));
        lerp(value(f, i, 0), value(f, i, 1), t)
    };
    /// `Clamp`: per component.
    Clamp => |f, i| clamp(value(f, i, 0), value(f, i, 1), value(f, i, 2));
    /// `Normalize`: unit length, zero stays zero.
    Normalize => |f, i| Value::Vec3(f.vec3(pin(i, 0)).normalize_or_zero());
    /// `Cross`: `a × b`.
    Cross => |f, i| Value::Vec3(f.vec3(pin(i, 0)).cross(f.vec3(pin(i, 1))));
    /// `Dot`: `a · b`.
    Dot => |f, i| Value::F32(f.vec3(pin(i, 0)).dot(f.vec3(pin(i, 1))));
    /// `QuatFromAxisAngle`: a rotation about an axis (a zero axis gives the identity).
    QuatFromAxisAngle => |f, i| {
        let axis = f.vec3(pin(i, 0));
        let degrees = f.f32(pin(i, 1));
        Value::Rotation(axis_angle(axis, degrees))
    };
    /// `BlendTransforms`: lerp, slerp, lerp by a weight in 0..=1.
    BlendTransforms => |f, i| {
        let (a, b) = (f.transform(pin(i, 0)), f.transform(pin(i, 1)));
        let w = f.f32(pin(i, 2));
        Value::Transform(blend_transform(&a, &b, unit_weight(w)))
    };
    /// `Compose`: `parent × child`.
    Compose => |f, i| {
        let (parent, child) = (f.transform(pin(i, 0)), f.transform(pin(i, 1)));
        Value::Transform(compose(&parent, &child))
    };
    /// `Inverse`: the inverse transform (identity when it has none).
    Inverse => |f, i| Value::Transform(invert(&f.transform(pin(i, 0))));
    /// `ProjectOnPlane`: the component along the normal removed (a zero normal changes nothing).
    ProjectOnPlane => |f, i| Value::Vec3(project_on_plane(f.vec3(pin(i, 0)), f.vec3(pin(i, 1))));
}

/// `Remap`: a number mapped linearly from one range to another, optionally clamped.
pub(crate) struct Remap {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) clamp: bool,
}

impl RigUnit for Remap {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], outputs: &[Register], frame: &mut RigFrame) {
        let [v, from_min, from_max, to_min, to_max] =
            [0, 1, 2, 3, 4].map(|k| frame.f32(pin(inputs, k)));
        let span = from_max - from_min;
        let t = if span == 0.0 {
            0.0
        } else {
            (v - from_min) / span
        };
        let mut r = to_min + (to_max - to_min) * t;
        if self.clamp {
            r = r.max(to_min.min(to_max)).min(to_min.max(to_max));
        }
        give(frame, outputs, Value::F32(r));
    }
}

/// `QuatFromEuler`: Euler angles in degrees, applied about the fixed axes in `order`.
pub(crate) struct QuatFromEuler {
    pub(crate) desc: &'static UnitDescriptor,
    pub(crate) order: EulerOrder,
}

impl RigUnit for QuatFromEuler {
    fn descriptor(&self) -> &UnitDescriptor {
        self.desc
    }

    fn evaluate(&self, inputs: &[Operand], outputs: &[Register], frame: &mut RigFrame) {
        let degrees = frame.vec3(pin(inputs, 0));
        give(frame, outputs, Value::Rotation(euler(degrees, self.order)));
    }
}

fn value(frame: &mut RigFrame, inputs: &[Operand], k: usize) -> Value {
    frame.value(pin(inputs, k)).unwrap_or(Value::F32(0.0))
}

fn add(a: Value, b: Value) -> Value {
    match (a, b) {
        (Value::F32(x), Value::F32(y)) => Value::F32(x + y),
        (Value::Vec3(x), Value::Vec3(y)) => Value::Vec3(x + y),
        (a, _) => a,
    }
}

fn sub(a: Value, b: Value) -> Value {
    match (a, b) {
        (Value::F32(x), Value::F32(y)) => Value::F32(x - y),
        (Value::Vec3(x), Value::Vec3(y)) => Value::Vec3(x - y),
        (a, _) => a,
    }
}

fn mul(a: Value, b: Value) -> Value {
    match (a, b) {
        (Value::F32(x), Value::F32(y)) => Value::F32(x * y),
        (Value::Vec3(x), Value::Vec3(y)) => Value::Vec3(x * y),
        (Value::Rotation(x), Value::Rotation(y)) => Value::Rotation(x * y),
        (Value::Transform(x), Value::Transform(y)) => Value::Transform(compose(&x, &y)),
        (a, _) => a,
    }
}

pub(crate) fn lerp(a: Value, b: Value, t: f32) -> Value {
    match (a, b) {
        (Value::F32(x), Value::F32(y)) => Value::F32(x + (y - x) * t),
        (Value::Vec3(x), Value::Vec3(y)) => Value::Vec3(x.lerp(y, t)),
        (Value::Rotation(x), Value::Rotation(y)) => Value::Rotation(x.slerp(y, t)),
        (Value::Transform(x), Value::Transform(y)) => Value::Transform(blend_transform(&x, &y, t)),
        (a, _) => a,
    }
}

fn unit_weight(w: f32) -> f32 {
    if w > 0.0 { w.min(1.0) } else { 0.0 }
}

fn axis_angle(axis: Vec3, degrees: f32) -> Quat {
    let axis = axis.normalize_or_zero();
    if axis == Vec3::ZERO {
        Quat::IDENTITY
    } else {
        Quat::from_axis_angle(axis, degrees.to_radians())
    }
}

/// `degrees` (about x, y and z) applied about the fixed axes, the order's first letter first.
pub(crate) fn euler(degrees: Vec3, order: EulerOrder) -> Quat {
    let (x, y, z) = (
        Quat::from_rotation_x(degrees.x.to_radians()),
        Quat::from_rotation_y(degrees.y.to_radians()),
        Quat::from_rotation_z(degrees.z.to_radians()),
    );
    match order {
        EulerOrder::Xyz => z * y * x,
        EulerOrder::Xzy => y * z * x,
        EulerOrder::Yxz => z * x * y,
        EulerOrder::Yzx => x * z * y,
        EulerOrder::Zxy => y * x * z,
        EulerOrder::Zyx => x * y * z,
    }
}

fn compose(parent: &Transform, child: &Transform) -> Transform {
    matrix_transform(transform_matrix(parent) * transform_matrix(child))
}

fn invert(t: &Transform) -> Transform {
    inverse(transform_matrix(t)).map_or_else(Transform::default, matrix_transform)
}

fn project_on_plane(v: Vec3, normal: Vec3) -> Vec3 {
    let nn = normal.length_squared();
    if nn > 0.0 && nn.is_finite() {
        v - normal * (v.dot(normal) / nn)
    } else {
        v
    }
}
