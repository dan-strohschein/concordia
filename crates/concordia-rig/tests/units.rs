//! The IK, orientation and constraint units over the evaluator (12.4b), on the gate's mannequin.

mod support;

use std::sync::Arc;

use concordia_anim::{Joint, Pose, Skeleton, blend_transform, matrix_transform};
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_rig::format::{ControlValue, Value};
use concordia_rig::program::{
    Operand, Register, RigError, RigEvent, RigFrame, RigProgram, SolverGoal, SolverReport,
    SolverStats, compile,
};
use concordia_rig::read_rig_with;
use concordia_rig::solve::orient::{limit_rotation, swing_twist};
use concordia_rig::unit::{
    BuiltinUnits, FieldType, InputDesc, PinType, Purity, RigUnit, UnitCatalog, UnitDescriptor,
};
use concordia_rig::world::{Hit, RigWorld};
use concordia_scene::builtin::Transform;
use proptest::prelude::*;
use support::arm::{bits, close, lit, pose_bits, rig, rig_text};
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

/// The rig debug view's data (12.13a): each reaching solver reports its chain, target and pole.
#[test]
fn reaching_solvers_report_their_chain_target_and_pole() {
    let program = compiled(&ik_rig(1.0));
    let mut frame = program.frame();
    let (foot, reach, grab) = ik_goals(&program, &mut frame);
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let goal = |name: &str| report(&program, &frame, name).goal;
    let ix = |b: &str| bone(b) as u32;
    assert_eq!(
        goal("leg"),
        Some(SolverGoal {
            root: ix("thigh_l"),
            tip: ix("foot_l"),
            target: foot.translation,
            pole: Some(Vec3::new(0.1, 0.5, 1.0)),
        })
    );
    assert_eq!(
        goal("fabrik"),
        Some(SolverGoal {
            root: ix("upper_arm_l"),
            tip: ix("index_l"),
            target: reach,
            pole: None,
        })
    );
    assert_eq!(
        goal("ccd").map(|g| (g.root, g.tip, g.target)),
        Some((ix("upper_arm_r"), ix("index_r"), grab))
    );
    let limited = compiled(
        r#"units: { "limit": LimitRotation(bone: "shin_l", swing_deg: Lit(F32(10.0)), twist_deg: Lit(F32(10.0))) },
        forward: ["limit"]"#,
    );
    let mut frame = limited.frame();
    limited.evaluate(RigEvent::Forward, &mut frame).unwrap();
    assert_eq!(
        report(&limited, &frame, "limit").goal,
        None,
        "limits reach for nothing"
    );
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
    let thigh = bone("thigh_l");
    assert_eq!(
        frame.pose().bones[thigh].translation,
        skeleton().rest_pose().bones[thigh].translation,
        "the root never moves"
    );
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
    // The tightest tolerance a rig may set, with a cap too low to reach it: each runs exactly
    // its cap. (With exact small turns, 12.15, CCD reaches 1e-5 on this arm in 3 iterations.)
    let program = compiled(&body(1e-6, "max_iterations: 2,"));
    let mut frame = program.frame();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let fabrik = report(&program, &frame, "fabrik");
    let ccd = report(&program, &frame, "ccd");
    assert_eq!(
        (fabrik.iterations, ccd.iterations),
        (2, 2),
        "{:?}",
        frame.stats()
    );
    assert!(!fabrik.converged && !ccd.converged, "{:?}", frame.stats());
    assert!(fabrik.reach_error > 1e-6 && fabrik.reach_error.is_finite());
    assert!(ccd.reach_error > 1e-6 && ccd.reach_error.is_finite());
    assert_eq!(frame.stats().ik_iterations, 4, "iterations are summed");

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

// ---- Contracts the mutation sweep asked for ---------------------------------------------------

/// The pose after one forward evaluation of `body` with control `w` (an `F32`) at `weight`.
fn weighted_pose(body: &str, weight: f32) -> Pose {
    let program = compiled(body);
    let mut frame = program.frame();
    let slot = program.control("w").expect("a weight control");
    frame.set_control(slot, Value::F32(weight)).unwrap();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    frame.pose().clone()
}

#[test]
fn partial_weights_blend_each_bone_from_the_input_to_the_solved_pose() {
    let controls = r#"controls: {
        "w": Control(value: F32),
        "goal": Control(value: Vec3, initial: Vec3((0.3, 1.2, 0.35))),
        "foot": Control(value: Vec3, initial: Vec3((0.1, 0.3, 0.25))),
    },"#;
    let units = [
        r#""u": TwoBoneIk(root: "thigh_l", mid: "shin_l", tip: "foot_l", target: Control("foot"), pole: Lit(Vec3((0.1, 0.5, 1.0))), max_stretch: Lit(F32(1.0)), weight: Control("w"))"#.to_owned(),
        format!(r#""u": FabrikIk(chain: {}, target: Control("goal"), tolerance: 0.0001, max_iterations: 50, weight: Control("w"))"#, names(&ARM)),
        format!(r#""u": CcdIk(chain: {}, target: Control("goal"), tolerance: 0.0001, max_iterations: 50, damping_deg: 0.0, weight: Control("w"))"#, names(&ARM)),
        r#""u": Aim(bone: "hand_l", target: Control("goal"), aim_axis: NegY, up_axis: PosZ, up_target: None, weight: Control("w"))"#.to_owned(),
    ];
    let rest = skeleton().rest_pose();
    for unit in units {
        let body = format!(r#"{controls} units: {{ {unit} }}, forward: ["u"]"#);
        let solved = weighted_pose(&body, 1.0);
        let partial = weighted_pose(&body, 0.3);
        let mut moved = 0;
        for (j, ((got, full), input)) in partial
            .bones
            .iter()
            .zip(&solved.bones)
            .zip(&rest.bones)
            .enumerate()
        {
            let want = blend_transform(input, full, 0.3);
            assert!(
                close(got, &want, 1e-6),
                "{unit}: bone {j}: {got:?} vs {want:?}"
            );
            moved += usize::from(!close(full, input, 1e-4));
        }
        assert!(moved > 0, "{unit} moved nothing at full weight");
    }
}

/// Two maintain-offset constraints on separate hands, their grips moved before any evaluation.
#[test]
fn every_maintained_offset_is_captured_at_bind_in_its_own_slot() {
    let start_r = Transform {
        translation: Vec3::new(-0.4, 1.1, 0.3),
        rotation: Quat::from_rotation_z(0.7),
        scale: Vec3::ONE,
    };
    let program = compiled(&format!(
        r#"controls: {{
            "grip_l": Control(value: Transform, initial: {left}),
            "grip_r": Control(value: Transform, initial: {right}),
        }},
        units: {{
            "left": ParentConstraint(bone: "hand_l", parent: Control("grip_l"), weight: Lit(F32(1.0)), maintain_offset: true),
            "right": ParentConstraint(bone: "hand_r", parent: Control("grip_r"), weight: Lit(F32(1.0)), maintain_offset: true),
        }},
        forward: ["left", "right"]"#,
        left = literal(&grip_start()),
        right = literal(&start_r),
    ));
    let mut frame = program.frame();
    let rest = (component(&frame, "hand_l"), component(&frame, "hand_r"));
    let moved_r = Transform {
        translation: Vec3::new(-0.1, 1.5, 0.2),
        rotation: Quat::from_rotation_x(-0.6),
        scale: Vec3::ONE,
    };
    set_transform(&program, &mut frame, "grip_l", grip_moved());
    set_transform(&program, &mut frame, "grip_r", moved_r);
    for _ in 0..2 {
        program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    }
    let m = concordia_anim::transform_matrix;
    let want = |moved: &Transform, start: &Transform, rest: &Transform| {
        matrix_transform(m(moved) * m(start).inverse() * m(rest))
    };
    let left = component(&frame, "hand_l");
    let right = component(&frame, "hand_r");
    assert!(
        close(&left, &want(&grip_moved(), &grip_start(), &rest.0), 1e-4),
        "{left:?}"
    );
    assert!(
        close(&right, &want(&moved_r, &start_r, &rest.1), 1e-4),
        "{right:?}"
    );
}

#[test]
fn aim_without_an_up_target_rolls_toward_world_up() {
    let program = compiled(
        r#"controls: { "aim": Control(value: Vec3) },
        units: { "point": Aim(bone: "hand_l", target: Control("aim"), aim_axis: NegY, up_axis: PosZ, up_target: None, weight: Lit(F32(1.0))) },
        forward: ["point"]"#,
    );
    let mut frame = program.frame();
    let turned = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    frame
        .set_world(Transform {
            rotation: turned,
            ..Transform::default()
        })
        .unwrap();
    set_vec3(&program, &mut frame, "aim", Vec3::new(0.34, 1.0, 1.0));
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let hand = turned * component(&frame, "hand_l").rotation;
    let (aim, up) = (hand * Vec3::NEG_Y, hand * Vec3::Z);
    let want = (Vec3::Y - aim * Vec3::Y.dot(aim)).normalize();
    assert!(
        angle(up, want) < 1e-4,
        "up {up} vs world up across the aim {want}"
    );
}

#[test]
fn aim_with_its_up_target_on_the_aim_line_is_reported_degenerate() {
    let program = compiled(
        r#"controls: { "aim": Control(value: Vec3, initial: Vec3((1.0, 1.4, 0.8))) },
        units: { "point": Aim(bone: "hand_l", target: Control("aim"), aim_axis: NegY, up_axis: PosZ, up_target: Some(Control("aim")), weight: Lit(F32(1.0))) },
        forward: ["point"]"#,
    );
    let mut frame = program.frame();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let r = report(&program, &frame, "point");
    assert!(r.degenerate && r.converged, "{r:?}");
}

/// A floor at world y = 0.
struct Floor;

impl RigWorld for Floor {
    fn raycast(&self, from: Vec3, dir: Vec3, max_distance: f32) -> Option<Hit> {
        let distance = -from.y / dir.y;
        (distance.is_finite() && (0.0..=max_distance).contains(&distance)).then(|| Hit {
            position: from + dir * distance,
            normal: Vec3::Y,
            distance,
        })
    }
}

#[test]
fn ground_probe_casts_through_a_turned_and_scaled_world() {
    let program = compiled(
        r#"controls: { "hit": Control(value: Bool), "at": Control(value: Vec3), "up": Control(value: Vec3) },
        units: {
            "probe": GroundProbe(from: Lit(Vec3((1.0, 0.0, 0.0))), direction: Lit(Vec3((-1.0, 0.0, 0.0))), max_distance: Lit(F32(3.0))),
            "hit": SetControl(control: "hit", value: Out("probe", "hit")),
            "at": SetControl(control: "at", value: Out("probe", "position")),
            "up": SetControl(control: "up", value: Out("probe", "normal")),
        },
        forward: ["hit", "at", "up"]"#,
    );
    let mut frame = program.frame();
    frame.set_rig_world(Some(Arc::new(Floor)));
    // Component +X is world +Y, scaled 2, raised 3: the ray starts at world (0, 5, 0) and falls
    // 5 world metres (2.5 component metres, inside the 3 allowed) to the floor.
    frame
        .set_world(Transform {
            translation: Vec3::new(0.0, 3.0, 0.0),
            rotation: Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            scale: Vec3::splat(2.0),
        })
        .unwrap();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let get = |name: &str| frame.control(program.control(name).unwrap());
    assert_eq!(get("hit"), Some(Value::Bool(true)));
    let Some(Value::Vec3(at)) = get("at") else {
        panic!()
    };
    let Some(Value::Vec3(up)) = get("up") else {
        panic!()
    };
    assert!(at.abs_diff_eq(Vec3::new(-1.5, 0.0, 0.0), 1e-5), "{at}");
    assert!(
        up.abs_diff_eq(Vec3::X, 1e-5),
        "world up is component +X: {up}"
    );
}

/// A custom unit that reports `1 / reach` as its reach error.
struct Reporter(UnitDescriptor);

impl RigUnit for Reporter {
    fn descriptor(&self) -> &UnitDescriptor {
        &self.0
    }

    fn evaluate(&self, inputs: &[Operand], _outputs: &[Register], frame: &mut RigFrame) {
        let reach = frame.f32(inputs[0]);
        frame.record_solver(SolverReport {
            iterations: 2,
            reach_error: 1.0 / reach,
            ..SolverReport::default()
        });
    }
}

struct ReporterCatalog(Arc<Reporter>);

impl UnitCatalog for ReporterCatalog {
    fn custom(&self, name: &str) -> Option<UnitDescriptor> {
        (name == "test/report").then(|| self.0.0.clone())
    }

    fn custom_unit(&self, name: &str) -> Option<Arc<dyn RigUnit>> {
        (name == "test/report").then(|| Arc::clone(&self.0) as Arc<dyn RigUnit>)
    }
}

#[test]
fn stats_record_a_non_finite_reach_as_max_and_find_each_unit_by_index() {
    let catalog = ReporterCatalog(Arc::new(Reporter(UnitDescriptor {
        name: "test/report".into(),
        doc: "Reports 1 / reach.".into(),
        purity: Purity::Mutating,
        invertible: false,
        inputs: vec![InputDesc {
            name: "reach".into(),
            ty: FieldType::Pin {
                ty: PinType::Is(ControlValue::F32),
                range: None,
                optional: false,
            },
            doc: "The reach.".into(),
        }],
        outputs: Vec::new(),
    })));
    let text = rig_text(
        r#"units: {
            "a": Custom(unit: "test/report", args: { "reach": Lit(F32(0.0)) }),
            "b": Custom(unit: "test/report", args: { "reach": Lit(F32(2.0)) }),
        },
        forward: ["a", "b"]"#,
    );
    let rig = read_rig_with(&text, None, &catalog).unwrap_or_else(|e| panic!("{e:#?}"));
    let program = compile(&rig, &skeleton(), &catalog).unwrap_or_else(|e| panic!("{e}"));
    let mut frame = program.frame();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let stats = frame.stats();
    assert_eq!(stats.solver(0).map(|s| s.reach_error), Some(f32::MAX));
    assert_eq!(stats.solver(1).map(|s| s.reach_error), Some(0.5));
    assert_eq!(stats.solver(1).map(|s| s.unit), Some(1));
    assert_eq!(stats.ik_iterations, 4);
}

