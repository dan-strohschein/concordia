//! IK solver tests (M12 12.3, ADR-0261): two-bone against an independent Python reference
//! (`reference/two_bone.py`), FABRIK and CCD by their proven properties.

use std::f32::consts::{FRAC_PI_2, PI};
use std::num::NonZeroU32;

use concordia_core::math::{Quat, Vec3};
use concordia_rig::solve::ik::{
    ChainJoint, ChainResult, IkError, JointLimit, MAX_CHAIN_JOINTS, ccd, ccd_observed, fabrik,
    two_bone,
};
use proptest::prelude::*;

/// Iteration cap for the reachability property (see its doc comment).
const REACH_CAP: u32 = 10_000;

const REFERENCE: &str = include_str!("reference/two_bone.json");

fn joint(position: Vec3) -> ChainJoint {
    ChainJoint {
        position,
        rotation: Quat::IDENTITY,
    }
}

fn joint_with(position: Vec3, rotation: Quat) -> ChainJoint {
    ChainJoint { position, rotation }
}

fn iterations(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).expect("non-zero iteration count")
}

fn vec3(value: &serde_json::Value) -> Vec3 {
    let a = value.as_array().expect("a 3-element array");
    let f = |i: usize| a[i].as_f64().expect("a number") as f32;
    Vec3::new(f(0), f(1), f(2))
}

fn assert_vec_close(actual: Vec3, expected: Vec3, tolerance: f32, what: &str) {
    assert!(
        actual.distance(expected) <= tolerance,
        "{what}: {actual:?} vs {expected:?} (±{tolerance})"
    );
}

/// Interior angle at `b` of the triangle a-b-c, in radians.
fn interior_angle(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    (a - b).angle_between(c - b)
}

/// Each bone's new vector is its old one carried by its joint's rotation change.
fn assert_rotations_carry_bones(before: &[ChainJoint], after: &[ChainJoint], tolerance: f32) {
    for i in 0..before.len() - 1 {
        let delta = after[i].rotation * before[i].rotation.inverse();
        let carried = delta * (before[i + 1].position - before[i].position);
        let actual = after[i + 1].position - after[i].position;
        assert_vec_close(actual, carried, tolerance, &format!("bone {i}"));
    }
}

fn bone_lengths(chain: &[ChainJoint]) -> Vec<f32> {
    chain
        .windows(2)
        .map(|w| w[0].position.distance(w[1].position))
        .collect()
}

/// Bend of bone `i` from its parent bone (bone 0: from `root_reference`), in radians.
fn bend(chain: &[ChainJoint], i: usize, root_reference: Vec3) -> f32 {
    let dir = chain[i + 1].position - chain[i].position;
    let parent = if i == 0 {
        root_reference
    } else {
        chain[i].position - chain[i - 1].position
    };
    dir.angle_between(parent)
}

/// A chain from the root through `offsets`, each joint with a distinct rotation.
fn chain_from(root: Vec3, offsets: &[Vec3]) -> Vec<ChainJoint> {
    let mut joints = vec![joint_with(root, Quat::from_rotation_y(0.3))];
    let mut at = root;
    for (i, offset) in offsets.iter().enumerate() {
        at += *offset;
        joints.push(joint_with(at, Quat::from_rotation_z(0.1 * i as f32 + 0.2)));
    }
    joints
}

fn straight_chain(bones: usize, length: f32) -> Vec<ChainJoint> {
    chain_from(Vec3::ZERO, &vec![Vec3::Y * length; bones])
}

fn arb_vec3(range: f32) -> impl Strategy<Value = Vec3> {
    (-range..range, -range..range, -range..range).prop_map(|(x, y, z)| Vec3::new(x, y, z))
}

/// Bone offsets with lengths in 0.3..1.2, so no single bone dominates (three or more bones).
fn arb_offsets(bones: std::ops::Range<usize>) -> impl Strategy<Value = Vec<Vec3>> {
    prop::collection::vec(
        (arb_vec3(1.0), 0.3f32..1.2).prop_filter_map("non-zero direction", |(d, len)| {
            d.try_normalize().map(|d| d * len)
        }),
        bones,
    )
}

fn assert_finite(result_rotations: &[Quat], positions: &[Vec3]) {
    for q in result_rotations {
        assert!(q.is_finite() && (q.length() - 1.0).abs() < 1e-3, "{q:?}");
    }
    for p in positions {
        assert!(p.is_finite(), "{p:?}");
    }
}

// ---- two-bone ----

