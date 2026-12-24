//! Input events for gameplay (M21 21.28): delivery order (listeners before the UI, the UI, then
//! gameplay by priority), consumption, Enhanced Input trigger phases, mouse motion and the wheel,
//! joypad queries and triggers in the map.
//!
//! Expected values come from the rules: a listener hears what is left when its turn comes and
//! takes what its `consume` rules match; the UI's consumption (`ConsumedActions`) applies after
//! `BeforeUi` listeners and before `Gameplay` ones; trigger events follow Enhanced Input's
//! transition table (None→Triggered gives Started, Triggered; Triggered→None gives Completed;
//! Ongoing→None gives Canceled).

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_api::{ApiError, Engine, EngineConfig, EngineModule, PlaySetup, WorldSel};
use concordia_core::id::{EntityId, SessionId};
use concordia_core::math::Vec2;
use concordia_input::{
    ActionTriggers, ConsumeRule, ConsumedActions, DeviceFilter, GamepadAxis, GamepadButton,
    InputDevices, InputError, InputEvent, InputListener, InputMap, InputMessage, InputModule,
    InputSampler, KeyCode, ListenerStage, MouseButton, Trigger, TriggerEvent,
};
use concordia_terra::{Phase, Schedule, World, system};
use serde_json::{Value, json};

const MAP: &str = r#"(
    actions: {
        "jump": (kind: Button, bindings: [Key(Space)]),
        "pause": (kind: Button, bindings: [Key(Escape)], trigger: Pressed),
        "charge": (kind: Button, bindings: [Key(C)], trigger: Hold(ticks: 3, one_shot: false)),
        "burst": (kind: Button, bindings: [Key(B)], trigger: Hold(ticks: 2, one_shot: true)),
        "dodge": (kind: Button, bindings: [Key(Q)], trigger: Tap(ticks: 2)),
        "fire": (kind: Button, bindings: [MouseButton(Left)], trigger: Released),
        "look": (kind: Axis2d, bindings: [MouseDelta]),
        "zoom": (kind: Axis1d, bindings: [Scroll]),
        "confirm": (kind: Button, bindings: [GamepadButton(South)]),
    },
)"#;

/// A stand-in for the UI: `ui.interact` takes the keyboard on chosen ticks.
#[derive(Debug)]
struct KeyTaker {
    ticks: Vec<u64>,
}

