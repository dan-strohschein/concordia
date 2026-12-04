//! Oracle suite `Pickup` (`oracle/godot/test_pickup.gd`), scaffolded by `translate.scaffold`
//! and translated: the same labels and assertions as the Godot runner's.

use concordia_translate_harness::oracle;
use grove_port::game_state::GameState;
use grove_port::pickup::{Effect, Pickup};
use std::num::NonZeroU32;

/// Godot's `Engine.physics_ticks_per_second`.
const HZ: NonZeroU32 = NonZeroU32::new(60).unwrap();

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

/// What the scene tree saw of the collections: the gem hidden, `collected` emissions.
#[derive(Default)]
struct Seen {
    hidden: bool,
    collected: u32,
}

/// `_on_body_entered`, its returned effects carried out as Godot's scene tree would.
fn enter(p: &mut Pickup, state: &mut GameState, seen: &mut Seen) {
    for effect in p.on_body_entered() {
        match effect {
            Effect::AddScore(add) => {
                state.add_score(add.amount);
            }
            Effect::HideGem => seen.hidden = true,
            Effect::PlaySound(_) => {}
            Effect::Collected(_) => seen.collected += 1,
        }
    }
}

#[test]
fn a_body_entering_collects_it_once() {
    oracle("Pickup", "a body entering collects it once", |t| {
        let (mut p, mut state, mut seen) = (pickup(), GameState::default(), Seen::default());
        let before = state.score;
        enter(&mut p, &mut state, &mut seen);
        t.check(!p.active, "inactive");
        t.equal(state.score - before, 1, "score added");
        t.check(seen.hidden, "the gem is hidden");
        enter(&mut p, &mut state, &mut seen);
        t.equal(state.score - before, 1, "a second entry adds nothing");
        t.equal(seen.collected, 1, "collected once");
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
