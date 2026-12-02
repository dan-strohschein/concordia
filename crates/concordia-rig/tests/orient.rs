//! Orientation solvers (12.4a): aim, look-at, swing-twist limits, distribution and constraint math.

use concordia_core::math::{Quat, Vec3};
use concordia_rig::solve::orient::{
    ConstraintKind, Degenerate, LookAtReport, OrientError, aim, constrain, constraint_offset,
    distribute_rotation, limit_rotation, look_at, swing_twist,
};
use concordia_scene::builtin::Transform;
use proptest::prelude::*;

/// Angle in radians between two directions (stable near zero).
fn angle_between(a: Vec3, b: Vec3) -> f32 {
    a.cross(b).length().atan2(a.dot(b))
}

/// Angle in radians between two rotations (sign-independent, stable near zero).
fn quat_distance(a: Quat, b: Quat) -> f32 {
    let d = a.conjugate() * b;
    2.0 * d.xyz().length().atan2(d.w.abs())
}

fn q(v: [f64; 4]) -> Quat {
    Quat::from_xyzw(v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32)
}

fn v3(v: [f64; 3]) -> Vec3 {
    Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32)
}

fn is_unit(q: Quat) -> bool {
    q.is_finite() && (q.length() - 1.0).abs() < 1e-3
}

