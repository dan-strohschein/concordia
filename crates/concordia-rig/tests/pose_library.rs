//! `.poselib.ron` (12.12) without an engine: canonical text, checks against the rig, weighted
//! blends and mirroring.

use concordia_core::math::{Quat, Vec3};
use concordia_rig::RigDiagnosticKind;
use concordia_rig::format::{MirrorAxis, Rig, Symmetry, Value};
use concordia_rig::pose_library::{
    ControlPose, PoseError, PoseLibrary, Weight, blend_pose, current_values, initial_values,
    mirror_name, mirror_pose, mirror_value, read_pose_library, select, validate_pose_library,
    write_pose_library,
};
use concordia_scene::builtin::Transform;
use proptest::prelude::*;

/// The gate's hand poses (open, fist, point), on the mannequin rig.
const HAND: &str = include_str!("../../../examples/m12-rig/assets/anim/poses/hand.poselib.ron");

/// A rig with both hands' fingers, a centre control of every other kind, and `_l`/`_r` symmetry.
fn hand_rig() -> Rig {
    let finger = |hand: &str| {
        format!(
            r#"(value: Transform, space: Bone("{hand}"), initial: Some(Transform((translation: (0.0, -0.07, 0.015), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)))))"#
        )
    };
    let text = format!(
        r#"Rig(version: 1, skeleton: "asset:0193d1a0-0000-7000-8000-000000000001#skin/0",
            controls: {{
                "index_l": {l}, "thumb_l": {l}, "index_r": {r}, "thumb_r": {r},
                "wrist_l_aim": (value: Vec3, space: Bone("hand_l")),
                "wrist_r_aim": (value: Vec3, space: Bone("hand_r")),
                "chest": (value: Rotation),
                "grip": (value: F32, initial: Some(F32(0.25))),
                "locked": (value: Bool),
            }},
            symmetry: Some((left: "_l", right: "_r", axis: X)))"#,
        l = finger("hand_l"),
        r = finger("hand_r"),
    );
    concordia_rig::read_rig(&text).expect("the hand rig is valid")
}

fn transform(translation: [f32; 3], rotation: Quat) -> Value {
    Value::Transform(Transform {
        translation: Vec3::from_array(translation),
        rotation,
        scale: Vec3::ONE,
    })
}

fn pose(entries: &[(&str, Value)]) -> ControlPose {
    entries
        .iter()
        .map(|(name, value)| ((*name).to_owned(), *value))
        .collect()
}

#[test]
fn pose_library_roundtrips_canonically() {
    let library = read_pose_library(HAND).expect("the hand library reads");
    assert_eq!(
        library.poses.keys().map(String::as_str).collect::<Vec<_>>(),
        ["fist", "open", "point"]
    );
    let written = write_pose_library(&library).unwrap();
    assert_eq!(written, HAND, "the committed library is canonical");
    assert_eq!(read_pose_library(&written).unwrap(), library);
    insta::assert_snapshot!("hand_poselib", written);

    // A library built in any order writes the same bytes.
    let mut built = PoseLibrary::new(library.rig.clone());
    for name in ["point", "open", "fist"] {
        built.poses.insert(name.into(), library.poses[name].clone());
    }
    assert_eq!(write_pose_library(&built).unwrap(), HAND);
}

#[test]
fn pose_library_shape_problems_have_their_paths() {
    let bad_name = HAND.replace("\"open\"", "\"op en\"");
    let problems = read_pose_library(&bad_name).unwrap_err();
    assert_eq!(problems[0].kind, RigDiagnosticKind::InvalidName);
    assert_eq!(problems[0].path, "/poses/op en");
    let unknown_field = HAND.replace("version: 1,", "version: 1,\n    extra: 2,");
    let problems = read_pose_library(&unknown_field).unwrap_err();
    assert_eq!(problems[0].kind, RigDiagnosticKind::Schema);
    let version = HAND.replace("version: 1,", "version: 2,");
    assert!(read_pose_library(&version).is_err(), "version 2 is refused");
}