#[test]
fn refused_inputs_are_degenerate_with_the_reach_left() {
    let program = compiled(&format!(
        r#"controls: {{
            "stretch": Control(value: F32, initial: F32(0.5)),
            "foot": Control(value: Vec3, initial: Vec3((0.1, 0.3, 0.25))),
            "goal": Control(value: Vec3, initial: Vec3((0.3, 1.2, 0.35))),
        }},
        units: {{
            "leg": TwoBoneIk(root: "thigh_l", mid: "shin_l", tip: "foot_l", target: Control("foot"), pole: Lit(Vec3((0.1, 0.5, 1.0))), max_stretch: Control("stretch"), weight: Lit(F32(1.0))),
            "fabrik": FabrikIk(chain: {arm}, target: Control("goal"), tolerance: 0.001, weight: Lit(F32(1.0))),
        }},
        forward: ["leg", "fabrik"]"#,
        arm = names(&ARM),
    ));
    let mut frame = program.frame();
    // A stretch under 1 refuses the leg; a zero-scale shoulder has no rotation to solve from.
    let mut pose = skeleton().rest_pose();
    pose.bones[bone("upper_arm_l")].scale = Vec3::ZERO;
    frame.set_pose(&pose).unwrap();
    let before = pose_bits(frame.pose());
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    assert_eq!(pose_bits(frame.pose()), before, "a refusal writes nothing");
    let leg = report(&program, &frame, "leg");
    let ankle = component_of(&pose, "foot_l").translation;
    assert!(leg.degenerate && !leg.converged, "{leg:?}");
    assert!(
        (leg.reach_error - ankle.distance(Vec3::new(0.1, 0.3, 0.25))).abs() < 1e-6,
        "{leg:?}"
    );
    let arm = report(&program, &frame, "fabrik");
    let tip = component_of(&pose, "index_l").translation;
    assert!(arm.degenerate && !arm.converged, "{arm:?}");
    assert!(
        (arm.reach_error - tip.distance(Vec3::new(0.3, 1.2, 0.35))).abs() < 1e-6,
        "{arm:?}"
    );
}