#[test]
fn aim_points_the_axis_at_the_target() {
    let cases = [
        (
            Quat::IDENTITY,
            Vec3::ZERO,
            Vec3::new(3.0, 1.0, -2.0),
            Vec3::X,
            Vec3::Y,
        ),
        (
            Quat::from_rotation_z(1.2),
            Vec3::new(1.0, 2.0, 3.0),
            Vec3::new(-4.0, 0.5, 7.0),
            Vec3::Z,
            Vec3::Y,
        ),
        (
            Quat::from_axis_angle(Vec3::new(1.0, 1.0, 0.0).normalize(), 2.5),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(-1.0, -10.0, 0.0),
            Vec3::new(0.0, 0.0, -1.0),
            Vec3::X,
        ),
        // The target straight behind the aim axis (antiparallel arc).
        (
            Quat::IDENTITY,
            Vec3::ZERO,
            Vec3::new(-5.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Z,
        ),
        // A non-unit, oblique aim axis.
        (
            Quat::IDENTITY,
            Vec3::new(0.5, 0.5, 0.5),
            Vec3::new(0.5, 9.0, 2.0),
            Vec3::new(2.0, -1.0, 0.5),
            Vec3::new(0.0, 1.0, 2.0),
        ),
    ];
    for (rotation, position, target, aim_axis, up_axis) in cases {
        let up_target = position + Vec3::new(0.3, 4.0, 0.7);
        let aimed = aim(rotation, position, target, aim_axis, up_axis, up_target).unwrap();
        let pointing = aimed.rotation * aim_axis.normalize();
        let error = angle_between(pointing, target - position);
        assert!(error <= 1e-5, "aim error {error} rad for target {target}");
        assert!(is_unit(aimed.rotation));
    }
}

#[test]
fn aim_up_axis_resolves_the_roll() {
    let position = Vec3::new(1.0, 0.0, 0.0);
    let target = Vec3::new(1.0, 0.0, 10.0);
    for up in [Vec3::Y, Vec3::X, Vec3::new(-1.0, 1.0, 0.3)] {
        let up_target = position + up;
        let aimed = aim(
            Quat::IDENTITY,
            position,
            target,
            Vec3::Z,
            Vec3::Y,
            up_target,
        )
        .unwrap();
        assert_eq!(aimed.degenerate, None);
        let dir = (target - position).normalize();
        let up_perp = (up - dir * up.dot(dir)).normalize();
        let got_up = aimed.rotation * Vec3::Y;
        let roll_error = angle_between(got_up, up_perp);
        assert!(
            roll_error <= 1e-5,
            "roll error {roll_error} rad for up {up}"
        );
        assert!(angle_between(aimed.rotation * Vec3::Z, dir) <= 1e-5);
    }
    // An up target on the aim line can't set the roll: the shortest arc from the current rotation.
    let current = Quat::from_rotation_z(0.4);
    let aimed = aim(
        current,
        position,
        target,
        Vec3::Z,
        Vec3::Y,
        position + Vec3::Z * 3.0,
    )
    .unwrap();
    assert_eq!(aimed.degenerate, Some(Degenerate::UpAlongAim));
    assert!(angle_between(aimed.rotation * Vec3::Z, Vec3::Z) <= 1e-5);
    assert!(quat_distance(aimed.rotation, current) <= 1e-5);
    // Parallel local axes are a configuration error.
    assert_eq!(
        aim(
            Quat::IDENTITY,
            position,
            target,
            Vec3::Z,
            Vec3::Z * -2.0,
            Vec3::Y
        ),
        Err(OrientError::ParallelAxes)
    );
}

#[test]
fn look_at_distributes_rotation_by_weights() {
    // Three bones aiming +X; the target is +Z, a 90° turn about -Y, split 1:1:2.
    let mut chain = [Quat::IDENTITY; 3];
    let end = Vec3::new(0.0, 1.5, 0.0);
    let target = end + Vec3::new(0.0, 0.0, 5.0);
    let report = look_at(
        &mut chain,
        end,
        &[1.0, 1.0, 2.0],
        target,
        Vec3::X,
        Vec3::Y,
        180.0,
    )
    .unwrap();
    assert!(!report.clamped);
    assert_eq!(report.degenerate, None);
    let expected = [22.5f32, 45.0, 90.0];
    for (bone, deg) in chain.iter().zip(expected) {
        let got = quat_distance(*bone, Quat::IDENTITY).to_degrees();
        assert!((got - deg).abs() < 1e-3, "cumulative turn {got}° vs {deg}°");
        let axis = bone.to_axis_angle().0;
        assert!(
            angle_between(axis, -Vec3::Y) < 1e-4,
            "turns about -Y, got {axis}"
        );
    }
    assert!(angle_between(chain[2] * Vec3::X, Vec3::Z) <= 1e-5);
    // Each bone's own share is weight / sum of the whole turn.
    let shares = [
        chain[0],
        chain[0].inverse() * chain[1],
        chain[1].inverse() * chain[2],
    ];
    for (share, w) in shares.iter().zip([0.25f32, 0.25, 0.5]) {
        let got = quat_distance(*share, Quat::IDENTITY);
        assert!((got - w * std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    }
    // Weights must be finite, non-negative, and sum above zero; one per bone.
    let mut chain = [Quat::IDENTITY; 2];
    for weights in [&[1.0, -0.5][..], &[0.0, 0.0], &[f32::NAN, 1.0], &[1.0]] {
        assert!(look_at(&mut chain, end, weights, target, Vec3::X, Vec3::Y, 90.0).is_err());
        assert_eq!(
            chain,
            [Quat::IDENTITY; 2],
            "an error leaves the chain untouched"
        );
    }
}

#[test]
fn look_at_clamps_to_the_cone_limit() {
    let start = Quat::from_rotation_y(0.3);
    let mut chain = [start];
    let end = Vec3::ZERO;
    let aim_now = start * Vec3::X;
    // A target 90° from the current aim, around the up axis.
    let target = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2) * aim_now * 4.0;
    let report = look_at(&mut chain, end, &[1.0], target, Vec3::X, Vec3::Y, 30.0).unwrap();
    assert!(report.clamped);
    let aim_after = chain[0] * Vec3::X;
    let turned = angle_between(aim_now, aim_after).to_degrees();
    assert!((turned - 30.0).abs() < 1e-3, "turned {turned}°");
    // Toward the target, in the plane of the old aim and the target.
    let normal = aim_now.cross(target).normalize();
    assert!(aim_after.dot(normal).abs() < 1e-5);
    assert!(angle_between(aim_after, target) < angle_between(aim_now, target));
    // Inside the cone, the aim reaches the target.
    let mut chain = [start];
    let near = Quat::from_rotation_y(0.2) * aim_now * 4.0;
    let report = look_at(&mut chain, end, &[1.0], near, Vec3::X, Vec3::Y, 30.0).unwrap();
    assert!(!report.clamped);
    assert!(angle_between(chain[0] * Vec3::X, near) <= 1e-5);
    // A zero cone holds the aim.
    let mut chain = [start];
    look_at(&mut chain, end, &[1.0], target, Vec3::X, Vec3::Y, 0.0).unwrap();
    assert!(angle_between(chain[0] * Vec3::X, aim_now) <= 1e-5);
}

/// One row printed by `orient_reference.py` (independent float64 Python).
struct Reference {
    name: &'static str,
    q: [f64; 4],
    axis: [f64; 3],
    swing_deg: f32,
    twist_deg: f32,
    swing: [f64; 4],
    twist: [f64; 4],
    limited: [f64; 4],
}

#[allow(
    clippy::approx_constant,
    reason = "values printed by orient_reference.py"
)]
const REFERENCE: &[Reference] = &[
    Reference {
        name: "pure_twist_clamped",
        q: [0.000000000, 0.422618262, 0.000000000, 0.906307787],
        axis: [0.000000000, 1.000000000, 0.000000000],
        swing_deg: 30.0,
        twist_deg: 40.0,
        swing: [0.000000000, 0.000000000, 0.000000000, 1.000000000],
        twist: [0.000000000, 0.422618262, 0.000000000, 0.906307787],
        limited: [0.000000000, 0.342020143, 0.000000000, 0.939692621],
    },
    Reference {
        name: "pure_swing_clamped",
        q: [0.573576436, 0.000000000, 0.000000000, 0.819152044],
        axis: [0.000000000, 1.000000000, 0.000000000],
        swing_deg: 45.0,
        twist_deg: 30.0,
        swing: [0.573576436, 0.000000000, 0.000000000, 0.819152044],
        twist: [-0.000000000, 0.000000000, 0.000000000, 1.000000000],
        limited: [0.382683432, 0.000000000, 0.000000000, 0.923879533],
    },
    Reference {
        name: "compound_both_clamped",
        q: [0.204733989, 0.409467978, 0.614201968, 0.642787610],
        axis: [0.000000000, 1.000000000, 0.000000000],
        swing_deg: 60.0,
        twist_deg: 20.0,
        swing: [0.502666520, -0.000000000, 0.408027490, 0.762128556],
        twist: [0.000000000, 0.537268910, -0.000000000, 0.843411002],
        limited: [0.327587122, 0.150383733, 0.377738902, 0.852868532],
    },
    Reference {
        name: "oblique_axis",
        q: [-0.298441817, 0.795844846, 0.497403029, 0.173648178],
        axis: [0.707106781, 0.707106781, 0.000000000],
        swing_deg: 90.0,
        twist_deg: 90.0,
        swing: [0.073153812, -0.073153812, 0.914023229, 0.392248105],
        twist: [0.634041340, 0.634041340, 0.000000000, 0.442699851],
        limited: [0.042006770, 0.665100011, 0.553061847, 0.500000000],
    },
    Reference {
        name: "inside_the_limits",
        q: [0.046678568, 0.023339284, -0.210053554, 0.976296007],
        axis: [0.000000000, 0.000000000, 1.000000000],
        swing_deg: 45.0,
        twist_deg: 45.0,
        swing: [0.050543476, 0.012998764, -0.000000000, 0.998637266],
        twist: [0.000000000, 0.000000000, -0.210340192, 0.977628254],
        limited: [0.046678568, 0.023339284, -0.210053554, 0.976296007],
    },
    Reference {
        name: "negative_twist",
        q: [-0.620885153, -0.166365675, 0.198266891, 0.739942112],
        axis: [1.000000000, 0.000000000, 0.000000000],
        swing_deg: 20.0,
        twist_deg: 45.0,
        swing: [-0.000000000, 0.000000000, 0.258819045, 0.965925826],
        twist: [-0.642787610, 0.000000000, 0.000000000, 0.766044443],
        limited: [-0.376869611, -0.066452281, 0.160429997, 0.909843726],
    },
];

