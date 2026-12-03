//! M13 13.0: the Godot oracle. Every committed `tests/fixtures/anim/oracle/<case>.spec.json` is
//! rebuilt as a `.glb` and an `.animgraph.ron`, played through `concordia-anim` and compared with
//! the pose Godot 4.7 recorded in `<case>.json` (made by `just godot-oracle`; CI never runs Godot).

use std::collections::BTreeMap;

use concordia_tests::anim_oracle::{
    self, BonePose, CaseCheck, OracleOutput, OracleSpec, TOLERANCE, TangentUnit, TickSample,
    compare_poses,
};
use concordia_tests::known_gap::judge;

/// The cases 13.0 commits for features that already exist (later steps add their own).
const EXISTING_FEATURES: [&str; 11] = [
    "blend2_amount_ramp",
    "blend2_amount_out_of_range",
    "blend2_rotation_axes",
    "blend2_filter",
    "blend_n_weights",
    "one_shot_linear_fade",
    "time_scale",
    "transition_xfade",
    "state_machine_immediate_at_end",
    "blend_playback_pass_through",
    "blend_n_playback_pass_through",
];

#[test]
fn oracle_spec_roundtrips() {
    let names = anim_oracle::case_names().unwrap();
    assert!(names.iter().any(|n| n == "curve_tangent_units"));
    for name in &names {
        let spec = anim_oracle::load_spec(name).unwrap();
        let text = serde_json::to_string_pretty(&spec).unwrap();
        let again: OracleSpec = serde_json::from_str(&text).unwrap();
        assert_eq!(spec, again, "{name}: the spec changes through JSON");
        spec.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
    }

    // Validation names what is wrong.
    let OracleSpec::Graph(good) = anim_oracle::load_spec("blend2_amount_ramp").unwrap() else {
        panic!("blend2_amount_ramp is a graph case");
    };
    let broken = |edit: &dyn Fn(&mut anim_oracle::GraphSpec)| {
        let mut spec = good.clone();
        edit(&mut spec);
        OracleSpec::Graph(spec).validate().unwrap_err()
    };
    assert!(broken(&|s| s.fps = 0).contains("fps"));
    assert!(broken(&|s| s.skeleton[1].parent = Some("nobody".into())).contains("nobody"));
    assert!(broken(&|s| s.clips[0].tracks[0].times.reverse()).contains("increasing"));
    assert!(broken(&|s| s.script[0].tick = s.ticks + 1).contains("tick"));
    // Ticks are 1-based: a script entry at tick 0 would never run.
    assert!(broken(&|s| s.script[0].tick = 0).contains("tick 0"));
    assert!(broken(&|s| s.sample.bones.push("ghost".into())).contains("ghost"));
    let undeclared = broken(&|s| {
        s.script[0]
            .set
            .insert("speed".into(), anim_oracle::ParamValue::Number(1.0));
    });
    assert!(undeclared.contains("speed"), "{undeclared}");
}

