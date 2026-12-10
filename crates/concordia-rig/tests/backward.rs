//! Setup and backward solve (12.5) on the gate's mannequin rig (`examples/m12-rig`): setup places
//! the controls at bind, backward turns poses into controls, and the two round-trip.

mod support;

use concordia_anim::{Pose, matrix_transform};
use concordia_core::math::{EulerRot, Quat, Vec3};
use concordia_rig::format::Value;
use concordia_rig::program::{Controls, RigEvent, RigProgram, compile};
use concordia_rig::unit::BuiltinUnits;
use concordia_rig::{Rig, RigDiagnosticKind, read_rig_with, validate_with, warnings, write_rig};
use concordia_scene::builtin::Transform;
use proptest::prelude::*;
use support::mannequin::{bone, skeleton, walk};

/// The gate's leg-IK mannequin rig.
const RIG: &str = include_str!("../../../examples/m12-rig/assets/anim/rigs/mannequin.rig.ron");
/// Per-bone position tolerance of a round trip (metres).
const POSITION: f32 = 1e-4;
/// Per-bone rotation tolerance of a round trip (radians).
const ROTATION: f32 = 1e-4;
/// The walk's frames per second and frames per loop.
const WALK_FPS: f32 = 30.0;
const WALK_FRAMES: u32 = 48;

fn mannequin_rig() -> Rig {
    read_rig_with(RIG, None, &BuiltinUnits).unwrap_or_else(|e| panic!("{e:#?}"))
}

fn program() -> RigProgram {
    compile(&mannequin_rig(), &skeleton(), &BuiltinUnits).unwrap_or_else(|e| panic!("{e}"))
}

/// Every bone's component transform in `pose`.
fn components(pose: &Pose) -> Vec<Transform> {
    skeleton()
        .model_space(pose)
        .expect("a mannequin pose")
        .into_iter()
        .map(matrix_transform)
        .collect()
}

/// The angle between two rotations, accurate near 0.
fn turn(a: Quat, b: Quat) -> f32 {
    let d = a.inverse() * b;
    2.0 * d.xyz().length().atan2(d.w.abs())
}

/// Asserts every bone of `got` is within the round-trip tolerances of `want`.
fn assert_same_pose(want: &Pose, got: &Pose, context: &str) {
    let names = skeleton();
    for (j, (a, b)) in components(want).iter().zip(components(got)).enumerate() {
        let name = &names.joints()[j].name;
        let moved = a.translation.distance(b.translation);
        let turned = turn(a.rotation, b.rotation);
        assert!(
            moved <= POSITION && turned <= ROTATION,
            "{context}: bone {name} is {moved} m and {turned} rad off ({a:?} vs {b:?})"
        );
    }
}

fn transform_of(controls: &Controls, name: &str) -> Transform {
    match controls.get(name) {
        Some(Value::Transform(t)) => t,
        other => panic!("control {name}: {other:?}"),
    }
}

fn vec3_of(controls: &Controls, name: &str) -> Vec3 {
    match controls.get(name) {
        Some(Value::Vec3(v)) => v,
        other => panic!("control {name}: {other:?}"),
    }
}

#[test]
fn the_mannequin_rig_is_canonical_and_valid_on_its_skeleton() {
    let rig = mannequin_rig();
    assert_eq!(
        write_rig(&rig).unwrap(),
        RIG,
        "the committed rig is canonical"
    );
    assert!(
        warnings(&rig, &BuiltinUnits).is_empty(),
        "every control is written backward"
    );
}

#[test]
fn setup_places_controls_at_their_bones_in_the_rest_pose() {
    let program = program();
    let rest = skeleton().rest_pose();
    let at = components(&rest);
    let controls = program.controls();
    for side in ["l", "r"] {
        let foot = transform_of(&controls, &format!("foot_{side}_ik"));
        let want = at[bone(&format!("foot_{side}"))];
        assert!(
            foot.translation.distance(want.translation) <= 1e-6
                && turn(foot.rotation, want.rotation) <= 1e-6,
            "foot_{side}_ik sits on its foot: {foot:?} vs {want:?}"
        );
        let knee = vec3_of(&controls, &format!("knee_{side}_pole"));
        assert!(
            knee.distance(at[bone(&format!("shin_{side}"))].translation) <= 1e-6,
            "knee_{side}_pole sits on its knee: {knee}"
        );
        // Arm controls are in their parent's space: the bone's local rest transform.
        let upper = transform_of(&controls, &format!("upper_arm_{side}_fk"));
        let local = rest.bones[bone(&format!("upper_arm_{side}"))];
        assert!(
            upper.translation.distance(local.translation) <= 1e-6
                && turn(upper.rotation, local.rotation) <= 1e-6,
            "upper_arm_{side}_fk is the arm's rest offset: {upper:?} vs {local:?}"
        );
    }
    let pelvis = transform_of(&controls, "pelvis_fk");
    assert!(pelvis.translation.distance(at[bone("pelvis")].translation) <= 1e-6);

    // Every frame starts from the setup values, and the rig at bind changes nothing.
    let frame = program.frame();
    for (name, value) in controls.iter() {
        let slot = program.control(name).unwrap();
        assert_eq!(frame.control(slot), Some(value), "{name} in a new frame");
    }
    assert_same_pose(
        &rest,
        &program.forward(&controls).unwrap(),
        "forward at bind",
    );
}