#[test]
fn a_zero_length_bone_is_reported_degenerate() {
    let program = compiled(&format!(
        r#"controls: {{ "goal": Control(value: Vec3, initial: Vec3((0.3, 1.2, 0.35))) }},
        units: {{ "fabrik": FabrikIk(chain: {arm}, target: Control("goal"), tolerance: 0.001, weight: Lit(F32(1.0))) }},
        forward: ["fabrik"]"#,
        arm = names(&ARM),
    ));
    let mut frame = program.frame();
    let mut pose = skeleton().rest_pose();
    pose.bones[bone("hand_l")].translation = Vec3::ZERO;
    frame.set_pose(&pose).unwrap();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let r = report(&program, &frame, "fabrik");
    assert!(r.degenerate, "{r:?}");
}

/// The left arm's pose after one iteration of `solver` toward a target across the body.
fn one_iteration(solver: &str, extra: &str) -> (Pose, SolverStats) {
    let program = compiled(&format!(
        r#"controls: {{ "goal": Control(value: Vec3, initial: Vec3((-0.2, 1.3, 0.3))) }},
        units: {{ "ik": {solver}(chain: {arm}, target: Control("goal"), tolerance: 0.00001, max_iterations: 1, {extra} weight: Lit(F32(1.0))) }},
        forward: ["ik"]"#,
        arm = names(&ARM),
    ));
    let mut frame = program.frame();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let r = report(&program, &frame, "ik");
    (frame.pose().clone(), r)
}