#[test]
fn two_bone_matches_analytic_reference_values() {
    let cases: serde_json::Value = serde_json::from_str(REFERENCE).expect("reference JSON");
    let cases = cases.as_array().expect("a list of cases");
    assert!(cases.len() >= 8);
    for case in cases {
        let name = case["name"].as_str().expect("a name");
        let rotations = [
            Quat::from_rotation_x(0.4),
            Quat::from_rotation_y(-0.7),
            Quat::from_rotation_z(1.1),
        ];
        let before = [
            joint_with(vec3(&case["root"]), rotations[0]),
            joint_with(vec3(&case["mid"]), rotations[1]),
            joint_with(vec3(&case["tip"]), rotations[2]),
        ];
        let result = two_bone(
            before[0],
            before[1],
            before[2],
            vec3(&case["target"]),
            vec3(&case["pole"]),
            1.0,
        )
        .expect(name);
        let expected = &case["expected"];
        assert_vec_close(result.mid_position, vec3(&expected["mid"]), 1e-4, name);
        assert_vec_close(result.tip_position, vec3(&expected["tip"]), 1e-4, name);
        let knee = interior_angle(before[0].position, result.mid_position, result.tip_position);
        let knee_expected = (expected["knee_deg"].as_f64().unwrap() as f32).to_radians();
        assert!(
            (knee - knee_expected).abs() < 1e-3,
            "{name}: knee {knee} vs {knee_expected}"
        );
        let reach = expected["reach_error"].as_f64().unwrap() as f32;
        assert!(
            (result.reach_error - reach).abs() < 1e-4,
            "{name}: reach error"
        );
        assert_eq!(result.stretch, 1.0, "{name}");
        let after = [
            joint_with(before[0].position, result.root_rotation),
            joint_with(result.mid_position, result.mid_rotation),
            joint_with(result.tip_position, result.tip_rotation),
        ];
        assert_rotations_carry_bones(&before, &after, 1e-4);
        let tip_local = before[1].rotation.inverse() * before[2].rotation;
        let tip_local_after = result.mid_rotation.inverse() * result.tip_rotation;
        assert!(
            tip_local.angle_between(tip_local_after) < 1e-3,
            "{name}: tip keeps its local rotation"
        );
    }
}

#[test]
fn two_bone_right_angle_case() {
    let target = Vec3::new(0.5, 0.5, 0.0);
    assert!((target.length() - 0.5f32.sqrt()).abs() < 1e-6);
    let result = two_bone(
        joint(Vec3::ZERO),
        joint(Vec3::new(0.0, 0.5, 0.0)),
        joint(Vec3::new(0.0, 1.0, 0.0)),
        target,
        Vec3::new(0.0, 0.0, 1.0),
        1.0,
    )
    .unwrap();
    let knee = interior_angle(Vec3::ZERO, result.mid_position, result.tip_position);
    assert!((knee - FRAC_PI_2).abs() < 1e-4, "knee {knee}");
    assert_vec_close(result.tip_position, target, 1e-5, "tip");
    assert!(result.reach_error < 1e-5);
    assert!(!result.degenerate);
}

#[test]
fn two_bone_beyond_reach_is_fully_extended_toward_the_target() {
    let root = Vec3::new(1.0, 2.0, 0.0);
    let (mid, tip) = (
        root + Vec3::new(0.6, 0.1, 0.0),
        root + Vec3::new(0.9, -0.3, 0.0),
    );
    let (l1, l2) = (root.distance(mid), mid.distance(tip));
    let target = root + Vec3::new(-2.0, 3.0, 1.0);
    let dir = (target - root).normalize();
    let result = two_bone(
        joint(root),
        joint(mid),
        joint(tip),
        target,
        root + Vec3::Z,
        1.0,
    )
    .unwrap();
    assert_vec_close(
        result.mid_position,
        root + dir * l1,
        1e-5,
        "mid on the line",
    );
    assert_vec_close(
        result.tip_position,
        root + dir * (l1 + l2),
        1e-5,
        "tip at full reach",
    );
    let expected_error = root.distance(target) - (l1 + l2);
    assert!((result.reach_error - expected_error).abs() < 1e-5);
    assert_eq!(result.stretch, 1.0);

    // Stretch reaches a target within max_stretch, and is capped by it beyond.
    let near = root + dir * (l1 + l2) * 1.2;
    let stretched = two_bone(
        joint(root),
        joint(mid),
        joint(tip),
        near,
        root + Vec3::Z,
        1.5,
    )
    .unwrap();
    assert!(
        (stretched.stretch - 1.2).abs() < 1e-4,
        "{}",
        stretched.stretch
    );
    assert_vec_close(stretched.tip_position, near, 1e-4, "stretched tip");
    let capped = two_bone(
        joint(root),
        joint(mid),
        joint(tip),
        target,
        root + Vec3::Z,
        1.5,
    )
    .unwrap();
    assert_eq!(capped.stretch, 1.5);
    assert_vec_close(
        capped.tip_position,
        root + dir * (l1 + l2) * 1.5,
        1e-4,
        "capped tip",
    );
}

