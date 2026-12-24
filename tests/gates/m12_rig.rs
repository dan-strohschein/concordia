//! M12 gate (`just gate-tests M12`, plan §4 and "Milestone gate"): the rigging items 1–7 and 9 on
//! `examples/m12-rig` (mannequin, strider, reed, crane, crowd), each asserting its outcome on the
//! gate's own rigs, clips, pose library and scenes. Item 8 (scale) is `m12_rig_perf.rs`; the live
//! gate is `m12_live_animator.rs`.
//!
//! Engines run on copies of the example with the project's custom unit (the crane's
//! `crane/couple`) registered through `Project::with_rig_units`, as a project's app would.

use std::collections::BTreeMap;
use std::f32::consts::PI;
use std::num::NonZeroU32;
use std::path::Path;

use concordia_anim::{BoundClip, Pose, Skeleton, read_clip, write_clip};
use concordia_assets::ChannelPath;
use concordia_core::math::{Quat, Vec3};
use concordia_rig::engine::{RigClip, RigInstance};
use concordia_rig::format::Value as RigValue;
use concordia_rig::pose_library::{read_pose_library, validate_pose_library, write_pose_library};
use concordia_rig::program::{Controls, RigEvent};
use concordia_rig::solve::ik::{ChainJoint, JointLimit, ccd_observed, fabrik, two_bone};
use concordia_rig::{Rig, read_rig_shape, write_rig};
use concordia_scene::builtin::Transform;
use concordia_tests::bins::concordia_mcp_bin;
use concordia_tests::mcp_client::McpClient;
use concordia_tests::rig_content::{CLIPS, POSES, RIGS, strider_speed};
use concordia_tests::rig_gate::{
    ACTOR, MANNEQUIN_SKIN, RigGate, SCENES, all_finite, component_space, project_copy, scene,
};
use serde_json::{Value, json};

/// The golden suite (`tests/golden/m12_rig/`).
const SUITE: &str = "m12_rig";
/// The mannequin rig's committed id (12.11's sidecar).
const MANNEQUIN_RIG: &str = "asset:01a238a6-4c20-7b11-8e2a-5d3f6c7a9b10";
/// The wave's baked skeleton clip (12.11's sidecar).
const WAVE_CLIP: &str = "asset:01a238a6-4c21-7c42-9f1b-2e4d6a8c0f31#clip/wave";
/// The mannequin model (its walk is `#clip/walk`).
const MANNEQUIN_MODEL: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb";
/// 12.5's round-trip tolerances: metres and radians per bone.
const POSITION: f32 = 1e-4;
const ROTATION: f32 = 1e-4;

fn read(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The angle between two rotations, accurate near 0.
fn turn(a: Quat, b: Quat) -> f32 {
    let d = a.inverse() * b;
    2.0 * d.xyz().length().atan2(d.w.abs())
}

fn vec3(v: &Value) -> Vec3 {
    serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}"))
}

fn vec3_control(v: Vec3) -> Value {
    json!({"Vec3": v.to_array()})
}

/// The rig's solver row named `unit` in a `rig.evaluate` result.
fn solver<'a>(result: &'a Value, unit: &str) -> &'a Value {
    result["stats"]["solvers"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["unit"] == unit))
        .unwrap_or_else(|| panic!("no solver {unit} in {result}"))
}

/// Bone `bone`'s world translation in a `rig.evaluate` result.
fn evaluated_bone(result: &Value, bone: &str) -> Vec3 {
    let found = result["bones"]
        .as_array()
        .and_then(|b| b.iter().find(|b| b["name"] == bone))
        .unwrap_or_else(|| panic!("no bone {bone} in {result}"));
    vec3(&found["world"]["translation"])
}

/// Every scene opens headless with a camera and a sun; once playing, each character's skeleton
/// binds with its bone count and every character carries its scene's rig (by its sidecar id).
#[test]
fn m12_gate_scenes_load_headless() {
    let mut gate = RigGate::open();
    let mut ids = BTreeMap::new();
    for path in RIGS {
        let id = gate.ok("asset.import", json!({"path": path, "actor": ACTOR}))["id"].clone();
        ids.insert(path, format!("asset:{}", id.as_str().unwrap()));
    }
    for scene in SCENES {
        gate.scene(&scene);
        let label = scene.file;
        assert_eq!(gate.rows("edit", &["Camera"]).len(), 1, "{label}: a camera");
        let suns = gate.rows("edit", &["DirectionalLight"]).len();
        assert_eq!(suns, 1, "{label}: a sun");
        let rigged = gate.rows("edit", &["Skinned", "RigInstance"]);
        assert_eq!(
            rigged.len(),
            scene.skinned,
            "{label}: every character is rigged"
        );
        let rig: RigInstance = {
            let got = gate.ok("entity.get", json!({"id": rigged[0]["id"]}));
            serde_json::from_value(got["components"]["RigInstance"].clone()).unwrap()
        };
        assert_eq!(rig.rig.to_string(), ids[scene.rig], "{label}: its rig");
        let entity = gate.character("edit");
        gate.ok("sim.step", json!({"ticks": 1}));
        let report = gate.ok("anim.inspect", json!({"entity": entity}));
        let bones = report["bones"].as_array().map_or(0, Vec::len);
        assert_eq!(bones, scene.bones, "{label}: {report}");
        if scene.file == "strider" {
            let colliders = gate.rows("edit", &["Collider", "RigidBody"]).len();
            assert!(colliders >= 5, "the stepped floor: {colliders} colliders");
        }
    }
}