#[test]
fn setup_values_replace_the_files_initial_values_only_for_controls_it_writes() {
    let mut rig = mannequin_rig();
    rig.setup.retain(|u| u != "knee_l_from_bone");
    let start = Vec3::new(0.1, 0.5, 0.4);
    rig.controls.get_mut("knee_l_pole").unwrap().initial = Some(Value::Vec3(start));
    let program = compile(&rig, &skeleton(), &BuiltinUnits).unwrap();
    let controls = program.controls();
    assert_eq!(controls.get("knee_l_pole"), Some(Value::Vec3(start)));
    let knee_r = vec3_of(&controls, "knee_r_pole");
    assert!(
        knee_r.distance(Vec3::new(-0.1, 0.5, 0.0)) <= 1e-6,
        "{knee_r}"
    );
    // A rig without a setup event keeps its file's values.
    rig.setup.clear();
    let program = compile(&rig, &skeleton(), &BuiltinUnits).unwrap();
    assert_eq!(
        program.controls().get("foot_l_ik"),
        Some(Value::Transform(Transform::default()))
    );
}

/// Controls the rig can reach: the pelvis moved and turned a little, the arms turned, each
/// foot below and within reach of its hip with a pole off the leg's line, no stretch.
#[derive(Debug, Clone)]
struct Drive {
    pelvis_offset: Vec3,
    pelvis_turn: Vec3,
    arms: [Vec3; 4],
    legs: [Leg; 2],
}

#[derive(Debug, Clone)]
struct Leg {
    /// Direction from the hip to the foot (normalized when used).
    toward: Vec3,
    /// Hip-to-foot distance as a fraction of the leg's length.
    reach: f32,
    /// Euler angles of the foot's rotation.
    foot_turn: Vec3,
    /// Where along the hip-to-foot line the pole's foot sits (fraction) and how far it stands
    /// off the line (metres), at which angle about it.
    pole_along: f32,
    pole_off: f32,
    pole_angle: f32,
}

fn vec3(range: f32) -> impl Strategy<Value = Vec3> {
    (-range..range, -range..range, -range..range).prop_map(|(x, y, z)| Vec3::new(x, y, z))
}

fn leg() -> impl Strategy<Value = Leg> {
    (
        // Feet below the hip: a thigh turned near-opposite its straight rest direction is
        // the swing's singularity, where no solve from rest is stable.
        vec3(1.0).prop_filter("a direction below the hip", |v| {
            v.length() > 0.2 && v.normalize().y <= -0.3
        }),
        0.3f32..0.95,
        vec3(1.0),
        0.0f32..1.0,
        0.1f32..0.6,
        0.0f32..std::f32::consts::TAU,
    )
        .prop_map(
            |(toward, reach, foot_turn, pole_along, pole_off, pole_angle)| Leg {
                toward,
                reach,
                foot_turn,
                pole_along,
                pole_off,
                pole_angle,
            },
        )
}

fn drive() -> impl Strategy<Value = Drive> {
    (
        vec3(0.05),
        vec3(0.3),
        [vec3(1.0), vec3(1.0), vec3(1.0), vec3(1.0)],
        [leg(), leg()],
    )
        .prop_map(|(pelvis_offset, pelvis_turn, arms, legs)| Drive {
            pelvis_offset,
            pelvis_turn,
            arms,
            legs,
        })
}

fn euler(v: Vec3) -> Quat {
    Quat::from_euler(EulerRot::XYZ, v.x, v.y, v.z)
}

/// Where `d`'s leg on `side` starts and ends, and its pole, in root space.
struct LegGoal {
    hip: Vec3,
    foot: Transform,
    pole: Vec3,
}