#[test]
fn ccd_damping_caps_each_joint_step_in_degrees() {
    let rest = skeleton().rest_pose();
    let (damped, r) = one_iteration("CcdIk", "damping_deg: 5.0,");
    assert!(!r.degenerate, "{r:?}");
    let mut turned = 0;
    for name in &ARM[..3] {
        let j = bone(name);
        let step = turn_between(rest.bones[j].rotation, damped.bones[j].rotation).to_degrees();
        assert!(step <= 5.0 + 1e-3, "{name} turned {step}°");
        turned += usize::from(step > 1.0);
    }
    assert!(turned > 0, "the damped sweep still turns the arm");

    // CCD and FABRIK are different solvers: one iteration of each ends somewhere else.
    let (ccd, _) = one_iteration("CcdIk", "damping_deg: 0.0,");
    let (fabrik, _) = one_iteration("FabrikIk", "");
    let differs = ccd
        .bones
        .iter()
        .zip(&fabrik.bones)
        .any(|(a, b)| !close(a, b, 1e-3));
    assert!(differs, "CCD ran FABRIK");
}

/// A rig of one unit `body`, compiled on the mannequin.
fn compile_one(unit: &str) -> Result<RigProgram, RigError> {
    let body = format!(
        r#"controls: {{ "goal": Control(value: Vec3) }}, units: {{ "u": {unit} }}, forward: ["u"]"#
    );
    compile(&rig(&body), &skeleton(), &BuiltinUnits)
}

