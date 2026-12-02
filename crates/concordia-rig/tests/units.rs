//! The IK, orientation and constraint units over the evaluator (12.4b), on the gate's mannequin.

mod support;

use concordia_anim::{Pose, matrix_transform};
use concordia_core::math::{Quat, Vec3};
use concordia_rig::format::Value;
use concordia_rig::program::{RigError, RigEvent, RigFrame, RigProgram, SolverStats, compile};
use concordia_rig::solve::orient::swing_twist;
use concordia_rig::unit::BuiltinUnits;
use concordia_scene::builtin::Transform;
use proptest::prelude::*;
use support::arm::{bits, close, lit, pose_bits, rig};
use support::mannequin::{bone, skeleton};

/// The left leg: hip, knee, ankle.
const LEG: [&str; 3] = ["thigh_l", "shin_l", "foot_l"];
/// The left arm down to the index finger.
const ARM: [&str; 4] = ["upper_arm_l", "forearm_l", "hand_l", "index_l"];

fn compiled(body: &str) -> RigProgram {
    compile(&rig(body), &skeleton(), &BuiltinUnits).unwrap_or_else(|e| panic!("{e}"))
}

/// Bone `name`'s component transform in the frame's pose.
fn component(frame: &RigFrame, name: &str) -> Transform {
    component_of(frame.pose(), name)
}

fn component_of(pose: &Pose, name: &str) -> Transform {
    let model = skeleton().model_space(pose).expect("a mannequin pose");
    matrix_transform(model[bone(name)])
}

/// The report of unit `name` in the last evaluation.
fn report(program: &RigProgram, frame: &RigFrame, name: &str) -> SolverStats {
    *frame
        .stats()
        .solvers
        .iter()
        .find(|s| program.unit_name(s.unit) == Some(name))
        .unwrap_or_else(|| panic!("no report from {name:?}: {:?}", frame.stats()))
}

/// The angle between two directions, accurate near 0 (glam's `angle_between` uses `acos`).
fn angle(a: Vec3, b: Vec3) -> f32 {
    let (a, b) = (a.normalize(), b.normalize());
    a.cross(b).length().atan2(a.dot(b))
}

/// The angle between two rotations, accurate near 0.
fn turn_between(a: Quat, b: Quat) -> f32 {
    let d = a.conjugate() * b;
    2.0 * d.xyz().length().atan2(d.w.abs())
}

fn set_vec3(program: &RigProgram, frame: &mut RigFrame, control: &str, v: Vec3) {
    let slot = program.control(control).expect("the control");
    frame.set_control(slot, Value::Vec3(v)).unwrap();
}

fn set_transform(program: &RigProgram, frame: &mut RigFrame, control: &str, t: Transform) {
    let slot = program.control(control).expect("the control");
    frame.set_control(slot, Value::Transform(t)).unwrap();
}

fn names(chain: &[&str]) -> String {
    let quoted: Vec<String> = chain.iter().map(|b| format!("{b:?}")).collect();
    format!("[{}]", quoted.join(", "))
}

/// One rig with all three IK units, each on its own limb, at weight `w`.
fn ik_rig(w: f32) -> String {
    format!(
        r#"controls: {{
            "foot": Control(value: Transform),
            "reach": Control(value: Vec3),
            "grab": Control(value: Vec3),
        }},
        units: {{
            "leg": TwoBoneIk(root: "thigh_l", mid: "shin_l", tip: "foot_l", target: Control("foot"), pole: Lit(Vec3((0.1, 0.5, 1.0))), max_stretch: Lit(F32(1.0)), weight: Lit(F32({w:?}))),
            "fabrik": FabrikIk(chain: {left}, target: Control("reach"), tolerance: 0.0001, max_iterations: 1000, weight: Lit(F32({w:?}))),
            "ccd": CcdIk(chain: {right}, target: Control("grab"), tolerance: 0.001, max_iterations: 1000, damping_deg: 0.0, weight: Lit(F32({w:?}))),
        }},
        forward: ["leg", "fabrik", "ccd"]"#,
        left = names(&ARM),
        right = names(
            &ARM.map(|b| b.replace("_l", "_r"))
                .each_ref()
                .map(String::as_str)
        ),
    )
}