fn leg_goal(d: &Drive, pelvis: &Transform, side: usize) -> LegGoal {
    let suffix = ["l", "r"][side];
    let rest = skeleton().rest_pose();
    let thigh = rest.bones[bone(&format!("thigh_{suffix}"))].translation;
    let hip = pelvis.translation + pelvis.rotation * (thigh * pelvis.scale);
    let at = components(&rest);
    let length = at[bone(&format!("thigh_{suffix}"))]
        .translation
        .distance(at[bone(&format!("shin_{suffix}"))].translation)
        + at[bone(&format!("shin_{suffix}"))]
            .translation
            .distance(at[bone(&format!("foot_{suffix}"))].translation);
    let leg = &d.legs[side];
    let dir = leg.toward.normalize();
    let target = hip + dir * leg.reach * length;
    let (b1, b2) = dir.any_orthonormal_pair();
    let off = b1 * leg.pole_angle.cos() + b2 * leg.pole_angle.sin();
    LegGoal {
        hip,
        foot: Transform {
            translation: target,
            rotation: euler(leg.foot_turn),
            scale: Vec3::ONE,
        },
        pole: hip + (target - hip) * leg.pole_along + off * leg.pole_off,
    }
}

fn controls_for(program: &RigProgram, d: &Drive) -> Controls {
    let rest = skeleton().rest_pose();
    let mut controls = program.controls();
    let pelvis = Transform {
        translation: components(&rest)[bone("pelvis")].translation + d.pelvis_offset,
        rotation: euler(d.pelvis_turn),
        scale: Vec3::ONE,
    };
    controls.set("pelvis_fk", Value::Transform(pelvis)).unwrap();
    let arms = ["upper_arm_l", "forearm_l", "upper_arm_r", "forearm_r"];
    for (name, turn) in arms.iter().zip(d.arms) {
        let local = Transform {
            rotation: euler(turn),
            ..rest.bones[bone(name)]
        };
        controls
            .set(&format!("{name}_fk"), Value::Transform(local))
            .unwrap();
    }
    for (side, suffix) in ["l", "r"].into_iter().enumerate() {
        let goal = leg_goal(d, &pelvis, side);
        controls
            .set(&format!("foot_{suffix}_ik"), Value::Transform(goal.foot))
            .unwrap();
        controls
            .set(&format!("knee_{suffix}_pole"), Value::Vec3(goal.pole))
            .unwrap();
    }
    controls
}

proptest! {
    #[test]
    fn forward_of_backward_reproduces_reachable_poses(d in drive()) {
        let program = program();
        let given = controls_for(&program, &d);
        let posed = program.forward(&given).unwrap();
        let at = components(&posed);
        for side in ["l", "r"] {
            let goal = transform_of(&given, &format!("foot_{side}_ik")).translation;
            let foot = at[bone(&format!("foot_{side}"))].translation;
            prop_assert!(foot.distance(goal) <= POSITION, "foot_{side} reaches its goal: {foot} vs {goal}");
        }
        let back = program.backward(&posed).unwrap();
        let again = program.forward(&back).unwrap();
        assert_same_pose(&posed, &again, &format!("{d:?}"));
    }

    #[test]
    fn backward_of_forward_reproduces_controls_in_range(d in drive()) {
        let program = program();
        let given = controls_for(&program, &d);
        let posed = program.forward(&given).unwrap();
        let back = program.backward(&posed).unwrap();
        for (name, value) in given.iter() {
            match (value, back.get(name).unwrap()) {
                (Value::Transform(a), Value::Transform(b)) => {
                    let moved = a.translation.distance(b.translation);
                    let turned = turn(a.rotation, b.rotation);
                    prop_assert!(
                        moved <= POSITION && turned <= ROTATION,
                        "{name}: {moved} m, {turned} rad ({a:?} vs {b:?})"
                    );
                }
                // A pole only sets the plane the leg bends in: compare the planes.
                (Value::Vec3(a), Value::Vec3(b)) => {
                    let side = if name.contains("_l_") { 0 } else { 1 };
                    let pelvis = transform_of(&given, "pelvis_fk");
                    let goal = leg_goal(&d, &pelvis, side);
                    let axis = goal.foot.translation - goal.hip;
                    let plane = |p: Vec3| axis.cross(p - goal.hip).normalize();
                    let turned = plane(a).cross(plane(b)).length().atan2(plane(a).dot(plane(b)));
                    prop_assert!(turned <= ROTATION, "{name}: the bend plane turned {turned} rad");
                }
                (a, b) => prop_assert!(false, "{name}: {a:?} came back as {b:?}"),
            }
        }
    }
}