/// A straight chain of `n` bones, `b0` to `b{n-1}`.
fn long_skeleton(n: usize) -> Skeleton {
    let joints = (0..n)
        .map(|i| Joint {
            name: format!("b{i}"),
            parent: i.checked_sub(1),
            offset: Mat4::IDENTITY,
            rest: Transform {
                translation: Vec3::Y * 0.1,
                ..Transform::default()
            },
            inverse_bind: Mat4::IDENTITY,
        })
        .collect();
    Skeleton::new(joints).expect("a chain")
}

#[test]
fn bad_unit_settings_are_compile_errors() {
    let bad = |unit: &str| match compile_one(unit) {
        Err(RigError::BadUnit { .. }) => {}
        other => panic!("{unit}: {:?}", other.map(|_| "compiled")),
    };
    bad(
        r#"LookAt(chain: ["spine_2", "neck", "head"], weights: [0.0, 0.0, 0.0], target: Control("goal"), aim_axis: PosZ, up_axis: PosY, limit_deg: Lit(F32(60.0)))"#,
    );
    bad(
        r#"DistributeRotation(chain: ["neck", "head"], rotation: Lit(Rotation((0.0, 0.0, 0.0, 1.0))), weights: [0.0, 0.0])"#,
    );
    bad(
        r#"Aim(bone: "head", target: Control("goal"), aim_axis: PosX, up_axis: NegX, up_target: None, weight: Lit(F32(1.0)))"#,
    );
    bad(
        r#"LookAt(chain: ["head"], weights: [1.0], target: Control("goal"), aim_axis: NegZ, up_axis: PosZ, limit_deg: Lit(F32(60.0)))"#,
    );
    // max_iterations 0 never reaches the compiler: validation refuses it first.
    let zero_cap = rig_text(&format!(
        r#"controls: {{ "goal": Control(value: Vec3) }},
        units: {{ "u": FabrikIk(chain: {}, target: Control("goal"), tolerance: 0.001, max_iterations: 0, weight: Lit(F32(1.0))) }},
        forward: ["u"]"#,
        names(&ARM)
    ));
    assert!(concordia_rig::read_rig(&zero_cap).is_err());

    // A chain may skip bones (a grandparent), but never climb.
    compile_one(r#"FabrikIk(chain: ["upper_arm_l", "hand_l", "index_l"], target: Control("goal"), tolerance: 0.001, weight: Lit(F32(1.0)))"#)
        .unwrap_or_else(|e| panic!("{e}"));

    // 64 bones is the solvers' cap; 65 is refused.
    let skeleton = long_skeleton(66);
    let chain = |n: usize| {
        let bones: Vec<String> = (0..n).map(|i| format!("{:?}", format!("b{i}"))).collect();
        rig(&format!(
            r#"controls: {{ "goal": Control(value: Vec3) }},
            units: {{ "u": FabrikIk(chain: [{}], target: Control("goal"), tolerance: 0.001, weight: Lit(F32(1.0))) }},
            forward: ["u"]"#,
            bones.join(", ")
        ))
    };
    compile(&chain(64), &skeleton, &BuiltinUnits).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(
        compile(&chain(65), &skeleton, &BuiltinUnits),
        Err(RigError::BadUnit { .. })
    ));
}