/// Goals the three IK units can reach: a foot forward and up (turned), a hand forward, the
/// other hand out to the side.
fn ik_goals(program: &RigProgram, frame: &mut RigFrame) -> (Transform, Vec3, Vec3) {
    let foot = Transform {
        translation: Vec3::new(0.1, 0.3, 0.25),
        rotation: Quat::from_rotation_x(0.3),
        ..Transform::default()
    };
    let reach = Vec3::new(0.3, 1.2, 0.35);
    let grab = Vec3::new(-0.6, 1.1, 0.1);
    set_transform(program, frame, "foot", foot);
    set_vec3(program, frame, "reach", reach);
    set_vec3(program, frame, "grab", grab);
    (foot, reach, grab)
}

#[test]
fn ik_weight_zero_leaves_the_pose_unchanged() {
    let program = compiled(&ik_rig(0.0));
    let mut frame = program.frame();
    ik_goals(&program, &mut frame);
    let before = pose_bits(frame.pose());
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    assert_eq!(pose_bits(frame.pose()), before, "weight 0 writes nothing");
    assert_eq!(frame.stats().solvers.len(), 3, "each solver still reports");
    assert_eq!(frame.stats().rejected_writes, 0);
}

#[test]
fn ik_weight_one_reaches_the_target() {
    let program = compiled(&ik_rig(1.0));
    let mut frame = program.frame();
    let (foot, reach, grab) = ik_goals(&program, &mut frame);
    let rest = frame.pose().clone();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();

    let ankle = component(&frame, "foot_l");
    assert!(
        ankle.translation.distance(foot.translation) < 1e-4,
        "{ankle:?}"
    );
    assert!(
        ankle.rotation.dot(foot.rotation).abs() > 1.0 - 1e-5,
        "a transform target also orients the tip: {:?}",
        ankle.rotation
    );
    let index = component(&frame, "index_l").translation;
    assert!(index.distance(reach) < 1e-4, "FABRIK tip {index}");
    let index_r = component(&frame, "index_r").translation;
    // CCD creeps near full extension (7.8e-4 m after 1,000 sweeps here), so its tolerance is 1 mm.
    assert!(
        index_r.distance(grab) < 1e-3,
        "CCD tip {index_r}: {:?}",
        report(&program, &frame, "ccd")
    );

    // Rotations only: every local translation and scale is the input's, bit for bit.
    for (j, (got, was)) in frame.pose().bones.iter().zip(&rest.bones).enumerate() {
        assert_eq!(
            (got.translation, got.scale),
            (was.translation, was.scale),
            "bone {j}"
        );
    }
    for (name, tolerance) in [("leg", 1e-4), ("fabrik", 1e-4), ("ccd", 1e-3)] {
        let r = report(&program, &frame, name);
        assert!(r.converged && !r.degenerate, "{name}: {r:?}");
        assert!(r.reach_error < tolerance, "{name}: {r:?}");
    }
    // The tip's real distance is the one reported.
    let r = report(&program, &frame, "fabrik");
    assert!(
        (r.reach_error - index.distance(reach)).abs() < 1e-5,
        "{r:?}"
    );
}

