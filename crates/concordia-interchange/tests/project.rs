//! Project settings (since 1.2): input actions become an engine input map, UI scaling converts
//! to UI roots, and singleton scripts are marked on their units.

mod common;

use std::path::Path;

use common::*;
use concordia_input::{
    ActionKind, AxisSide, Binding, DEFAULT_DEAD_ZONE, GamepadAxis, GamepadButton, InputMap,
    KeyCode, Modifier, MouseButton,
};
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;

const DEST: &str = "imported/game";
const MAP: &str = "imported/game/project.input.ron";

fn key(code: &str) -> IxInputBinding {
    IxInputBinding::Key {
        code: code.into(),
        modifiers: Vec::new(),
    }
}

fn action(name: &str, bindings: Vec<IxInputBinding>) -> IxInputAction {
    IxInputAction {
        name: name.into(),
        deadzone: Some(0.2),
        bindings,
    }
}

#[test]
fn input_actions_lower_to_an_engine_input_map() {
    let mut d = doc();
    d.input = vec![
        action("move_forward", vec![key("KeyW"), key("ArrowUp")]),
        action(
            "save",
            vec![IxInputBinding::Key {
                code: "KeyS".into(),
                modifiers: vec![IxModifier::Control],
            }],
        ),
        action(
            "attack",
            vec![
                IxInputBinding::MouseButton {
                    button: IxMouseButton::Left,
                    modifiers: Vec::new(),
                },
                IxInputBinding::GamepadButton { button: 2 },
            ],
        ),
        action("skill_1", vec![key("Digit1"), key("NumpadMultiply")]),
        action("Zoom In", vec![key("Equal")]),
        action(
            "aim",
            vec![IxInputBinding::MouseButton {
                button: IxMouseButton::Right,
                modifiers: vec![IxModifier::Shift],
            }],
        ),
        action("menu", vec![key("MetaLeft"), key("MetaRight")]),
    ];
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let map = InputMap::parse(text(&plan, MAP)).unwrap();
    let def = |name: &str| {
        map.actions
            .get(name)
            .unwrap_or_else(|| panic!("{name}: {map:?}"))
    };
    assert_eq!(def("move_forward").kind, ActionKind::Button);
    assert_eq!(
        def("move_forward").bindings,
        [Binding::Key(KeyCode::W), Binding::Key(KeyCode::ArrowUp)]
    );
    assert_eq!(
        def("save").bindings,
        [Binding::Chord {
            modifiers: vec![Modifier::Control],
            key: KeyCode::S
        }]
    );
    assert_eq!(
        def("attack").bindings,
        [
            Binding::MouseButton(MouseButton::Left),
            Binding::GamepadButton(GamepadButton::West)
        ]
    );
    assert_eq!(def("skill_1").bindings, [Binding::Key(KeyCode::Digit1)]);
    assert_eq!(def("zoom_in").bindings, [Binding::Key(KeyCode::Equal)]);
    assert_eq!(def("aim").bindings, [], "engine chords are keys");
    assert_eq!(
        def("menu").bindings,
        [
            Binding::Key(KeyCode::SuperLeft),
            Binding::Key(KeyCode::SuperRight)
        ],
        "Meta is the UI Events name of the Super keys"
    );
    let entry = |object: &str, feature: &str| {
        plan.report
            .entries
            .iter()
            .find(|e| e.source_ref.object == object && e.feature == feature)
            .unwrap_or_else(|| panic!("{object} {feature}: {:?}", plan.report.entries))
    };
    assert_eq!(entry("skill_1", "key").severity, Severity::Dropped);
    assert_eq!(entry("aim", "mouse_chord").severity, Severity::Dropped);
    // M21 21.38: a rename is lossless (one shared rule), so it is Info naming the new name.
    let renamed = entry("Zoom In", "action_name");
    assert_eq!(renamed.severity, Severity::Info);
    assert!(renamed.message.contains("zoom_in"), "{}", renamed.message);
    // M21 21.25: the import sets `[input] map` in concordia.toml itself.
    let wire = entry("input", "manifest:input.map");
    assert_eq!(wire.severity, Severity::Info);
    assert!(wire.message.contains(MAP), "{}", wire.message);
}

fn pad_axis(axis: u32, direction: f64) -> IxInputBinding {
    IxInputBinding::GamepadAxis { axis, direction }
}