#[test]
fn two_bone_pole_sets_the_bend_plane() {
    let (root, mid, tip) = (
        Vec3::ZERO,
        Vec3::new(0.0, -0.5, 0.05),
        Vec3::new(0.0, -1.0, 0.0),
    );
    let target = Vec3::new(0.2, -0.7, 0.1);
    let axis = target.normalize();
    for k in 0..12 {
        let angle = k as f32 * PI / 6.0;
        let pole = Quat::from_axis_angle(axis, angle) * axis.any_orthonormal_vector() * 2.0 + axis;
        let result = two_bone(joint(root), joint(mid), joint(tip), target, pole, 1.0).unwrap();
        let normal = target.cross(pole).normalize();
        let bend = result.mid_position - root;
        assert!(
            bend.dot(normal).abs() < 1e-5,
            "pole {k}: mid leaves the plane"
        );
        let pole_side = pole - axis * pole.dot(axis);
        assert!(
            bend.dot(pole_side) > 0.0,
            "pole {k}: mid bends away from the pole"
        );
        assert!(!result.degenerate, "pole {k}");
    }
}

#[test]
fn two_bone_reports_its_fallbacks() {
    let (root, mid, tip) = (Vec3::ZERO, Vec3::Y, Vec3::Y * 2.0);
    let at_root = two_bone(joint(root), joint(mid), joint(tip), root, Vec3::Z, 1.0).unwrap();
    assert!(at_root.degenerate);
    let pole_on_line = two_bone(
        joint(root),
        joint(mid),
        joint(tip),
        Vec3::Y * 1.5,
        Vec3::Y * 5.0,
        1.0,
    )
    .unwrap();
    assert!(pole_on_line.degenerate);
    let zero_bone = two_bone(joint(root), joint(root), joint(tip), Vec3::X, Vec3::Z, 1.0).unwrap();
    assert!(zero_bone.degenerate);
    assert_vec_close(
        zero_bone.tip_position,
        Vec3::X * 2.0,
        1e-5,
        "the remaining bone points at the target",
    );
}

#[test]
fn two_bone_pole_on_the_line_after_rounding_is_degenerate() {
    // 12.4b: the axis to the target normalizes to slightly under 1, so the pole's off-axis part
    // is a rounding residue along the axis itself. It must count as on the line, or the bend
    // "direction" points along the axis and the solved bones change length.
    let (root, mid, tip) = (
        Vec3::new(0.1, 0.92, 0.0),
        Vec3::new(0.1, 0.5, 0.0),
        Vec3::new(0.1, 0.08, 0.0),
    );
    let target = root + Vec3::X * 0.469_046_4;
    let pole = root + Vec3::X * 0.293_489_13;
    let solved = two_bone(joint(root), joint(mid), joint(tip), target, pole, 1.0).unwrap();
    assert!(solved.degenerate, "{solved:?}");
    let upper = solved.mid_position.distance(root);
    let lower = solved.tip_position.distance(solved.mid_position);
    assert!((upper - 0.42).abs() < 1e-5, "upper bone {upper}");
    assert!((lower - 0.42).abs() < 1e-5, "lower bone {lower}");
}

#[test]
fn two_bone_straight_chain_with_rounding_noise_swings_without_twist() {
    // 12.5: a straight chain turned through matrices keeps a rounding residue across its line.
    // That residue is no bend plane: the solve must swing the chain as if it were straight,
    // or the twist it adds follows the noise (a backward-then-forward round trip turned a thigh
    // by up to half a turn).
    let (root, mid, tip) = (
        Vec3::new(0.1, 0.92, 0.0),
        Vec3::new(0.1, 0.5, 0.0),
        Vec3::new(0.1, 0.08, 0.0),
    );
    let target = root + Vec3::new(0.0, -0.25, 0.0);
    let pole = root + Vec3::new(0.0, 0.0, 0.1);
    let straight = two_bone(joint(root), joint(mid), joint(tip), target, pole, 1.0).unwrap();
    for noise in [
        Vec3::new(3e-8, 0.0, 0.0),
        Vec3::new(0.0, 0.0, -2e-8),
        Vec3::new(4e-8, 0.0, 4e-8),
    ] {
        let noisy = two_bone(
            joint(root),
            joint(mid + noise),
            joint(tip),
            target,
            pole,
            1.0,
        )
        .unwrap();
        let twist = (straight.root_rotation.inverse() * noisy.root_rotation)
            .xyz()
            .length()
            .atan2(
                (straight.root_rotation.inverse() * noisy.root_rotation)
                    .w
                    .abs(),
            )
            * 2.0;
        assert!(
            twist < 1e-4,
            "noise {noise}: the root turned {twist} rad more"
        );
    }
}

/// The angle between two rotations, accurate near 0.
fn turn_between(a: Quat, b: Quat) -> f32 {
    let d = a.inverse() * b;
    2.0 * d.xyz().length().atan2(d.w.abs())
}