/// Item 1: every rig, clip and pose library is canonical text, and validates with no diagnostics:
/// rigs through `rig.validate` (the mannequin's, whose backward event is complete, with no
/// warnings either), clips against their rig's controls, the pose library against its rig.
#[test]
fn m12_rig_formats_round_trip_and_validate() {
    let mut gate = RigGate::open();
    let root = gate.root().to_path_buf();
    let mut rigs: BTreeMap<String, Rig> = BTreeMap::new();
    for path in RIGS {
        let text = read(&root, path);
        let rig = read_rig_shape(&text).unwrap_or_else(|e| panic!("{path}: {e:?}"));
        assert_eq!(write_rig(&rig).unwrap(), text, "{path} is canonical");
        let checked = gate.ok("rig.validate", json!({"path": path}));
        assert_eq!(checked["ok"], true, "{path}: {checked:#}");
        assert_eq!(checked["diagnostics"], json!([]), "{path}: {checked:#}");
        assert_eq!(checked["note"], Value::Null, "{path}: bones checked");
        if path == RIGS[0] {
            assert_eq!(checked["warnings"], json!([]), "{path}: {checked:#}");
        }
        let id = gate.ok("asset.import", json!({"path": path, "actor": ACTOR}))["id"].clone();
        rigs.insert(format!("asset:{}", id.as_str().unwrap()), rig);
    }
    for path in CLIPS {
        let text = read(&root, path);
        let clip = read_clip(&text).unwrap_or_else(|e| panic!("{path}: {e:?}"));
        assert_eq!(write_clip(&clip).unwrap(), text, "{path} is canonical");
        let named = clip.rig.as_ref().expect("a control clip").to_string();
        let rig = rigs
            .get(&named)
            .unwrap_or_else(|| panic!("{path}: names {named}, not a gate rig"));
        let controls = rig.controls.iter().filter(|(_, c)| c.animatable);
        let problems = clip.validate_against(controls.map(|(n, _)| n.as_str()));
        assert!(problems.is_empty(), "{path}: {problems:?}");
        assert!(!clip.curves.is_empty(), "{path} keys controls");
    }
    let text = read(&root, POSES);
    let library = read_pose_library(&text).unwrap_or_else(|e| panic!("{POSES}: {e:?}"));
    assert_eq!(write_pose_library(&library).unwrap(), text, "{POSES}");
    let rig = &rigs[&library.rig.to_string()];
    assert_eq!(library.rig.to_string(), MANNEQUIN_RIG);
    assert_eq!(validate_pose_library(&library, rig), Vec::new(), "{POSES}");
    assert_eq!(library.poses.len(), 3, "open, fist and point");
}

/// The rest pose's joints `names` as a chain in component space.
fn chain(skeleton: &Skeleton, names: &[&str]) -> Vec<ChainJoint> {
    let rest = component_space(skeleton, &skeleton.rest_pose());
    names
        .iter()
        .map(|n| {
            let j = skeleton
                .index_of(n)
                .unwrap_or_else(|| panic!("no bone {n}"));
            ChainJoint {
                position: rest[j].0,
                rotation: rest[j].1,
            }
        })
        .collect()
}

fn lengths(chain: &[ChainJoint]) -> Vec<f32> {
    chain
        .windows(2)
        .map(|w| w[0].position.distance(w[1].position))
        .collect()
}

/// Deterministic directions spread over the sphere (a golden-angle spiral).
fn directions(n: usize) -> Vec<Vec3> {
    (0..n)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
            let r = (1.0 - y * y).sqrt();
            let a = i as f32 * PI * (3.0 - 5f32.sqrt());
            Vec3::new(r * a.cos(), y, r * a.sin())
        })
        .collect()
}

/// Asserts the analytic two-bone table on one fixture chain (`root`, `mid`, `tip`): for each
/// direction and reach fraction the tip lands where the law of cosines puts it, the knee's
/// interior angle matches, bones keep their lengths and the knee bends in the pole's plane.
fn two_bone_table(label: &str, joints: &[ChainJoint], pole_side: Vec3) -> usize {
    let [root, mid, tip] = [joints[0], joints[1], joints[2]];
    let (l1, l2) = (
        root.position.distance(mid.position),
        mid.position.distance(tip.position),
    );
    let mut rows = 0;
    for dir in directions(12) {
        for fraction in [0.2, 0.5, 0.75, 0.95, 1.0, 1.3] {
            let d = fraction * (l1 + l2);
            let reach = d.clamp((l1 - l2).abs(), l1 + l2);
            let target = root.position + dir * d;
            let side = pole_side - dir * pole_side.dot(dir);
            if side.length() < 0.1 {
                continue;
            }
            let pole = root.position + dir * reach * 0.5 + side;
            let r = two_bone(root, mid, tip, target, pole, 1.0)
                .unwrap_or_else(|e| panic!("{label}: {e}"));
            let row = format!("{label} dir {dir} at {fraction}: {r:?}");
            assert!(!r.degenerate, "{row}");
            let want_tip = root.position + dir * reach;
            assert!(r.tip_position.distance(want_tip) < 1e-4, "{row}");
            assert!((r.reach_error - (d - reach).abs()).abs() < 1e-4, "{row}");
            assert!(
                (r.mid_position.distance(root.position) - l1).abs() < 1e-4,
                "{row}"
            );
            assert!(
                (r.tip_position.distance(r.mid_position) - l2).abs() < 1e-4,
                "{row}"
            );
            let cos = ((l1 * l1 + l2 * l2 - reach * reach) / (2.0 * l1 * l2)).clamp(-1.0, 1.0);
            let a = root.position - r.mid_position;
            let b = r.tip_position - r.mid_position;
            let interior = a.angle_between(b);
            assert!((interior - cos.acos()).abs() < 2e-3, "{row}: {interior}");
            let normal = dir.cross(side).normalize();
            let off_plane = (r.mid_position - root.position).dot(normal);
            assert!(off_plane.abs() < 1e-4, "{row}: off the pole's plane");
            if reach > (l1 - l2).abs() + 1e-3 && reach < l1 + l2 - 1e-3 {
                let toward = (r.mid_position - root.position).dot(side.normalize());
                assert!(toward > 0.0, "{row}: bends away from the pole");
            }
            rows += 1;
        }
    }
    rows
}

