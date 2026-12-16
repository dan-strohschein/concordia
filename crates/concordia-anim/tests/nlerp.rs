//! Graph blending is Unreal's nlerp (ADR-0282 point 1, M13 13.1b): a weighted sum of local
//! transforms, quaternions sign-aligned to the running sum and normalized once, weights not
//! renormalized. Rig blending (`blend_transform`) stays slerp. Every expected value is
//! hand-computed.

use concordia_anim::{AnimError, Pose, PoseBlend, blend_transform};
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

fn pose(bone: Transform) -> Pose {
    Pose {
        bones: vec![bone],
        properties: Vec::new(),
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

#[test]
fn nlerp_blend_is_a_normalized_weighted_sum() {
    let a = tr(Vec3::X, Quat::IDENTITY, Vec3::ONE);
    let b = tr(
        Vec3::new(0.0, 2.0, 0.0),
        Quat::from_rotation_z(90f32.to_radians()),
        Vec3::splat(2.0),
    );
    let c = tr(
        Vec3::new(0.0, 0.0, 4.0),
        Quat::from_rotation_x(90f32.to_radians()),
        Vec3::new(1.0, 3.0, 1.0),
    );
    // Weights sum to 1.2 and are not renormalized.
    let mut blend = PoseBlend::new(1);
    blend.add(&pose(a), 0.5).unwrap();
    blend.add(&pose(b), 0.3).unwrap();
    blend.add(&pose(c), 0.4).unwrap();
    let out = blend.finish();
    // T = 0.5·(1,0,0) + 0.3·(0,2,0) + 0.4·(0,0,4); S = 0.5·1 + 0.3·2 + 0.4·(1,3,1).
    // R = normalize(0.5·(0,0,0,1) + 0.3·(0,0,s,s) + 0.4·(s,0,0,s)), s = √½:
    // (0.4s, 0, 0.3s, 0.5 + 0.7s) / 1.0559 = (0.2678628, 0, 0.2008971, 0.9422791).
    let want = tr(
        Vec3::new(0.5, 0.6, 1.6),
        Quat::from_xyzw(0.267_862_8, 0.0, 0.200_897_1, 0.942_279_1),
        Vec3::new(1.5, 2.3, 1.5),
    );
    assert_bone(&out.bones[0], &want);
}

#[test]
fn nlerp_aligns_signs_to_the_running_sum() {
    // The first input has weight 0, so aligning to it (not the running sum) would flip neither
    // 170° nor -170° and give the identity. Aligned to the running sum they average to 180°.
    let rest = tr(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let plus = tr(
        Vec3::ZERO,
        Quat::from_xyzw(0.0, 0.0, 85f32.to_radians().sin(), 85f32.to_radians().cos()),
        Vec3::ONE,
    );
    let minus = tr(
        Vec3::ZERO,
        Quat::from_xyzw(
            0.0,
            0.0,
            -85f32.to_radians().sin(),
            85f32.to_radians().cos(),
        ),
        Vec3::ONE,
    );
    let mut blend = PoseBlend::new(1);
    blend.add(&pose(rest), 0.0).unwrap();
    blend.add(&pose(plus), 0.5).unwrap();
    blend.add(&pose(minus), 0.5).unwrap();
    let out = blend.finish();
    let want = tr(Vec3::ZERO, Quat::from_xyzw(0.0, 0.0, 1.0, 0.0), Vec3::ONE);
    assert_bone(&out.bones[0], &want);
}

#[test]
fn nlerp_toward_is_a_two_way_sum_that_keeps_masked_out_bones() {
    let a = tr(Vec3::X, Quat::IDENTITY, Vec3::ONE);
    let b = tr(
        Vec3::Y,
        Quat::from_rotation_z(90f32.to_radians()),
        Vec3::splat(3.0),
    );
    let mut out = Pose {
        bones: vec![a, a, a],
        properties: Vec::new(),
    };
    let to = Pose {
        bones: vec![b, b, b],
        properties: Vec::new(),
    };
    out.nlerp_toward(&to, 0.5, Some(&[false, true])).unwrap();
    // Bone 0 is masked out and bone 2 is past the mask's end: both keep `a`.
    assert_bone(&out.bones[0], &a);
    assert_bone(&out.bones[2], &a);
    // Bone 1: half of each; R = normalize((0,0,0,½) + (0,0,½s,½s)) = rotZ(45°) (nlerp of two
    // rotations at ½ equals slerp).
    let want = tr(
        Vec3::new(0.5, 0.5, 0.0),
        Quat::from_rotation_z(45f32.to_radians()),
        Vec3::splat(2.0),
    );
    assert_bone(&out.bones[1], &want);
}

#[test]
fn nlerp_rejects_bad_inputs() {
    let mut blend = PoseBlend::new(2);
    assert!(matches!(
        blend.add(&Pose::default(), 1.0),
        Err(AnimError::PoseSize {
            expected: 2,
            got: 0
        })
    ));
    let two = Pose {
        bones: vec![Transform::default(); 2],
        properties: Vec::new(),
    };
    assert!(matches!(
        blend.add(&two, f32::NAN),
        Err(AnimError::Weight { .. })
    ));
    let mut out = two.clone();
    assert!(matches!(
        out.nlerp_toward(&Pose::default(), 0.5, None),
        Err(AnimError::PoseSize { .. })
    ));
}

#[test]
fn nlerp_with_no_weight_keeps_the_first_rotation_and_sums_to_zero() {
    // No weight at all: translation and scale sum to zero (weights are not renormalized); the
    // rotation has no direction, so the first input's is kept.
    let a = tr(Vec3::X, Quat::from_rotation_y(0.3), Vec3::ONE);
    let mut blend = PoseBlend::new(1);
    blend.add(&pose(a), 0.0).unwrap();
    let out = blend.finish();
    assert_bone(
        &out.bones[0],
        &tr(Vec3::ZERO, Quat::from_rotation_y(0.3), Vec3::ZERO),
    );
}

#[test]
fn rig_blend_transform_is_unchanged() {
    // `blend_transform` stays slerp: a third of the way from 0° to 120° is exactly 40°, where
    // nlerp would give normalize(⅔·(0,0,0,1) + ⅓·(0,0,sin60°,cos60°)) ≈ 35.3°.
    let a = tr(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let b = tr(
        Vec3::new(3.0, 0.0, 0.0),
        Quat::from_rotation_z(120f32.to_radians()),
        Vec3::splat(4.0),
    );
    let got = blend_transform(&a, &b, 1.0 / 3.0);
    let want = tr(
        Vec3::new(1.0, 0.0, 0.0),
        Quat::from_rotation_z(40f32.to_radians()),
        Vec3::splat(2.0),
    );
    assert_bone(&got, &want);
}

proptest::proptest! {
    /// Rotations come out unit length, and a pose blended with itself (or its negated
    /// quaternions) at weights summing to 1 is itself.
    #[test]
    fn nlerp_of_one_pose_is_that_pose(
        axis in (-1.0f32..1.0, -1.0f32..1.0, 0.1f32..1.0),
        angle in -3.1f32..3.1,
        t in proptest::array::uniform3(-10.0f32..10.0),
        w in 0.0f32..=1.0,
    ) {
        let q = Quat::from_axis_angle(Vec3::new(axis.0, axis.1, axis.2).normalize(), angle);
        let a = tr(Vec3::from(t), q, Vec3::new(1.0, 2.0, 0.5));
        let flipped = Transform { rotation: -q, ..a };
        let mut blend = PoseBlend::new(1);
        blend.add(&pose(a), 1.0 - w).unwrap();
        blend.add(&pose(flipped), w).unwrap();
        let out = blend.finish();
        proptest::prop_assert!((out.bones[0].rotation.length() - 1.0).abs() < 1e-5);
        proptest::prop_assert!(out.bones[0].rotation.dot(q).abs() > 1.0 - 1e-5);
        proptest::prop_assert!(out.bones[0].translation.abs_diff_eq(a.translation, 1e-4));
        proptest::prop_assert!(out.bones[0].scale.abs_diff_eq(a.scale, 1e-5));
    }
}

#[test]
fn nlerp_toward_weights_the_target_by_w() {
    // w = 0.2: 0.8·a + 0.2·b. T = 0.8·(1,0,0) + 0.2·(0,1,0); S = 0.8 + 0.2·3 = 1.4;
    // R = normalize(0.8·(0,0,0,1) + 0.2·(0,0,s,s)), s = √½: (0, 0, 0.1414214, 0.9414214) / 0.9519843.
    let a = tr(Vec3::X, Quat::IDENTITY, Vec3::ONE);
    let b = tr(
        Vec3::Y,
        Quat::from_rotation_z(90f32.to_radians()),
        Vec3::splat(3.0),
    );
    let mut out = pose(a);
    out.nlerp_toward(&pose(b), 0.2, None).unwrap();
    let want = tr(
        Vec3::new(0.8, 0.2, 0.0),
        Quat::from_xyzw(0.0, 0.0, 0.148_554_3, 0.988_904_3),
        Vec3::splat(1.4),
    );
    assert_bone(&out.bones[0], &want);
}

#[test]
fn a_rotation_sum_with_no_weight_keeps_the_first_inputs_rotation() {
    let first = tr(Vec3::ZERO, Quat::from_rotation_y(0.3), Vec3::ONE);
    let second = tr(Vec3::ZERO, Quat::from_rotation_x(1.2), Vec3::ONE);
    let mut blend = PoseBlend::new(1);
    blend.add(&pose(first), 0.0).unwrap();
    blend.add(&pose(second), 0.0).unwrap();
    let out = blend.finish();
    assert!(
        out.bones[0].rotation.dot(Quat::from_rotation_y(0.3)).abs() > 1.0 - EPS,
        "{}",
        out.bones[0].rotation
    );
}