#[test]
fn unknown_control_in_a_pose_suggests_the_nearest() {
    let rig = hand_rig();
    let mut library = PoseLibrary::new(rig.skeleton.clone());
    library.poses.insert(
        "fist".into(),
        pose(&[
            ("index_l", transform([0.0, -0.07, 0.015], Quat::IDENTITY)),
            ("thumbl", transform([0.0, -0.03, 0.04], Quat::IDENTITY)),
            ("grip", Value::Bool(true)),
            (
                "chest",
                Value::Rotation(Quat::from_xyzw(0.0, 0.0, 0.0, 2.0)),
            ),
            ("wrist_l_aim", Value::Vec3(Vec3::new(f32::NAN, 0.0, 0.0))),
        ]),
    );
    let problems = validate_pose_library(&library, &rig);
    let found: Vec<(RigDiagnosticKind, &str)> =
        problems.iter().map(|d| (d.kind, d.path.as_str())).collect();
    assert_eq!(
        found,
        [
            (RigDiagnosticKind::Range, "/poses/fist/chest"),
            (RigDiagnosticKind::WrongControlKind, "/poses/fist/grip"),
            (RigDiagnosticKind::UnknownName, "/poses/fist/thumbl"),
            (RigDiagnosticKind::Range, "/poses/fist/wrist_l_aim"),
        ],
        "{problems:#?}"
    );
    let unknown = &problems[2];
    assert_eq!(
        unknown.suggestion.as_deref(),
        Some("did you mean `thumb_l`?")
    );
    assert!(unknown.message.contains("thumbl"), "{}", unknown.message);

    library.poses.clear();
    library.poses.insert(
        "open".into(),
        pose(&[("index_l", transform([0.0, -0.07, 0.015], Quat::IDENTITY))]),
    );
    assert_eq!(validate_pose_library(&library, &rig), []);

    // Pose names follow the rig's name rule.
    let open = library.poses.remove("open").unwrap();
    library.poses.insert("op en".into(), open);
    let problems = validate_pose_library(&library, &rig);
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert_eq!(problems[0].kind, RigDiagnosticKind::InvalidName);
    assert_eq!(problems[0].path, "/poses/op en");
}

#[test]
fn pose_apply_at_half_weight_blends_by_lerp_and_slerp() {
    let rig = hand_rig();
    let quarter_turn = Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2);
    let fist = pose(&[
        ("index_l", transform([0.0, -0.05, 0.035], quarter_turn)),
        ("wrist_l_aim", Value::Vec3(Vec3::new(1.0, 2.0, -4.0))),
        ("chest", Value::Rotation(Quat::from_rotation_y(1.0))),
        ("grip", Value::F32(0.75)),
        ("locked", Value::Bool(true)),
    ]);
    // Current values: what the instance sets, the rest at their initial values.
    let current = current_values(
        &initial_values(&rig),
        &pose(&[("wrist_l_aim", Value::Vec3(Vec3::ONE))]),
    );
    assert_eq!(current.len(), rig.controls.len());
    assert_eq!(current["grip"], Value::F32(0.25), "the initial value");
    assert_eq!(
        current["chest"],
        Value::Rotation(Quat::IDENTITY),
        "no initial: identity"
    );

    let half = blend_pose(&current, &fist, Weight::new(0.5).unwrap());
    assert_eq!(half.len(), fist.len(), "only the pose's controls");
    let Value::Transform(index) = half["index_l"] else {
        panic!("{half:?}")
    };
    assert!(
        index
            .translation
            .abs_diff_eq(Vec3::new(0.0, -0.06, 0.025), 1e-6)
    );
    let eighth_turn = Quat::from_rotation_z(-std::f32::consts::FRAC_PI_4);
    assert!(
        index.rotation.abs_diff_eq(eighth_turn, 1e-6),
        "slerp: {}",
        index.rotation
    );
    assert_eq!(index.scale, Vec3::ONE);
    assert_eq!(half["wrist_l_aim"], Value::Vec3(Vec3::new(1.0, 1.5, -1.5)));
    let Value::Rotation(chest) = half["chest"] else {
        panic!()
    };
    assert!(
        chest.abs_diff_eq(Quat::from_rotation_y(0.5), 1e-6),
        "slerp: {chest}"
    );
    assert_eq!(half["grip"], Value::F32(0.5));
    assert_eq!(
        half["locked"],
        Value::Bool(true),
        "flags switch at half weight"
    );

    // The ends are exact; a flag stays below half.
    assert_eq!(blend_pose(&current, &fist, Weight::FULL), fist);
    let none = blend_pose(&current, &fist, Weight::new(0.0).unwrap());
    assert!(none.iter().all(|(name, v)| current[name] == *v), "{none:?}");
    let little = blend_pose(&current, &fist, Weight::new(0.25).unwrap());
    assert_eq!(little["locked"], Value::Bool(false));

    // Both ends are accepted; 1 is the whole pose.
    assert_eq!(Weight::new(1.0).unwrap(), Weight::FULL);
    assert_eq!(blend_pose(&current, &fist, Weight::new(1.0).unwrap()), fist);
    assert_eq!(Weight::new(0.0).unwrap().get(), 0.0);
    for w in [-0.1, 1.5, f32::NAN, f32::INFINITY] {
        assert!(matches!(Weight::new(w), Err(PoseError::Weight(_))), "{w}");
    }
}