/// The mannequin's leg scaled by `scale`, its mid joint moved off the line by `bend` (relative to
/// the bones' length) along +X, solved toward a target and pole scaled the same way.
fn scaled_leg(scale: f32, bend: f32) -> concordia_rig::solve::ik::TwoBoneResult {
    let root = Vec3::new(0.1, 0.92, 0.0) * scale;
    let mid = Vec3::new(0.1 + 0.42 * bend, 0.5, 0.0) * scale;
    let tip = Vec3::new(0.1, 0.08, 0.0) * scale;
    let target = root + Vec3::new(0.0, -0.25, 0.1) * scale;
    let pole = root + Vec3::new(0.0, 0.0, 0.3) * scale;
    two_bone(joint(root), joint(mid), joint(tip), target, pole, 1.0).unwrap()
}

#[test]
fn two_bone_straight_threshold_is_relative_to_the_bones() {
    // 12.5 mutation follow-up: the same shapes at 1 mm, 1 m and 1 km solve to the same
    // rotations. Noise of 3e-8 of a bone is no plane; a bend of 1e-4 of a bone is one, and its
    // plane is turned onto the pole's (a quarter turn here), which a straight chain never is.
    let at_one = scaled_leg(1.0, 3e-8);
    let bent = scaled_leg(1.0, 1e-4);
    let straight = scaled_leg(1.0, 0.0);
    assert!(
        turn_between(at_one.root_rotation, straight.root_rotation) < 1e-5,
        "noise is no plane"
    );
    assert!(
        turn_between(bent.root_rotation, straight.root_rotation) > 1.0,
        "a small genuine bend is a plane, and its twist follows the pole"
    );
    for scale in [1e-3, 1e3] {
        for (bend, want) in [(3e-8, &straight), (1e-4, &bent)] {
            let got = scaled_leg(scale, bend);
            let off = turn_between(got.root_rotation, want.root_rotation);
            assert!(
                off < 1e-3,
                "scale {scale}, bend {bend}: {off} rad from the 1 m solve"
            );
        }
    }
}

#[test]
fn two_bone_solved_straight_chain_swings_without_twist() {
    // 12.5 mutation follow-up: a target beyond reach solves to a straight chain whose cross is a
    // rounding residue; that is no plane either, so a bent input only swings (no twist toward
    // the noise).
    let (root, mid, tip) = (
        Vec3::new(0.1, 0.92, 0.0),
        Vec3::new(0.1, 0.5, 0.2),
        Vec3::new(0.1, 0.08, 0.0),
    );
    let mut noisy = 0;
    for k in 0..64 {
        let a = k as f32 * 0.37;
        let dir = Vec3::new(a.cos() * 0.6, -1.0, a.sin() * 0.6).normalize();
        let target = root + dir * 2.0;
        let solved = two_bone(
            joint(root),
            joint(mid),
            joint(tip),
            target,
            root + Vec3::Z,
            1.0,
        )
        .unwrap();
        let (up, low) = (
            solved.mid_position - root,
            solved.tip_position - solved.mid_position,
        );
        let cross = up.cross(low).length();
        if cross > 1e-6 * up.length() * low.length() {
            continue;
        }
        noisy += usize::from(cross > 0.0);
        let swing = Quat::from_rotation_arc((mid - root).normalize(), up.normalize());
        let off = turn_between(solved.root_rotation, swing);
        assert!(
            off < 1e-4,
            "target {target}: twisted {off} rad beyond the swing"
        );
    }
    assert!(noisy > 0, "some solved chains carry a rounding residue");
}

fn arb_degenerate_point() -> impl Strategy<Value = Vec3> {
    let coord = prop_oneof![
        Just(0.0f32),
        Just(1.0),
        Just(-1.0),
        Just(1e-7),
        -2.0f32..2.0
    ];
    (coord.clone(), coord.clone(), coord).prop_map(|(x, y, z)| Vec3::new(x, y, z))
}

proptest! {
    #[test]
    fn two_bone_degenerate_inputs_never_produce_nan(
        root in arb_degenerate_point(),
        mid in arb_degenerate_point(),
        tip in arb_degenerate_point(),
        target in arb_degenerate_point(),
        pole in arb_degenerate_point(),
        stretch in prop_oneof![Just(1.0f32), 1.0f32..3.0],
        coincide in 0usize..6,
    ) {
        // Force the cases a random draw rarely hits: coincident points and a pole on the chain's line.
        let (mid, tip, target, pole) = match coincide {
            0 => (root, tip, target, pole),
            1 => (mid, mid, target, pole),
            2 => (mid, tip, root, pole),
            3 => (mid, tip, target, root + (target - root) * 2.0),
            4 => (root, root, root, root),
            _ => (mid, tip, target, pole),
        };
        let result = two_bone(joint(root), joint(mid), joint(tip), target, pole, stretch).unwrap();
        assert_finite(
            &[result.root_rotation, result.mid_rotation, result.tip_rotation],
            &[result.mid_position, result.tip_position],
        );
        prop_assert!(result.reach_error.is_finite() && result.stretch.is_finite());
        prop_assert!((result.tip_position.distance(target) - result.reach_error).abs() < 1e-4);
        prop_assert!(result.stretch >= 1.0 && result.stretch <= stretch);
    }
}

// ---- FABRIK ----

