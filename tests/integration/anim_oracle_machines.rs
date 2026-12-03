//! M13 13.5b: state machine advance expressions and transition chains against the Godot oracle.
//! Each case holds one translation per state, so a tick's pose names the state, and compares the
//! engine with Godot one tick later. Godot shows a switch on the tick after it decides it, and
//! that is ADR-0282 point 3's switch timing. The unshifted comparison is in
//! `known_differences.ron`.

use concordia_tests::anim_oracle::{
    self, CaseCheck, OracleOutput, OracleSpec, TOLERANCE, TickSample, compare_poses,
};

/// Case `name`, the engine's tick t against Godot's tick t + 1.
fn check_shifted(name: &str) -> CaseCheck {
    let OracleSpec::Graph(spec) = anim_oracle::load_spec(name).unwrap() else {
        panic!("{name} is a graph case");
    };
    spec.validate().unwrap();
    let OracleOutput::Graph(godot) = anim_oracle::load_output(name).unwrap() else {
        panic!("{name} is a graph case");
    };
    let ours = anim_oracle::play(&spec).unwrap();
    let later: Vec<TickSample> = godot
        .samples
        .iter()
        .skip(1)
        .map(|s| TickSample {
            tick: s.tick - 1,
            bones: s.bones.clone(),
        })
        .collect();
    let ours = &ours[..later.len()];
    compare_poses(name, &later, ours).unwrap()
}

#[track_caller]
fn assert_matches(name: &str) {
    let check = check_shifted(name);
    assert!(check.max_error <= TOLERANCE, "{}", check.describe_worst());
}

#[test]
fn expression_transitions_match_godot_oracle() {
    // Conditions with expressions, int ÷ 0 (false), int/float promotion, truncating int
    // division, a one-tick trigger, and travel along an Enabled transition whose expression is
    // false.
    assert_matches("state_machine_expressions");
}

#[test]
fn auto_chains_match_godot_oracle() {
    // a -> b -> c -> d on one tick, stopping after c -> d starts its cross-fade.
    assert_matches("state_machine_auto_chain");
}

#[test]
fn travel_chains_match_godot_oracle() {
    // Three Enabled steps with no cross-fade on one tick (max_transitions_per_tick 3).
    assert_matches("state_machine_travel_chain");
}