#[test]
fn swing_twist_limit_matches_reference_decomposition() {
    for r in REFERENCE {
        let (swing, twist) = swing_twist(q(r.q), v3(r.axis)).unwrap();
        assert!(
            quat_distance(swing, q(r.swing)) < 1e-5,
            "{}: swing {swing}",
            r.name
        );
        assert!(
            quat_distance(twist, q(r.twist)) < 1e-5,
            "{}: twist {twist}",
            r.name
        );
        let limited = limit_rotation(q(r.q), v3(r.axis), r.swing_deg, r.twist_deg).unwrap();
        assert!(
            quat_distance(limited.rotation, q(r.limited)) < 1e-5,
            "{}: limited {}",
            r.name,
            limited.rotation
        );
        assert_eq!(limited.clamped, r.name != "inside_the_limits", "{}", r.name);
    }
}

#[test]
fn distribute_rotation_splits_a_rotation_into_weighted_shares() {
    let rotation = Quat::from_axis_angle(Vec3::new(1.0, 2.0, -1.0).normalize(), 1.2);
    let mut out = [Quat::IDENTITY; 4];
    distribute_rotation(rotation, &[1.0, 0.0, 2.0, 1.0], &mut out).unwrap();
    let composed = out.iter().fold(Quat::IDENTITY, |acc, s| acc * *s);
    assert!(quat_distance(composed, rotation) < 1e-5);
    assert!((quat_distance(out[2], Quat::IDENTITY) - 0.6).abs() < 1e-5);
    assert_eq!(out[1], Quat::IDENTITY);
    let mut short = [Quat::IDENTITY; 2];
    assert!(matches!(
        distribute_rotation(rotation, &[1.0], &mut short),
        Err(OrientError::WeightCount {
            weights: 1,
            bones: 2
        })
    ));
}