proptest! {
    #[test]
    fn fabrik_preserves_bone_lengths(
        offsets in arb_offsets(2..10),
        target in arb_vec3(6.0),
        bend_limit in prop::option::of(0.2f32..PI),
    ) {
        let chain = chain_from(Vec3::new(0.5, 1.0, -0.5), &offsets);
        let limits = vec![JointLimit { max_bend: bend_limit, damping: None }; chain.len()];
        let lengths = bone_lengths(&chain);
        for n in 1..=8 {
            let mut solved = chain.clone();
            let result = fabrik(&mut solved, target, 1e-4, iterations(n), &limits).unwrap();
            let tip = solved.last().unwrap().position;
            prop_assert!((tip.distance(target) - result.reach_error).abs() < 1e-4, "{result:?}");
            for (i, (a, b)) in lengths.iter().zip(bone_lengths(&solved)).enumerate() {
                prop_assert!((a - b).abs() < 1e-4, "iteration {n}, bone {i}: {a} vs {b}");
            }
            assert_rotations_carry_bones(&chain, &solved, 1e-3);
        }
    }

    /// FABRIK converges linearly at a rate set by the pose, so no small cap holds for every reachable target:
    /// in 40,000 random cases of this generator (float64 reference) 99% needed ≤ 16 iterations, 99.9% ≤ 66 and the
    /// worst 1,083, when the chain must fold back past its root (the 12.3b regression needs 115). The cap is the
    /// observed worst with a ~10× margin; `fabrik_reach_error_never_increases_between_iterations` covers the rate.
    #[test]
    fn fabrik_reaches_reachable_targets_within_tolerance(
        offsets in arb_offsets(3..12),
        direction in arb_vec3(1.0).prop_filter_map("non-zero", |d| d.try_normalize()),
        fraction in 0.05f32..0.9,
    ) {
        let chain = chain_from(Vec3::ZERO, &offsets);
        let lengths = bone_lengths(&chain);
        let total: f32 = lengths.iter().sum();
        let longest = lengths.iter().copied().fold(0.0, f32::max);
        let inner = (2.0 * longest - total).max(0.0);
        let target = direction * (inner + (total - inner) * fraction);
        let mut solved = chain.clone();
        let result = fabrik(&mut solved, target, 1e-3, iterations(REACH_CAP), &[]).unwrap();
        let tip = solved.last().unwrap().position;
        prop_assert!(result.converged, "{result:?}");
        prop_assert!(result.reach_error <= 1e-3);
        prop_assert!((tip.distance(target) - result.reach_error).abs() < 1e-5);
    }

    #[test]
    fn fabrik_reach_error_never_increases_between_iterations(
        offsets in arb_offsets(2..12),
        target in arb_vec3(6.0),
    ) {
        let chain = chain_from(Vec3::ZERO, &offsets);
        let mut previous = chain.last().unwrap().position.distance(target);
        for n in 1..=20 {
            let mut solved = chain.clone();
            let result = fabrik(&mut solved, target, 1e-6, iterations(n), &[]).unwrap();
            prop_assert!(result.reach_error <= previous + 1e-5, "iteration {n}: {previous} -> {}", result.reach_error);
            previous = result.reach_error;
        }
    }
}

#[test]
fn fabrik_keeps_the_root_fixed() {
    let chain = chain_from(
        Vec3::new(3.0, -1.0, 2.0),
        &[Vec3::Y, Vec3::X * 0.5, Vec3::Y * 0.7, Vec3::Z * 0.4],
    );
    let limits = [JointLimit {
        max_bend: Some(0.6),
        damping: None,
    }; 5];
    for target in [
        Vec3::new(4.0, 0.0, 2.5),
        Vec3::new(3.0, -1.0, 2.0),
        Vec3::new(40.0, 9.0, 0.0),
    ] {
        for limits in [&limits[..], &[]] {
            let mut solved = chain.clone();
            let result = fabrik(&mut solved, target, 1e-4, iterations(20), limits).unwrap();
            assert_eq!(solved[0].position, chain[0].position, "target {target:?}");
            assert!(
                result.iterations > 0 && solved != chain,
                "target {target:?}: the chain moved"
            );
        }
    }
}

#[test]
fn fabrik_unreachable_target_straightens_the_chain_toward_it() {
    let chain = chain_from(
        Vec3::ONE,
        &[Vec3::Y, Vec3::X * 0.5, Vec3::Y * 0.7, Vec3::Z * 0.4],
    );
    let lengths = bone_lengths(&chain);
    let total: f32 = lengths.iter().sum();
    let target = Vec3::new(-5.0, 6.0, 3.0);
    let dir = (target - Vec3::ONE).normalize();
    let mut solved = chain.clone();
    let result = fabrik(&mut solved, target, 1e-4, iterations(10), &[]).unwrap();
    let mut along = 0.0;
    for (i, j) in solved.iter().enumerate() {
        assert_vec_close(
            j.position,
            Vec3::ONE + dir * along,
            1e-4,
            &format!("joint {i}"),
        );
        along += lengths.get(i).copied().unwrap_or(0.0);
    }
    assert!((result.reach_error - (Vec3::ONE.distance(target) - total)).abs() < 1e-4);
    assert!(!result.converged);
    assert_rotations_carry_bones(&chain, &solved, 1e-4);
}