/// FABRIK's properties on a fixture chain: bones keep their lengths and the root stays put;
/// reachable targets are reached within tolerance with an error that never grows between
/// iterations; a target out of reach straightens the chain toward it in one iteration.
fn fabrik_properties(label: &str, start: &[ChainJoint]) {
    let total: f32 = lengths(start).iter().sum();
    let root = start[0].position;
    let min_reach = lengths(start).iter().cloned().fold(0.0, f32::max) * 2.0 - total;
    let near = min_reach.max(0.0) / total + 0.05;
    for (i, dir) in directions(40).into_iter().enumerate() {
        let fraction = near + (0.9 - near) * (i % 8) as f32 / 7.0;
        let target = root + dir * fraction * total;
        let mut solved = start.to_vec();
        let iterations = NonZeroU32::new(200).unwrap();
        let r = fabrik(&mut solved, target, 1e-3, iterations, &[]).unwrap();
        let case = format!("{label} target {target}: {r:?}");
        assert!(r.converged && r.reach_error <= 1e-3, "{case}");
        assert_eq!(solved[0].position, root, "{case}: the root moved");
        for (a, b) in lengths(start).iter().zip(lengths(&solved)) {
            assert!((a - b).abs() < 1e-4, "{case}: a bone changed length");
        }
        let mut last = f32::INFINITY;
        for k in 1..=6 {
            let mut chain = start.to_vec();
            let r = fabrik(&mut chain, target, 1e-6, NonZeroU32::new(k).unwrap(), &[]).unwrap();
            assert!(r.reach_error <= last + 1e-5, "{case}: error grew at {k}");
            last = r.reach_error;
        }
    }
    for dir in directions(8) {
        let target = root + dir * total * 1.5;
        let mut solved = start.to_vec();
        let r = fabrik(&mut solved, target, 1e-3, NonZeroU32::new(16).unwrap(), &[]).unwrap();
        let case = format!("{label} unreachable {target}: {r:?}");
        assert_eq!(r.iterations, 1, "{case}");
        assert!(
            !r.converged && (r.reach_error - total * 0.5).abs() < 1e-3,
            "{case}"
        );
        let mut along = 0.0;
        for (joint, length) in solved[1..].iter().zip(lengths(start)) {
            along += length;
            assert!(joint.position.distance(root + dir * along) < 1e-3, "{case}");
        }
    }
}

/// The bend of bone `i` from its parent bone (bone 0: from `reference`).
fn bend(chain: &[ChainJoint], i: usize, reference: Vec3) -> f32 {
    let parent = match i {
        0 => reference,
        _ => chain[i].position - chain[i - 1].position,
    };
    parent.angle_between(chain[i + 1].position - chain[i].position)
}

/// CCD's properties on the crane's arm with joint limits: no joint step moves the tip away from
/// the target, every bone stays inside its limit, and bones keep their lengths.
fn ccd_properties(start: &[ChainJoint]) {
    let limit = 100f32.to_radians();
    let bent = JointLimit {
        max_bend: Some(limit),
        damping: Some(30f32.to_radians()),
    };
    let limits = [JointLimit::FREE, bent, bent, JointLimit::FREE];
    let root = start[0].position;
    let reference = start[1].position - start[0].position;
    let total: f32 = lengths(start).iter().sum();
    for (i, dir) in directions(30).into_iter().enumerate() {
        let target = root + dir * total * (0.3 + 0.6 * (i % 5) as f32 / 4.0);
        let mut chain = start.to_vec();
        let mut distance = chain[3].position.distance(target);
        ccd_observed(
            &mut chain,
            target,
            1e-3,
            NonZeroU32::new(32).unwrap(),
            &limits,
            |joint, now| {
                let d = now[now.len() - 1].position.distance(target);
                assert!(
                    d <= distance + 1e-5,
                    "crane {target}: joint {joint} moved away"
                );
                distance = d;
            },
        )
        .unwrap();
        for b in 1..3 {
            let angle = bend(&chain, b, reference);
            assert!(
                angle <= limit + 1e-3,
                "crane {target}: bone {b} bent {angle}"
            );
        }
        for (a, b) in lengths(start).iter().zip(lengths(&chain)) {
            assert!(
                (a - b).abs() < 1e-4,
                "crane {target}: a bone changed length"
            );
        }
    }
}

/// Item 2: the analytic two-bone table on the mannequin's and the strider's legs, FABRIK's
/// properties on the strider's legs and the reed, CCD's on the crane's arm with joint limits, and
/// every crane target reached within tolerance through `rig.evaluate` (CCD, limits and the
/// custom coupling together).
#[test]
fn m12_rig_solvers_hold_on_the_fixture_chains() {
    let mut gate = RigGate::open();
    let mannequin = gate.skeleton(MANNEQUIN_SKIN);
    let strider = gate.skeleton(scene("strider").skin);
    let reed = gate.skeleton(scene("reed").skin);
    let crane = gate.skeleton(scene("crane").skin);
    let mut rows = 0;
    for side in ["l", "r"] {
        let names = ["thigh", "shin", "foot"].map(|b| format!("{b}_{side}"));
        let joints = chain(&mannequin, &names.each_ref().map(String::as_str));
        rows += two_bone_table(&format!("mannequin {side}"), &joints, Vec3::Z);
    }
    for leg in ["fl", "fr", "bl", "br"] {
        let names = ["upper", "lower", "foot"].map(|b| format!("leg_{leg}_{b}"));
        let joints = chain(&strider, &names.each_ref().map(String::as_str));
        rows += two_bone_table(&format!("strider {leg}"), &joints, Vec3::Y);
        fabrik_properties(&format!("strider {leg}"), &joints);
    }
    assert!(rows >= 300, "{rows} two-bone rows");
    let stalk: Vec<String> = (0..12).map(|k| format!("seg_{k:02}")).collect();
    let stalk: Vec<&str> = stalk.iter().map(String::as_str).collect();
    fabrik_properties("reed", &chain(&reed, &stalk));
    ccd_properties(&chain(
        &crane,
        &["joint_1", "joint_2", "joint_3", "joint_4"],
    ));

    gate.scene(&scene("crane"));
    let entity = gate.character("edit");
    for target in [
        [0.7, 0.9, 1.1],
        [-0.8, 1.2, 0.6],
        [0.0, 1.6, 1.0],
        [1.2, 0.5, 0.4],
        [0.3, 0.4, 1.4],
        [-0.5, 0.8, -1.0],
    ] {
        let target = Vec3::from_array(target);
        let result = gate.ok(
            "rig.evaluate",
            json!({"entity": entity, "controls": {"target": vec3_control(target)}}),
        );
        let arm = solver(&result, "arm");
        assert_eq!(arm["converged"], true, "crane {target}: {arm}");
        assert!(arm["reach_error"].as_f64().unwrap() <= 1e-3, "{arm}");
        let tip = evaluated_bone(&result, "joint_4");
        assert!(
            tip.distance(target) <= 1.1e-3,
            "crane {target}: the hook's joint is at {tip} after the limits and the coupling"
        );
    }
}