#[test]
fn constraint_maintain_offset_keeps_the_initial_offset() {
    let driven = Transform {
        translation: Vec3::new(1.0, 2.0, 3.0),
        rotation: Quat::from_rotation_x(0.7),
        scale: Vec3::splat(1.5),
    };
    let driver = Transform {
        translation: Vec3::new(-2.0, 0.5, 1.0),
        rotation: Quat::from_rotation_y(-0.4),
        scale: Vec3::splat(2.0),
    };
    for kind in [
        ConstraintKind::Parent,
        ConstraintKind::Position,
        ConstraintKind::Rotation,
        ConstraintKind::Scale,
    ] {
        let offset = constraint_offset(kind, &driven, &driver).unwrap();
        // At the moment the offset is taken, the constraint changes nothing.
        let held = constrain(kind, &driven, &driver, Some(&offset), 1.0).unwrap();
        assert!(
            held.translation.distance(driven.translation) < 1e-5,
            "{kind:?}"
        );
        assert!(
            quat_distance(held.rotation, driven.rotation) < 1e-5,
            "{kind:?}"
        );
        assert!(held.scale.distance(driven.scale) < 1e-5, "{kind:?}");
    }
    // The parent constraint follows the driver as if parented.
    let offset = constraint_offset(ConstraintKind::Parent, &driven, &driver).unwrap();
    let moved = Transform {
        translation: driver.translation + Vec3::X,
        rotation: Quat::from_rotation_z(0.5) * driver.rotation,
        ..driver
    };
    let followed = constrain(ConstraintKind::Parent, &driven, &moved, Some(&offset), 1.0).unwrap();
    let local = driver.rotation.inverse() * (driven.translation - driver.translation) / 2.0;
    let expected = moved.translation + moved.rotation * (local * 2.0);
    assert!(followed.translation.distance(expected) < 1e-4);
}

