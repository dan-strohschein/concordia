//! M13 13.5b: state machine advance expressions and transition chains against the Godot oracle.
//! Each case holds one translation per state, so a tick's pose names the state. Godot shows a
//! switch one tick after it decides it (ADR-0282 point 3), so each spec aligns the ticks after
//! its first switch with `sample.align`; with that, the cases match Godot with no known difference.

use concordia_tests::anim_oracle::{self, TOLERANCE};

#[track_caller]
fn assert_matches(name: &str) {
    let check = anim_oracle::check_case(name).unwrap();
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
