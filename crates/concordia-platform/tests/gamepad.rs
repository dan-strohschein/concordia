//! gilrs gamepad events become engine `InputEvent`s on the standard layout (M21 21.7).

use concordia_input::{GamepadAxis, GamepadButton, InputEvent};
use concordia_platform::{
    Gamepads, axis_input, button_input, gamepad_axis_from_gilrs, gamepad_button_from_gilrs,
    gamepad_input, trigger_input,
};
use gilrs::{Axis, Button, EventType};

#[test]
fn every_standard_button_maps_and_triggers_and_extras_do_not() {
    let mapped = [
        (Button::South, GamepadButton::South),
        (Button::East, GamepadButton::East),
        (Button::West, GamepadButton::West),
        (Button::North, GamepadButton::North),
        (Button::LeftTrigger, GamepadButton::LeftShoulder),
        (Button::RightTrigger, GamepadButton::RightShoulder),
        (Button::LeftThumb, GamepadButton::LeftStick),
        (Button::RightThumb, GamepadButton::RightStick),
        (Button::DPadUp, GamepadButton::DPadUp),
        (Button::DPadDown, GamepadButton::DPadDown),
        (Button::DPadLeft, GamepadButton::DPadLeft),
        (Button::DPadRight, GamepadButton::DPadRight),
        (Button::Start, GamepadButton::Start),
        (Button::Select, GamepadButton::Select),
        (Button::Mode, GamepadButton::Guide),
    ];
    for (gilrs, ours) in mapped {
        assert_eq!(gamepad_button_from_gilrs(gilrs), Some(ours), "{gilrs:?}");
    }
    for unmapped in [
        Button::LeftTrigger2,
        Button::RightTrigger2,
        Button::C,
        Button::Z,
        Button::Unknown,
    ] {
        assert_eq!(gamepad_button_from_gilrs(unmapped), None, "{unmapped:?}");
    }
}

#[test]
fn stick_axes_map_and_others_do_not() {
    assert_eq!(
        gamepad_axis_from_gilrs(Axis::LeftStickX),
        Some(GamepadAxis::LeftX)
    );
    assert_eq!(
        gamepad_axis_from_gilrs(Axis::LeftStickY),
        Some(GamepadAxis::LeftY)
    );
    assert_eq!(
        gamepad_axis_from_gilrs(Axis::RightStickX),
        Some(GamepadAxis::RightX)
    );
    assert_eq!(
        gamepad_axis_from_gilrs(Axis::RightStickY),
        Some(GamepadAxis::RightY)
    );
    for other in [
        Axis::LeftZ,
        Axis::RightZ,
        Axis::DPadX,
        Axis::DPadY,
        Axis::Unknown,
    ] {
        assert_eq!(gamepad_axis_from_gilrs(other), None, "{other:?}");
    }
}

#[test]
fn buttons_triggers_and_axes_become_engine_events() {
    assert_eq!(
        button_input(2, Button::South, true),
        Some(InputEvent::GamepadButton {
            gamepad: 2,
            button: GamepadButton::South,
            pressed: true
        })
    );
    assert_eq!(
        button_input(2, Button::LeftTrigger2, true),
        None,
        "analog: an axis"
    );
    assert_eq!(
        trigger_input(0, Button::RightTrigger2, 0.75),
        Some(InputEvent::GamepadAxis {
            gamepad: 0,
            axis: GamepadAxis::RightTrigger,
            value: 0.75
        })
    );
    assert_eq!(trigger_input(0, Button::South, 1.0), None);
    assert_eq!(
        axis_input(1, Axis::LeftStickY, 0.5),
        Some(InputEvent::GamepadAxis {
            gamepad: 1,
            axis: GamepadAxis::LeftY,
            value: 0.5
        })
    );
}

#[test]
fn out_of_range_driver_values_are_clamped_into_the_layout_range() {
    let value = |e: Option<InputEvent>| match e {
        Some(InputEvent::GamepadAxis { value, .. }) => value,
        other => panic!("{other:?}"),
    };
    assert_eq!(value(axis_input(0, Axis::LeftStickX, 1.2)), 1.0);
    assert_eq!(value(axis_input(0, Axis::LeftStickX, f32::NAN)), 0.0);
    assert_eq!(value(trigger_input(0, Button::LeftTrigger2, -0.3)), 0.0);
}

#[test]
fn hot_plug_disconnect_releases_and_connect_is_silent() {
    assert_eq!(
        gamepad_input(4, EventType::Disconnected),
        Some(InputEvent::GamepadDisconnected { gamepad: 4 })
    );
    assert_eq!(gamepad_input(4, EventType::Connected), None);
    assert_eq!(gamepad_input(4, EventType::Dropped), None);
}

/// Opening the backend never fails: with no devices (CI) it just reports nothing.
#[test]
fn the_backend_opens_without_a_device() {
    let mut pads = Gamepads::new();
    let events = pads.poll();
    assert!(
        events.iter().all(|e| matches!(
            e,
            InputEvent::GamepadButton { .. }
                | InputEvent::GamepadAxis { .. }
                | InputEvent::GamepadDisconnected { .. }
        )),
        "{events:?}"
    );
}