#[test]
fn gamepad_bindings_lower_onto_the_standard_layout() {
    let mut d = doc();
    let mut with_dead_zone = |name: &str, deadzone: Option<f64>, bindings| {
        let mut a = action(name, bindings);
        a.deadzone = deadzone;
        d.input.push(a);
    };
    let buttons = (0..15)
        .map(|button| IxInputBinding::GamepadButton { button })
        .collect();
    with_dead_zone("buttons", None, buttons);
    with_dead_zone(
        "axes",
        Some(0.35),
        vec![
            pad_axis(0, -1.0),
            pad_axis(1, 1.0),
            pad_axis(2, 1.0),
            pad_axis(3, -1.0),
            pad_axis(4, 1.0),
            pad_axis(5, 1.0),
        ],
    );
    with_dead_zone(
        "extras",
        Some(1.0),
        vec![
            IxInputBinding::GamepadButton { button: 16 },
            pad_axis(6, 1.0),
            pad_axis(0, 1.0),
        ],
    );
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let map = InputMap::parse(text(&plan, MAP)).unwrap();
    use GamepadButton::*;
    let expected: Vec<Binding> = [
        South,
        East,
        West,
        North,
        Select,
        Guide,
        Start,
        LeftStick,
        RightStick,
        LeftShoulder,
        RightShoulder,
        DPadUp,
        DPadDown,
        DPadLeft,
        DPadRight,
    ]
    .into_iter()
    .map(Binding::GamepadButton)
    .collect();
    assert_eq!(
        map.actions["buttons"].bindings, expected,
        "SDL button order"
    );
    let axis = |axis, side| Binding::GamepadAxis {
        axis,
        side,
        dead_zone: 0.35,
    };
    assert_eq!(
        map.actions["axes"].bindings,
        [
            axis(GamepadAxis::LeftX, AxisSide::Negative),
            axis(GamepadAxis::LeftY, AxisSide::Negative),
            axis(GamepadAxis::RightX, AxisSide::Positive),
            axis(GamepadAxis::RightY, AxisSide::Positive),
            axis(GamepadAxis::LeftTrigger, AxisSide::Positive),
            axis(GamepadAxis::RightTrigger, AxisSide::Positive),
        ],
        "SDL's y axes point down; the engine's up"
    );
    assert_eq!(
        map.actions["extras"].bindings,
        [Binding::GamepadAxis {
            axis: GamepadAxis::LeftX,
            side: AxisSide::Positive,
            dead_zone: DEFAULT_DEAD_ZONE
        }],
        "a dead zone of 1 falls back to the default"
    );
    let features: Vec<(&str, &str, Severity)> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.feature.starts_with("gamepad"))
        .map(|e| (e.source_ref.object.as_str(), e.feature.as_str(), e.severity))
        .collect();
    assert_eq!(
        features,
        [
            ("extras", "gamepad_axis", Severity::Dropped),
            ("extras", "gamepad_button", Severity::Dropped),
            ("extras", "gamepad_dead_zone", Severity::Approximated),
        ],
        "only the unmappable are reported"
    );
}

#[test]
fn ui_scaling_converts_to_ui_roots() {
    let scaling = IxUiScaling {
        canvas: [1280.0, 720.0],
        stretch: IxStretch::Scale,
        aspect: IxAspect::Expand,
        blend_space: IxUiBlendSpace::Srgb,
    };
    let root = ui_root(&scaling).unwrap();
    assert_eq!(root.blend_space, concordia_ui::UiBlendSpace::Srgb);
    let linear = IxUiScaling {
        blend_space: IxUiBlendSpace::Linear,
        ..scaling
    };
    assert_eq!(
        ui_root(&linear).unwrap().blend_space,
        concordia_ui::UiBlendSpace::Linear
    );
    assert_eq!(root.canvas, [1280.0, 720.0]);
    assert_eq!(root.stretch, concordia_ui::Stretch::Scale);
    assert_eq!(root.aspect, concordia_ui::Aspect::Expand);
    let bad = IxUiScaling {
        canvas: [0.0, 720.0],
        ..scaling
    };
    assert!(ui_root(&bad).is_err());
    use concordia_ui::Aspect;
    for (from, to) in [
        (IxAspect::Ignore, Aspect::Ignore),
        (IxAspect::Keep, Aspect::Keep),
        (IxAspect::KeepWidth, Aspect::KeepWidth),
        (IxAspect::KeepHeight, Aspect::KeepHeight),
        (IxAspect::Expand, Aspect::Expand),
    ] {
        let s = IxUiScaling {
            aspect: from,
            ..scaling
        };
        assert_eq!(ui_root(&s).unwrap().aspect, to, "{from:?}");
    }
    // A document's scaling is reported where it is used: by the UI roots it imports.
    let mut d = doc();
    d.ui = Some(scaling);
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.feature == "ui_scaling")
    );
}

#[test]
fn singleton_scripts_are_marked_on_their_units() {
    let script = IxScriptRef {
        unit_id: "scripts/game_state.gd".into(),
        language: IxScriptLanguage::GdScript,
        source_path: "scripts/game_state.gd".into(),
        field_values: Default::default(),
        singleton: Some("GameState".into()),
    };
    let file = StubUnits.unit(&script).unwrap();
    let stub: UnitStub = concordia_scene::read_document(&file.text).unwrap();
    assert_eq!(stub.singleton.as_deref(), Some("GameState"));
    let plain = StubUnits
        .unit(&IxScriptRef {
            singleton: None,
            ..script
        })
        .unwrap();
    assert!(!plain.text.contains("singleton"), "{}", plain.text);
}

/// M21 21.77: the bracket, backslash and keypad Enter keys bind (Unreal's `EKeys` has them).
#[test]
fn bracket_backslash_and_keypad_enter_keys_bind() {
    let mut d = doc();
    d.input = vec![
        action("cycle", vec![key("BracketLeft"), key("BracketRight")]),
        action("lower", vec![key("Backslash")]),
        action("accept", vec![key("Enter"), key("NumpadEnter")]),
    ];
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    assert!(
        !plan.report.entries.iter().any(|e| e.feature == "key"),
        "{:?}",
        plan.report.entries
    );
    let map = InputMap::parse(text(&plan, MAP)).unwrap();
    let bindings = |name: &str| map.actions[name].bindings.clone();
    assert_eq!(
        bindings("cycle"),
        [
            Binding::Key(KeyCode::BracketLeft),
            Binding::Key(KeyCode::BracketRight)
        ]
    );
    assert_eq!(bindings("lower"), [Binding::Key(KeyCode::Backslash)]);
    assert_eq!(
        bindings("accept"),
        [
            Binding::Key(KeyCode::Enter),
            Binding::Key(KeyCode::NumpadEnter)
        ]
    );
}
