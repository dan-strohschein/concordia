//! Oracle suite `Door` (`oracle/godot/test_door.gd`), scaffolded by `translate.scaffold` and
//! translated: the same labels and assertions as the Godot runner's. Run with
//! `CONCORDIA_ORACLE_RESULTS=port/oracle/results` so `translate.verify` sees the counts.

use concordia_translate_harness::oracle;
use grove_port::door::Door;

const DT: f64 = 1.0 / 60.0;

/// The suite's door: hinge and trigger set (any entities: the suite only reads `yaw`).
fn door() -> Door {
    Door::default()
}

#[test]
fn a_closed_door_stays_shut() {
    oracle("Door", "a closed door stays shut", |t| {
        let mut door = door();
        for _ in 0..30 {
            door.physics_process(DT);
        }
        t.equal(door.yaw, 0.0, "closed yaw");
        t.check(!door.is_open, "closed");
    });
}

#[test]
fn a_body_opens_it_once() {
    oracle("Door", "a body opens it once", |t| {
        let mut door = door();
        let opened = [door.on_body_entered(), door.on_body_entered()]
            .iter()
            .filter(|o| o.is_some())
            .count();
        t.check(door.is_open, "open");
        t.equal(opened, 1, "opened once");
    });
}

#[test]
#[allow(
    clippy::approx_constant,
    reason = "the Godot suite's literal bounds, kept as written"
)]
fn it_swings_at_its_speed_and_stops_at_the_open_yaw() {
    oracle(
        "Door",
        "it swings at its speed and stops at the open yaw",
        |t| {
            let mut door = door();
            door.on_body_entered();
            door.physics_process(DT);
            t.in_range(
                door.yaw,
                -0.02619,
                -0.02617,
                "one tick at 90 degrees a second",
            );
            for _ in 0..59 {
                door.physics_process(DT);
            }
            t.in_range(door.yaw, -1.5709, -1.5707, "a second: 90 degrees");
            for _ in 0..60 {
                door.physics_process(DT);
            }
            t.in_range(door.yaw, -1.74533, -1.74532, "clamped at -100 degrees");
        },
    );
}
