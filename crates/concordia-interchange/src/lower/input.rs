//! Input actions to the engine's input map (`<dest>/project.input.ron`): every action a button
//! with the same name, keys, mouse buttons and gamepad inputs as bindings; what the engine can't
//! read is reported.

use std::collections::BTreeMap;

use concordia_input::{
    ActionDef, ActionKind, AxisSide, Binding, DEFAULT_DEAD_ZONE, GamepadAxis, GamepadButton,
    InputMap, KeyCode, Modifier, MouseButton, is_valid_dead_zone,
};

use super::ctx::{Ctx, entry, source};
use super::{PlannedContent, PlannedFile};
use crate::error::IxError;
use crate::model::{IxDocument, IxInputAction, IxInputBinding, IxModifier, IxMouseButton};
use crate::report::{ReportCategory, Severity};

/// The input map file, if the document has actions.
pub(crate) fn input_map(
    doc: &IxDocument,
    ctx: &mut Ctx<'_>,
) -> Result<Option<PlannedFile>, IxError> {
    if doc.input.is_empty() {
        return Ok(None);
    }
    let mut map = InputMap::default();
    for action in &doc.input {
        let name = action_name(action, ctx);
        let dead_zone = dead_zone(action, ctx);
        let bindings = action
            .bindings
            .iter()
            .filter_map(|b| binding(&action.name, b, dead_zone, ctx))
            .collect();
        map.actions.insert(
            name,
            ActionDef {
                kind: ActionKind::Button,
                bindings,
            },
        );
    }
    let path = format!("{}/project.input.ron", ctx.opts.dest);
    let text = map
        .validate()
        .and_then(|()| map.to_ron())
        .map_err(|e| IxError::Write(format!("{path}: {e}")))?;
    ctx.report(
        entry(
            Severity::NeedsAgent,
            ReportCategory::Document,
            source("", "input", ""),
            "input_map",
            format!(
                "{} input actions are in {path}; set `[input] map = \"{path}\"` in concordia.toml \
                 to use them",
                map.actions.len()
            ),
        )
        .with_fallback("no input map"),
    );
    Ok(Some(PlannedFile {
        path,
        content: PlannedContent::Text(text),
        asset: None,
        origin: None,
    }))
}

/// The engine's name for an action: lowercase `[a-z][a-z0-9_]*`, reported when it changes.
fn action_name(action: &IxInputAction, ctx: &mut Ctx<'_>) -> String {
    let mut name: String = action
        .name
        .chars()
        .map(|c| match c.is_ascii_alphanumeric() {
            true => c.to_ascii_lowercase(),
            false => '_',
        })
        .collect();
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        name.insert_str(0, "action_");
    }
    if name != action.name {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Document,
            source("", &action.name, ""),
            "action_name",
            format!(
                "engine action names are lowercase letters, digits and _; {} is {name}",
                action.name
            ),
        ));
    }
    name
}

/// The action's dead zone for its gamepad axes: its own when usable, else the engine's default.
fn dead_zone(action: &IxInputAction, ctx: &mut Ctx<'_>) -> f32 {
    let Some(given) = action.deadzone else {
        return DEFAULT_DEAD_ZONE;
    };
    let value = given as f32;
    if is_valid_dead_zone(value) {
        return value;
    }
    ctx.report(entry(
        Severity::Approximated,
        ReportCategory::Document,
        source("", &action.name, "deadzone"),
        "gamepad_dead_zone",
        format!(
            "dead zones are at least 0 and below 1; {given} became the default {DEFAULT_DEAD_ZONE}"
        ),
    ));
    DEFAULT_DEAD_ZONE
}