#[test]
fn two_bone_stretch_moves_the_mid_and_tip_bones() {
    let program = compiled(
        r#"controls: { "foot": Control(value: Vec3) },
        units: {
            "leg": TwoBoneIk(root: "thigh_l", mid: "shin_l", tip: "foot_l", target: Control("foot"), pole: Lit(Vec3((0.1, 0.5, 1.0))), max_stretch: Lit(F32(1.5)), weight: Lit(F32(1.0))),
        },
        forward: ["leg"]"#,
    );
    let mut frame = program.frame();
    // 0.84 m of leg, 1.0 m to the target: stretched by 1/0.84.
    let goal = Vec3::new(0.1, -0.08, 0.0);
    set_vec3(&program, &mut frame, "foot", goal);
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let ankle = component(&frame, "foot_l").translation;
    assert!(ankle.distance(goal) < 1e-4, "{ankle}");
    let knee = component(&frame, "shin_l").translation;
    let hip = component(&frame, "thigh_l").translation;
    assert!((knee.distance(hip) - 0.5).abs() < 1e-4, "upper bone {knee}");
    assert!(report(&program, &frame, "leg").converged);
}

#[test]
fn solver_stops_at_tolerance_or_max_iterations() {
    // Each arm reaches up and across to its own shoulder's front: the arm must fold.
    let body = |tolerance: f32, cap: &str| {
        format!(
            r#"controls: {{
                "left": Control(value: Vec3, initial: Vec3((0.3, 1.5, 0.15))),
                "right": Control(value: Vec3, initial: Vec3((-0.3, 1.5, 0.15))),
            }},
            units: {{
                "fabrik": FabrikIk(chain: {left}, target: Control("left"), tolerance: {tolerance:?}, {cap} weight: Lit(F32(1.0))),
                "ccd": CcdIk(chain: {right}, target: Control("right"), tolerance: {tolerance:?}, {cap} damping_deg: 0.0, weight: Lit(F32(1.0))),
            }},
            forward: ["fabrik", "ccd"]"#,
            left = names(&ARM),
            right = names(
                &ARM.map(|b| b.replace("_l", "_r"))
                    .each_ref()
                    .map(String::as_str)
            ),
        )
    };
    // A tolerance no float run reaches: each runs exactly its cap.
    let program = compiled(&body(1e-5, "max_iterations: 3,"));
    let mut frame = program.frame();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let fabrik = report(&program, &frame, "fabrik");
    let ccd = report(&program, &frame, "ccd");
    assert_eq!(
        (fabrik.iterations, ccd.iterations),
        (3, 3),
        "{:?}",
        frame.stats()
    );
    assert!(!fabrik.converged && !ccd.converged);
    assert!(fabrik.reach_error > 1e-5 && fabrik.reach_error.is_finite());
    assert_eq!(frame.stats().ik_iterations, 6, "iterations are summed");

    // A loose tolerance stops early, converged.
    let program = compiled(&body(0.05, "max_iterations: 1000,"));
    let mut frame = program.frame();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    for name in ["fabrik", "ccd"] {
        let r = report(&program, &frame, name);
        assert!(r.converged && r.reach_error <= 0.05, "{name}: {r:?}");
        assert!(r.iterations < 1000, "{name}: {r:?}");
    }

    // Without a cap, the default is small (16) and the rest shows in the reach error.
    let program = compiled(&body(1e-5, ""));
    let mut frame = program.frame();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    for name in ["fabrik", "ccd"] {
        let r = report(&program, &frame, name);
        assert!(r.iterations <= 16, "{name}: {r:?}");
        assert!(r.converged || r.iterations == 16, "{name}: {r:?}");
    }
}

#[test]
fn aim_unit_points_the_bone_at_a_control() {
    let program = compiled(
        r#"controls: { "aim": Control(value: Vec3, space: World) },
        units: {
            "point": Aim(bone: "hand_l", target: Control("aim"), aim_axis: NegY, up_axis: PosZ, up_target: None, weight: Lit(F32(1.0))),
        },
        forward: ["point"]"#,
    );
    let mut frame = program.frame();
    let goal = Vec3::new(1.0, 1.4, 0.8);
    set_vec3(&program, &mut frame, "aim", goal);
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let hand = component(&frame, "hand_l");
    let axis = hand.rotation * Vec3::NEG_Y;
    let want = (goal - hand.translation).normalize();
    assert!(angle(axis, want) < 1e-5, "{axis} vs {want}");
    let r = report(&program, &frame, "point");
    assert!(r.converged && r.reach_error < 1e-5, "{r:?}");
    assert_eq!(r.iterations, 0, "closed form");
    assert_eq!(
        frame.pose().bones[bone("hand_l")].translation,
        skeleton().rest_pose().bones[bone("hand_l")].translation
    );
}

