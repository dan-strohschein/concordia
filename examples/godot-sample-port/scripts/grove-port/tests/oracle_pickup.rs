//! Oracle suite `Pickup` (`oracle/godot/test_pickup.gd`), scaffolded by `translate.scaffold`
//! and translated: the same labels and assertions as the Godot runner's.

use concordia_translate_harness::oracle;
use grove_port::game_state::GameState;
use grove_port::pickup::Pickup;

const HZ: f64 = 60.0;

/// The suite's pickup: the grove scene's values (bob 0.2, 120 degrees a second).
fn pickup() -> Pickup {
    Pickup {
        bob_height: 0.2,
        spin_degrees_per_second: 120.0,
        ..Pickup::default()
    }
}

/// `n` physics ticks; the last bob height (0 when inactive, as the gem stays put).
fn ticks(pickup: &mut Pickup, n: usize, bob: &mut f64) {
    for _ in 0..n {
        if let Some(y) = pickup.physics_process(HZ) {
            *bob = y;
        }
    }
}

#[test]
fn the_gem_bobs_and_spins_with_the_tick() {
    oracle("Pickup", "the gem bobs and spins with the tick", |t| {
        let (mut p, mut bob) = (pickup(), 0.0);
        ticks(&mut p, 10, &mut bob);
        t.in_range(bob, 0.0999, 0.1001, "bob at tick 10");
        t.in_range(p.yaw, 0.3490, 0.3491, "yaw at tick 10");
        ticks(&mut p, 50, &mut bob);
        t.in_range(bob, -0.0001, 0.0001, "bob at tick 60");
        t.in_range(p.yaw, 2.0943, 2.0944, "yaw at tick 60");
        ticks(&mut p, 60, &mut bob);
        t.in_range(p.yaw, -2.0944, -2.0943, "yaw wraps to -2pi/3 at tick 120");
    });
}

#[test]
fn a_body_entering_collects_it_once() {
    oracle("Pickup", "a body entering collects it once", |t| {
        let mut p = pickup();
        let mut state = GameState::default();
        let (mut collected, mut hidden) = (0, false);
        let mut enter = |p: &mut Pickup, state: &mut GameState| {
            if let Some(c) = p.on_body_entered() {
                state.add_score(c.score_value);
                hidden = true;
                collected += 1;
            }
        };
        enter(&mut p, &mut state);
        t.check(!p.active, "inactive");
        t.equal(state.score, 1, "score added");
        enter(&mut p, &mut state);
        t.check(hidden, "the gem is hidden");
        t.equal(state.score, 1, "a second entry adds nothing");
        t.equal(collected, 1, "collected once");
    });
}

#[test]
fn an_inactive_pickup_stops_bobbing() {
    oracle("Pickup", "an inactive pickup stops bobbing", |t| {
        let (mut p, mut bob) = (pickup(), 0.0);
        ticks(&mut p, 120, &mut bob);
        p.on_body_entered();
        let before = bob;
        ticks(&mut p, 1, &mut bob);
        t.equal(bob, before, "bob unchanged");
    });
}