/// The mannequin's walk, frame by frame, as `AnimPlayer` samples it.
fn walk_poses(gate: &mut RigGate, skeleton: &Skeleton) -> Vec<Pose> {
    let walk = gate.clip(&format!("{MANNEQUIN_MODEL}#clip/walk"));
    let clip = BoundClip::bind(&walk, skeleton).expect("the walk binds");
    (0..48)
        .map(|f| {
            let mut pose = skeleton.rest_pose();
            clip.sample(f as f32 / 30.0, &mut pose).unwrap();
            pose
        })
        .collect()
}

/// Asserts two poses agree within 12.5's tolerances in component space.
fn assert_same_pose(skeleton: &Skeleton, want: &Pose, got: &Pose, context: &str) {
    let (a, b) = (
        component_space(skeleton, want),
        component_space(skeleton, got),
    );
    for (j, (a, b)) in a.iter().zip(&b).enumerate() {
        let name = &skeleton.joints()[j].name;
        let (moved, turned) = (a.0.distance(b.0), turn(a.1, b.1));
        assert!(
            moved <= POSITION && turned <= ROTATION,
            "{context}: bone {name} is {moved} m and {turned} rad off"
        );
    }
}

/// The angle between the bend planes of a leg from `hip` to `foot` past poles `a` and `b`, in
/// f64 by atan2 (an f32 `acos` of the normals' dot cannot resolve angles under 3.5e-4 rad).
fn bend_planes_angle(hip: Vec3, foot: Vec3, a: Vec3, b: Vec3) -> f32 {
    let (hip, line) = (hip.as_dvec3(), (foot - hip).as_dvec3());
    let normal = |pole: Vec3| line.cross(pole.as_dvec3() - hip).normalize();
    let (na, nb) = (normal(a), normal(b));
    na.cross(nb).length().atan2(na.dot(nb)) as f32
}

/// Asserts `got` reproduces `want`'s controls: transforms and vectors within 12.5's tolerances,
/// the knee poles by the bend planes they set with the posed hips `hips` (a pole only picks the
/// plane).
fn assert_same_controls(want: &Controls, got: &Controls, hips: [Vec3; 2], context: &str) {
    for (name, a) in want.iter() {
        let b = got.get(name).expect("the same controls");
        match (a, b) {
            (RigValue::Transform(a), RigValue::Transform(b)) => {
                let (moved, turned) = (
                    a.translation.distance(b.translation),
                    turn(a.rotation, b.rotation),
                );
                assert!(moved <= POSITION && turned <= ROTATION, "{context}: {name}");
            }
            (RigValue::Vec3(a), RigValue::Vec3(b)) if name.ends_with("_pole") => {
                let (hip, foot) = match name.starts_with("knee_l") {
                    true => (hips[0], "foot_l_ik"),
                    false => (hips[1], "foot_r_ik"),
                };
                let Some(RigValue::Transform(target)) = want.get(foot) else {
                    panic!("{foot}");
                };
                let at = target.translation;
                let angle = bend_planes_angle(hip, at, a, b);
                assert!(
                    angle <= ROTATION,
                    "{context}: {name}'s plane is {angle} rad off"
                );
            }
            (RigValue::Vec3(a), RigValue::Vec3(b)) => {
                assert!(a.distance(b) <= POSITION, "{context}: {name}: {a} vs {b}");
            }
            (a, b) => assert_eq!(a, b, "{context}: {name}"),
        }
    }
}

/// `controls` with `name`'s transform changed by `edit`.
fn edited(controls: &mut Controls, name: &str, edit: impl Fn(&mut Transform)) {
    let Some(RigValue::Transform(mut t)) = controls.get(name) else {
        panic!("{name} is a transform control");
    };
    edit(&mut t);
    controls.set(name, RigValue::Transform(t)).unwrap();
}

/// Item 3: on the mannequin, forward of backward reproduces every walk frame and backward of
/// forward reproduces walk-derived control sets with the arms, pelvis and feet moved, all within
/// 12.5's tolerances (1e-4 m, 1e-4 rad).
#[test]
fn m12_rig_forward_and_backward_round_trip_on_the_mannequin() {
    let mut gate = RigGate::open();
    let bound = gate.bound(RIGS[0], MANNEQUIN_SKIN);
    let program = bound.program();
    let skeleton = bound.skeleton().clone();
    let poses = walk_poses(&mut gate, &skeleton);
    for (f, pose) in poses.iter().enumerate() {
        let controls = program.backward(pose).unwrap();
        let again = program.forward(&controls).unwrap();
        assert_same_pose(&skeleton, pose, &again, &format!("walk frame {f}"));
    }
    for f in [0, 6, 12, 24, 30, 42] {
        let mut controls = program.backward(&poses[f]).unwrap();
        edited(&mut controls, "upper_arm_r_fk", |t| {
            t.rotation = (t.rotation * Quat::from_rotation_z(-0.5)).normalize();
        });
        edited(&mut controls, "forearm_l_fk", |t| {
            t.rotation = (t.rotation * Quat::from_rotation_x(-0.4)).normalize();
        });
        edited(&mut controls, "pelvis_fk", |t| t.translation.y -= 0.03);
        edited(&mut controls, "foot_l_ik", |t| {
            t.translation += Vec3::new(0.03, 0.05, 0.04);
        });
        let posed = program.forward(&controls).unwrap();
        let at = component_space(&skeleton, &posed);
        let hips = ["thigh_l", "thigh_r"].map(|b| at[skeleton.index_of(b).unwrap()].0);
        let back = program.backward(&posed).unwrap();
        assert_same_controls(&controls, &back, hips, &format!("edited frame {f}"));
    }
}