#[test]
fn constraint_weight_blends_translation_linearly_and_rotation_by_slerp() {
    let driven = Transform::default();
    let driver = Transform {
        translation: Vec3::new(4.0, 0.0, -2.0),
        rotation: Quat::from_rotation_y(1.0),
        scale: Vec3::splat(3.0),
    };
    let half = constrain(ConstraintKind::Parent, &driven, &driver, None, 0.25).unwrap();
    assert!(half.translation.distance(Vec3::new(1.0, 0.0, -0.5)) < 1e-6);
    assert!(quat_distance(half.rotation, Quat::from_rotation_y(0.25)) < 1e-5);
    assert!(half.scale.distance(Vec3::splat(1.5)) < 1e-6);
    // A position constraint moves only the translation.
    let pos = constrain(ConstraintKind::Position, &driven, &driver, None, 0.5).unwrap();
    assert_eq!(pos.rotation, driven.rotation);
    assert_eq!(pos.scale, driven.scale);
    assert!(pos.translation.distance(Vec3::new(2.0, 0.0, -1.0)) < 1e-6);
    for weight in [-0.1, 1.5, f32::NAN] {
        assert!(constrain(ConstraintKind::Parent, &driven, &driver, None, weight).is_err());
    }
}

fn unit_quat() -> impl Strategy<Value = Quat> {
    (
        -1.0f32..1.0,
        -1.0f32..1.0,
        -1.0f32..1.0,
        -std::f32::consts::PI..std::f32::consts::PI,
    )
        .prop_filter("a non-zero axis", |(x, y, z, _)| {
            Vec3::new(*x, *y, *z).length() > 1e-3
        })
        .prop_map(|(x, y, z, a)| Quat::from_axis_angle(Vec3::new(x, y, z).normalize(), a))
}

fn axis() -> impl Strategy<Value = Vec3> {
    (-2.0f32..2.0, -2.0f32..2.0, -2.0f32..2.0)
        .prop_map(|(x, y, z)| Vec3::new(x, y, z))
        .prop_filter("a non-zero axis", |v| v.length() > 1e-3)
}

/// Any f32, weighted toward the values that break naive maths.
fn nasty() -> impl Strategy<Value = f32> {
    prop_oneof![
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
        Just(0.0),
        Just(-0.0),
        Just(1e-30),
        Just(1e30),
        Just(f32::MAX),
        Just(f32::MIN_POSITIVE),
        -10.0f32..10.0,
        any::<f32>(),
    ]
}

fn nasty_vec3() -> impl Strategy<Value = Vec3> {
    (nasty(), nasty(), nasty()).prop_map(|(x, y, z)| Vec3::new(x, y, z))
}

fn nasty_quat() -> impl Strategy<Value = Quat> {
    prop_oneof![
        unit_quat(),
        (nasty(), nasty(), nasty(), nasty()).prop_map(|(x, y, z, w)| Quat::from_xyzw(x, y, z, w)),
    ]
}