#[test]
fn select_keeps_the_named_controls_and_names_the_nearest_for_a_miss() {
    let fist = pose(&[("index_l", Value::F32(1.0)), ("thumb_l", Value::F32(2.0))]);
    assert_eq!(select(&fist, None).unwrap(), fist);
    let only = select(&fist, Some(&["thumb_l".to_owned()])).unwrap();
    assert_eq!(only, pose(&[("thumb_l", Value::F32(2.0))]));
    let problems = select(&fist, Some(&["index_l".into(), "thumbl".into()])).unwrap_err();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].path, "/controls/1");
    assert_eq!(
        problems[0].suggestion.as_deref(),
        Some("did you mean `thumb_l`?")
    );
}

#[test]
fn mirroring_swaps_sides_and_reflects_values() {
    let symmetry = Symmetry {
        left: "_l".into(),
        right: "_r".into(),
        axis: MirrorAxis::X,
    };
    for (name, mirrored) in [
        ("hand_l", "hand_r"),
        ("hand_r", "hand_l"),
        ("foot_l_ik", "foot_r_ik"),
        ("upper_arm_r-fk", "upper_arm_l-fk"),
        ("chest", "chest"),
        ("leg_long", "leg_long"),
        ("_l", "_r"),
        // The last marker swaps: a repeated one, and either side after the other.
        ("hand_l_l", "hand_l_r"),
        ("arm_l_rear_r", "arm_l_rear_l"),
        ("arm_r_rear_l", "arm_r_rear_r"),
    ] {
        assert_eq!(mirror_name(name, &symmetry), mirrored, "{name}");
    }

    let rotation = Quat::from_xyzw(0.1, 0.2, 0.3, 0.9).normalize();
    let value = transform([0.5, 0.25, -1.0], rotation);
    let Value::Transform(x) = mirror_value(value, MirrorAxis::X) else {
        panic!()
    };
    assert_eq!(x.translation, Vec3::new(-0.5, 0.25, -1.0));
    assert_eq!(
        x.rotation,
        Quat::from_xyzw(rotation.x, -rotation.y, -rotation.z, rotation.w)
    );
    assert_eq!(x.scale, Vec3::ONE);
    // A reflected rotation turns a reflected point where the rotation turns the point, reflected.
    let p = Vec3::new(0.3, -0.7, 0.2);
    let flip = Vec3::new(-1.0, 1.0, 1.0);
    assert!((x.rotation * (p * flip)).abs_diff_eq((rotation * p) * flip, 1e-6));
    assert_eq!(
        mirror_value(Value::Vec3(Vec3::new(1.0, 2.0, 3.0)), MirrorAxis::Y),
        Value::Vec3(Vec3::new(1.0, -2.0, 3.0))
    );
    assert_eq!(
        mirror_value(Value::Rotation(rotation), MirrorAxis::Z),
        Value::Rotation(Quat::from_xyzw(
            -rotation.x,
            -rotation.y,
            rotation.z,
            rotation.w
        ))
    );
    assert_eq!(
        mirror_value(Value::F32(0.5), MirrorAxis::X),
        Value::F32(0.5)
    );
    assert_eq!(
        mirror_value(Value::Bool(true), MirrorAxis::X),
        Value::Bool(true)
    );

    let left = pose(&[("index_l", value), ("chest", Value::Rotation(rotation))]);
    let right = mirror_pose(&left, &symmetry).unwrap();
    assert_eq!(
        right.keys().map(String::as_str).collect::<Vec<_>>(),
        ["chest", "index_r"]
    );
    assert_eq!(right["index_r"], mirror_value(value, MirrorAxis::X));

    let bad = Symmetry {
        left: "_l".into(),
        right: "_l".into(),
        axis: MirrorAxis::X,
    };
    assert!(matches!(
        mirror_pose(&left, &bad),
        Err(PoseError::BadSymmetry { .. })
    ));
    let empty = Symmetry {
        left: String::new(),
        ..symmetry
    };
    assert!(matches!(
        mirror_pose(&left, &empty),
        Err(PoseError::BadSymmetry { .. })
    ));
}

