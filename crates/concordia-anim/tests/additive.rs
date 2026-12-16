//! The additive pose op (M13 13.3a; scale made multiplicative by 13.3b, ADR-0282 point 7): the
//! shot's offset from the reference pose, weighted, on top of the base. Every expected value is
//! hand-computed.

mod common;

use common::joint;
use concordia_anim::{AnimError, Pose, Skeleton};
use concordia_core::math::{Quat, Vec3};
use concordia_scene::builtin::Transform;

const EPS: f32 = 1e-5;

fn tr(translation: Vec3, rotation: Quat, scale: Vec3) -> Transform {
    Transform {
        translation,
        rotation,
        scale,
    }
}

fn assert_bone(got: &Transform, want: &Transform) {
    assert!(
        got.translation.abs_diff_eq(want.translation, EPS),
        "translation {} != {}",
        got.translation,
        want.translation
    );
    assert!(
        got.scale.abs_diff_eq(want.scale, EPS),
        "scale {} != {}",
        got.scale,
        want.scale
    );
    assert!(
        got.rotation.dot(want.rotation).abs() > 1.0 - EPS,
        "rotation {} != {}",
        got.rotation,
        want.rotation
    );
    assert!(
        (got.rotation.length() - 1.0).abs() < EPS,
        "rotation not normalized"
    );
}

/// Base: T (1, 2, 3), R 30° about Z, S (2, 3, 4).
fn base_bone() -> Transform {
    tr(
        Vec3::new(1.0, 2.0, 3.0),
        Quat::from_rotation_z(30f32.to_radians()),
        Vec3::new(2.0, 3.0, 4.0),
    )
}

/// Reference: T (0.5, 0, -1), R 90° about X, S (1, 2, 0.5).
fn reference_bone() -> Transform {
    tr(
        Vec3::new(0.5, 0.0, -1.0),
        Quat::from_rotation_x(90f32.to_radians()),
        Vec3::new(1.0, 2.0, 0.5),
    )
}

/// Shot: the reference moved by (1, 2, 2), turned 60° about its own Y, scaled by +(1, 0.5, 1).
fn shot_bone() -> Transform {
    tr(
        Vec3::new(1.5, 2.0, 1.0),
        Quat::from_rotation_x(90f32.to_radians()) * Quat::from_rotation_y(60f32.to_radians()),
        Vec3::new(2.0, 2.5, 1.5),
    )
}

fn pose(bone: Transform, bones: usize) -> Pose {
    Pose {
        bones: vec![bone; bones],
        properties: Vec::new(),
    }
}

#[test]
fn additive_adds_the_offset_from_rest() {
    let mut out = pose(base_bone(), 1);
    out.add_offset(&pose(shot_bone(), 1), &pose(reference_bone(), 1), 0.5, None)
        .unwrap();
    // T: (1, 2, 3) + 0.5 · (1, 2, 2). S (multiplicative, ADR-0282 point 7; 13.3b changed it from
    // 13.3a's difference): shot / ref = (2, 1.25, 3), so (2, 3, 4) · (1 + 0.5 · (1, 0.25, 2)) =
    // (3, 3.375, 8). R: rotZ(30°) · rotY(30°); with s = sin 15°, c = cos 15° that is
    // (x, y, z, w) = (-s², c·s, c·s, c²) = (-0.0669873, 0.25, 0.25, 0.9330127).
    let want = tr(
        Vec3::new(1.5, 3.0, 4.0),
        Quat::from_xyzw(-0.066_987_3, 0.25, 0.25, 0.933_012_7),
        Vec3::new(3.0, 3.375, 8.0),
    );
    assert_bone(&out.bones[0], &want);
}

#[test]
fn additive_at_zero_weight_is_the_base() {
    let mut out = pose(base_bone(), 2);
    out.add_offset(&pose(shot_bone(), 2), &pose(reference_bone(), 2), 0.0, None)
        .unwrap();
    for bone in &out.bones {
        assert_bone(bone, &base_bone());
    }
}