proptest! {
    #[test]
    fn swing_twist_recomposes_to_the_input(q in unit_quat(), axis in axis()) {
        let (swing, twist) = swing_twist(q, axis).unwrap();
        prop_assert!(quat_distance(swing * twist, q) < 1e-4, "swing {swing} twist {twist} q {q}");
        let a = axis.normalize();
        // The twist turns about the axis; the swing about a line perpendicular to it.
        prop_assert!(twist.xyz().cross(a).length() < 1e-4);
        prop_assert!(swing.xyz().dot(a).abs() < 1e-4);
    }

    #[test]
    fn orientation_degenerate_inputs_never_produce_nan(
        rotation in nasty_quat(),
        position in nasty_vec3(),
        target in nasty_vec3(),
        aim_axis in nasty_vec3(),
        up_axis in nasty_vec3(),
        up_target in nasty_vec3(),
        weights in proptest::collection::vec(nasty(), 1..4),
        limit in nasty(),
    ) {
        if let Ok(aimed) = aim(rotation, position, target, aim_axis, up_axis, up_target) {
            prop_assert!(is_unit(aimed.rotation), "aim gave {}", aimed.rotation);
        }
        let mut chain = vec![rotation; weights.len()];
        if look_at(&mut chain, position, &weights, target, aim_axis, up_axis, limit).is_ok() {
            prop_assert!(chain.iter().all(|q| is_unit(*q)), "look_at gave {chain:?}");
        }
        if let Ok((swing, twist)) = swing_twist(rotation, aim_axis) {
            prop_assert!(is_unit(swing) && is_unit(twist), "swing {swing} twist {twist}");
        }
        if let Ok(limited) = limit_rotation(rotation, aim_axis, limit, limit) {
            prop_assert!(is_unit(limited.rotation), "limit gave {}", limited.rotation);
        }
        let mut out = vec![Quat::IDENTITY; weights.len()];
        if distribute_rotation(rotation, &weights, &mut out).is_ok() {
            prop_assert!(out.iter().all(|q| is_unit(*q)), "distribute gave {out:?}");
        }
        let driven = Transform { translation: position, rotation, scale: up_axis };
        let driver = Transform { translation: target, rotation, scale: aim_axis };
        for kind in [ConstraintKind::Parent, ConstraintKind::Position, ConstraintKind::Rotation, ConstraintKind::Scale] {
            let offset = constraint_offset(kind, &driven, &driver).ok();
            if let Ok(t) = constrain(kind, &driven, &driver, offset.as_ref(), limit) {
                prop_assert!(t.translation.is_finite() && t.scale.is_finite() && is_unit(t.rotation), "{kind:?} gave {t:?}");
            }
        }
    }
}

#[test]
fn aim_rolls_with_an_up_target_close_to_the_aim_line() {
    // The up direction is 0.1 rad off the aim: still enough to set the roll.
    let target = Vec3::new(0.0, 0.0, 10.0);
    let up = Vec3::new(0.0, 0.1f32.sin(), 0.1f32.cos());
    let aimed = aim(Quat::IDENTITY, Vec3::ZERO, target, Vec3::Z, Vec3::X, up).unwrap();
    assert_eq!(aimed.degenerate, None);
    assert!(angle_between(aimed.rotation * Vec3::X, Vec3::Y) <= 1e-4);
}

#[test]
fn aim_fallback_turns_the_current_rotation_by_the_shortest_arc() {
    let current = Quat::from_rotation_x(0.5) * Quat::from_rotation_z(0.4);
    let position = Vec3::new(1.0, -1.0, 2.0);
    let dir = Vec3::new(1.0, 2.0, -0.5).normalize();
    let target = position + dir * 3.0;
    let aimed = aim(current, position, target, Vec3::Z, Vec3::Y, target + dir).unwrap();
    assert_eq!(aimed.degenerate, Some(Degenerate::UpAlongAim));
    assert!(angle_between(aimed.rotation * Vec3::Z, dir) <= 1e-5);
    // The turn is the shortest arc, applied in the outer space: its axis is perpendicular to both aims.
    let turn = aimed.rotation * current.inverse();
    let axis = turn.to_axis_angle().0;
    assert!(axis.dot(current * Vec3::Z).abs() < 1e-4 && axis.dot(dir).abs() < 1e-4);
}

#[test]
fn aim_handles_huge_finite_offsets() {
    let target = Vec3::new(1e30, 2e30, 0.0);
    let aimed = aim(
        Quat::IDENTITY,
        Vec3::ZERO,
        target,
        Vec3::X,
        Vec3::Z,
        Vec3::new(0.0, 0.0, 1e30),
    )
    .unwrap();
    assert_eq!(aimed.degenerate, None);
    assert!(angle_between(aimed.rotation * Vec3::X, target / 1e30) <= 1e-5);
}

