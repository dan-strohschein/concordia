//! Gamepad bindings and events (M21 21.7): Enhanced Input-style dead zones, validation,
//! canonical RON, injection and replay.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Instant;

use concordia_api::{Engine, EngineConfig, WorldSel};
use concordia_core::math::Vec2;
use concordia_input::{
    ActionDef, ActionKind, ActionStates, ActionValue, AxisSide, Binding, DEFAULT_DEAD_ZONE,
    GamepadAxis, GamepadButton, GamepadStick, InputError, InputEvent, InputMap, InputModule,
    InputSampler, KeyCode, apply_dead_zone, apply_radial_dead_zone,
};
use serde_json::json;

const MAP: &str = r#"(
    actions: {
        "jump": (kind: Button, bindings: [GamepadButton(South), Key(Space)]),
        "fire": (kind: Button, bindings: [GamepadAxis(axis: RightTrigger, side: Positive, dead_zone: 0.25)]),
        "steer": (kind: Axis1d, bindings: [GamepadAxis(axis: LeftX, side: Both)]),
        "walk_left": (kind: Axis1d, bindings: [GamepadAxis(axis: LeftX, side: Negative, dead_zone: 0.5)]),
        "move": (kind: Axis2d, bindings: [GamepadStick(stick: Left, dead_zone: 0.2)]),
        "look": (kind: Axis2d, bindings: [GamepadStick(stick: Right)]),
    },
)"#;

fn sampler() -> InputSampler {
    InputSampler::new(InputMap::parse(MAP).unwrap())
}

fn button(gamepad: u32, button: GamepadButton, pressed: bool) -> InputEvent {
    InputEvent::GamepadButton {
        gamepad,
        button,
        pressed,
    }
}

fn axis(gamepad: u32, axis: GamepadAxis, value: f32) -> InputEvent {
    InputEvent::GamepadAxis {
        gamepad,
        axis,
        value,
    }
}

fn axis1d(states: &ActionStates, action: &str) -> f32 {
    match states.get(action).unwrap().value {
        ActionValue::Axis1d(v) => v,
        other => panic!("{action} is {other:?}"),
    }
}