#[test]
fn limit_rotation_on_a_leaf_twists_about_y_and_measures_from_a_turned_rest() {
    // A leaf (the index finger) has no child to give its axis: +Y.
    let program = compiled(
        r#"units: { "limit": LimitRotation(bone: "index_l", swing_deg: Lit(F32(45.0)), twist_deg: Lit(F32(30.0))) },
        forward: ["limit"]"#,
    );
    let mut frame = program.frame();
    let mut pose = skeleton().rest_pose();
    pose.bones[bone("index_l")].rotation = Quat::from_rotation_y(50f32.to_radians());
    frame.set_pose(&pose).unwrap();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let got = frame.pose().bones[bone("index_l")].rotation;
    let want = Quat::from_rotation_y(30f32.to_radians());
    assert!(turn_between(got, want) < 1e-5, "{got:?}");

    // A rest turned 90° about z: the limit applies to rest⁻¹ · local, not local · rest⁻¹.
    let rest = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let turned = Skeleton::new(vec![
        Joint {
            name: "base".into(),
            parent: None,
            offset: Mat4::IDENTITY,
            rest: Transform {
                rotation: rest,
                ..Transform::default()
            },
            inverse_bind: Mat4::IDENTITY,
        },
        Joint {
            name: "tip".into(),
            parent: Some(0),
            offset: Mat4::IDENTITY,
            rest: Transform {
                translation: Vec3::Y,
                ..Transform::default()
            },
            inverse_bind: Mat4::IDENTITY,
        },
    ])
    .unwrap();
    let limit = rig(
        r#"units: { "limit": LimitRotation(bone: "base", swing_deg: Lit(F32(45.0)), twist_deg: Lit(F32(30.0))) }, forward: ["limit"]"#,
    );
    let program = compile(&limit, &turned, &BuiltinUnits).unwrap();
    let mut frame = program.frame();
    let mut pose = turned.rest_pose();
    pose.bones[0].rotation = rest * Quat::from_rotation_x(80f32.to_radians());
    frame.set_pose(&pose).unwrap();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let want = rest
        * limit_rotation(
            Quat::from_rotation_x(80f32.to_radians()),
            Vec3::Y,
            45.0,
            30.0,
        )
        .unwrap()
        .rotation;
    let got = frame.pose().bones[0].rotation;
    assert!(turn_between(got, want) < 1e-5, "{got:?} vs {want:?}");
    assert!(report(&program, &frame, "limit").converged);
}

