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
    // Every recorded difference names a case that still exists and, re-judged by 13.1b, is by
    // design under an ADR-0282 point.
    for (case, gap) in &bar.software {
        assert!(
            names.contains(case),
            "known difference {case} names no case"
        );
        assert!(
            gap.plan.starts_with("by design (ADR-0282 point"),
            "known difference {case}: {}",
            gap.plan
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// M13 13.7: TimeSeek against Godot's `AnimationNodeTimeSeek`: seeks forward, backward, past the
/// end (wrapped and clamped) and to 0, each landing on its tick and played on from there.
#[test]
fn time_seek_matches_godot_oracle() {
    let gaps = anim_oracle::known_differences().unwrap();
    let bar = gaps.bar(anim_oracle::BAR).unwrap();
    for name in ["time_seek_looping", "time_seek_clamped"] {
        assert!(
            !bar.software.contains_key(name),
            "{name} has no known difference"
        );
        let check = anim_oracle::check_case(name).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            check.max_error <= TOLERANCE,
            "{name}: {}",
            check.describe_worst()
        );
    }
}

#[test]
fn oracle_alignment_removes_the_switch_tick() {
    // ADR-0282 point 3: Godot starts a switched-in input and its cross-fade at 0 on the switch
    // tick; the engine advances both by dt. `switch_alignment` moves nothing else, so comparing
    // Godot's tick t + 1 with the engine's t from the switch on removes the difference.
    let OracleSpec::Graph(spec) = anim_oracle::load_spec("switch_alignment").unwrap() else {
        panic!("switch_alignment is a graph case");
    };
    let OracleOutput::Graph(godot) = anim_oracle::load_output("switch_alignment").unwrap() else {
        panic!("switch_alignment has graph output");
    };
    assert_eq!(spec.engine_tick(19), 19, "before the switch, tick to tick");
    assert_eq!(spec.engine_tick(20), 19, "from the switch, one tick behind");
    let aligned = anim_oracle::check_graph("switch_alignment", &spec, &godot).unwrap();
    assert!(
        aligned.max_error <= TOLERANCE,
        "{}",
        aligned.describe_worst()
    );

    let mut unaligned = spec.clone();
    unaligned.sample.align.clear();
    let raw = anim_oracle::check_graph("switch_alignment", &unaligned, &godot).unwrap();
    assert!(
        raw.max_error > 0.01,
        "without alignment the switch tick shows: {}",
        raw.describe_worst()
    );

    // Windows are checked: lag 0, a lag reaching tick 0, and overlaps are refused.
    let broken = |align: Vec<anim_oracle::AlignSpec>| {
        let mut s = spec.clone();
        s.sample.align = align;
        OracleSpec::Graph(s).validate().unwrap_err()
    };
    let window = |from, to, lag| anim_oracle::AlignSpec { from, to, lag };
    assert!(broken(vec![window(20, 30, 0)]).contains("lag"));
    assert!(broken(vec![window(1, 30, 1)]).contains("lag"));
    assert!(broken(vec![window(30, 20, 1)]).contains("from"));
    assert!(broken(vec![window(20, 61, 1)]).contains("61"));
    assert!(broken(vec![window(20, 30, 1), window(25, 40, 2)]).contains("overlap"));
}

/// `curve_fades`' graph, its Godot output, and the hip's z (transition) or x (one-shot) per tick.
fn curve_fades() -> (
    anim_oracle::GraphSpec,
    anim_oracle::GraphOutput,
    concordia_assets::AnimGraph,
) {
    let OracleSpec::Graph(spec) = anim_oracle::load_spec("curve_fades").unwrap() else {
        panic!("curve_fades is a graph case");
    };
    let OracleOutput::Graph(godot) = anim_oracle::load_output("curve_fades").unwrap() else {
        panic!("curve_fades has graph output");
    };
    let graph = spec
        .anim_graph("018bcfe5-6800-7000-a424-6c55076b137f")
        .unwrap();
    (spec, godot, graph)
}

/// Godot's hip translation component `axis` after tick `tick`.
fn godot_hip(godot: &anim_oracle::GraphOutput, tick: u32, axis: usize) -> f32 {
    let sample = godot.samples.iter().find(|s| s.tick == tick).unwrap();
    sample.bones["hip"].t[axis]
}

#[test]
fn oracle_alignment_windows_validate_and_map_ticks() {
    let OracleSpec::Graph(spec) = anim_oracle::load_spec("switch_alignment").unwrap() else {
        panic!("switch_alignment is a graph case");
    };
    let window = |from, to, lag| anim_oracle::AlignSpec { from, to, lag };
    let with = |align: Vec<anim_oracle::AlignSpec>| {
        let mut s = spec.clone();
        s.sample.align = align;
        s
    };
    let validate = |s: &anim_oracle::GraphSpec| OracleSpec::Graph(s.clone()).validate();

    // A single-tick window is accepted and moves only its tick.
    let single = with(vec![window(30, 30, 2)]);
    validate(&single).unwrap();
    assert_eq!([29, 30, 31].map(|t| single.engine_tick(t)), [29, 28, 31]);

    // Touching windows share a tick, so they overlap; adjacent ones are accepted.
    let touching = OracleSpec::Graph(with(vec![window(10, 20, 1), window(20, 30, 2)]));
    assert!(touching.validate().unwrap_err().contains("overlap"));
    validate(&with(vec![window(10, 20, 1), window(21, 30, 2)])).unwrap();

    // Two windows: a tick in each, between, before and after them.
    let in_order = with(vec![window(10, 20, 1), window(40, 50, 3)]);
    validate(&in_order).unwrap();
    let ticks = [5, 10, 20, 30, 40, 50, 55];
    let want = [5, 9, 19, 30, 37, 47, 55];
    assert_eq!(ticks.map(|t| in_order.engine_tick(t)), want);

    // Out of order: validated and mapped the same as in order.
    let reversed = with(vec![window(40, 50, 3), window(10, 20, 1)]);
    validate(&reversed).unwrap();
    assert_eq!(ticks.map(|t| reversed.engine_tick(t)), want);
    let reversed_overlap = OracleSpec::Graph(with(vec![window(15, 30, 1), window(10, 20, 1)]));
    assert!(reversed_overlap.validate().unwrap_err().contains("overlap"));
}

#[test]
fn curve_fades_match_godot_oracle() {
    use concordia_anim::BoundFade;
    use concordia_assets::AnimNode;
    let (spec, godot, graph) = curve_fades();
    let Some(AnimNode::OneShot { fade_in_curve, .. }) = graph.node("attack") else {
        panic!("attack is a one-shot");
    };
    let Some(AnimNode::Transition { curve, .. }) = graph.node("root") else {
        panic!("root is a transition");
    };
    let (fade_in, xfade) = (
        BoundFade::bind(fade_in_curve).unwrap(),
        BoundFade::bind(curve).unwrap(),
    );

    // Through the fade-in and the exact tie (Godot tick 22, both ramps 0.5), the engine matches
    // Godot within the bar once aligned: a tie goes to the fade-in curve in both (0.8, not the
    // fade-out curve's 0.2).
    let mut early = spec.clone();
    early.sample.ticks = Some((1..=22).collect());
    let check = anim_oracle::check_graph("curve_fades", &early, &godot_until(&godot, 22)).unwrap();
    assert!(check.max_error <= TOLERANCE, "{}", check.describe_worst());
    assert!((godot_hip(&godot, 22, 0) - 0.8).abs() < 1e-5);

    // By design (ADR-0282 point 8): after the tie Godot keeps the fade-in curve until the fade-in
    // completes, then drops the shot at its end; the engine takes the lower ramp (13.1), so the
    // weight never jumps. Godot's tick t has w_in = (t − 6) / 32.
    for tick in 23..=37 {
        let w_in = (tick - 6) as f32 / 32.0;
        let want = fade_in.weight(w_in);
        let got = godot_hip(&godot, tick, 0);
        assert!(
            (got - want).abs() < 1e-4,
            "tick {tick}: Godot {got}, fade-in {want}"
        );
    }

    // By design (ADR-0282 point 4): Godot shapes a cross-fade by the outgoing input's weight,
    // 1 − c(1 − p); Unreal's curve (the engine's) gives the incoming weight, c(p). Godot's tick t
    // has p = (t − 50) / 64 / 0.3; the incoming clip holds z = −2.
    for tick in 50..=69 {
        let p = (tick - 50) as f32 / 64.0 / 0.3;
        let want = -2.0 * (1.0 - xfade.weight(1.0 - p));
        let got = godot_hip(&godot, tick, 2);
        assert!(
            (got - want).abs() < 1e-4,
            "tick {tick}: Godot {got}, mirrored {want}"
        );
    }
}

#[test]
fn additive_matches_godot_oracle() {
    // ADR-0282 point 7: an additive one-shot adds the shot's offset from the skeleton's rest.
    // With every scale 1 (where Godot's and Unreal's scale rules agree) the engine matches Godot
    // within the bar, aligned two ticks from the request (point 3).
    let check = anim_oracle::check_case("additive_one_shot").unwrap();
    assert!(check.max_error <= TOLERANCE, "{}", check.describe_worst());

    // With unequal scales, translation and rotation still match; only scale differs, by design:
    // Godot adds the difference, base + w·(shot − rest), the engine (Unreal) multiplies,
    // base·(1 + w·(shot/rest − 1)).
    let OracleSpec::Graph(spec) = anim_oracle::load_spec("additive_one_shot_scale").unwrap() else {
        panic!("additive_one_shot_scale is a graph case");
    };
    let OracleOutput::Graph(godot) = anim_oracle::load_output("additive_one_shot_scale").unwrap()
    else {
        panic!("additive_one_shot_scale has graph output");
    };
    let ours = anim_oracle::play(&spec).unwrap();
    let unscaled = |samples: &[TickSample]| -> Vec<TickSample> {
        let mut samples = samples.to_vec();
        for bone in samples.iter_mut().flat_map(|s| s.bones.values_mut()) {
            bone.s = [1.0; 3];
        }
        samples
    };
    let tr = compare_poses("scale", &unscaled(&godot.samples), &unscaled(&ours)).unwrap();
    assert!(tr.max_error <= TOLERANCE, "{}", tr.describe_worst());

    // The hip: rest scale (1, 2, 0.5), base (2, 3, 4), shot (2, 2.5, 1.5); the shot's weight is
    // read from Godot's hip x (base 0.3, shot offset 0.5).
    let (rest, base, shot) = ([1.0, 2.0, 0.5], [2.0, 3.0, 4.0], [2.0, 2.5, 1.5]);
    let mut weights = Vec::new();
    for (g, e) in godot.samples.iter().zip(&ours) {
        assert_eq!(g.tick, e.tick);
        let w = (g.bones["hip"].t[0] - 0.3) / 0.5;
        weights.push(w);
        for axis in 0..3 {
            let difference = base[axis] + w * (shot[axis] - rest[axis]);
            let ratio = base[axis] * (1.0 + w * (shot[axis] / rest[axis] - 1.0));
            let (gs, es) = (g.bones["hip"].s[axis], e.bones["hip"].s[axis]);
            assert!(
                (gs - difference).abs() < 1e-4,
                "tick {}: Godot's scale {gs}, difference {difference}",
                g.tick
            );
            assert!(
                (es - ratio).abs() < 1e-4,
                "tick {}: engine scale {es}, multiplicative {ratio}",
                g.tick
            );
        }
    }
    assert!(
        weights.iter().any(|w| (w - 1.0).abs() < 1e-5)
            && weights.iter().any(|w| *w > 0.0 && *w < 0.5),
        "the case covers the fades and the full weight: {weights:?}"
    );
}

/// Godot's samples up to tick `last`.
fn godot_until(godot: &anim_oracle::GraphOutput, last: u32) -> anim_oracle::GraphOutput {
    anim_oracle::GraphOutput {
        samples: godot
            .samples
            .iter()
            .filter(|s| s.tick <= last)
            .cloned()
            .collect(),
        ..godot.clone()
    }
}

#[test]
fn one_shot_requests_match_godot_oracle() {
    // M13 13.2: fire, a replay after its delay, a fade-out request at full weight (where Unreal's
    // "from the current weight" and Godot's "from 1" agree) whose end re-arms the replay, an abort
    // with no replay after it, and a fade-out request cancelling a pending replay. Random delay 0:
    // Godot's isn't reproducible.
    let name = "one_shot_requests";
    let check = anim_oracle::check_case(name).unwrap_or_else(|e| panic!("{e}"));
    let gaps = anim_oracle::known_differences().unwrap();
    let bar = gaps.bar(anim_oracle::BAR).unwrap();
    let verdict = judge(
        name,
        check.max_error,
        TOLERANCE,
        bar.software.get(name),
        gaps.margin,
    );
    if let Err(why) = verdict {
        panic!("{why}\n  worst: {}", check.describe_worst());
    }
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

#[test]
fn transition_extras_match_godot_oracle() {
    // M13 13.4: auto-advance (with break_loop_at_end and the select write-back) and a transition
    // to self, against Godot 4.7.2.
    const CASE: &str = "transition_extras";
    let OracleSpec::Graph(spec) = anim_oracle::load_spec(CASE).unwrap() else {
        panic!("{CASE} is a graph case");
    };
    let OracleOutput::Graph(godot) = anim_oracle::load_output(CASE).unwrap() else {
        panic!("{CASE} has graph output");
    };
    let ours = anim_oracle::play(&spec).unwrap();
    // Up to the first switch (tick 51) nothing differs by design, so the auto-advance asks on
    // the same tick as Godot's (tick 50: a's remaining 0.197 s is within the 0.2 s fade).
    let before = |s: &[TickSample]| {
        s.iter()
            .filter(|t| t.tick <= 50)
            .cloned()
            .collect::<Vec<_>>()
    };
    let check = compare_poses(CASE, &before(&godot.samples), &before(&ours)).unwrap();
    assert!(check.max_error < TOLERANCE, "{}", check.describe_worst());

    // The whole case, its switch ticks aligned by `sample.align` (ADR-0282 point 3), within 1e-4:
    // it has no known difference.
    let gaps = anim_oracle::known_differences().unwrap();
    let bar = gaps.bar(anim_oracle::BAR).unwrap();
    let check = anim_oracle::check_case(CASE).unwrap();
    let verdict = judge(
        CASE,
        check.max_error,
        TOLERANCE,
        bar.software.get(CASE),
        gaps.margin,
    );
    assert!(
        verdict.is_ok(),
        "{verdict:?}\n  worst: {}",
        check.describe_worst()
    );
}