#[test]
fn additive_respects_the_mask() {
    let mut out = pose(base_bone(), 3);
    let mask = [false, true];
    out.add_offset(
        &pose(shot_bone(), 3),
        &pose(reference_bone(), 3),
        1.0,
        Some(&mask),
    )
    .unwrap();
    // Bone 0 is masked out, bone 2 is past the mask's end (out, as `blend_toward` reads it).
    assert_bone(&out.bones[0], &base_bone());
    assert_bone(&out.bones[2], &base_bone());
    // Bone 1 takes the full offset: T + (1, 2, 2), S · (2, 1.25, 3) (13.3b: multiplicative),
    // R · rotY(60°).
    let want = tr(
        Vec3::new(2.0, 4.0, 5.0),
        Quat::from_rotation_z(30f32.to_radians()) * Quat::from_rotation_y(60f32.to_radians()),
        Vec3::new(4.0, 3.75, 12.0),
    );
    assert_bone(&out.bones[1], &want);
}

#[test]
fn additive_of_the_reference_is_the_base() {
    let skeleton = Skeleton::new(vec![
        joint("hip", None, Vec3::new(0.0, 1.0, 0.0)),
        joint("arm", Some(0), Vec3::new(0.5, 0.0, 0.0)),
    ])
    .unwrap();
    let rest = skeleton.rest_pose();
    let mut out = pose(base_bone(), 2);
    out.add_offset(&rest, &rest, 0.7, None).unwrap();
    for bone in &out.bones {
        assert_bone(bone, &base_bone());
    }
}

#[test]
fn additive_refuses_poses_of_other_sizes() {
    let mut out = pose(base_bone(), 2);
    let err = out
        .add_offset(&pose(shot_bone(), 3), &pose(reference_bone(), 2), 0.5, None)
        .unwrap_err();
    assert!(
        matches!(
            err,
            AnimError::PoseSize {
                expected: 2,
                got: 3
            }
        ),
        "{err}"
    );
    let err = out
        .add_offset(&pose(shot_bone(), 2), &pose(reference_bone(), 1), 0.5, None)
        .unwrap_err();
    assert!(
        matches!(
            err,
            AnimError::PoseSize {
                expected: 2,
                got: 1
            }
        ),
        "{err}"
    );
    assert_eq!(out, pose(base_bone(), 2), "a refused call changes nothing");
}

#[test]
fn additive_refuses_a_non_finite_weight() {
    for weight in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut out = pose(base_bone(), 1);
        let err = out
            .add_offset(
                &pose(shot_bone(), 1),
                &pose(reference_bone(), 1),
                weight,
                None,
            )
            .unwrap_err();
        assert!(matches!(err, AnimError::Weight { .. }), "{err}");
        assert_eq!(out, pose(base_bone(), 1), "a refused call changes nothing");
    }
}

#[test]
fn additive_scale_is_multiplicative() {
    // ADR-0282 point 7 (Unreal): scale is base · (1 + w · (shot / ref − 1)), per component; a zero
    // reference component has no ratio, so that axis keeps the base (ratio 1).
    let scaled = |base: Vec3, shot: Vec3, reference: Vec3, w: f32| {
        let one = |s| tr(Vec3::ZERO, Quat::IDENTITY, s);
        let mut out = pose(one(base), 1);
        out.add_offset(&pose(one(shot), 1), &pose(one(reference), 1), w, None)
            .unwrap();
        out.bones[0]
    };
    let (base, shot, reference) = (
        Vec3::new(2.0, 3.0, 4.0),
        Vec3::new(6.0, 0.25, 5.0),
        Vec3::new(4.0, 0.5, 0.0),
    );
    // Ratios (1.5, 0.5, none). At w = 0.25: x 2 · 1.125 = 2.25 (a difference would give 2.5),
    // y 3 · 0.875 = 2.625 (a difference: 2.9375), z keeps 4.
    let got = scaled(base, shot, reference, 0.25);
    assert_bone(
        &got,
        &tr(Vec3::ZERO, Quat::IDENTITY, Vec3::new(2.25, 2.625, 4.0)),
    );
    // At w = 2 the offset is amplified: x 2 · 2 = 4, y 3 · 0 = 0, z still 4.
    let got = scaled(base, shot, reference, 2.0);
    assert_bone(
        &got,
        &tr(Vec3::ZERO, Quat::IDENTITY, Vec3::new(4.0, 0.0, 4.0)),
    );
    // At w = 1 the base takes the whole ratio: (3, 1.5, 4).
    let got = scaled(base, shot, reference, 1.0);
    assert_bone(
        &got,
        &tr(Vec3::ZERO, Quat::IDENTITY, Vec3::new(3.0, 1.5, 4.0)),
    );
    assert!(
        got.scale.is_finite(),
        "a zero reference never divides by zero"
    );
}