#[test]
fn constraint_weights_clamp_vector_drivers_fit_their_channel_and_bad_offsets_refuse() {
    // A weight above 1 (from a control without limits) acts as 1.
    let program = compiled(&format!(
        r#"controls: {{ "w": Control(value: F32, initial: F32(1.5)), "grip": Control(value: Transform, initial: {grip}) }},
        units: {{ "c": ParentConstraint(bone: "hand_l", parent: Control("grip"), weight: Control("w"), maintain_offset: false) }},
        forward: ["c"]"#,
        grip = literal(&grip_moved()),
    ));
    let mut frame = program.frame();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let hand = component(&frame, "hand_l");
    assert!(close(&hand, &grip_moved(), 1e-4), "{hand:?}");
    let r = report(&program, &frame, "c");
    assert!(r.converged && !r.degenerate, "{r:?}");

    // A vector drives a scale constraint's scale and a position constraint's translation.
    let program = compiled(
        r#"controls: { "v": Control(value: Vec3, initial: Vec3((1.5, 1.5, 1.5))) },
        units: {
            "scale": ScaleConstraint(bone: "hand_l", target: Control("v"), weight: Lit(F32(1.0)), maintain_offset: false),
            "position": PositionConstraint(bone: "hand_r", target: Control("v"), weight: Lit(F32(1.0)), maintain_offset: false),
        },
        forward: ["scale", "position"]"#,
    );
    let mut frame = program.frame();
    let rest_l = component(&frame, "hand_l");
    let rest_r = component(&frame, "hand_r");
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let scaled = component(&frame, "hand_l");
    let want = Transform {
        scale: Vec3::splat(1.5),
        ..rest_l
    };
    assert!(close(&scaled, &want, 1e-5), "{scaled:?}");
    let placed = component(&frame, "hand_r");
    let want = Transform {
        translation: Vec3::splat(1.5),
        ..rest_r
    };
    assert!(close(&placed, &want, 1e-5), "{placed:?}");

    // A driver of zero scale has no offset to keep: refused, nothing written.
    let flat = Transform {
        scale: Vec3::ZERO,
        ..grip_start()
    };
    let program = compiled(&format!(
        r#"controls: {{ "grip": Control(value: Transform, initial: {grip}) }},
        units: {{ "c": ParentConstraint(bone: "hand_l", parent: Control("grip"), weight: Lit(F32(1.0)), maintain_offset: true) }},
        forward: ["c"]"#,
        grip = literal(&flat),
    ));
    let mut frame = program.frame();
    let before = pose_bits(frame.pose());
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    assert_eq!(pose_bits(frame.pose()), before);
    let r = report(&program, &frame, "c");
    assert!(r.degenerate && !r.converged, "{r:?}");
}

#[test]
fn closed_form_units_report_converged() {
    let program = compiled(
        r#"units: {
            "turn": QuatFromAxisAngle(axis: Lit(Vec3((0.0, 1.0, 0.0))), degrees: Lit(F32(30.0))),
            "spread": DistributeRotation(chain: ["neck", "head"], rotation: Out("turn", "result"), weights: [1.0, 1.0]),
        },
        forward: ["spread"]"#,
    );
    let mut frame = program.frame();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let r = report(&program, &frame, "spread");
    assert!(
        r.converged && !r.degenerate && r.reach_error == 0.0,
        "{r:?}"
    );
}

#[test]
fn two_bone_stretch_keeps_the_root_bit_for_bit_under_a_turned_offset_parent() {
    // The arm hangs from a spine turned 90° with a joint offset: recomputing the root's local
    // translation from its own position would round differently.
    let arm = support::arm::skeleton();
    let body = rig(
        r#"controls: { "goal": Control(value: Vec3, initial: Vec3((0.0, 2.0, 1.2))) },
        units: { "ik": TwoBoneIk(root: "arm", mid: "hand", tip: "finger", target: Control("goal"), pole: Lit(Vec3((1.0, 2.3, 0.5))), max_stretch: Lit(F32(1.5)), weight: Lit(F32(1.0))) },
        forward: ["ik"]"#,
    );
    let program = compile(&body, &arm, &BuiltinUnits).unwrap();
    let mut frame = program.frame();
    let mut pose = arm.rest_pose();
    pose.bones[support::arm::SPINE].rotation = Quat::from_rotation_z(1.234);
    pose.bones[support::arm::ARM].translation = Vec3::new(0.731, 0.177, -0.093);
    frame.set_pose(&pose).unwrap();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let r = report(&program, &frame, "ik");
    assert!(r.converged, "{r:?}");
    assert_eq!(
        bits(&frame.pose().bones[support::arm::ARM])[..3],
        bits(&pose.bones[support::arm::ARM])[..3],
        "the root's translation is untouched"
    );
}