fn axis2d(states: &ActionStates, action: &str) -> Vec2 {
    match states.get(action).unwrap().value {
        ActionValue::Axis2d(v) => v,
        other => panic!("{action} is {other:?}"),
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

// --- acceptance ---------------------------------------------------------------------------

#[test]
fn a_button_bound_action_fires_from_an_injected_gamepad_button() {
    let mut s = sampler();
    s.push(0, button(0, GamepadButton::South, true)).unwrap();
    let t0 = *s.sample(0).get("jump").unwrap();
    assert!(t0.pressed && t0.just_pressed);
    s.push(1, button(0, GamepadButton::South, false)).unwrap();
    let t1 = *s.sample(1).get("jump").unwrap();
    assert!(!t1.pressed && t1.just_released);
}

#[test]
fn a_stick_bound_action_fires_from_injected_axes_with_up_positive() {
    let mut s = sampler();
    s.push(0, axis(0, GamepadAxis::LeftX, 1.0)).unwrap();
    s.push(0, axis(0, GamepadAxis::LeftY, 0.0)).unwrap();
    let states = s.sample(0);
    assert_eq!(axis2d(states, "move"), Vec2::new(1.0, 0.0));
    assert!(states.get("move").unwrap().just_pressed);
    s.push(1, axis(0, GamepadAxis::LeftX, 0.0)).unwrap();
    s.push(1, axis(0, GamepadAxis::LeftY, 1.0)).unwrap();
    assert_eq!(axis2d(s.sample(1), "move"), Vec2::new(0.0, 1.0));
}

#[test]
fn the_dead_zone_suppresses_small_values() {
    let mut s = sampler();
    s.push(0, axis(0, GamepadAxis::LeftX, 0.15)).unwrap();
    s.push(0, axis(0, GamepadAxis::LeftY, 0.1)).unwrap();
    s.push(0, axis(0, GamepadAxis::RightTrigger, 0.2)).unwrap();
    let states = s.sample(0);
    assert_eq!(
        axis2d(states, "move"),
        Vec2::ZERO,
        "inside the radial dead zone"
    );
    assert_eq!(axis1d(states, "steer"), 0.0, "inside the axial dead zone");
    assert!(!states.get("fire").unwrap().pressed, "trigger under 0.25");
    assert!(!states.get("move").unwrap().pressed);
}

#[test]
fn values_beyond_the_dead_zone_rescale_from_zero_to_one() {
    let mut s = sampler();
    s.push(0, axis(0, GamepadAxis::LeftX, -0.6)).unwrap();
    s.push(0, axis(0, GamepadAxis::RightTrigger, 1.0)).unwrap();
    let states = s.sample(0);
    // Both, default 0.2: -(0.6 - 0.2) / 0.8.
    assert!(
        close(axis1d(states, "steer"), -0.5),
        "{}",
        axis1d(states, "steer")
    );
    // Negative, 0.5: (0.6 - 0.5) / 0.5.
    assert!(close(axis1d(states, "walk_left"), 0.2));
    assert!(states.get("fire").unwrap().pressed);
}

#[test]
fn half_axis_bindings_ignore_the_other_side() {
    let mut s = sampler();
    s.push(0, axis(0, GamepadAxis::LeftX, 1.0)).unwrap();
    assert_eq!(axis1d(s.sample(0), "walk_left"), 0.0);
}

#[test]
fn a_radial_dead_zone_keeps_the_direction_and_caps_the_length() {
    let mut s = sampler();
    s.push(0, axis(0, GamepadAxis::LeftX, 1.0)).unwrap();
    s.push(0, axis(0, GamepadAxis::LeftY, 1.0)).unwrap();
    let v = axis2d(s.sample(0), "move");
    assert!(close(v.length(), 1.0), "{v}");
    assert!(close(v.x, v.y), "{v}");
    let half = apply_radial_dead_zone(Vec2::new(0.0, -0.6), 0.2);
    assert!(close(half.y, -0.5) && half.x == 0.0, "{half}");
}

#[test]
fn a_gamepad_button_on_an_axis1d_action_reads_one() {
    let map = InputMap::single(
        "throttle",
        ActionKind::Axis1d,
        vec![Binding::GamepadButton(GamepadButton::RightShoulder)],
    )
    .unwrap();
    let mut s = InputSampler::new(map);
    s.push(0, button(3, GamepadButton::RightShoulder, true))
        .unwrap();
    assert_eq!(axis1d(s.sample(0), "throttle"), 1.0);
}

#[test]
fn disconnecting_a_gamepad_releases_its_buttons_and_rests_its_axes() {
    let mut s = sampler();
    s.push(0, button(1, GamepadButton::South, true)).unwrap();
    s.push(0, axis(1, GamepadAxis::LeftX, 1.0)).unwrap();
    s.sample(0);
    s.push(1, InputEvent::GamepadDisconnected { gamepad: 1 })
        .unwrap();
    let states = s.sample(1);
    assert!(states.get("jump").unwrap().just_released);
    assert_eq!(axis2d(states, "move"), Vec2::ZERO);
}

#[test]
fn two_gamepads_merge_and_the_furthest_push_wins() {
    let mut s = sampler();
    s.push(0, axis(0, GamepadAxis::LeftX, 0.6)).unwrap();
    s.push(0, axis(1, GamepadAxis::LeftX, -1.0)).unwrap();
    s.push(0, button(1, GamepadButton::South, true)).unwrap();
    let states = s.sample(0);
    assert!(close(axis1d(states, "steer"), -1.0));
    assert!(states.get("jump").unwrap().pressed);
    s.push(1, InputEvent::GamepadDisconnected { gamepad: 1 })
        .unwrap();
    assert!(close(axis1d(s.sample(1), "steer"), 0.5));
}

#[test]
fn keyboard_and_gamepad_drive_the_same_action() {
    let mut s = sampler();
    s.push(
        0,
        InputEvent::Key {
            key: KeyCode::Space,
            pressed: true,
        },
    )
    .unwrap();
    assert!(s.sample(0).get("jump").unwrap().pressed);
}

// --- quality: bad values are refused with clear errors ------------------------------------

#[test]
fn out_of_range_and_non_finite_axis_values_are_refused() {
    let s = sampler();
    let cases = [
        (GamepadAxis::LeftX, 1.5),
        (GamepadAxis::LeftY, -1.01),
        (GamepadAxis::LeftTrigger, -0.1),
        (GamepadAxis::RightTrigger, f32::NAN),
        (GamepadAxis::RightX, f32::INFINITY),
    ];
    for (a, v) in cases {
        let err = s.check(0, &axis(0, a, v)).unwrap_err();
        assert!(matches!(err, InputError::Gamepad(_)), "{a:?} {v}: {err:?}");
        assert!(err.to_string().contains(&format!("{a:?}")), "{err}");
    }
    s.check(0, &axis(0, GamepadAxis::LeftX, -1.0)).unwrap();
    s.check(0, &axis(0, GamepadAxis::LeftTrigger, 1.0)).unwrap();
}

#[test]
fn bad_dead_zones_are_refused_when_the_map_is_read() {
    for dz in ["1.0", "-0.1", "1.5"] {
        let text = format!(
            r#"(actions: {{"move": (kind: Axis2d, bindings: [GamepadStick(stick: Left, dead_zone: {dz})])}})"#
        );
        let err = InputMap::parse(&text).unwrap_err();
        assert!(
            matches!(&err, InputError::DeadZone { action, .. } if action == "move"),
            "{dz}: {err:?}"
        );
        assert!(err.to_string().contains("below 1"), "{err}");
    }
    let nan = InputMap::single(
        "fire",
        ActionKind::Button,
        vec![Binding::GamepadAxis {
            axis: GamepadAxis::LeftTrigger,
            side: AxisSide::Positive,
            dead_zone: f32::NAN,
        }],
    );
    assert!(matches!(nan, Err(InputError::DeadZone { .. })));
}

#[test]
fn gamepad_bindings_must_fit_the_action_kind() {
    let stick_on_button = InputMap::single(
        "jump",
        ActionKind::Button,
        vec![Binding::GamepadStick {
            stick: GamepadStick::Left,
            dead_zone: DEFAULT_DEAD_ZONE,
        }],
    );
    assert!(matches!(
        stick_on_button,
        Err(InputError::BindingKind { .. })
    ));
    let axis_on_axis2d = InputMap::single(
        "move",
        ActionKind::Axis2d,
        vec![Binding::GamepadAxis {
            axis: GamepadAxis::LeftX,
            side: AxisSide::Both,
            dead_zone: DEFAULT_DEAD_ZONE,
        }],
    );
    assert!(matches!(
        axis_on_axis2d,
        Err(InputError::BindingKind { .. })
    ));
    let button_on_ray = InputMap::single(
        "aim",
        ActionKind::Ray,
        vec![Binding::GamepadButton(GamepadButton::North)],
    );
    assert!(matches!(button_on_ray, Err(InputError::BindingKind { .. })));
}

#[test]
fn unknown_buttons_and_axes_do_not_parse() {
    let text = r#"(actions: {"jump": (kind: Button, bindings: [GamepadButton(Paddle1)])})"#;
    assert!(matches!(InputMap::parse(text), Err(InputError::Parse(_))));
}

#[test]
fn the_dead_zone_math_has_clean_edges() {
    assert_eq!(apply_dead_zone(0.2, 0.2), 0.0);
    assert_eq!(apply_dead_zone(1.0, 0.2), 1.0);
    assert_eq!(apply_dead_zone(2.0, 0.2), 1.0, "over-range input is capped");
    assert_eq!(
        apply_dead_zone(0.5, 0.0),
        0.5,
        "no dead zone passes through"
    );
    assert_eq!(AxisSide::Both.read(-1.0, 0.0), -1.0);
    assert_eq!(AxisSide::Negative.read(-1.0, 0.0), 1.0);
    assert_eq!(AxisSide::Positive.read(-1.0, 0.0), 0.0);
}

// --- remapping: canonical RON ---------------------------------------------------------------

#[test]
fn gamepad_bindings_round_trip_through_canonical_ron() {
    let map = InputMap::parse(MAP).unwrap();
    let text = map.to_ron().unwrap();
    let again = InputMap::parse(&text).unwrap();
    assert_eq!(again, map);
    assert_eq!(again.to_ron().unwrap(), text, "canonical text is stable");
    assert!(
        text.contains("dead_zone: 0.2"),
        "the default is written out:\n{text}"
    );
}

#[test]
fn a_remapped_binding_takes_effect() {
    let mut map = InputMap::parse(MAP).unwrap();
    map.actions.insert(
        "jump".into(),
        ActionDef {
            kind: ActionKind::Button,
            bindings: vec![Binding::GamepadButton(GamepadButton::East)],
        },
    );
    let mut s = InputSampler::new(InputMap::parse(&map.to_ron().unwrap()).unwrap());
    s.push(0, button(0, GamepadButton::South, true)).unwrap();
    assert!(!s.sample(0).get("jump").unwrap().pressed);
    s.push(1, button(0, GamepadButton::East, true)).unwrap();
    assert!(s.sample(1).get("jump").unwrap().pressed);
}

// --- determinism and replay -----------------------------------------------------------------

fn script() -> Vec<(u64, InputEvent)> {
    vec![
        (0, axis(0, GamepadAxis::LeftX, 0.7)),
        (0, button(0, GamepadButton::South, true)),
        (2, axis(1, GamepadAxis::RightY, -0.9)),
        (3, button(0, GamepadButton::South, false)),
        (4, axis(0, GamepadAxis::RightTrigger, 0.8)),
        (5, InputEvent::GamepadDisconnected { gamepad: 0 }),
    ]
}

fn run(events: &[(u64, InputEvent)]) -> Vec<ActionStates> {
    let mut s = sampler();
    for (tick, event) in events {
        s.push(*tick, event.clone()).unwrap();
    }
    (0..8).map(|t| s.sample(t).clone()).collect()
}

#[test]
fn the_same_gamepad_events_give_the_same_states() {
    assert_eq!(run(&script()), run(&script()));
}

#[test]
fn recorded_gamepad_states_play_back_identically() {
    let live = run(&script());
    let mut changes = BTreeMap::new();
    let mut previous = sampler().states().clone();
    for (tick, states) in live.iter().enumerate() {
        changes.insert(tick as u64, states.changed_since(&previous));
        previous = states.clone();
    }
    let mut replay = sampler();
    replay.play_back(changes, live.len() as u64).unwrap();
    replay
        .push(1, button(0, GamepadButton::East, true))
        .unwrap();
    let played: Vec<ActionStates> = (0..live.len() as u64)
        .map(|t| replay.sample(t).clone())
        .collect();
    assert_eq!(played, live, "device events during playback are dropped");
}

#[test]
fn gamepad_events_round_trip_through_json_as_inject_takes_them() {
    for (_, event) in script() {
        let json = serde_json::to_value(&event).unwrap();
        let back: InputEvent = serde_json::from_value(json).unwrap();
        assert_eq!(back, event);
    }
}

#[test]
fn input_inject_takes_gamepad_events_all_or_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.deterministic_ids = Some(7);
    config.threads = NonZeroUsize::MIN;
    config.journal.sync = false;
    config.modules = vec![Arc::new(InputModule::new(InputMap::parse(MAP).unwrap()))];
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let ok = |engine: &mut Engine, m: &str, p: serde_json::Value| {
        engine
            .call(session, m, p.clone())
            .unwrap_or_else(|e| panic!("{m} {p}: {e:?}"))
    };
    ok(
        &mut engine,
        "session.open",
        json!({"client": "test", "actor": "agent:test"}),
    );
    ok(
        &mut engine,
        "scene.new",
        json!({"path": "scenes/t.scene.ron", "name": "T"}),
    );
    let bad = json!({"events": [
        {"event": {"GamepadButton": {"gamepad": 0, "button": "South", "pressed": true}}},
        {"event": {"GamepadAxis": {"gamepad": 0, "axis": "LeftTrigger", "value": 2.0}}},
    ]});
    let err = engine.call(session, "input.inject", bad).unwrap_err();
    assert!(err.message.contains("LeftTrigger"), "{err:?}");
    let good = json!({"events": [
        {"event": {"GamepadButton": {"gamepad": 0, "button": "South", "pressed": true}}},
        {"event": {"GamepadAxis": {"gamepad": 0, "axis": "LeftY", "value": -1.0}}},
    ]});
    ok(&mut engine, "input.inject", good);
    ok(&mut engine, "sim.step", json!({"ticks": 1}));
    let states = engine
        .world(WorldSel::play)
        .unwrap()
        .resource::<ActionStates>()
        .cloned()
        .unwrap();
    assert!(states.get("jump").unwrap().just_pressed);
    assert_eq!(axis2d(&states, "move"), Vec2::new(0.0, -1.0));
}

// --- performance ----------------------------------------------------------------------------

/// 64 actions x 8 gamepad bindings, one event, sampled per tick: well under 0.1 ms in release.
#[test]
fn mapping_64_actions_by_8_bindings_is_cheap() {
    let bindings = |i: usize| -> Vec<Binding> {
        (0..8)
            .map(|j| match (i + j) % 3 {
                0 => Binding::GamepadButton(GamepadButton::South),
                1 => Binding::GamepadAxis {
                    axis: GamepadAxis::LeftX,
                    side: AxisSide::Both,
                    dead_zone: DEFAULT_DEAD_ZONE,
                },
                _ => Binding::Key(KeyCode::Space),
            })
            .collect()
    };
    let actions = (0..64)
        .map(|i| {
            let def = ActionDef {
                kind: ActionKind::Axis1d,
                bindings: bindings(i),
            };
            (format!("a{i}"), def)
        })
        .collect();
    let mut s = InputSampler::new(InputMap { actions });
    let ticks = 200u64;
    let start = Instant::now();
    for t in 0..ticks {
        let v = if t % 2 == 0 { 0.9 } else { -0.4 };
        s.push(t, axis(0, GamepadAxis::LeftX, v)).unwrap();
        std::hint::black_box(s.sample(t));
    }
    let per_tick = start.elapsed() / ticks as u32;
    // Generous for debug builds and loaded CI machines; release runs are ~100x under it.
    let bound = if cfg!(debug_assertions) { 2_000 } else { 100 };
    assert!(
        per_tick.as_micros() < bound,
        "{per_tick:?} per tick for 64 actions x 8 bindings"
    );
}