#[test]
fn look_at_turns_each_bone_of_an_asymmetric_chain_by_its_share() {
    let r0 = Quat::from_axis_angle(Vec3::new(1.0, 0.3, 0.0).normalize(), 0.4);
    let r1 = r0 * Quat::from_rotation_z(0.3);
    let r2 = r1 * Quat::from_rotation_x(-0.5);
    let old = [r0, r1, r2];
    let mut chain = old;
    let end = Vec3::new(0.2, 1.6, 0.1);
    let target = end + Vec3::new(2.0, 0.5, 3.0);
    let report = look_at(
        &mut chain,
        end,
        &[3.0, 1.0, 2.0],
        target,
        Vec3::Z,
        Vec3::Y,
        180.0,
    )
    .unwrap();
    assert_eq!(
        report,
        LookAtReport {
            clamped: false,
            degenerate: None
        }
    );
    let dir = (target - end).normalize();
    assert!(angle_between(chain[2] * Vec3::Z, dir) <= 1e-5);
    // The end bone's up stays in the plane of the new aim and its old up (the roll is kept).
    let old_up = r2 * Vec3::Y;
    let up_perp = (old_up - dir * old_up.dot(dir)).normalize();
    assert!(angle_between(chain[2] * Vec3::Y, up_perp) <= 1e-4);
    // Bone i's turn (new · old⁻¹, in the outer space) is the first i + 1 shares, all about one axis.
    let turns: Vec<Quat> = chain
        .iter()
        .zip(&old)
        .map(|(n, o)| *n * o.inverse())
        .collect();
    let (axis, total) = turns[2].to_axis_angle();
    let cumulative = [0.5f32, 4.0 / 6.0, 1.0];
    for (turn, part) in turns.iter().zip(cumulative) {
        let expected = Quat::from_axis_angle(axis, total * part);
        assert!(
            quat_distance(*turn, expected) < 1e-5,
            "turn {turn} vs {expected}"
        );
    }
}

#[test]
fn look_at_turns_about_the_up_axis_for_a_target_behind() {
    let start = Quat::from_rotation_y(0.3) * Quat::from_rotation_x(0.6);
    let mut chain = [start];
    let aim_now = start * Vec3::X;
    let up = start * Vec3::Z;
    let report = look_at(
        &mut chain,
        Vec3::ZERO,
        &[1.0],
        -aim_now * 5.0,
        Vec3::X,
        Vec3::Z,
        40.0,
    )
    .unwrap();
    assert!(report.clamped);
    let aim_after = chain[0] * Vec3::X;
    assert!((angle_between(aim_now, aim_after).to_degrees() - 40.0).abs() < 1e-3);
    assert!(aim_after.dot(up).abs() < 1e-5, "turned about the up axis");
}

#[test]
fn look_at_target_at_the_bone_changes_nothing() {
    let start = [Quat::from_rotation_y(0.3), Quat::from_rotation_x(0.2)];
    let mut chain = start;
    let end = Vec3::new(1.0, 2.0, 3.0);
    let report = look_at(&mut chain, end, &[1.0, 1.0], end, Vec3::X, Vec3::Y, 30.0).unwrap();
    assert_eq!(
        report,
        LookAtReport {
            clamped: false,
            degenerate: Some(Degenerate::TargetAtBone)
        }
    );
    for (a, b) in chain.iter().zip(&start) {
        assert!(quat_distance(*a, *b) < 1e-6);
    }
}