#[test]
fn the_hand_poses_mirror_onto_the_right_hand() {
    let rig = hand_rig();
    let library = read_pose_library(HAND).unwrap();
    let symmetry = rig.symmetry.as_ref().unwrap();
    for (name, left) in &library.poses {
        let right = mirror_pose(left, symmetry).unwrap();
        assert!(right.keys().all(|c| c.ends_with("_r")), "{name}: {right:?}");
        let mut check = PoseLibrary::new(library.rig.clone());
        check.poses.insert(name.clone(), right);
        assert_eq!(validate_pose_library(&check, &rig), [], "{name}");
    }
}

fn arb_value() -> impl Strategy<Value = Value> {
    let n = || -100.0f32..100.0;
    let q = || (-1.0f32..1.0, -1.0f32..1.0, -1.0f32..1.0, 0.1f32..1.0);
    prop_oneof![
        (n(), n(), n(), q()).prop_map(|(x, y, z, (a, b, c, d))| transform(
            [x, y, z],
            Quat::from_xyzw(a, b, c, d).normalize()
        )),
        (n(), n(), n()).prop_map(|(x, y, z)| Value::Vec3(Vec3::new(x, y, z))),
        q().prop_map(|(a, b, c, d)| Value::Rotation(Quat::from_xyzw(a, b, c, d).normalize())),
        n().prop_map(Value::F32),
        any::<bool>().prop_map(Value::Bool),
    ]
}

proptest! {
    #[test]
    fn mirrored_pose_applied_twice_is_the_original(
        entries in prop::collection::btree_map(
            prop::sample::select(vec![
                "index_l", "index_r", "thumb_l", "chest", "foot_l_ik", "foot_r_ik", "grip",
            ]).prop_map(str::to_owned),
            arb_value(),
            0..7,
        ),
        axis in prop::sample::select(vec![MirrorAxis::X, MirrorAxis::Y, MirrorAxis::Z]),
    ) {
        let symmetry = Symmetry { left: "_l".into(), right: "_r".into(), axis };
        let once = mirror_pose(&entries, &symmetry).unwrap();
        prop_assert_eq!(once.len(), entries.len());
        let twice = mirror_pose(&once, &symmetry).unwrap();
        prop_assert_eq!(twice, entries);
    }
}

#[test]
fn an_unknown_pose_names_the_nearest_pose() {
    let mut library = read_pose_library(HAND).unwrap();
    let fist = library.poses["fist"].clone();
    library.poses.insert("fists".into(), fist);
    let err = library.pose("fis").unwrap_err();
    assert_eq!(
        err,
        PoseError::UnknownPose {
            name: "fis".into(),
            nearest: Some("fist".into()),
        }
    );
    assert_eq!(
        err.to_string(),
        "the library has no pose `fis`; did you mean `fist`?"
    );
    let far = library.pose("zzzzzzzz").unwrap_err();
    assert_eq!(far.to_string(), "the library has no pose `zzzzzzzz`");
    assert!(library.pose("point").is_ok());
}