#[test]
fn look_at_unit_follows_the_target_within_its_limit() {
    let program = compiled(
        r#"controls: { "look": Control(value: Vec3) },
        units: {
            "look": LookAt(chain: ["spine_2", "neck", "head"], weights: [0.2, 0.3, 0.5], target: Control("look"), aim_axis: PosZ, up_axis: PosY, limit_deg: Lit(F32(60.0))),
        },
        forward: ["look"]"#,
    );
    let mut frame = program.frame();
    let rest = frame.pose().clone();

    // Inside the limit: the head faces the target.
    let ahead = Vec3::new(2.0, 2.5, 6.0);
    set_vec3(&program, &mut frame, "look", ahead);
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let head = component(&frame, "head");
    let facing = head.rotation * Vec3::Z;
    let off = angle(facing, ahead - head.translation);
    assert!(off < 0.02, "the head faces the target ({off} rad)");
    let r = report(&program, &frame, "look");
    assert!(!r.clamped && !r.degenerate, "{r:?}");
    assert!((r.reach_error - off).abs() < 1e-5, "{r:?} vs {off}");
    for name in ["spine_2", "neck"] {
        let turned = component(&frame, name).rotation;
        assert!(
            turned.angle_between(Quat::IDENTITY) > 0.01,
            "{name} shares the turn"
        );
    }

    // Behind and to the side: clamped to the cone.
    frame.set_pose(&rest).unwrap();
    let behind = Vec3::new(4.0, 1.6, -3.0);
    set_vec3(&program, &mut frame, "look", behind);
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let facing = component(&frame, "head").rotation * Vec3::Z;
    let from_rest = angle(facing, Vec3::Z).to_degrees();
    assert!((from_rest - 60.0).abs() < 1e-2, "{from_rest}° from rest");
    let r = report(&program, &frame, "look");
    assert!(r.clamped && !r.converged, "{r:?}");
}

/// A hand rig with one constraint of `kind` on `hand_l`, driven by the `grip` transform control.
fn constraint_rig(kind: &str, input: &str, weight: f32, offset: bool) -> RigProgram {
    compiled(&format!(
        r#"controls: {{ "grip": Control(value: Transform, initial: {initial}) }},
        units: {{
            "c": {kind}(bone: "hand_l", {input}: Control("grip"), weight: Lit(F32({weight:?})), maintain_offset: {offset}),
        }},
        forward: ["c"]"#,
        initial = literal(&grip_start()),
    ))
}

/// A transform value in `.rig.ron` (a literal without its `Lit(…)`).
fn literal(t: &Transform) -> String {
    let text = lit(t);
    let inner = text.strip_prefix("Lit(").and_then(|s| s.strip_suffix(')'));
    inner.expect("a literal").to_owned()
}

fn grip_start() -> Transform {
    Transform {
        translation: Vec3::new(0.5, 1.0, 0.2),
        rotation: Quat::from_rotation_y(0.4),
        scale: Vec3::ONE,
    }
}

fn grip_moved() -> Transform {
    Transform {
        translation: Vec3::new(0.1, 1.3, 0.6),
        rotation: Quat::from_rotation_x(1.1) * Quat::from_rotation_z(-0.5),
        scale: Vec3::splat(1.5),
    }
}