#[test]
fn orientation_inputs_out_of_range_are_errors() {
    let mut chain = [Quat::IDENTITY; 2];
    let target = Vec3::new(0.0, 0.0, 5.0);
    assert_eq!(
        look_at(
            &mut chain,
            Vec3::ZERO,
            &[1.0, 1.0, 1.0],
            target,
            Vec3::X,
            Vec3::Y,
            90.0
        ),
        Err(OrientError::WeightCount {
            weights: 3,
            bones: 2
        })
    );
    for limit in [180.5, 200.0, 360.0, -1.0] {
        assert!(matches!(
            look_at(
                &mut chain,
                Vec3::ZERO,
                &[1.0, 1.0],
                target,
                Vec3::X,
                Vec3::Y,
                limit
            ),
            Err(OrientError::OutOfRange {
                what: "limit_deg",
                ..
            })
        ));
        assert!(limit_rotation(Quat::IDENTITY, Vec3::Y, limit, 10.0).is_err());
    }
    // A driver scale with a (near) zero component has no inverse.
    let driven = Transform::default();
    for scale in [Vec3::new(1.0, 0.0, 1.0), Vec3::splat(1e-7)] {
        let driver = Transform {
            scale,
            ..Transform::default()
        };
        for kind in [ConstraintKind::Parent, ConstraintKind::Scale] {
            assert_eq!(
                constraint_offset(kind, &driven, &driver),
                Err(OrientError::ZeroLength {
                    what: "driver scale"
                }),
                "{kind:?} {scale}"
            );
        }
    }
}

#[test]
fn swing_twist_parts_are_canonical_and_a_half_turn_swing_has_no_twist() {
    // The same rotation with w < 0 gives the same canonical parts.
    let q = Quat::from_axis_angle(Vec3::new(1.0, 2.0, 3.0).normalize(), 2.0);
    for input in [q, -q] {
        let (swing, twist) = swing_twist(input, Vec3::Y).unwrap();
        assert!(
            swing.w >= 0.0 && twist.w >= 0.0,
            "swing {swing} twist {twist}"
        );
    }
    // A 180° swing: the twist is the identity and the swing is the whole rotation.
    let half = Quat::from_rotation_x(std::f32::consts::PI);
    let (swing, twist) = swing_twist(half, Vec3::Y).unwrap();
    assert!(quat_distance(swing, half) < 1e-6);
    assert_eq!(twist, Quat::IDENTITY);
}

#[test]
fn distribute_rotation_takes_the_short_way_for_a_negative_w_rotation() {
    let rotation = Quat::from_axis_angle(Vec3::new(0.0, 1.0, 1.0).normalize(), 1.2);
    let mut out = [Quat::IDENTITY; 2];
    distribute_rotation(-rotation, &[1.0, 3.0], &mut out).unwrap();
    for (share, part) in out.iter().zip([0.25f32, 0.75]) {
        assert!(
            (quat_distance(*share, Quat::IDENTITY) - 1.2 * part).abs() < 1e-5,
            "share {share}"
        );
    }
}

#[test]
fn rotation_and_scale_constraints_blend_their_own_channel() {
    let driven = Transform::default();
    let driver = Transform {
        translation: Vec3::new(4.0, 0.0, -2.0),
        rotation: Quat::from_rotation_y(1.0),
        scale: Vec3::splat(3.0),
    };
    let rot = constrain(ConstraintKind::Rotation, &driven, &driver, None, 0.5).unwrap();
    assert!(quat_distance(rot.rotation, Quat::from_rotation_y(0.5)) < 1e-5);
    assert_eq!(
        (rot.translation, rot.scale),
        (driven.translation, driven.scale)
    );
    let scale = constrain(ConstraintKind::Scale, &driven, &driver, None, 0.5).unwrap();
    assert!(scale.scale.distance(Vec3::splat(2.0)) < 1e-6);
    assert_eq!(
        (scale.translation, scale.rotation),
        (driven.translation, driven.rotation)
    );
}

#[test]
fn look_at_on_the_cone_edge_is_not_clamped() {
    // A target on the limit (within the 1e-5 rad rounding slack) is inside the cone and reached exactly.
    for extra in [0.0f32, 5e-6] {
        let mut chain = [Quat::IDENTITY];
        let target = Quat::from_rotation_y(30f32.to_radians() + extra) * Vec3::X * 4.0;
        let report = look_at(
            &mut chain,
            Vec3::ZERO,
            &[1.0],
            target,
            Vec3::X,
            Vec3::Y,
            30.0,
        )
        .unwrap();
        assert!(!report.clamped, "{extra} rad past the edge");
        assert!(angle_between(chain[0] * Vec3::X, target) <= 1e-5);
    }
}