fn binding(action: &str, b: &IxInputBinding, dead_zone: f32, ctx: &mut Ctx<'_>) -> Option<Binding> {
    let dropped = |ctx: &mut Ctx<'_>, feature: &str, message: String| {
        ctx.report(entry(
            Severity::Dropped,
            ReportCategory::Document,
            source("", action, "bindings"),
            feature,
            message,
        ));
        None
    };
    match b {
        IxInputBinding::Key { code, modifiers } => match key(code) {
            Some(key) if modifiers.is_empty() => Some(Binding::Key(key)),
            Some(key) => Some(Binding::Chord {
                modifiers: modifiers.iter().map(|m| modifier(*m)).collect(),
                key,
            }),
            None => dropped(ctx, "key", format!("the engine has no key {code}")),
        },
        IxInputBinding::MouseButton { button, modifiers } => match mouse(*button) {
            Some(m) if modifiers.is_empty() => Some(Binding::MouseButton(m)),
            Some(_) => dropped(
                ctx,
                "mouse_chord",
                format!("engine chords are keys; {button:?} with {modifiers:?} is not kept"),
            ),
            None => dropped(
                ctx,
                "mouse_wheel",
                format!("{button:?} is the wheel; bind the action to Scroll instead"),
            ),
        },
        IxInputBinding::GamepadButton { button } => match gamepad_button(*button) {
            Some(b) => Some(Binding::GamepadButton(b)),
            None => dropped(
                ctx,
                "gamepad_button",
                format!("gamepad button {button} (paddle, touchpad or misc) has no engine button"),
            ),
        },
        IxInputBinding::GamepadAxis { axis, direction } => match gamepad_axis(*axis) {
            Some(a) => Some(Binding::GamepadAxis {
                axis: a,
                side: axis_side(a, *direction),
                dead_zone,
            }),
            None => dropped(
                ctx,
                "gamepad_axis",
                format!("gamepad axis {axis} has no engine axis"),
            ),
        },
    }
}

/// An SDL game-controller button index (Godot's `JOY_BUTTON_*`) on the standard layout.
fn gamepad_button(index: u32) -> Option<GamepadButton> {
    use GamepadButton::*;
    const BY_INDEX: [GamepadButton; 15] = [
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
    ];
    BY_INDEX.get(usize::try_from(index).ok()?).copied()
}

/// An SDL game-controller axis index (Godot's `JOY_AXIS_*`) on the standard layout.
fn gamepad_axis(index: u32) -> Option<GamepadAxis> {
    use GamepadAxis::*;
    const BY_INDEX: [GamepadAxis; 6] = [LeftX, LeftY, RightX, RightY, LeftTrigger, RightTrigger];
    BY_INDEX.get(usize::try_from(index).ok()?).copied()
}

/// The side a Godot axis direction reads; SDL's y axes point down, the engine's up.
fn axis_side(axis: GamepadAxis, direction: f64) -> AxisSide {
    let flipped = matches!(axis, GamepadAxis::LeftY | GamepadAxis::RightY);
    match (direction < 0.0) != flipped {
        true => AxisSide::Negative,
        false => AxisSide::Positive,
    }
}

fn modifier(m: IxModifier) -> Modifier {
    match m {
        IxModifier::Shift => Modifier::Shift,
        IxModifier::Control => Modifier::Control,
        IxModifier::Alt => Modifier::Alt,
        IxModifier::Super => Modifier::Super,
    }
}

fn mouse(b: IxMouseButton) -> Option<MouseButton> {
    Some(match b {
        IxMouseButton::Left => MouseButton::Left,
        IxMouseButton::Right => MouseButton::Right,
        IxMouseButton::Middle => MouseButton::Middle,
        IxMouseButton::Back => MouseButton::Back,
        IxMouseButton::Forward => MouseButton::Forward,
        IxMouseButton::WheelUp | IxMouseButton::WheelDown => return None,
    })
}

/// A UI Events `code` name as an engine key.
fn key(code: &str) -> Option<KeyCode> {
    if let Some(letter) = code.strip_prefix("Key") {
        return letters().get(letter).copied();
    }
    match code {
        "MetaLeft" => return Some(KeyCode::SuperLeft),
        "MetaRight" => return Some(KeyCode::SuperRight),
        _ => {}
    }
    let json = serde_json::Value::String(code.to_owned());
    serde_json::from_value::<KeyCode>(json).ok().filter(|k| {
        // Letters are spelled `KeyA` in `code`; the engine's bare `A` isn't a `code` name.
        !letters().values().any(|l| l == k)
    })
}

fn letters() -> BTreeMap<&'static str, KeyCode> {
    use KeyCode::*;
    BTreeMap::from([
        ("A", A),
        ("B", B),
        ("C", C),
        ("D", D),
        ("E", E),
        ("F", F),
        ("G", G),
        ("H", H),
        ("I", I),
        ("J", J),
        ("K", K),
        ("L", L),
        ("M", M),
        ("N", N),
        ("O", O),
        ("P", P),
        ("Q", Q),
        ("R", R),
        ("S", S),
        ("T", T),
        ("U", U),
        ("V", V),
        ("W", W),
        ("X", X),
        ("Y", Y),
        ("Z", Z),
    ])
}
