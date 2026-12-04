//! Oracle suite `Mover` (`oracle/godot/test_mover.gd`), scaffolded by `translate.scaffold` and
//! translated: the same labels and assertions as the Godot runner's.

use concordia_translate_harness::oracle;
use grove_port::mover::{Mover, get_vector};

/// The sample's scripted input (`res://input/walk.inputs`).
const WALK: &str = include_str!("../../../../godot-sample/input/walk.inputs");

#[test]
fn the_input_file_reads_as_presses_and_releases_by_tick() {
    oracle(
        "Mover",
        "the input file reads as presses and releases by tick",
        |t| {
            let events = Mover::read_events(WALK);
            let at = |tick: i64| events.get(&tick).cloned().unwrap_or_default();
            t.equal(events.len(), 6, "six ticks with events");
            t.check(at(1) == [("move_forward".to_owned(), true)], "tick 1");
            t.check(at(90) == [("move_forward".to_owned(), false)], "tick 90");
            t.check(at(91) == [("move_right".to_owned(), true)], "tick 91");
            t.check(!events.contains_key(&2), "no event on tick 2");
        },
    );
}

#[test]
fn held_actions_set_the_horizontal_velocity() {
    oracle("Mover", "held actions set the horizontal velocity", |t| {
        let mut mover = Mover::default();
        let held = |name: &'static str| move |a: &str| a == name;
        let [x, z] = mover.physics_process(get_vector(held("move_forward")));
        t.equal(x, 0.0, "x with forward held");
        t.equal(z, -4.0, "z with forward held");
        let [x, z] = mover.physics_process(get_vector(held("move_right")));
        t.equal(x, 4.0, "x with right held");
        t.equal(z, 0.0, "z with right held");
        let [x, _] = mover.physics_process(get_vector(|_| false));
        t.equal(x, 0.0, "x with nothing held");
    });
}