impl EngineModule for KeyTaker {
    fn name(&self) -> &'static str {
        "key-taker"
    }

    fn start_play(&self, _: &mut World) -> Result<PlaySetup, ApiError> {
        let ticks = self.ticks.clone();
        let mut schedule = Schedule::new();
        schedule.add_in(
            Phase::PrePhysics,
            system("ui.interact", move |world: &mut World, ctx| {
                if ticks.contains(&ctx.tick.0)
                    && let Some(c) = world.resource_mut::<ConsumedActions>()
                {
                    c.consume_keys();
                }
            })
            .after_if_present("input.sample"),
        );
        Ok(PlaySetup {
            schedule,
            state: None,
        })
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Rig {
    fn new(ui_takes_keys_on: Vec<u64>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.deterministic_ids = Some(7);
        config.threads = NonZeroUsize::MIN;
        config.journal.sync = false;
        config.modules = vec![
            Arc::new(InputModule::new(InputMap::parse(MAP).unwrap())),
            Arc::new(KeyTaker {
                ticks: ui_takes_keys_on,
            }),
        ];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut rig = Self {
            _dir: dir,
            engine,
            session,
        };
        rig.ok(
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        );
        rig.ok(
            "scene.new",
            json!({"path": "scenes/t.scene.ron", "name": "T"}),
        );
        rig
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn spawn(&mut self, components: Value) -> EntityId {
        self.ok("entity.spawn", json!({ "components": components }))["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap()
    }

    fn listener(&mut self, listener: &InputListener) -> EntityId {
        self.spawn(json!({ "InputListener": listener }))
    }

    fn inject(&mut self, tick: u64, events: &[InputEvent]) {
        let events: Vec<Value> = events
            .iter()
            .map(|e| json!({"tick": tick, "event": e}))
            .collect();
        self.ok("input.inject", json!({ "events": events }));
    }

    fn step(&mut self) {
        self.ok("sim.step", json!({"ticks": 1}));
    }

    fn heard(&self, id: EntityId) -> Vec<InputMessage> {
        self.engine
            .world(WorldSel::play)
            .unwrap()
            .get::<InputListener>(id)
            .cloned()
            .expect("InputListener in the play world")
            .events
    }

    fn devices(&self, id: EntityId) -> InputDevices {
        self.engine
            .world(WorldSel::play)
            .unwrap()
            .get::<InputDevices>(id)
            .cloned()
            .expect("InputDevices in the play world")
    }
}

fn key(key: KeyCode, pressed: bool) -> InputEvent {
    InputEvent::Key {
        key,
        pressed,
        echo: false,
    }
}

fn listener(stage: ListenerStage, priority: i32, consume: Vec<ConsumeRule>) -> InputListener {
    InputListener {
        stage,
        priority,
        actions: vec!["jump".into(), "pause".into()],
        consume,
        ..InputListener::default()
    }
}

/// The device events a listener heard, as events.
fn devices_heard(messages: &[InputMessage]) -> Vec<InputEvent> {
    messages
        .iter()
        .filter_map(|m| match m {
            InputMessage::Device { event, .. } => Some(event.clone()),
            InputMessage::Action(_) => None,
        })
        .collect()
}

/// The trigger events a listener heard, as (action, event).
fn triggers_heard(messages: &[InputMessage]) -> Vec<(String, TriggerEvent)> {
    messages
        .iter()
        .filter_map(|m| match m {
            InputMessage::Action(a) => Some((a.action.clone(), a.trigger)),
            InputMessage::Device { .. } => None,
        })
        .collect()
}

/// Before-UI listeners hear everything; the UI takes the keyboard on tick 1, so gameplay
/// listeners don't hear that tick's key; gameplay hears by priority whatever the spawn order.
#[test]
fn listeners_hear_before_the_ui_then_gameplay_by_priority() {
    let mut rig = Rig::new(vec![1]);
    // Spawned low first, so only priority can put `high` ahead.
    let low = rig.listener(&listener(
        ListenerStage::Gameplay,
        -5,
        vec![ConsumeRule::Key(KeyCode::Space)],
    ));
    let high = rig.listener(&listener(
        ListenerStage::Gameplay,
        10,
        vec![ConsumeRule::Key(KeyCode::Space)],
    ));
    let early = rig.listener(&listener(ListenerStage::BeforeUi, 0, vec![]));
    rig.inject(0, &[key(KeyCode::Space, true)]);
    rig.inject(1, &[key(KeyCode::Space, false)]);

    rig.step();
    let press = vec![key(KeyCode::Space, true)];
    assert_eq!(devices_heard(&rig.heard(early)), press);
    assert_eq!(
        devices_heard(&rig.heard(high)),
        press,
        "higher priority first"
    );
    assert_eq!(
        devices_heard(&rig.heard(low)),
        Vec::<InputEvent>::new(),
        "high consumed Space"
    );
    let jump = vec![
        ("jump".to_owned(), TriggerEvent::Started),
        ("jump".to_owned(), TriggerEvent::Triggered),
    ];
    assert_eq!(
        triggers_heard(&rig.heard(low)),
        jump,
        "Key(Space) leaves the action"
    );

    rig.step();
    assert_eq!(
        devices_heard(&rig.heard(early)),
        vec![key(KeyCode::Space, false)],
        "before the UI, it hears what the UI takes"
    );
    assert!(devices_heard(&rig.heard(high)).is_empty(), "the UI took it");
    assert!(
        triggers_heard(&rig.heard(high)).is_empty(),
        "keyboard actions are consumed too"
    );
}

/// A menu at priority 10 consuming `pause` hides Escape and its trigger events from gameplay,
/// but not Space.
#[test]
fn consumption_stops_lower_listeners() {
    let mut rig = Rig::new(vec![]);
    let game = rig.listener(&listener(ListenerStage::Gameplay, 0, vec![]));
    let menu = rig.listener(&listener(
        ListenerStage::Gameplay,
        10,
        vec![ConsumeRule::Action("pause".into())],
    ));
    rig.inject(0, &[key(KeyCode::Escape, true), key(KeyCode::Space, true)]);
    rig.step();
    let menu_heard = rig.heard(menu);
    assert!(menu_heard[0].is_action_pressed("pause"), "{menu_heard:?}");
    assert_eq!(
        triggers_heard(&menu_heard),
        [
            ("jump".to_owned(), TriggerEvent::Started),
            ("jump".to_owned(), TriggerEvent::Triggered),
            ("pause".to_owned(), TriggerEvent::Started),
            ("pause".to_owned(), TriggerEvent::Triggered),
        ]
    );
    let game_heard = rig.heard(game);
    assert_eq!(devices_heard(&game_heard), [key(KeyCode::Space, true)]);
    assert_eq!(
        triggers_heard(&game_heard),
        [
            ("jump".to_owned(), TriggerEvent::Started),
            ("jump".to_owned(), TriggerEvent::Triggered),
        ]
    );
    assert!(game_heard[0].is_action_pressed("jump"));
}

/// Key repeats (M21 21.109; Godot's `is_echo`, Unreal's `IE_Repeat`): an echo reaches listeners
/// as a pressed key event with `echo` set, bound to its actions; `is_action_pressed` skips it
/// (Godot's `allow_echo` is false by default) and `is_action_pressed_or_echo` doesn't. It changes
/// no state: every tick's trigger events match a run without the repeats. It is recorded as
/// JSON with `echo`, and a key event without it reads as no repeat (older recordings).
#[test]
fn key_repeats_reach_listeners_as_echoes_and_change_no_state() {
    let esc = key(KeyCode::Escape, true);
    let repeat = InputEvent::Key {
        key: KeyCode::Escape,
        pressed: true,
        echo: true,
    };
    let run = |echoes: bool| {
        let mut rig = Rig::new(vec![]);
        let game = rig.listener(&listener(ListenerStage::Gameplay, 0, vec![]));
        rig.inject(0, std::slice::from_ref(&esc));
        if echoes {
            rig.inject(1, std::slice::from_ref(&repeat));
            rig.inject(2, std::slice::from_ref(&repeat));
        }
        rig.inject(3, &[key(KeyCode::Escape, false)]);
        (0..4)
            .map(|_| {
                rig.step();
                rig.heard(game)
            })
            .collect::<Vec<_>>()
    };
    let (with, without) = (run(true), run(false));
    for tick in 0..4 {
        assert_eq!(
            triggers_heard(&with[tick]),
            triggers_heard(&without[tick]),
            "tick {tick}"
        );
    }
    assert!(with[0][0].is_action_pressed("pause") && !with[0][0].is_echo());
    let heard = &with[1];
    assert_eq!(devices_heard(heard), std::slice::from_ref(&repeat));
    assert!(heard[0].is_echo() && heard[0].bound_to("pause"));
    assert!(!heard[0].is_action_pressed("pause"), "skipped by default");
    assert!(heard[0].is_action_pressed_or_echo("pause"));
    assert_eq!(heard[0].pressed(), Some(true));
    assert_eq!(
        serde_json::to_value(&repeat).unwrap(),
        json!({"Key": {"key": "Escape", "pressed": true, "echo": true}})
    );
    assert_eq!(
        serde_json::to_value(&esc).unwrap(),
        json!({"Key": {"key": "Escape", "pressed": true}}),
        "no `echo` written for a press: older recordings stay byte-identical"
    );
}

/// A before-UI listener consuming `All` (a modal menu) hides everything from gameplay.
#[test]
fn a_modal_listener_consuming_all_hides_everything() {
    let mut rig = Rig::new(vec![]);
    let game = rig.listener(&listener(ListenerStage::Gameplay, 0, vec![]));
    let menu = rig.listener(&listener(ListenerStage::Gameplay, 10, vec![]));
    let modal = rig.listener(&listener(
        ListenerStage::BeforeUi,
        0,
        vec![ConsumeRule::All],
    ));
    rig.inject(0, &[key(KeyCode::Space, true)]);
    rig.step();
    assert_eq!(
        devices_heard(&rig.heard(modal)),
        [key(KeyCode::Space, true)]
    );
    assert_eq!(
        triggers_heard(&rig.heard(modal)),
        [
            ("jump".to_owned(), TriggerEvent::Started),
            ("jump".to_owned(), TriggerEvent::Triggered),
        ]
    );
    assert!(rig.heard(menu).is_empty(), "{:?}", rig.heard(menu));
    assert!(rig.heard(game).is_empty(), "{:?}", rig.heard(game));
}

/// The trigger events of each action, tick by tick, for a list of (tick, event) inputs.
fn phases(action: &str, inputs: &[(u64, InputEvent)], ticks: u64) -> Vec<Vec<TriggerEvent>> {
    let map = InputMap::parse(MAP).unwrap();
    let mut sampler = InputSampler::new(map.clone());
    let mut triggers = ActionTriggers::new(&map);
    for (tick, event) in inputs {
        sampler.push(*tick, event.clone()).unwrap();
    }
    (0..ticks)
        .map(|t| {
            let states = sampler.sample(t).clone();
            triggers
                .step(&states)
                .iter()
                .filter(|e| e.action == action)
                .map(|e| e.trigger)
                .collect()
        })
        .collect()
}

#[test]
fn trigger_phases_follow_enhanced_input() {
    use TriggerEvent::{Canceled, Completed, Ongoing, Started, Triggered};
    let press = |k| key(k, true);
    let release = |k| key(k, false);
    let space = [(0, press(KeyCode::Space)), (2, release(KeyCode::Space))];
    assert_eq!(
        phases("jump", &space, 4),
        [
            vec![Started, Triggered],
            vec![Triggered],
            vec![Completed],
            vec![]
        ],
        "Down: every actuated tick"
    );
    let esc = [(0, press(KeyCode::Escape)), (2, release(KeyCode::Escape))];
    assert_eq!(
        phases("pause", &esc, 3),
        [vec![Started, Triggered], vec![Completed], vec![]],
        "Pressed: once"
    );
    let click = [
        (
            0,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                pressed: true,
            },
        ),
        (
            2,
            InputEvent::MouseButton {
                button: MouseButton::Left,
                pressed: false,
            },
        ),
    ];
    assert_eq!(
        phases("fire", &click, 4),
        [
            vec![Started, Ongoing],
            vec![Ongoing],
            vec![Triggered],
            vec![Completed]
        ],
        "Released: on release"
    );
    let held = [(0, press(KeyCode::C)), (4, release(KeyCode::C))];
    assert_eq!(
        phases("charge", &held, 5),
        [
            vec![Started, Ongoing],
            vec![Ongoing],
            vec![Triggered],
            vec![Triggered],
            vec![Completed]
        ],
        "Hold 3: fires from the third held tick"
    );
    let short = [(0, press(KeyCode::C)), (1, release(KeyCode::C))];
    assert_eq!(
        phases("charge", &short, 3),
        [vec![Started, Ongoing], vec![Canceled], vec![]],
        "Hold released early is canceled"
    );
    let burst = [(0, press(KeyCode::B)), (4, release(KeyCode::B))];
    assert_eq!(
        phases("burst", &burst, 5),
        [
            vec![Started, Ongoing],
            vec![Triggered],
            vec![Completed],
            vec![],
            vec![]
        ],
        "one-shot Hold fires once per hold"
    );
    let tap = [(0, press(KeyCode::Q)), (1, release(KeyCode::Q))];
    assert_eq!(
        phases("dodge", &tap, 3),
        [vec![Started, Ongoing], vec![Triggered], vec![Completed]],
        "Tap: released within 2 ticks"
    );
    let slow = [(0, press(KeyCode::Q)), (3, release(KeyCode::Q))];
    assert_eq!(
        phases("dodge", &slow, 4),
        [
            vec![Started, Ongoing],
            vec![Ongoing],
            vec![Canceled],
            vec![]
        ],
        "Tap held too long is canceled"
    );
    let blip = [(0, press(KeyCode::Space)), (0, release(KeyCode::Space))];
    assert_eq!(
        phases("jump", &blip, 2),
        [vec![Started, Triggered], vec![Completed]],
        "a press and release inside one tick still triggers"
    );
}

/// Mouse motion within a tick is summed into one event, pointer moves keep the last, and the
/// wheel arrives as `Scroll`; the bound actions trigger with those values. A keys-only listener
/// hears none of it.
#[test]
fn mouse_motion_and_wheel_reach_listeners() {
    let mut rig = Rig::new(vec![]);
    let all = rig.listener(&InputListener {
        actions: vec!["look".into(), "zoom".into()],
        ..InputListener::default()
    });
    let keys = rig.listener(&InputListener {
        devices: DeviceFilter::Keys,
        ..InputListener::default()
    });
    rig.inject(
        0,
        &[
            InputEvent::MouseMotion { dx: 1.0, dy: 2.0 },
            InputEvent::MouseMotion { dx: 3.0, dy: 4.0 },
            InputEvent::PointerMove { x: 10.0, y: 20.0 },
            InputEvent::PointerMove { x: 12.0, y: 25.0 },
            InputEvent::Scroll { dx: 0.0, dy: 1.0 },
        ],
    );
    rig.step();
    let heard = rig.heard(all);
    assert_eq!(
        devices_heard(&heard),
        [
            InputEvent::MouseMotion { dx: 4.0, dy: 6.0 },
            InputEvent::PointerMove { x: 12.0, y: 25.0 },
            InputEvent::Scroll { dx: 0.0, dy: 1.0 },
        ]
    );
    assert!(heard[0].bound_to("look") && heard[2].bound_to("zoom"));
    let values: Vec<_> = heard
        .iter()
        .filter_map(|m| match m {
            InputMessage::Action(a) if a.trigger == TriggerEvent::Triggered => {
                Some((a.action.clone(), a.value))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        values,
        [
            (
                "look".to_owned(),
                concordia_input::ActionValue::Axis2d(Vec2::new(4.0, 6.0))
            ),
            ("zoom".to_owned(), concordia_input::ActionValue::Axis1d(1.0)),
        ]
    );
    assert!(rig.heard(keys).is_empty());
}

/// A pinch reaches listeners as a device event (M21 21.60; Godot's `InputEventMagnifyGesture`,
/// Unreal's `Gesture_Pinch`), one tick's pinches multiplied as Godot accumulates them
/// (1.25 × 1.2 = 1.5); a factor that isn't finite and positive is refused.
#[test]
fn a_pinch_reaches_listeners_and_a_bad_factor_is_refused() {
    let mut rig = Rig::new(vec![]);
    let all = rig.listener(&InputListener::default());
    rig.inject(
        0,
        &[
            InputEvent::Magnify { factor: 1.25 },
            InputEvent::Magnify { factor: 1.2 },
        ],
    );
    rig.step();
    let heard = devices_heard(&rig.heard(all));
    assert_eq!(heard.len(), 1, "{heard:?}");
    let InputEvent::Magnify { factor } = heard[0] else {
        panic!("{heard:?}");
    };
    assert!((factor - 1.5).abs() < 1e-6, "{factor}");
    let mut sampler = InputSampler::new(InputMap::default());
    for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let e = sampler
            .push(0, InputEvent::Magnify { factor: bad })
            .unwrap_err();
        assert!(e.to_string().contains("pinch factor"), "{bad}: {e}");
    }
    assert!(sampler.push(0, InputEvent::Magnify { factor: 0.5 }).is_ok());
}

/// `InputDevices` answers Godot's `is_joy_button_pressed` and `get_joy_axis` per pad; an unplugged
/// pad reads released.
#[test]
fn joypad_queries_read_each_pad() {
    let mut rig = Rig::new(vec![]);
    let id = rig.spawn(json!({"InputDevices": {}}));
    rig.inject(
        0,
        &[
            InputEvent::GamepadButton {
                gamepad: 1,
                button: GamepadButton::South,
                pressed: true,
            },
            InputEvent::GamepadAxis {
                gamepad: 1,
                axis: GamepadAxis::LeftX,
                value: -0.5,
            },
            key(KeyCode::W, true),
        ],
    );
    rig.step();
    let d = rig.devices(id);
    assert!(d.is_joy_button_pressed(1, GamepadButton::South));
    assert!(!d.is_joy_button_pressed(0, GamepadButton::South));
    assert!(!d.is_joy_button_pressed(1, GamepadButton::East));
    assert_eq!(d.joy_axis(1, GamepadAxis::LeftX), -0.5);
    assert_eq!(d.connected_gamepads(), [1]);
    assert!(d.is_key_pressed(KeyCode::W));
    rig.inject(1, &[InputEvent::GamepadDisconnected { gamepad: 1 }]);
    rig.step();
    let d = rig.devices(id);
    assert!(!d.is_joy_button_pressed(1, GamepadButton::South));
    assert!(d.connected_gamepads().is_empty());
}

#[test]
fn triggers_round_trip_in_the_map_and_zero_durations_are_refused() {
    let map = InputMap::parse(MAP).unwrap();
    assert_eq!(map.action("jump").unwrap().trigger, Trigger::Down);
    assert_eq!(
        map.action("charge").unwrap().trigger,
        Trigger::Hold {
            ticks: 3,
            one_shot: false
        }
    );
    let text = map.to_ron().unwrap();
    assert_eq!(InputMap::parse(&text).unwrap(), map);
    assert_eq!(
        text.matches("trigger:").count(),
        5,
        "Down is left out: {text}"
    );
    let bad = MAP.replace("Tap(ticks: 2)", "Tap(ticks: 0)");
    match InputMap::parse(&bad) {
        Err(InputError::Trigger { action, .. }) => assert_eq!(action, "dodge"),
        other => panic!("{other:?}"),
    }
}