// ---- CCD ----

proptest! {
    #[test]
    fn ccd_distance_to_target_never_increases_per_joint_step(
        offsets in arb_offsets(2..10),
        target in arb_vec3(5.0),
        extra in prop::collection::vec(prop::option::of(0.0f32..1.5), 10),
        damping in prop::collection::vec(prop::option::of(0.05f32..1.0), 10),
        sweeps in 1u32..6,
    ) {
        let chain = chain_from(Vec3::ZERO, &offsets);
        let root_reference = chain[1].position - chain[0].position;
        // Limits the start pose already meets: each joint's current bend plus some slack.
        let limits: Vec<JointLimit> = (0..chain.len())
            .map(|i| JointLimit {
                max_bend: (i + 1 < chain.len())
                    .then(|| extra[i].map(|e| (bend(&chain, i, root_reference) + e).min(PI)))
                    .flatten(),
                damping: damping[i],
            })
            .collect();
        let mut previous = chain.last().unwrap().position.distance(target);
        let mut steps = 0;
        let mut solved = chain.clone();
        ccd_observed(&mut solved, target, 1e-4, iterations(sweeps), &limits, |joint, state| {
            let distance = state.last().unwrap().position.distance(target);
            assert!(distance <= previous + 1e-4, "step {steps} (joint {joint}): {previous} -> {distance}");
            previous = distance;
            steps += 1;
        })
        .unwrap();
        prop_assert!(steps > 0 || previous <= 1e-4);
        assert_rotations_carry_bones(&chain, &solved, 1e-3);
    }
}

#[test]
fn ccd_respects_joint_limits_after_every_iteration() {
    let max_bend = 20f32.to_radians();
    let limits = [JointLimit {
        max_bend: Some(max_bend),
        damping: None,
    }; 7];
    let valid_start = straight_chain(6, 0.5);
    // A start pose that breaks the limits: the clamp must bring it back within them.
    let invalid_start = chain_from(
        Vec3::ZERO,
        &[
            Vec3::Y * 0.5,
            Vec3::X * 0.5,
            Vec3::NEG_Y * 0.5,
            Vec3::X * 0.5,
            Vec3::Y * 0.5,
            Vec3::Z * 0.5,
        ],
    );
    for (name, start) in [("valid", valid_start), ("invalid", invalid_start)] {
        let root_reference = start[1].position - start[0].position;
        for target in [
            Vec3::new(2.0, 0.5, 0.0),
            Vec3::new(-0.5, 1.0, 1.0),
            Vec3::new(0.0, -2.0, 0.0),
        ] {
            for n in 1..=10 {
                let mut solved = start.clone();
                ccd(&mut solved, target, 1e-5, iterations(n), &limits).unwrap();
                for bone in 0..solved.len() - 1 {
                    let angle = bend(&solved, bone, root_reference);
                    assert!(
                        angle <= max_bend + 1e-3,
                        "{name} start, target {target:?}, iteration {n}, bone {bone}: {} deg",
                        angle.to_degrees()
                    );
                }
                assert_rotations_carry_bones(&start, &solved, 1e-3);
            }
        }
    }
}

/// A bone past its cone (90° against a 20° limit) whose full step would land inside the cone measured from where it
/// starts, but outside it measured from the cone point it first returns to: the step must start from that point.
#[test]
fn ccd_step_from_outside_its_cone_starts_from_the_cone() {
    let max_bend = 20f32.to_radians();
    let limits = [
        JointLimit::FREE,
        JointLimit {
            max_bend: Some(max_bend),
            damping: None,
        },
        JointLimit::FREE,
    ];
    let start = chain_from(Vec3::ZERO, &[Vec3::Y, Vec3::X]);
    // 100° from +X in the XY plane: 10° past +Y, away from the bone.
    let toward = Vec3::new(100f32.to_radians().cos(), 100f32.to_radians().sin(), 0.0);
    let target = start[1].position + toward * 0.5;
    let mut solved = start.clone();
    let mut checked = false;
    ccd_observed(
        &mut solved,
        target,
        1e-6,
        iterations(1),
        &limits,
        |joint, state| {
            if joint == 1 {
                let angle = bend(state, 1, Vec3::Y);
                assert!(
                    angle <= max_bend + 1e-3,
                    "bone 1 bends {} deg after its step",
                    angle.to_degrees()
                );
                checked = true;
            }
        },
    )
    .unwrap();
    assert!(checked);
}

// ---- both iterative solvers ----

type Solver =
    fn(&mut [ChainJoint], Vec3, f32, NonZeroU32, &[JointLimit]) -> Result<ChainResult, IkError>;