#[test]
fn parent_constraint_with_maintain_offset_keeps_the_initial_offset() {
    let program = constraint_rig("ParentConstraint", "parent", 1.0, true);
    let mut frame = program.frame();
    let rest = component(&frame, "hand_l");

    // At bind the constraint changes nothing.
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    assert!(
        close(&component(&frame, "hand_l"), &rest, 1e-5),
        "{:?}",
        component(&frame, "hand_l")
    );

    // Moved, the hand keeps its bind offset from the grip: moved · start⁻¹ · rest.
    set_transform(&program, &mut frame, "grip", grip_moved());
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let start = concordia_anim::transform_matrix(&grip_start());
    let moved = concordia_anim::transform_matrix(&grip_moved());
    let want = matrix_transform(moved * start.inverse() * concordia_anim::transform_matrix(&rest));
    let got = component(&frame, "hand_l");
    assert!(close(&got, &want, 1e-4), "{got:?} vs {want:?}");

    // Without the offset, the hand snaps to the grip.
    let program = constraint_rig("ParentConstraint", "parent", 1.0, false);
    let mut frame = program.frame();
    set_transform(&program, &mut frame, "grip", grip_moved());
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let got = component(&frame, "hand_l");
    assert!(close(&got, &grip_moved(), 1e-4), "{got:?}");
}

#[test]
fn constraint_weight_blends_linearly_in_translation_and_by_slerp_in_rotation() {
    let w = 0.25;
    let goal = grip_moved();
    let run = |kind: &str, input: &str| {
        let program = constraint_rig(kind, input, w, false);
        let mut frame = program.frame();
        let rest = component(&frame, "hand_l");
        set_transform(&program, &mut frame, "grip", goal);
        program.evaluate(RigEvent::Forward, &mut frame).unwrap();
        (rest, component(&frame, "hand_l"))
    };

    let (rest, got) = run("ParentConstraint", "parent");
    let want = Transform {
        translation: rest.translation.lerp(goal.translation, w),
        rotation: rest.rotation.slerp(goal.rotation, w),
        scale: rest.scale.lerp(goal.scale, w),
    };
    assert!(close(&got, &want, 1e-4), "parent {got:?} vs {want:?}");

    let (rest, got) = run("PositionConstraint", "target");
    let want = Transform {
        translation: rest.translation.lerp(goal.translation, w),
        ..rest
    };
    assert!(close(&got, &want, 1e-4), "position {got:?} vs {want:?}");

    let (rest, got) = run("RotationConstraint", "target");
    let want = Transform {
        rotation: rest.rotation.slerp(goal.rotation, w),
        ..rest
    };
    assert!(close(&got, &want, 1e-4), "rotation {got:?} vs {want:?}");

    let (rest, got) = run("ScaleConstraint", "target");
    let want = Transform {
        scale: rest.scale.lerp(goal.scale, w),
        ..rest
    };
    assert!(close(&got, &want, 1e-4), "scale {got:?} vs {want:?}");
}

#[test]
fn limit_rotation_unit_clamps_swing_and_twist() {
    let program = compiled(
        r#"units: { "limit": LimitRotation(bone: "neck", swing_deg: Lit(F32(45.0)), twist_deg: Lit(F32(30.0))) },
        forward: ["limit"]"#,
    );
    let mut frame = program.frame();
    let neck = bone("neck");
    let mut pose = skeleton().rest_pose();

    // Inside both limits: untouched, bit for bit.
    pose.bones[neck].rotation = Quat::from_rotation_x(0.5) * Quat::from_rotation_y(0.3);
    frame.set_pose(&pose).unwrap();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    assert_eq!(bits(&frame.pose().bones[neck]), bits(&pose.bones[neck]));
    assert!(!report(&program, &frame, "limit").clamped);

    // An 80° bend and a 50° twist about the bone's axis (+Y, toward the head): 45° and 30°.
    pose.bones[neck].rotation =
        Quat::from_rotation_x(80f32.to_radians()) * Quat::from_rotation_y(50f32.to_radians());
    frame.set_pose(&pose).unwrap();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let (swing, twist) = swing_twist(frame.pose().bones[neck].rotation, Vec3::Y).unwrap();
    let swing_deg = swing.angle_between(Quat::IDENTITY).to_degrees();
    let twist_deg = twist.angle_between(Quat::IDENTITY).to_degrees();
    assert!((swing_deg - 45.0).abs() < 1e-3, "swing {swing_deg}");
    assert!((twist_deg - 30.0).abs() < 1e-3, "twist {twist_deg}");
    let swing_axis = swing.to_axis_angle().0;
    assert!(
        swing_axis.abs_diff_eq(Vec3::X, 1e-4),
        "the swing keeps its axis"
    );
    let r = report(&program, &frame, "limit");
    assert!(r.clamped && !r.degenerate, "{r:?}");
}