/// The floor's top under (x, z) in the strider's scene: four 8 cm steps from z = 2.4.
fn floor(x: f32, z: f32) -> f32 {
    if x.abs() > 1.5 {
        return 0.0;
    }
    (1..=4)
        .find(|&k| {
            let start = 0.8 * k as f32 + 1.6;
            (start..start + 0.8).contains(&z)
        })
        .map_or(0.0, |k| 0.08 * k as f32)
}

/// The strider's feet in `gate`'s play world: each foot joint's height, less the foot bone's
/// 0.1 m, over the nearest floor within a centimetre of it (a step's edge may be either side: the
/// body moves 6 mm a tick).
fn foot_clearances(gate: &mut RigGate, strider: &Value) -> Vec<f32> {
    ["fl", "fr", "bl", "br"]
        .map(|leg| {
            let at = gate.bone_world(strider, &format!("leg_{leg}_foot"));
            let height = at.y - 0.1;
            [-0.01, 0.0, 0.01]
                .map(|dz| height - floor(at.x, at.z + dz))
                .into_iter()
                .min_by(|a, b| a.abs().total_cmp(&b.abs()))
                .expect("three floors")
        })
        .to_vec()
}

/// An engine on `root` at `threads`, the strider walking.
fn strider_engine(root: &Path, threads: usize) -> RigGate {
    let mut gate = RigGate::open_in(root, Some(threads));
    gate.scene(&scene("strider"));
    gate
}

/// Item 4a: the strider (a Simulation rig: FABRIK legs on ground probes, driven by a control
/// clip) walks up the steps with its feet on them, and its 600-tick play-world hashes are equal
/// at 1 and 8 threads.
#[test]
fn m12_rig_strider_walks_the_steps_with_equal_hashes_at_1_and_8_threads() {
    let (one, eight) = (project_copy(), project_copy());
    let mut a = strider_engine(one.path(), 1);
    let mut b = strider_engine(eight.path(), 8);
    let strider = a.character("edit");
    let mut climbed = 0.0f32;
    for k in 1..=10 {
        let (ha, hb) = (a.step(60), b.step(60));
        assert_eq!(ha, hb, "tick {}: 1 and 8 threads", k * 60);
        let got = a.ok("entity.get", json!({"id": strider, "world": "play"}));
        let z = got["components"]["Transform"]["translation"][2]
            .as_f64()
            .unwrap() as f32;
        let want = strider_speed() * k as f32;
        assert!(
            (z - want).abs() < 1e-3,
            "tick {}: at z {z}, not {want}",
            k * 60
        );
        let feet = foot_clearances(&mut a, &strider);
        let planted = feet.iter().filter(|c| c.abs() <= 0.012).count();
        assert!(
            feet.iter().all(|&c| c >= -0.012) && planted >= 3,
            "tick {}: feet over the floor {feet:?}",
            k * 60
        );
        let fl = a.bone_world(&strider, "leg_fl_foot");
        climbed = climbed.max(floor(fl.x, fl.z));
    }
    assert!(climbed >= 0.16, "the strider climbed {climbed} m of steps");
}

/// Item 4b: a 600-tick replay of the strider verifies at 1 and 8 threads, and a changed strider
/// rig refuses it by its fingerprint.
#[test]
fn m12_rig_strider_replay_verifies_and_a_changed_rig_refuses_it() {
    const REPLAY: &str = "replays/strider.replay.ron";
    let dir = project_copy();
    let recorded = {
        let mut gate = strider_engine(dir.path(), 4);
        gate.ok(
            "replay.record",
            json!({"path": REPLAY, "checkpoint_every": 60}),
        );
        let hash = gate.step(600);
        gate.ok("replay.record", json!({"action": "stop"}));
        let rigs: Vec<String> = gate
            .engine()
            .fingerprints()
            .into_iter()
            .filter(|f| f.module == "rig")
            .map(|f| f.name)
            .collect();
        assert!(rigs.contains(&RIGS[1].to_owned()), "{rigs:?}");
        assert!(!rigs.contains(&RIGS[2].to_owned()), "{rigs:?}");
        hash
    };
    for threads in [1, 8] {
        let mut gate = strider_engine(dir.path(), threads);
        let run = gate.ok("replay.run", json!({"path": REPLAY}));
        assert_eq!(run["ok"], true, "{threads} threads: {run}");
        assert_eq!(run["matched"], 11, "{threads} threads: {run}");
        assert_eq!(run["world_hash"], recorded.as_str(), "{threads} threads");
    }
    let rig = dir.path().join(RIGS[1]);
    let text = std::fs::read_to_string(&rig).unwrap();
    std::fs::write(
        &rig,
        text.replacen("tolerance: 0.001", "tolerance: 0.002", 1),
    )
    .unwrap();
    let mut gate = strider_engine(dir.path(), 1);
    gate.ok("asset.import", json!({"path": RIGS[1], "actor": ACTOR}));
    let err = gate
        .call("replay.run", json!({"path": REPLAY}))
        .expect_err("a changed rig refuses the replay");
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::ReplayMismatch,
        "{err:?}"
    );
    assert!(err.message.contains(RIGS[1]), "names the rig: {err:?}");
}