const SOLVERS: [(&str, Solver); 2] = [("fabrik", fabrik), ("ccd", ccd)];

#[test]
fn solver_stops_at_tolerance_or_max_iterations() {
    let chain = straight_chain(5, 0.5);
    let reachable = Vec3::new(1.2, 1.0, 0.3);
    for (name, solve) in SOLVERS {
        let mut loose = chain.clone();
        let result = solve(&mut loose, reachable, 0.05, iterations(200), &[]).unwrap();
        assert!(
            result.converged && result.reach_error <= 0.05,
            "{name}: {result:?}"
        );
        assert!(
            result.iterations >= 1 && result.iterations < 200,
            "{name}: {result:?}"
        );

        let mut tight = chain.clone();
        let result = solve(&mut tight, reachable, 1e-9, iterations(3), &[]).unwrap();
        assert_eq!(result.iterations, 3, "{name}: {result:?}");
        assert!(!result.converged, "{name}");

        let mut already = chain.clone();
        let tip = chain.last().unwrap().position;
        let result = solve(&mut already, tip, 1e-4, iterations(5), &[]).unwrap();
        assert_eq!(result.iterations, 0, "{name}");
        assert!(result.converged);
        assert_eq!(
            already, chain,
            "{name}: a chain already at its target is unchanged"
        );
    }
}

#[test]
fn solvers_are_deterministic() {
    let chain = chain_from(
        Vec3::ZERO,
        &[Vec3::Y, Vec3::X * 0.5, Vec3::Y * 0.7, Vec3::Z * 0.4],
    );
    let limits = [JointLimit {
        max_bend: Some(0.8),
        damping: Some(0.3),
    }; 5];
    let target = Vec3::new(0.7, 1.1, 0.9);
    for (name, solve) in SOLVERS {
        let (mut a, mut b) = (chain.clone(), chain.clone());
        let ra = solve(&mut a, target, 1e-5, iterations(15), &limits).unwrap();
        let rb = solve(&mut b, target, 1e-5, iterations(15), &limits).unwrap();
        assert!(ra.iterations > 0, "{name}: {ra:?}");
        assert_eq!(ra, rb, "{name}");
        assert_eq!(a, b, "{name}");
    }
}

#[test]
fn invalid_inputs_are_descriptive_errors() {
    let chain = straight_chain(3, 1.0);
    let it = iterations(5);
    let mut c = chain.clone();
    assert_eq!(
        fabrik(&mut c, Vec3::NAN, 1e-3, it, &[]),
        Err(IkError::NonFinite {
            what: "target",
            joint: None
        })
    );
    assert!(matches!(
        fabrik(&mut c[..1], Vec3::X, 1e-3, it, &[]),
        Err(IkError::ChainTooShort { joints: 1 })
    ));
    let mut long = straight_chain(MAX_CHAIN_JOINTS, 0.1);
    assert!(matches!(
        ccd(&mut long, Vec3::X, 1e-3, it, &[]),
        Err(IkError::ChainTooLong { .. })
    ));
    for tolerance in [0.0, -1.0, f32::NAN] {
        assert!(matches!(
            ccd(&mut c, Vec3::X, tolerance, it, &[]),
            Err(IkError::InvalidTolerance { .. })
        ));
    }
    assert!(matches!(
        fabrik(&mut c, Vec3::X, 1e-3, it, &[JointLimit::FREE; 2]),
        Err(IkError::LimitCount {
            joints: 4,
            limits: 2
        })
    ));
    let bad_bend = [JointLimit {
        max_bend: Some(-0.1),
        damping: None,
    }; 4];
    let error = fabrik(&mut c, Vec3::X, 1e-3, it, &bad_bend).unwrap_err();
    assert!(error.to_string().contains("max_bend"), "{error}");
    let bad_damping = [JointLimit {
        max_bend: None,
        damping: Some(0.0),
    }; 4];
    assert!(matches!(
        ccd(&mut c, Vec3::X, 1e-3, it, &bad_damping),
        Err(IkError::InvalidLimit {
            field: "damping",
            ..
        })
    ));
    let mut skewed = chain.clone();
    skewed[2].rotation = Quat::from_xyzw(0.0, 0.0, 0.0, 2.0);
    assert!(matches!(
        ccd(&mut skewed, Vec3::X, 1e-3, it, &[]),
        Err(IkError::NotNormalized { joint: Some(2), .. })
    ));
    skewed[2].position = Vec3::INFINITY;
    assert!(matches!(
        fabrik(&mut skewed, Vec3::X, 1e-3, it, &[]),
        Err(IkError::NonFinite { joint: Some(2), .. })
    ));
    assert_eq!(c, chain, "refused inputs leave the chain untouched");

    let (r, m, t) = (joint(Vec3::ZERO), joint(Vec3::Y), joint(Vec3::Y * 2.0));
    for max_stretch in [0.5, f32::NAN, f32::INFINITY] {
        assert!(matches!(
            two_bone(r, m, t, Vec3::X, Vec3::Z, max_stretch),
            Err(IkError::InvalidMaxStretch { .. })
        ));
    }
    assert!(matches!(
        two_bone(r, m, t, Vec3::X, Vec3::NAN, 1.0),
        Err(IkError::NonFinite { what: "pole", .. })
    ));
    let skew = joint_with(Vec3::Y, Quat::from_xyzw(0.0, 0.0, 0.0, 0.5));
    assert!(matches!(
        two_bone(r, skew, t, Vec3::X, Vec3::Z, 1.0),
        Err(IkError::NotNormalized { what: "mid", .. })
    ));
}

