//! M13 13.0: the Godot oracle. Every committed `tests/fixtures/anim/oracle/<case>.spec.json` is
//! rebuilt as a `.glb` and an `.animgraph.ron`, played through `concordia-anim` and compared with
//! the pose Godot 4.7 recorded in `<case>.json` (made by `just godot-oracle`; CI never runs Godot).

use concordia_tests::anim_oracle::{
    self, CaseCheck, OracleOutput, OracleSpec, TOLERANCE, TangentUnit,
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