#[test]
fn distribute_rotation_spreads_a_turn_along_the_chain() {
    let program = compiled(
        r#"units: {
            "turn": QuatFromAxisAngle(axis: Lit(Vec3((0.0, 1.0, 0.0))), degrees: Lit(F32(60.0))),
            "spread": DistributeRotation(chain: ["spine_2", "neck", "head"], rotation: Out("turn", "result"), weights: [1.0, 1.0, 1.0]),
        },
        forward: ["spread"]"#,
    );
    let mut frame = program.frame();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    for (name, degrees) in [("spine_2", 20.0f32), ("neck", 40.0), ("head", 60.0)] {
        let got = component(&frame, name).rotation;
        let want = Quat::from_rotation_y(degrees.to_radians());
        assert!(turn_between(got, want) < 1e-5, "{name}: {got:?}");
    }
}

#[test]
fn chains_that_are_not_parent_to_child_are_compile_errors() {
    let bad = rig(r#"controls: { "reach": Control(value: Vec3) },
        units: { "ik": FabrikIk(chain: ["hand_l", "forearm_l"], target: Control("reach"), tolerance: 0.001, max_iterations: 10, weight: Lit(F32(1.0))) },
        forward: ["ik"]"#);
    let err = compile(&bad, &skeleton(), &BuiltinUnits).expect_err("a reversed chain");
    assert!(
        matches!(&err, RigError::BadUnit { unit, .. } if unit == "ik"),
        "{err}"
    );
    let crossed = rig(r#"controls: { "reach": Control(value: Vec3) },
        units: { "leg": TwoBoneIk(root: "thigh_l", mid: "shin_r", tip: "foot_r", target: Control("reach"), pole: Lit(Vec3((0.0, 0.0, 1.0))), max_stretch: Lit(F32(1.0)), weight: Lit(F32(1.0))) },
        forward: ["leg"]"#);
    let err = compile(&crossed, &skeleton(), &BuiltinUnits).expect_err("a crossed leg");
    assert!(matches!(&err, RigError::BadUnit { .. }), "{err}");
}

/// A case for the never-NaN property: where the targets and the pole go.
#[derive(Debug, Clone, Copy)]
enum Case {
    /// Anywhere within 1 km.
    Anywhere(Vec3, Vec3),
    /// Far beyond reach.
    Beyond(Vec3),
    /// The target within reach along an axis from the hip, the pole on that line (`k` times as
    /// far). A target beyond reach straightens the leg, which needs no pole.
    PoleOnLine(Vec3, f32, f32),
    /// The target on the hip.
    AtTheRoot(Vec3),
}

fn vec3(range: f32) -> impl Strategy<Value = Vec3> {
    (-range..range, -range..range, -range..range).prop_map(|(x, y, z)| Vec3::new(x, y, z))
}

fn case() -> impl Strategy<Value = Case> {
    prop_oneof![
        (vec3(1000.0), vec3(1000.0)).prop_map(|(t, p)| Case::Anywhere(t, p)),
        vec3(1.0).prop_map(|d| Case::Beyond(d.normalize_or(Vec3::X) * 50.0)),
        (0usize..6, 0.05f32..0.8, -3.0f32..3.0).prop_map(|(a, s, k)| {
            let axes = [
                Vec3::X,
                Vec3::NEG_X,
                Vec3::Y,
                Vec3::NEG_Y,
                Vec3::Z,
                Vec3::NEG_Z,
            ];
            Case::PoleOnLine(axes[a], s, k)
        }),
        vec3(1.0).prop_map(Case::AtTheRoot),
    ]
}

fn degenerate_rig() -> RigProgram {
    compiled(&format!(
        r#"controls: {{ "target": Control(value: Vec3), "pole": Control(value: Vec3), "weight": Control(value: F32, limits: (min: F32(0.0), max: F32(1.0))) }},
        units: {{
            "leg": TwoBoneIk(root: "thigh_l", mid: "shin_l", tip: "foot_l", target: Control("target"), pole: Control("pole"), max_stretch: Lit(F32(1.2)), weight: Control("weight")),
            "fabrik": FabrikIk(chain: {right_leg}, target: Control("target"), tolerance: 0.001, max_iterations: 8, weight: Control("weight")),
            "ccd": CcdIk(chain: {arm}, target: Control("target"), tolerance: 0.001, max_iterations: 8, damping_deg: 20.0, weight: Control("weight")),
            "aim": Aim(bone: "hand_r", target: Control("target"), aim_axis: NegY, up_axis: PosZ, up_target: Some(Control("pole")), weight: Control("weight")),
            "look": LookAt(chain: ["spine_2", "neck", "head"], weights: [0.2, 0.3, 0.5], target: Control("target"), aim_axis: PosZ, up_axis: PosY, limit_deg: Lit(F32(70.0))),
        }},
        forward: ["leg", "fabrik", "ccd", "aim", "look"]"#,
        right_leg = names(
            &LEG.map(|b| b.replace("_l", "_r"))
                .each_ref()
                .map(String::as_str)
        ),
        arm = names(&ARM),
    ))
}

proptest! {
    #[test]
    fn unreachable_targets_and_degenerate_poles_are_reported_never_nan(case in case(), weight in 0.0f32..=1.0) {
        let program = degenerate_rig();
        let mut frame = program.frame();
        let hip = component(&frame, "thigh_l").translation;
        let (target, pole) = match case {
            Case::Anywhere(t, p) => (t, p),
            Case::Beyond(d) => (hip + d, hip + Vec3::Z),
            Case::PoleOnLine(axis, s, k) => (hip + axis * s, hip + axis * k),
            Case::AtTheRoot(p) => (hip, hip + p),
        };
        set_vec3(&program, &mut frame, "target", target);
        set_vec3(&program, &mut frame, "pole", pole);
        frame.set_control(program.control("weight").unwrap(), Value::F32(weight)).unwrap();
        program.evaluate(RigEvent::Forward, &mut frame).unwrap();

        for (j, t) in frame.pose().bones.iter().enumerate() {
            prop_assert!(
                t.translation.is_finite() && t.rotation.is_finite() && t.scale.is_finite(),
                "bone {} is {:?}", j, t
            );
        }
        let stats = frame.stats();
        prop_assert_eq!(stats.solvers.len(), 5, "every solver reports: {:?}", stats);
        for s in &stats.solvers {
            prop_assert!(s.reach_error.is_finite() && s.reach_error >= 0.0, "{:?}", s);
        }
        let leg = report(&program, &frame, "leg");
        let reach = 0.84 * 1.2;
        if hip.distance(target) > reach + 1e-3 {
            prop_assert!(!leg.converged, "{:?}", leg);
            prop_assert!(leg.reach_error >= hip.distance(target) - reach - 1e-3, "{:?}", leg);
        }
        if matches!(case, Case::PoleOnLine(..) | Case::AtTheRoot(_)) {
            prop_assert!(leg.degenerate, "{:?} for {:?}", leg, case);
        }
    }
}
