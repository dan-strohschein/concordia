//! A small posed skeleton for the compiler and evaluator tests (12.2), with rigs written over it.
//!
//! ```text
//! root ─┬─ spine (0,1,0), 90° about z ── arm (offset (0,0,0.5); (1,0,0)) ── hand (0.5,0,0) ── finger (0.1,0,0)
//!       └─ leg (0,-1,0)
//! ```

use concordia_anim::{Joint, Pose, Skeleton};
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_rig::format::Value;
use concordia_rig::{Rig, read_rig};
use concordia_scene::builtin::Transform;

/// Bone indices of [`skeleton`].
pub const ROOT: usize = 0;
pub const SPINE: usize = 1;
pub const ARM: usize = 2;
pub const HAND: usize = 3;
pub const FINGER: usize = 4;
pub const LEG: usize = 5;

fn joint(name: &str, parent: Option<usize>, offset: Mat4, rest: Transform) -> Joint {
    Joint {
        name: name.into(),
        parent,
        offset,
        rest,
        inverse_bind: Mat4::IDENTITY,
    }
}

/// A transform with no rotation or scale.
pub fn at(x: f32, y: f32, z: f32) -> Transform {
    Transform {
        translation: Vec3::new(x, y, z),
        ..Transform::default()
    }
}

/// A quarter turn about +z, in degrees given.
pub fn about_z(degrees: f32) -> Quat {
    Quat::from_rotation_z(degrees.to_radians())
}

/// The test skeleton (see the module docs).
pub fn skeleton() -> Skeleton {
    skeleton_named(["root", "spine", "arm", "hand", "finger", "leg"])
}

/// The test skeleton with its bones renamed.
pub fn skeleton_named(names: [&str; 6]) -> Skeleton {
    let spine = Transform {
        rotation: about_z(90.0),
        ..at(0.0, 1.0, 0.0)
    };
    Skeleton::new(vec![
        joint(names[0], None, Mat4::IDENTITY, Transform::default()),
        joint(names[1], Some(ROOT), Mat4::IDENTITY, spine),
        joint(
            names[2],
            Some(SPINE),
            Mat4::from_translation(Vec3::new(0.0, 0.0, 0.5)),
            at(1.0, 0.0, 0.0),
        ),
        joint(names[3], Some(ARM), Mat4::IDENTITY, at(0.5, 0.0, 0.0)),
        joint(names[4], Some(HAND), Mat4::IDENTITY, at(0.1, 0.0, 0.0)),
        joint(names[5], Some(ROOT), Mat4::IDENTITY, at(0.0, -1.0, 0.0)),
    ])
    .expect("a valid skeleton")
}

/// A rig over the test skeleton: `body` holds its `params`, `controls`, `units` and events.
pub fn rig(body: &str) -> Rig {
    read_rig(&rig_text(body)).unwrap_or_else(|e| panic!("{e:#?}"))
}

/// The `.rig.ron` text of [`rig`].
pub fn rig_text(body: &str) -> String {
    format!(
        "Rig(version: 1, skeleton: \"asset:0193d1a0-0000-7000-8000-000000000001#skin/0\", {body})"
    )
}

/// A transform literal in `.rig.ron`.
pub fn lit(t: &Transform) -> String {
    let (p, q, s) = (t.translation, t.rotation, t.scale);
    format!(
        "Lit(Transform((translation: ({:?}, {:?}, {:?}), rotation: ({:?}, {:?}, {:?}, {:?}), scale: ({:?}, {:?}, {:?}))))",
        p.x, p.y, p.z, q.x, q.y, q.z, q.w, s.x, s.y, s.z
    )
}

/// A transform's bits, for exact comparisons.
pub fn bits(t: &Transform) -> [u32; 10] {
    let (p, q, s) = (t.translation, t.rotation, t.scale);
    [p.x, p.y, p.z, q.x, q.y, q.z, q.w, s.x, s.y, s.z].map(f32::to_bits)
}

/// A pose's bits.
pub fn pose_bits(pose: &Pose) -> Vec<[u32; 10]> {
    pose.bones.iter().map(bits).collect()
}

/// A control value as a transform (panics on another kind).
pub fn as_transform(v: Option<Value>) -> Transform {
    match v {
        Some(Value::Transform(t)) => t,
        other => panic!("expected a transform, got {other:?}"),
    }
}

/// Whether two transforms agree within `eps` (rotations up to sign).
pub fn close(a: &Transform, b: &Transform, eps: f32) -> bool {
    a.translation.abs_diff_eq(b.translation, eps)
        && a.scale.abs_diff_eq(b.scale, eps)
        && a.rotation.dot(b.rotation).abs() >= 1.0 - eps
}

/// Two bones whose transforms don't commute: `base` at (0, 1, 0) turned 90° about z, and `tip`
/// below it with joint offset (1, 0, 0) and rest (0.5, 0, 0) turned 90° about z.
pub fn bent_skeleton() -> Skeleton {
    Skeleton::new(vec![
        joint(
            "base",
            None,
            Mat4::IDENTITY,
            Transform {
                rotation: about_z(90.0),
                ..at(0.0, 1.0, 0.0)
            },
        ),
        joint(
            "tip",
            Some(0),
            Mat4::from_translation(Vec3::X),
            Transform {
                rotation: about_z(90.0),
                ..at(0.5, 0.0, 0.0)
            },
        ),
    ])
    .expect("a valid skeleton")
}