#[test]
fn oracle_harness_matches_godot_on_existing_features() {
    let names = anim_oracle::case_names().unwrap();
    for want in EXISTING_FEATURES {
        assert!(names.iter().any(|n| n == want), "no oracle case {want}");
    }
    let gaps = anim_oracle::known_differences().unwrap();
    let bar = gaps.bar(anim_oracle::BAR).unwrap();
    assert_eq!(bar.limit, TOLERANCE, "the bar is the plan's 1e-4");
    let mut failures = Vec::new();
    for name in &names {
        let check: CaseCheck = anim_oracle::check_case(name).unwrap_or_else(|e| panic!("{e}"));
        let verdict = judge(
            name,
            check.max_error,
            TOLERANCE,
            bar.software.get(name),
            gaps.margin,
        );
        match verdict {
            Ok(line) => println!("{line}"),
            Err(why) => failures.push(format!("{why}\n  worst: {}", check.describe_worst())),
        }
    }
    // Every recorded difference names a case that still exists.
    for case in bar.software.keys() {
        assert!(
            names.contains(case),
            "known difference {case} names no case"
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn oracle_curve_tangents_are_slopes() {
    // Refinement Q12: Godot's docs call Curve tangents degrees; the oracle measured slopes (dy/dx),
    // and concordia-anim's `Tangent::User` slopes reproduce Godot's samples.
    let OracleOutput::Curve(curve) = anim_oracle::load_output("curve_tangent_units").unwrap()
    else {
        panic!("curve_tangent_units is a curve case");
    };
    assert_eq!(curve.tangent_unit, TangentUnit::Slope);
    assert!(curve.max_error_if_slopes < 1e-6 && curve.max_error_if_degrees > 1e-2);
    let check = anim_oracle::check_case("curve_tangent_units").unwrap();
    assert!(check.max_error <= TOLERANCE, "{}", check.describe_worst());
}

/// A 30° turn about Z (xyzw).
const TURN: [f32; 4] = [0.0, 0.0, 0.258_819, 0.965_926];

fn pose() -> BonePose {
    BonePose {
        t: [1.0, 2.0, 3.0],
        r: TURN,
        s: [1.0, 1.0, 1.0],
    }
}

/// Three ticks of bones `hip` and `arm`, all at [`pose`].
fn ticks() -> Vec<TickSample> {
    (1..=3)
        .map(|tick| TickSample {
            tick,
            bones: BTreeMap::from([("arm".to_owned(), pose()), ("hip".to_owned(), pose())]),
        })
        .collect()
}

/// `ticks()` against a copy with `edit` applied to tick `tick`'s bone `bone`.
fn compare_edited(tick: usize, bone: &str, edit: impl Fn(&mut BonePose)) -> CaseCheck {
    let godot = ticks();
    let mut ours = ticks();
    edit(ours[tick].bones.get_mut(bone).unwrap());
    compare_poses("unit", &godot, &ours).unwrap()
}

#[track_caller]
fn assert_worst(
    check: &CaseCheck,
    tick: u32,
    bone: &str,
    component: &str,
    expected: f32,
    actual: f32,
) {
    let worst = check.worst.as_ref().expect("a worst value");
    assert_eq!(
        (worst.tick, worst.bone.as_str(), worst.component.as_str()),
        (tick, bone, component),
        "{}",
        check.describe_worst()
    );
    assert_eq!((worst.expected, worst.actual), (expected, actual));
    assert!((check.max_error - (expected - actual).abs()).abs() < 1e-6);
}

#[test]
fn anim_oracle_compare_reports_each_component() {
    let same = compare_poses("unit", &ticks(), &ticks()).unwrap();
    assert_eq!(same.max_error, 0.0);

    let t = compare_edited(1, "hip", |p| p.t[1] = 2.5);
    assert_worst(&t, 2, "hip", "translation.y", 2.0, 2.5);
    let s = compare_edited(1, "hip", |p| p.s[2] = 1.25);
    assert_worst(&s, 2, "hip", "scale.z", 1.0, 1.25);
    let r = compare_edited(1, "hip", |p| p.r = [0.0, 0.0, 0.0, 1.0]);
    assert_worst(&r, 2, "hip", "rotation.z", TURN[2], 0.0);
    assert!(
        r.max_error > 0.2,
        "a different rotation is caught: {}",
        r.max_error
    );
}

#[test]
fn anim_oracle_compare_treats_q_and_minus_q_as_equal() {
    let flipped = compare_edited(1, "hip", |p| p.r = p.r.map(|v| -v));
    assert_eq!(flipped.max_error, 0.0, "{}", flipped.describe_worst());
    // A rotation that is not −q still differs after the hemisphere flip.
    let other = compare_edited(1, "hip", |p| p.r = [0.0, 0.0, -TURN[2], TURN[3]]);
    assert!(other.max_error > 0.5, "{}", other.describe_worst());
}

#[test]
fn anim_oracle_compare_checks_the_first_tick_and_the_last_bone() {
    let first = compare_edited(0, "arm", |p| p.t[0] = 1.5);
    assert_worst(&first, 1, "arm", "translation.x", 1.0, 1.5);
    // `hip` sorts last.
    let last = compare_edited(2, "hip", |p| p.s[0] = 0.5);
    assert_worst(&last, 3, "hip", "scale.x", 1.0, 0.5);
}

#[test]
fn anim_oracle_compare_fails_on_nan() {
    let ours = compare_edited(1, "arm", |p| p.t[2] = f32::NAN);
    assert!(!ours.max_error.is_finite(), "NaN must not read as 0");
    assert!(judge("unit", ours.max_error, TOLERANCE, None, 0.0).is_err());
    let mut godot = ticks();
    godot[2].bones.get_mut("hip").unwrap().r[0] = f32::NAN;
    let theirs = compare_poses("unit", &godot, &ticks()).unwrap();
    assert!(
        !theirs.max_error.is_finite(),
        "NaN in Godot's values must fail too"
    );
    assert!(judge("unit", theirs.max_error, TOLERANCE, None, 0.0).is_err());
}

#[test]
fn anim_oracle_script_sets_bools() {
    let graph = concordia_assets::AnimGraph {
        parameters: BTreeMap::from([("flag".to_owned(), concordia_assets::Parameter::Bool(false))]),
        ..Default::default()
    };
    let file = "asset:018bcfe5-6800-7000-a424-6c55076b137f"
        .parse()
        .unwrap();
    let mut player = concordia_anim::AnimGraphPlayer::new(file);
    for value in [true, false] {
        let entry = anim_oracle::ScriptEntry {
            tick: 1,
            set: BTreeMap::from([("flag".to_owned(), anim_oracle::ParamValue::Bool(value))]),
            fire: Vec::new(),
            travel: BTreeMap::new(),
        };
        anim_oracle::apply(&entry, &graph, &mut player);
        assert_eq!(
            player.bools.get("flag"),
            Some(&value),
            "set flag to {value}"
        );
    }
}

#[test]
fn anim_oracle_build_keeps_bone_parents() {
    // Two bones, `arm` under `hip`: the built `.glb`'s imported skeleton keeps the hierarchy.
    let OracleSpec::Graph(mut spec) = anim_oracle::load_spec("blend2_amount_ramp").unwrap() else {
        panic!("blend2_amount_ramp is a graph case");
    };
    spec.skeleton.truncate(2);
    spec.sample.bones = vec!["hip".to_owned(), "arm".to_owned()];
    assert_eq!(spec.skeleton[1].parent.as_deref(), Some("hip"));
    OracleSpec::Graph(spec.clone()).validate().unwrap();
    let built = anim_oracle::build(&spec).unwrap();
    let joints = built.skeleton.joints();
    let parents: Vec<(&str, Option<usize>)> =
        joints.iter().map(|j| (j.name.as_str(), j.parent)).collect();
    assert_eq!(parents, [("hip", None), ("arm", Some(0))]);
}