/// Item 4c: the reed (a Presentation rig tracking a drifting target) changes no hash: 600 ticks
/// hash the same as with a rig that solves nothing, while the presented poses differ.
#[test]
fn m12_rig_reed_changes_no_hash() {
    let (with, without) = (project_copy(), project_copy());
    let idle = read(with.path(), RIGS[2])
        .replace(r#""stalk","#, "")
        .replace(
            r#"forward: [
        "stalk",
    ],"#,
            "forward: [],",
        );
    let idle = read_rig_shape(&idle).map(|mut r| {
        r.units.clear();
        r.forward.clear();
        write_rig(&r).unwrap()
    });
    std::fs::write(without.path().join(RIGS[2]), idle.unwrap()).unwrap();
    let mut a = RigGate::open_in(with.path(), None);
    let mut b = RigGate::open_in(without.path(), None);
    for gate in [&mut a, &mut b] {
        gate.scene(&scene("reed"));
    }
    for k in 1..=10 {
        assert_eq!(a.step(60), b.step(60), "tick {}", k * 60);
    }
    let presented = |gate: &mut RigGate| {
        let rows = gate.ok(
            "query.run",
            json!({"with": ["PresentedPose"], "select": ["PresentedPose"], "world": "play"}),
        );
        rows["rows"][0]["components"]["PresentedPose"].clone()
    };
    let (solved, idle) = (presented(&mut a), presented(&mut b));
    assert!(solved.is_object() && idle.is_object(), "{solved} {idle}");
    assert_ne!(solved, idle, "the reed's rig ran");
    let fingerprinted = a
        .engine()
        .fingerprints()
        .into_iter()
        .any(|f| f.name == RIGS[2]);
    assert!(!fingerprinted, "a Presentation rig is not fingerprinted");
}

/// Every file of the project at `root` (engine state left out), by path.
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().is_some_and(|n| n == ".concordia") {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            out.insert(name, std::fs::read(&path).unwrap());
        }
    }
    out
}

async fn tool(client: &McpClient, name: &str, args: Value) -> Value {
    client
        .call(name, args.clone())
        .await
        .unwrap_or_else(|e| panic!("{name} {args}: {}", e.text))
}

/// The mannequin's leg IK built from nothing with `rig.apply`.
fn leg_ik_edits() -> Value {
    let mut edits = Vec::new();
    for side in ["l", "r"] {
        edits.push(json!({"AddControl": {"name": format!("foot_{side}_ik"),
            "control": {"value": "Transform", "space": "Root"}}}));
        edits.push(json!({"AddControl": {"name": format!("knee_{side}_pole"),
            "control": {"value": "Vec3", "space": "Root",
                "initial": {"Vec3": [if side == "l" { 0.1 } else { -0.1 }, 0.5, 0.5]}}}}));
        edits.push(
            json!({"AddUnit": {"name": format!("leg_{side}"), "unit": {"TwoBoneIk": {
            "root": format!("thigh_{side}"), "mid": format!("shin_{side}"),
            "tip": format!("foot_{side}"),
            "target": {"Control": format!("foot_{side}_ik")},
            "pole": {"Control": format!("knee_{side}_pole")},
            "max_stretch": {"Lit": {"F32": 1.0}}, "weight": {"Lit": {"F32": 1.0}}}}}}),
        );
        edits.push(json!({"AddUnit": {"name": format!("foot_{side}_from_bone"),
            "unit": {"SetControlFromBone": {"control": format!("foot_{side}_ik"),
                "bone": format!("foot_{side}")}}}}));
    }
    edits.push(json!({"SetEvent": {"event": "Forward", "units": ["leg_l", "leg_r"]}}));
    edits.push(json!({"SetEvent": {"event": "Setup",
        "units": ["foot_l_from_bone", "foot_r_from_bone"]}}));
    Value::Array(edits)
}

/// A 48-frame wave on the mannequin rig's right arm (degrees about Z).
fn wave_keys() -> Value {
    let arm = [
        (0, -135.0),
        (12, -150.0),
        (24, -135.0),
        (36, -150.0),
        (48, -135.0),
    ];
    let fore = [(0, -20.0), (12, 25.0), (24, -20.0), (36, 25.0), (48, -20.0)];
    let mut keys = Vec::new();
    for (channel, frames) in [
        ("upper_arm_r_fk.rotation.z", arm),
        ("forearm_r_fk.rotation.z", fore),
    ] {
        for (frame, value) in frames {
            keys.push(json!({"channel": channel, "frame": frame, "value": value}));
        }
    }
    Value::Array(keys)
}

/// Item 5: a scripted MCP session (the server process, as an agent's harness drives it) builds
/// the mannequin's leg IK with `rig_apply`, keys a 48-frame wave with `anim_key_set`, applies a
/// hand pose and its mirror with `rig_pose_apply`; each step is in the journal with the session's
/// actor, and undoing all of them restores every file byte for byte and the character's rig.
#[tokio::test(flavor = "multi_thread")]
async fn m12_rig_authoring_session_is_journaled_and_undoes_byte_identical() {
    const AGENT: &str = "agent:m12-gate";
    const LEGS: &str = "assets/anim/rigs/legs.rig.ron";
    const WAVE: &str = "assets/anim/clips/gate_wave.clip.ron";
    let dir = project_copy();
    let root = dir.path().to_str().unwrap();
    let before = files(dir.path());
    let args = [
        "--project",
        root,
        "--actor",
        AGENT,
        "--deterministic-ids",
        "12",
    ];
    let client = McpClient::spawn(&concordia_mcp_bin(), &args)
        .await
        .expect("the server starts");
    tool(
        &client,
        "scene_open",
        json!({"path": scene("mannequin").path()}),
    )
    .await;
    let rows = tool(
        &client,
        "query_run",
        json!({"with": ["RigInstance"], "select": ["RigInstance"], "world": "edit"}),
    )
    .await;
    let mannequin = rows["rows"][0]["id"].clone();
    let rig_before = rows["rows"][0]["components"]["RigInstance"].clone();

    let built = tool(
        &client,
        "rig_apply",
        json!({"path": LEGS, "skeleton": MANNEQUIN_SKIN, "edits": leg_ik_edits()}),
    )
    .await;
    assert_eq!(
        (built["ok"].clone(), built["written"].clone()),
        (json!(true), json!(true)),
        "{built}"
    );
    let keyed = tool(
        &client,
        "anim_key_set",
        json!({"path": WAVE, "rig": MANNEQUIN_RIG, "keys": wave_keys(), "frames": 48}),
    )
    .await;
    assert_eq!(
        (keyed["created"].clone(), keyed["frames"].clone()),
        (json!(true), json!(48)),
        "{keyed}"
    );
    let got = tool(
        &client,
        "anim_key_get",
        json!({"path": WAVE, "channel": "upper_arm_r_fk.rotation.z"}),
    )
    .await;
    assert!(
        got.to_string().contains("-150"),
        "the wave's keys read back: {got}"
    );
    for (pose, mirror) in [("fist", false), ("point", true)] {
        let posed = tool(
            &client,
            "rig_pose_apply",
            json!({"entity": mannequin, "library": POSES, "pose": pose, "mirror": mirror}),
        )
        .await;
        assert_eq!(posed["changed"], true, "{pose}: {posed}");
        let side = if mirror { "index_r" } else { "index_l" };
        assert!(
            posed["values"].get(side).is_some(),
            "{pose} poses {side}: {posed}"
        );
    }

    let history = tool(&client, "txn_history", json!({"limit": 20})).await;
    let commits: Vec<&Value> = history["entries"]
        .as_array()
        .unwrap_or_else(|| panic!("history entries: {history:#}"))
        .iter()
        .filter(|r| r["kind"] == "commit")
        .collect();
    assert!(commits.len() >= 4, "{history:#}");
    let ours = &commits[commits.len() - 4..];
    let steps: Vec<(&str, &str)> = ours
        .iter()
        .map(|r| (r["label"].as_str().unwrap(), r["actor"].as_str().unwrap()))
        .collect();
    let want = [
        "rig.apply",
        "anim.key_set",
        "rig.pose_apply",
        "rig.pose_apply",
    ];
    assert_eq!(
        steps,
        want.map(|label| (label, AGENT)),
        "the journal's last four commits"
    );

    for _ in 0..4 {
        let undone = tool(&client, "txn_undo", json!({})).await;
        assert_eq!(undone["by"], AGENT, "{undone}");
    }
    let rows = tool(
        &client,
        "query_run",
        json!({"with": ["RigInstance"], "select": ["RigInstance"], "world": "edit"}),
    )
    .await;
    assert_eq!(rows["rows"][0]["components"]["RigInstance"], rig_before);
    client.shutdown().await;
    let after = files(dir.path());
    let changed: Vec<&String> = before
        .keys()
        .chain(after.keys())
        .filter(|k| before.get(*k) != after.get(*k))
        .collect();
    assert!(
        changed.is_empty(),
        "files differ after undoing everything: {changed:?}"
    );
}