/// CCD's per-joint angle is exact for small turns: `to_axis_angle`'s `2·acos(w)` in `f32` can't
/// express a turn below about 7e-4 rad, so a 2 m arm stalled 2 mm short of a 1 mm tolerance (the
/// M12 gate's crane, 12.15). The angle now comes from `atan2(|a × b|, a · b)`.
#[test]
fn ccd_converges_to_tight_tolerances_where_each_turn_is_tiny() {
    let start = chain_from(
        Vec3::new(0.0, 0.3, 0.0),
        &[Vec3::Y * 0.7, Vec3::Z * 0.8, Vec3::Z * 0.6],
    );
    let limits = [JointLimit {
        max_bend: None,
        damping: Some(30f32.to_radians()),
    }; 4];
    for target in [Vec3::new(0.0, 1.6, 1.0), Vec3::new(0.4, 1.2, 1.3)] {
        let mut chain = start.clone();
        let result = ccd(&mut chain, target, 1e-4, iterations(500), &limits).unwrap();
        assert!(
            result.converged && result.reach_error <= 1e-4,
            "{target}: {result:?}"
        );
    }
}

/// A CCD step turns by the exact angle between tip and target, also for large turns (where
/// `|a × b|` alone would be the sine, not the angle): one free bone reaches a target 120° away in
/// one step.
#[test]
fn ccd_step_turns_by_the_exact_angle_for_large_turns() {
    let start = vec![joint(Vec3::ZERO), joint(Vec3::X)];
    let target = Vec3::new(
        (120f32).to_radians().cos(),
        (120f32).to_radians().sin(),
        0.0,
    );
    let mut chain = start.clone();
    let result = ccd(&mut chain, target, 1e-5, iterations(1), &[]).unwrap();
    assert!(
        chain[1].position.distance(target) <= 1e-5 && result.converged,
        "{:?} {result:?}",
        chain[1].position
    );
}

/// A CCD step whose tip points exactly away from the target (antiparallel, so no cross product
/// picks an axis) still turns the whole half turn: the first step swings the last bone onto the
/// target's side.
#[test]
fn ccd_step_turns_a_half_turn_when_the_tip_points_exactly_away() {
    let start = vec![
        joint(Vec3::ZERO),
        joint(Vec3::X),
        joint(Vec3::new(1.0, 1.0, 0.0)),
    ];
    let target = Vec3::new(1.0, -0.5, 0.0);
    let mut chain = start.clone();
    let mut first = None;
    ccd_observed(
        &mut chain,
        target,
        1e-4,
        iterations(1),
        &[],
        |joint, now| {
            if first.is_none() {
                first = Some((joint, now[2].position));
            }
        },
    )
    .unwrap();
    let (joint, tip) = first.expect("a step ran");
    assert_eq!(joint, 1, "the sweep starts at the joint nearest the tip");
    assert!(
        tip.distance(Vec3::new(1.0, -1.0, 0.0)) <= 1e-5,
        "the last bone turned the half turn onto the target's side: {tip}"
    );
}

/// A straight chain aimed exactly backward folds its tip onto the root on the first step, and
/// CCD has no way out: the root can't move a tip on its own pivot, and the mid joint already
/// points the tip at the target. Every later step is the identity, a fixed point of CCD itself
/// (an independent float64 CCD, `reference/ccd_folded.py`, stops at the same tip, 1 m short). What
/// is guaranteed: it is reported, degenerate and not converged, with finite numbers, never NaN.
#[test]
fn ccd_folded_onto_its_root_is_a_fixed_point_reported_degenerate() {
    let mut chain = vec![joint(Vec3::ZERO), joint(Vec3::Y), joint(Vec3::Y * 2.0)];
    let target = Vec3::new(0.0, -1.0, 0.0);
    let result = ccd(&mut chain, target, 1e-4, iterations(64), &[]).unwrap();
    assert!(result.degenerate && !result.converged, "{result:?}");
    assert_eq!(result.iterations, 64, "{result:?}");
    assert!((result.reach_error - 1.0).abs() < 1e-5, "{result:?}");
    assert!(chain[2].position.distance(Vec3::ZERO) < 1e-5, "{chain:?}");
    assert!(
        chain
            .iter()
            .all(|j| j.position.is_finite() && j.rotation.is_finite()),
        "{chain:?}"
    );
}