/// The gate's item 3 (12.5's done criterion): every frame of the mannequin's walk survives
/// backward then forward within the tolerances.
#[test]
fn the_mannequin_walk_round_trips_through_its_controls() {
    let program = program();
    let clip = walk();
    for k in 0..WALK_FRAMES {
        let mut pose = skeleton().rest_pose();
        clip.sample(k as f32 / WALK_FPS, &mut pose).unwrap();
        let controls = program.backward(&pose).unwrap();
        let again = program.forward(&controls).unwrap();
        assert_same_pose(&pose, &again, &format!("walk frame {k}"));
    }
}

#[test]
fn backward_and_forward_refuse_foreign_inputs() {
    let (rig, other) = (program(), program());
    assert!(
        rig.forward(&other.controls()).is_err(),
        "controls of another program"
    );
    let program = rig;
    let short = Pose {
        bones: vec![Transform::default(); 3],
        properties: Vec::new(),
    };
    assert!(
        program.backward(&short).is_err(),
        "a pose of another skeleton"
    );
    let mut controls = program.controls();
    assert!(controls.set("no_such_control", Value::F32(1.0)).is_err());
    assert!(
        controls.set("knee_l_pole", Value::F32(1.0)).is_err(),
        "a value of the wrong kind"
    );
    assert!(
        controls
            .set("knee_l_pole", Value::Vec3(Vec3::new(f32::NAN, 0.0, 0.0)))
            .is_err()
    );
}

#[test]
fn backward_runs_only_the_backward_event() {
    let (rig, program) = (mannequin_rig(), program());
    let order: Vec<&str> = program.order(RigEvent::Backward).collect();
    let listed: Vec<&str> = order
        .iter()
        .copied()
        .filter(|u| rig.backward.iter().any(|b| b == u))
        .collect();
    assert_eq!(
        listed, rig.backward,
        "backward's units, in order: {order:?}"
    );
    assert!(
        order.iter().all(|u| !rig.forward.iter().any(|f| f == u)),
        "no forward unit runs backward: {order:?}"
    );
}

#[test]
fn controls_never_written_by_backward_are_reported() {
    let mut rig = mannequin_rig();
    rig.backward.retain(|u| u != "knee_l_from_bone");
    let found = warnings(&rig, &BuiltinUnits);
    assert_eq!(found.len(), 1, "{found:#?}");
    let w = &found[0];
    assert_eq!(w.kind, RigDiagnosticKind::NotWrittenBackward);
    assert_eq!(w.path, "/controls/knee_l_pole");
    assert!(
        w.message.contains("leg_l"),
        "names the forward unit: {}",
        w.message
    );
    let fix = w.suggestion.as_deref().unwrap_or_default();
    assert!(fix.contains("backward"), "{fix}");
    // A warning doesn't make the rig invalid.
    assert!(validate_with(&rig, None, &BuiltinUnits).is_empty());

    // Through a pure unit, and with a reader that isn't invertible.
    let rig = with_extra(
        r#""hand_goal": (value: Vec3, space: Root)"#,
        r#""goal": GetControl(control: "hand_goal"), "reach": FabrikIk(chain: ["upper_arm_l", "forearm_l", "hand_l"], target: Out("goal", "value"), tolerance: 0.001, weight: Lit(F32(1.0)))"#,
        "reach",
    );
    let found = warnings(&rig, &BuiltinUnits);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].path, "/controls/hand_goal");
    assert!(found[0].message.contains("reach"), "{}", found[0].message);
    let fix = found[0].suggestion.as_deref().unwrap_or_default();
    assert!(fix.contains("not invertible"), "{fix}");

    // A control only setup or backward touches isn't reported.
    let rig = with_extra(
        r#""spare": (value: Vec3, space: Root)"#,
        r#""spare_from_bone": SetControlFromBone(control: "spare", bone: "head")"#,
        "",
    );
    assert!(warnings(&rig, &BuiltinUnits).is_empty());
}

/// The mannequin rig plus one control, the given units, and `forward_unit` (if any) appended
/// to its forward event.
fn with_extra(control: &str, units: &str, forward_unit: &str) -> Rig {
    let mut rig = mannequin_rig();
    let extra = read_rig_with(
        &format!(
            "Rig(version: 1, skeleton: \"asset:0193d1a0-0000-7000-8000-000000000001#skin/0\", controls: {{{control}}}, units: {{{units}}})"
        ),
        None,
        &BuiltinUnits,
    )
    .unwrap_or_else(|e| panic!("{e:#?}"));
    rig.controls.extend(extra.controls);
    rig.units.extend(extra.units);
    if !forward_unit.is_empty() {
        rig.forward.push(forward_unit.to_owned());
    }
    assert!(
        validate_with(&rig, None, &BuiltinUnits).is_empty(),
        "{:#?}",
        validate_with(&rig, None, &BuiltinUnits)
    );
    rig
}