/// The parts of `t` along `path`.
fn part(t: &Transform, path: ChannelPath) -> Vec<f32> {
    match path {
        ChannelPath::Translation => t.translation.to_array().to_vec(),
        ChannelPath::Rotation => t.rotation.to_array().to_vec(),
        ChannelPath::Scale => t.scale.to_array().to_vec(),
        ChannelPath::Weights => Vec::new(),
    }
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|v| v.to_bits()).collect()
}

/// Item 6: the wave's import bake equals live evaluation at every frame, bit for bit on its
/// stored samples: `rig.evaluate` on the mannequin with the clip's controls at each frame (and the
/// look target at its initial value, as baking leaves it). Then the baked clip plays on
/// mannequins with no `RigInstance`, matching it at every frame they pass.
#[test]
fn m12_rig_baked_wave_equals_live_evaluation() {
    let mut gate = RigGate::open();
    gate.scene(&scene("mannequin"));
    gate.ok("asset.import", json!({"path": CLIPS[0], "actor": ACTOR}));
    let baked = gate.clip(WAVE_CLIP);
    let wave = read_clip(&read(gate.root(), CLIPS[0])).unwrap();
    let bound = gate.bound(RIGS[0], MANNEQUIN_SKIN);
    let live = RigClip::new(&wave).unwrap();
    let entity = gate.character("edit");
    let look = bound.animatable_controls()["look_target"];
    let names: Vec<String> = bound
        .skeleton()
        .joints()
        .iter()
        .map(|j| j.name.clone())
        .collect();
    let rest = bound.skeleton().rest_pose();
    let mut moving = 0;
    for f in 0..=wave.frames {
        let seconds = concordia_rig::bake::frame_time(f, wave.rate);
        let mut controls: serde_json::Map<String, Value> = live
            .controls_at(seconds, bound.animatable_controls(), 1.0)
            .into_iter()
            .map(|(name, value)| (name, serde_json::to_value(value).unwrap()))
            .collect();
        controls.insert("look_target".into(), serde_json::to_value(look).unwrap());
        let result = gate.ok(
            "rig.evaluate",
            json!({"entity": entity, "controls": controls}),
        );
        for (j, name) in names.iter().enumerate() {
            let report = result["bones"]
                .as_array()
                .and_then(|b| b.iter().find(|b| b["name"] == *name))
                .unwrap();
            let local: Transform = serde_json::from_value(report["local"].clone()).unwrap();
            for path in [
                ChannelPath::Translation,
                ChannelPath::Rotation,
                ChannelPath::Scale,
            ] {
                let width = part(&rest.bones[j], path).len();
                let channel = baked
                    .channels
                    .iter()
                    .find(|c| c.target_name == *name && c.path == path);
                let stored = match channel {
                    Some(c) => {
                        moving += 1;
                        c.values[f as usize * width..(f as usize + 1) * width].to_vec()
                    }
                    None => part(&rest.bones[j], path),
                };
                assert_eq!(
                    bits(&stored),
                    bits(&part(&local, path)),
                    "frame {f}: {name} {path:?}"
                );
            }
        }
    }
    assert!(moving >= 2 * 49, "the arm's bones are baked: {moving}");

    // Played with no rig: three mannequins on the baked clip, phases apart.
    for k in 0..3 {
        gate.ok(
            "entity.spawn",
            json!({"actor": ACTOR, "components": {
                "Transform": {"translation": [2.0 + k as f32, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                "Skinned": {"skin": MANNEQUIN_SKIN},
                "AnimPlayer": {"clip": WAVE_CLIP, "time": k as f32 * 0.4, "speed": 1.0, "looping": true},
            }}),
        );
    }
    let clip = BoundClip::bind(&baked, bound.skeleton()).unwrap();
    let arm = bound.skeleton().index_of("upper_arm_r").unwrap();
    let mut checked = 0;
    for _ in 0..5 {
        gate.step(12);
        for row in gate.rows("play", &["AnimPlayer"]) {
            let got = gate.ok("entity.get", json!({"id": row["id"], "world": "play"}));
            let components = &got["components"];
            if components["AnimPlayer"]["clip"] != WAVE_CLIP {
                continue;
            }
            assert!(components.get("RigInstance").is_none());
            let time = components["AnimPlayer"]["time"].as_f64().unwrap() as f32;
            let mut want = bound.skeleton().rest_pose();
            clip.sample(time, &mut want).unwrap();
            let pose: Pose = serde_json::from_value(components["Pose"].clone()).unwrap();
            let turned = turn(pose.bones[arm].rotation, want.bones[arm].rotation);
            assert!(turned < 1e-4, "the baked wave at {time}: {turned} rad off");
            assert!(
                turn(pose.bones[arm].rotation, Quat::IDENTITY) > 2.0,
                "the right arm is raised"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 15, "three rigless mannequins at five times");
}

/// Item 7: each scene's first capture (a fresh engine per image, so Photon starts from nothing)
/// at a fixed tick matches its golden within mean FLIP 0.01 (`tests/golden/m12_rig/`, blessed
/// by the author from these Vulkan actuals, R12), and a second fresh run gives the same image.
#[test]
fn m12_rig_scenes_match_their_goldens() {
    if !concordia_tests::has_device() {
        return;
    }
    let backend = concordia_rhi_select::choose_from_env(Default::default()).unwrap();
    let store = concordia_testkit::golden::Golden::from_env();
    let mut failures = Vec::new();
    for (file, ticks) in [
        ("mannequin", 45),
        ("strider", 480),
        ("reed", 75),
        ("crane", 10),
        ("crowd", 30),
    ] {
        let shot = || {
            let dir = project_copy();
            let mut gate = RigGate::open_in(dir.path(), None);
            gate.scene(&scene(file));
            gate.step(ticks);
            gate.capture(480, 270)
        };
        let image = shot();
        assert!(
            image.pixels() == shot().pixels(),
            "{file}: two fresh runs differ"
        );
        if let Err(e) = store.check_on(Some(backend), SUITE, file, &image) {
            failures.push(format!("{file}: {e}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Item 9: unreachable targets, iteration caps and degenerate poles are reported in `RigStats`
/// and `rig.evaluate`, never as NaN: the crane reaching past its arm, the reed's stalk capped at
/// one iteration (an edit through `rig.apply`) and the mannequin's knee pole on its leg's line.
#[test]
fn m12_rig_reports_failures_and_never_nan() {
    let mut gate = RigGate::open();
    gate.scene(&scene("crane"));
    let crane = gate.character("edit");
    let far = gate.ok(
        "rig.evaluate",
        json!({"entity": crane, "controls": {"target": vec3_control(Vec3::new(4.0, 3.0, 4.0))}}),
    );
    let arm = solver(&far, "arm");
    let error = arm["reach_error"].as_f64().unwrap();
    assert!(
        arm["converged"] == false && error > 3.0,
        "unreachable: {arm}"
    );
    assert!(all_finite(&far), "{far}");

    gate.scene(&scene("reed"));
    let reed = gate.character("edit");
    let capped = json!([{"ReplaceUnit": {"name": "stalk", "unit": {"FabrikIk": {
        "chain": (0..12).map(|k| format!("seg_{k:02}")).collect::<Vec<_>>(),
        "target": {"Control": "target"}, "tolerance": 0.000001, "max_iterations": 1,
        "weight": {"Lit": {"F32": 1.0}}}}}}]);
    let applied = gate.ok(
        "rig.apply",
        json!({"path": RIGS[2], "edits": capped, "actor": ACTOR}),
    );
    assert_eq!(applied["ok"], true, "{applied}");
    let bent = gate.ok(
        "rig.evaluate",
        json!({"entity": reed, "controls": {"target": vec3_control(Vec3::new(-0.9, 1.6, 0.8))}}),
    );
    let stalk = solver(&bent, "stalk");
    assert_eq!(stalk["iterations"], 1, "{stalk}");
    assert!(stalk["converged"] == false && stalk["reach_error"].as_f64().unwrap() > 1e-6);
    assert!(all_finite(&bent), "{bent}");

    gate.scene(&scene("mannequin"));
    let mannequin = gate.character("edit");
    let hip = Vec3::new(0.1, 0.92, 0.0);
    let foot = Vec3::new(0.1, 0.3, 0.2);
    let pole = hip.lerp(foot, 0.5);
    let target = json!({"Transform": {"translation": foot.to_array(),
        "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]}});
    let degenerate = gate.ok(
        "rig.evaluate",
        json!({"entity": mannequin, "controls": {"foot_l_ik": target, "knee_l_pole": vec3_control(pole)}}),
    );
    let leg = solver(&degenerate, "leg_l");
    assert_eq!(leg["degenerate"], true, "a pole on the leg's line: {leg}");
    assert!(all_finite(&degenerate), "{degenerate}");

    // The same three cases straight through the program's `RigStats`.
    let bound = gate.bound(RIGS[0], MANNEQUIN_SKIN);
    let program = bound.program();
    let mut frame = program.frame();
    frame.set_pose(&bound.skeleton().rest_pose()).unwrap();
    let foot_slot = program.control("foot_l_ik").unwrap();
    let pole_slot = program.control("knee_l_pole").unwrap();
    let placed = Transform {
        translation: foot,
        ..Default::default()
    };
    frame
        .set_control(foot_slot, RigValue::Transform(placed))
        .unwrap();
    frame.set_control(pole_slot, RigValue::Vec3(pole)).unwrap();
    program.evaluate(RigEvent::Forward, &mut frame).unwrap();
    let stats = frame.stats();
    let leg_l = stats
        .solvers
        .iter()
        .find(|s| program.unit_name(s.unit) == Some("leg_l"))
        .expect("leg_l's stats");
    assert!(
        leg_l.degenerate && leg_l.reach_error.is_finite(),
        "{leg_l:?}"
    );
    let pose = frame.pose();
    assert!(
        pose.bones
            .iter()
            .all(|t| t.translation.is_finite() && t.rotation.is_finite()),
        "no NaN in the solved pose"
    );
}
