//! Gameplay input events replay exactly (M21 21.28): a recording keeps each tick's device events,
//! and playing it back delivers the same events to the same `InputListener`s (with the same
//! consumption) and the same `InputDevices`, at 1 and at 8 threads. Listeners and devices are
//! hashed play state, so the per-tick hashes check every tick; the last tick's scroll and key are
//! checked by value too.

mod common;

use common::{Opts, Rig, steering};
use concordia_api::WorldSel;
use concordia_core::id::EntityId;
use concordia_input::{InputDevices, InputEvent, InputListener, InputMessage};
use concordia_replay::read_replay;
use serde_json::{Value, json};

const PATH: &str = "tests/replays/events.replay.ron";
const TICKS: u32 = 60;

fn spawn(rig: &mut Rig, components: Value) -> EntityId {
    rig.ok("entity.spawn", json!({ "components": components }))["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

/// `steering()` plus mouse motion, the wheel, an unbound key and a gamepad, ending on the last tick.
fn events() -> Value {
    let mut all = steering().as_array().unwrap().clone();
    let last = u64::from(TICKS) - 1;
    for (tick, event) in [
        (12, json!({"MouseMotion": {"dx": 1.5, "dy": -2.0}})),
        (12, json!({"MouseMotion": {"dx": 0.5, "dy": 1.0}})),
        (20, json!({"Scroll": {"dx": 0.0, "dy": 2.0}})),
        (
            25,
            json!({"GamepadButton": {"gamepad": 0, "button": "South", "pressed": true}}),
        ),
        (
            26,
            json!({"GamepadAxis": {"gamepad": 0, "axis": "LeftY", "value": 0.75}}),
        ),
        (40, json!({"PointerMove": {"x": 300.0, "y": 200.0}})),
        (last, json!({"Scroll": {"dx": 0.0, "dy": -1.0}})),
        (last, json!({"Key": {"key": "Q", "pressed": true}})),
    ] {
        all.push(json!({"tick": tick, "event": event}));
    }
    Value::Array(all)
}

struct Seen {
    hash: String,
    front: InputListener,
    back: InputListener,
    devices: InputDevices,
}

fn seen(rig: &Rig, ids: [EntityId; 3], hash: String) -> Seen {
    let world = rig.engine.world(WorldSel::play).unwrap();
    Seen {
        hash,
        front: world.get::<InputListener>(ids[0]).cloned().unwrap(),
        back: world.get::<InputListener>(ids[1]).cloned().unwrap(),
        devices: world.get::<InputDevices>(ids[2]).cloned().unwrap(),
    }
}

fn record_and_replay(threads: usize) -> (Seen, Seen) {
    let mut rig = Rig::with(Opts {
        threads,
        ..Opts::default()
    });
    let front = spawn(
        &mut rig,
        json!({"InputListener": {
            "priority": 5,
            "actions": ["camera_zoom", "select"],
            "consume": [{"Action": "camera_zoom"}],
        }}),
    );
    let back = spawn(
        &mut rig,
        json!({"InputListener": {"actions": ["camera_zoom", "camera_pan"]}}),
    );
    let devices = spawn(&mut rig, json!({"InputDevices": {}}));
    let ids = [front, back, devices];
    let (_, hash) = rig.record(PATH, 15, events(), TICKS);
    let recorded = seen(&rig, ids, hash);

    let replay = read_replay(&rig.file(PATH)).unwrap();
    let kept: usize = replay.inputs.iter().map(|i| i.events.len()).sum();
    // `steering()` events at ticks 90 and 100 fall after the 60 recorded ticks.
    assert_eq!(kept, 10, "device events recorded");
    assert!(
        replay
            .inputs
            .iter()
            .flat_map(|i| &i.events)
            .any(|e| *e == InputEvent::MouseMotion { dx: 2.0, dy: -1.0 }),
        "motion within a tick is recorded summed"
    );

    rig.ok("sim.stop", json!({}));
    let run = rig.ok("replay.run", json!({"path": PATH}));
    assert_eq!(run["ok"], true, "{run}");
    assert_eq!(run["divergence"], Value::Null, "{run}");
    let hash = run["world_hash"].as_str().unwrap().to_owned();
    (recorded, seen(&rig, ids, hash))
}

fn heard_scroll(l: &InputListener) -> bool {
    l.events.iter().any(|m| {
        matches!(
            m,
            InputMessage::Device {
                event: InputEvent::Scroll { .. },
                ..
            }
        )
    })
}

#[test]
fn recorded_input_events_replay_exactly_at_1_and_8_threads() {
    let mut hashes = Vec::new();
    for threads in [1, 8] {
        let (recorded, replayed) = record_and_replay(threads);
        assert_eq!(replayed.hash, recorded.hash, "{threads} threads");
        assert_eq!(replayed.front, recorded.front, "{threads} threads");
        assert_eq!(replayed.back, recorded.back, "{threads} threads");
        assert_eq!(replayed.devices, recorded.devices, "{threads} threads");
        assert!(heard_scroll(&recorded.front), "{:?}", recorded.front.events);
        assert!(
            !heard_scroll(&recorded.back),
            "the front listener consumed the zoom wheel: {:?}",
            recorded.back.events
        );
        assert!(
            recorded
                .back
                .events
                .iter()
                .any(|m| m.as_text() == "Q" && m.pressed() == Some(true)),
            "{:?}",
            recorded.back.events
        );
        assert!(
            recorded
                .devices
                .is_joy_button_pressed(0, concordia_input::GamepadButton::South)
        );
        hashes.push(recorded.hash);
    }
    assert_eq!(hashes[0], hashes[1], "the thread count changes nothing");
}