#[test]
fn controls_set_clamps_to_limits_and_refuses_zero_rotations() {
    let rig = with_extra(
        r#""lean": (value: F32, initial: F32(0.0), limits: (min: F32(-0.5), max: F32(0.5)), space: Root), "turn": (value: Rotation, space: Root)"#,
        "",
        "",
    );
    let program = compile(&rig, &skeleton(), &BuiltinUnits).unwrap();
    let mut controls = program.controls();
    controls.set("lean", Value::F32(2.0)).unwrap();
    assert_eq!(
        controls.get("lean"),
        Some(Value::F32(0.5)),
        "clamped to max"
    );
    controls.set("lean", Value::F32(-3.0)).unwrap();
    assert_eq!(
        controls.get("lean"),
        Some(Value::F32(-0.5)),
        "clamped to min"
    );
    assert!(
        controls
            .set("turn", Value::Rotation(Quat::from_xyzw(0.0, 0.0, 0.0, 0.0)))
            .is_err(),
        "a zero-length rotation"
    );
    controls
        .set("turn", Value::Rotation(Quat::from_xyzw(0.0, 0.0, 0.0, 2.0)))
        .unwrap();
    assert_eq!(controls.get("turn"), Some(Value::Rotation(Quat::IDENTITY)));
}

#[test]
fn a_pure_unit_in_backward_writes_no_control() {
    // Validation refuses a pure unit in an event, but the warning must still be right for such
    // a rig: reading a control is not writing it.
    let mut rig = mannequin_rig();
    let peek = read_rig_with(
        r#"Rig(version: 1, skeleton: "asset:0193d1a0-0000-7000-8000-000000000001#skin/0", controls: {"knee_l_pole": (value: Vec3, space: Root)}, units: {"peek": GetControl(control: "knee_l_pole")})"#,
        None,
        &BuiltinUnits,
    )
    .unwrap();
    rig.units.extend(peek.units);
    rig.backward.retain(|u| u != "knee_l_from_bone");
    rig.backward.push("peek".to_owned());
    let found = warnings(&rig, &BuiltinUnits);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].path, "/controls/knee_l_pole");
}

#[test]
fn a_control_whose_space_control_is_unwritten_is_reported() {
    let mut rig = with_extra(
        r#""anchor": (value: Transform, space: Root), "head_fk": (value: Transform, space: Control("anchor"))"#,
        r#""head": SetBone(bone: "head", space: Component, value: Control("head_fk"), weight: Lit(F32(1.0)), propagate: true), "head_from_bone": SetControlFromBone(control: "head_fk", bone: "head")"#,
        "head",
    );
    rig.backward.push("head_from_bone".to_owned());
    let found = warnings(&rig, &BuiltinUnits);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(
        found[0].path, "/controls/anchor",
        "the space head_fk sits in"
    );
    assert!(found[0].message.contains("`head`"), "{}", found[0].message);
}

#[test]
fn a_unit_reading_a_control_twice_is_named_once() {
    let rig = with_extra(
        r#""reach": (value: Vec3, space: Root)"#,
        r#""grab": TwoBoneIk(root: "upper_arm_l", mid: "forearm_l", tip: "hand_l", target: Control("reach"), pole: Control("reach"), max_stretch: Lit(F32(1.0)), weight: Lit(F32(1.0)))"#,
        "grab",
    );
    let found = warnings(&rig, &BuiltinUnits);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(
        found[0].message.matches("`grab`").count(),
        1,
        "{}",
        found[0].message
    );
    // A unit listed twice in forward (an error validation reports) is still named once.
    let mut rig = mannequin_rig();
    rig.backward.retain(|u| u != "knee_l_from_bone");
    rig.forward.push("leg_l".to_owned());
    let found = warnings(&rig, &BuiltinUnits);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(
        found[0].message.matches("`leg_l`").count(),
        1,
        "{}",
        found[0].message
    );
}

#[test]
fn warnings_are_sorted_by_path() {
    let mut rig = mannequin_rig();
    rig.backward
        .retain(|u| u != "knee_l_from_bone" && u != "knee_r_from_bone" && u != "pelvis_from_bone");
    let paths: Vec<String> = warnings(&rig, &BuiltinUnits)
        .into_iter()
        .map(|w| w.path)
        .collect();
    assert_eq!(
        paths,
        [
            "/controls/knee_l_pole",
            "/controls/knee_r_pole",
            "/controls/pelvis_fk"
        ]
    );
}
