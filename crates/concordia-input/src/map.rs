//! Input maps: named actions and their bindings, read from `.input.ron`.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use concordia_scene::{read_document, write_document};
use serde::{Deserialize, Serialize};

use crate::device::{KeyCode, Modifier, MouseButton};
use crate::error::InputError;
use crate::event::InputEvent;
use crate::gamepad::{
    AxisSide, GamepadAxis, GamepadButton, GamepadStick, default_dead_zone, is_valid_dead_zone,
};
use crate::trigger::Trigger;

/// The left stick's dead zone for the UI's moves: a firm push, so a resting stick never drifts
/// focus.
const UI_STICK_DEAD_ZONE: f32 = 0.5;

pub use concordia_script_protocol::input::ActionKind;

/// A device input that drives an action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum Binding {
    /// A key (Button: pressed; Axis1d: +1).
    Key(KeyCode),
    /// A mouse button (Button).
    MouseButton(MouseButton),
    /// A key while every modifier is held (Button).
    Chord {
        /// Modifiers that must be held.
        modifiers: Vec<Modifier>,
        /// The key.
        key: KeyCode,
    },
    /// Two keys as -1 / +1 (Axis1d).
    KeyAxis {
        /// Key for -1.
        negative: KeyCode,
        /// Key for +1.
        positive: KeyCode,
    },
    /// Four keys as a normalized 2D direction (Axis2d; up is +y).
    KeyAxis2d {
        /// Key for +y.
        up: KeyCode,
        /// Key for -y.
        down: KeyCode,
        /// Key for -x.
        left: KeyCode,
        /// Key for +x.
        right: KeyCode,
    },
    /// Pointer position in logical pixels, origin top-left (Axis2d).
    PointerPosition,
    /// Mouse motion this tick (Axis2d).
    MouseDelta,
    /// Scroll this tick (Axis2d; Axis1d uses the vertical delta).
    Scroll,
    /// The latest world-space pointer ray (Ray).
    PointerRay,
    /// The viewport's size in logical pixels (Axis2d; zero until the first `Viewport` event).
    Viewport,
    /// A button on any gamepad (Button: pressed; Axis1d: +1).
    GamepadButton(GamepadButton),
    /// A gamepad axis, or one side of it, after an axial dead zone (Button: pushed past the dead
    /// zone; Axis1d: the value, rescaled to 0..1 beyond the dead zone).
    GamepadAxis {
        /// The axis.
        axis: GamepadAxis,
        /// The part of the axis read (`Positive` and `Negative` read 0..1).
        side: AxisSide,
        /// Values up to this magnitude read 0 (0..1; default 0.2).
        #[serde(default = "default_dead_zone")]
        dead_zone: f32,
    },
    /// A thumbstick after a radial dead zone (Axis2d; up and right positive).
    GamepadStick {
        /// The stick.
        stick: GamepadStick,
        /// Deflections up to this length read zero (0..1; default 0.2).
        #[serde(default = "default_dead_zone")]
        dead_zone: f32,
    },
}

impl Binding {
    /// The binding's dead zone, if it reads an analog gamepad input.
    pub fn dead_zone(&self) -> Option<f32> {
        match self {
            Self::GamepadAxis { dead_zone, .. } | Self::GamepadStick { dead_zone, .. } => {
                Some(*dead_zone)
            }
            _ => None,
        }
    }

    /// Whether `event` is input this binding reads (Godot's `InputEvent.is_action`).
    pub fn reads(&self, event: &InputEvent) -> bool {
        match (self, event) {
            (Self::Key(k) | Self::Chord { key: k, .. }, InputEvent::Key { key, .. }) => k == key,
            (Self::KeyAxis { negative, positive }, InputEvent::Key { key, .. }) => {
                key == negative || key == positive
            }
            (
                Self::KeyAxis2d {
                    up,
                    down,
                    left,
                    right,
                },
                InputEvent::Key { key, .. },
            ) => [up, down, left, right].contains(&key),
            (Self::MouseButton(b), InputEvent::MouseButton { button, .. }) => b == button,
            (Self::GamepadButton(b), InputEvent::GamepadButton { button, .. }) => b == button,
            (Self::GamepadAxis { axis: a, .. }, InputEvent::GamepadAxis { axis, .. }) => a == axis,
            (Self::GamepadStick { stick, .. }, InputEvent::GamepadAxis { axis, .. }) => {
                let (x, y) = stick.axes();
                *axis == x || *axis == y
            }
            (Self::PointerPosition, InputEvent::PointerMove { .. })
            | (Self::MouseDelta, InputEvent::MouseMotion { .. })
            | (Self::Scroll, InputEvent::Scroll { .. })
            | (Self::PointerRay, InputEvent::PointerRay { .. })
            | (Self::Viewport, InputEvent::Viewport { .. }) => true,
            _ => false,
        }
    }

    fn fits(&self, kind: ActionKind) -> bool {
        use ActionKind::{Axis1d, Axis2d, Button};
        match self {
            Self::Key(_) | Self::GamepadButton(_) | Self::GamepadAxis { .. } => {
                matches!(kind, Button | Axis1d)
            }
            Self::GamepadStick { .. } => kind == Axis2d,
            Self::MouseButton(_) | Self::Chord { .. } => kind == Button,
            Self::KeyAxis { .. } => kind == Axis1d,
            Self::KeyAxis2d { .. } | Self::PointerPosition | Self::MouseDelta | Self::Viewport => {
                kind == Axis2d
            }
            Self::Scroll => matches!(kind, Axis1d | Axis2d),
            Self::PointerRay => kind == ActionKind::Ray,
        }
    }
}

/// One action: its kind and bindings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ActionDef {
    /// What the action produces.
    pub kind: ActionKind,
    /// Inputs that drive it (any of them).
    pub bindings: Vec<Binding>,
    /// When it triggers (M21 21.28; default `Down`, every tick it is actuated).
    #[serde(default, skip_serializing_if = "Trigger::is_down")]
    pub trigger: Trigger,
}

impl ActionDef {
    /// An action of `kind` with `bindings` and the implicit `Down` trigger.
    pub fn new(kind: ActionKind, bindings: Vec<Binding>) -> Self {
        Self {
            kind,
            bindings,
            trigger: Trigger::Down,
        }
    }
}

/// Actions by name; the contents of an `.input.ron` file.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct InputMap {
    /// Actions, keyed by name (`[a-z][a-z0-9_]*`).
    pub actions: BTreeMap<String, ActionDef>,
}

impl InputMap {
    /// Parses and validates `.input.ron` text.
    pub fn parse(text: &str) -> Result<Self, InputError> {
        let map: Self = read_document(text).map_err(|e| InputError::Parse(e.to_string()))?;
        map.validate()?;
        Ok(map)
    }

    /// A map with one action (validated).
    pub fn single(
        name: &str,
        kind: ActionKind,
        bindings: Vec<Binding>,
    ) -> Result<Self, InputError> {
        let map = Self {
            actions: BTreeMap::from([(name.to_owned(), ActionDef::new(kind, bindings))]),
        };
        map.validate()?;
        Ok(map)
    }

    /// Canonical `.input.ron` text.
    pub fn to_ron(&self) -> Result<String, InputError> {
        write_document(self).map_err(|e| InputError::Parse(e.to_string()))
    }

    /// Checks action names, that every binding fits its action's kind, and dead zones (0..1).
    pub fn validate(&self) -> Result<(), InputError> {
        for (name, def) in &self.actions {
            validate_name(name)?;
            if let Some(bad) = def.bindings.iter().find(|b| !b.fits(def.kind)) {
                return Err(InputError::BindingKind {
                    action: name.clone(),
                    kind: format!("{:?}", def.kind),
                    binding: format!("{bad:?}"),
                });
            }
            validate_dead_zones(name, def)?;
            if !def.trigger.is_valid() {
                return Err(InputError::Trigger {
                    action: name.clone(),
                    trigger: format!("{:?}", def.trigger),
                });
            }
        }
        Ok(())
    }

    /// The map new projects start with: `move` (left click) and `pointer_ray` (the pointer as a
    /// world ray), the actions `ClickToMove` uses by default, plus the in-game UI's `ui_*`
    /// actions ([`InputMap::engine_ui_actions`]).
    pub fn starter() -> Self {
        let mut map = Self::engine_ui_actions();
        map.actions.insert(
            "move".to_owned(),
            ActionDef::new(
                ActionKind::Button,
                vec![Binding::MouseButton(MouseButton::Left)],
            ),
        );
        map.actions.insert(
            "pointer_ray".to_owned(),
            ActionDef::new(ActionKind::Ray, vec![Binding::PointerRay]),
        );
        map
    }

    /// This map with the engine's built-in UI actions added where it lacks them (M21 21.41,
    /// ADR-0456): the in-game UI takes clicks, scrolls and focus keys with no project mapping,
    /// as Slate and Godot's Controls do. The project's own definitions win.
    pub fn with_engine_ui_actions(mut self) -> Self {
        for (name, def) in Self::engine_ui_actions().actions {
            self.actions.entry(name).or_insert(def);
        }
        self
    }

    /// The in-game UI's own actions: `ui_pointer`, `ui_click`, `ui_scroll`, `ui_viewport`, the
    /// focus keys (`ui_up`/`down`/`left`/`right`, `ui_accept`, `ui_cancel`, `ui_next`,
    /// `ui_prev`), the page keys and the `ui_shift`/`ui_ctrl` modifiers. Since M21 21.49 the
    /// moves also read the gamepad's d-pad and left stick, accept its bottom face button and
    /// cancel its right one (Unreal's default UI navigation keys).
    pub fn engine_ui_actions() -> Self {
        use ActionKind::{Axis2d, Button};
        let key = |k| Binding::Key(k);
        let nav = |k, button, axis, side| {
            vec![
                Binding::Key(k),
                Binding::GamepadButton(button),
                Binding::GamepadAxis {
                    axis,
                    side,
                    dead_zone: UI_STICK_DEAD_ZONE,
                },
            ]
        };
        let actions = [
            ("ui_pointer", Axis2d, vec![Binding::PointerPosition]),
            (
                "ui_click",
                Button,
                vec![Binding::MouseButton(MouseButton::Left)],
            ),
            ("ui_scroll", Axis2d, vec![Binding::Scroll]),
            ("ui_viewport", Axis2d, vec![Binding::Viewport]),
            (
                "ui_up",
                Button,
                nav(
                    KeyCode::ArrowUp,
                    GamepadButton::DPadUp,
                    GamepadAxis::LeftY,
                    AxisSide::Positive,
                ),
            ),
            (
                "ui_down",
                Button,
                nav(
                    KeyCode::ArrowDown,
                    GamepadButton::DPadDown,
                    GamepadAxis::LeftY,
                    AxisSide::Negative,
                ),
            ),
            (
                "ui_left",
                Button,
                nav(
                    KeyCode::ArrowLeft,
                    GamepadButton::DPadLeft,
                    GamepadAxis::LeftX,
                    AxisSide::Negative,
                ),
            ),
            (
                "ui_right",
                Button,
                nav(
                    KeyCode::ArrowRight,
                    GamepadButton::DPadRight,
                    GamepadAxis::LeftX,
                    AxisSide::Positive,
                ),
            ),
            (
                "ui_accept",
                Button,
                vec![
                    key(KeyCode::Enter),
                    key(KeyCode::Space),
                    Binding::GamepadButton(GamepadButton::South),
                ],
            ),
            (
                "ui_cancel",
                Button,
                vec![
                    key(KeyCode::Escape),
                    Binding::GamepadButton(GamepadButton::East),
                ],
            ),
            ("ui_next", Button, vec![key(KeyCode::Tab)]),
            (
                "ui_prev",
                Button,
                vec![Binding::Chord {
                    modifiers: vec![Modifier::Shift],
                    key: KeyCode::Tab,
                }],
            ),
            ("ui_page_up", Button, vec![key(KeyCode::PageUp)]),
            ("ui_page_down", Button, vec![key(KeyCode::PageDown)]),
            (
                "ui_shift",
                Button,
                vec![key(KeyCode::ShiftLeft), key(KeyCode::ShiftRight)],
            ),
            (
                "ui_ctrl",
                Button,
                vec![
                    key(KeyCode::ControlLeft),
                    key(KeyCode::ControlRight),
                    key(KeyCode::SuperLeft),
                    key(KeyCode::SuperRight),
                ],
            ),
        ];
        Self {
            actions: actions
                .into_iter()
                .map(|(name, kind, bindings)| (name.to_owned(), ActionDef::new(kind, bindings)))
                .collect(),
        }
    }

    /// Gives each of the engine's `ui_*` actions this map has, but binds to no gamepad input, the
    /// engine's gamepad bindings (M21 21.49: an imported project that binds its UI actions to keys
    /// only still navigates with a gamepad).
    pub fn with_engine_ui_gamepad(mut self) -> Self {
        for (name, def) in Self::engine_ui_actions().actions {
            let pads: Vec<Binding> = def.bindings.into_iter().filter(Self::is_gamepad).collect();
            if let Some(own) = self.actions.get_mut(&name)
                && !pads.is_empty()
                && !own.bindings.iter().any(Self::is_gamepad)
            {
                own.bindings.extend(pads);
            }
        }
        self
    }

    /// Whether `binding` reads a gamepad.
    pub fn is_gamepad(binding: &Binding) -> bool {
        matches!(
            binding,
            Binding::GamepadButton(_) | Binding::GamepadAxis { .. } | Binding::GamepadStick { .. }
        )
    }

    /// Whether `binding` reads the keyboard.
    pub fn is_key(binding: &Binding) -> bool {
        matches!(
            binding,
            Binding::Key(_)
                | Binding::Chord { .. }
                | Binding::KeyAxis { .. }
                | Binding::KeyAxis2d { .. }
        )
    }

    /// Whether `binding` reads the pointer device (buttons, position, ray, motion, scroll).
    pub fn is_pointer(binding: &Binding) -> bool {
        matches!(
            binding,
            Binding::MouseButton(_)
                | Binding::PointerPosition
                | Binding::PointerRay
                | Binding::MouseDelta
                | Binding::Scroll
        )
    }

    /// Action names in id order (sorted).
    pub fn action_names(&self) -> impl Iterator<Item = &str> {
        self.actions.keys().map(String::as_str)
    }

    /// An action by name.
    pub fn action(&self, name: &str) -> Option<&ActionDef> {
        self.actions.get(name)
    }

    /// The actions with a binding that reads `event`, in name order.
    pub fn actions_reading(&self, event: &InputEvent) -> Vec<String> {
        self.actions
            .iter()
            .filter(|(_, def)| def.bindings.iter().any(|b| b.reads(event)))
            .map(|(name, _)| name.clone())
            .collect()
    }
}

fn validate_dead_zones(action: &str, def: &ActionDef) -> Result<(), InputError> {
    let bad = def
        .bindings
        .iter()
        .filter_map(Binding::dead_zone)
        .find(|dz| !is_valid_dead_zone(*dz));
    match bad {
        Some(dead_zone) => Err(InputError::DeadZone {
            action: action.to_owned(),
            dead_zone,
        }),
        None => Ok(()),
    }
}

/// The engine's name for an action named `source` elsewhere (an imported Godot action, M21 21.38):
/// ASCII letters and digits lowercased, anything else `_`, and `action_` in front unless it then
/// starts with a letter (`Respawn` → `respawn`, `ZoomIn` → `zoomin`, `Zoom In` → `zoom_in`).
/// The import and translated scripts share it, so both name the action the same.
pub fn engine_action_name(source: &str) -> String {
    let mut name: String = source
        .chars()
        .map(|c| match c.is_ascii_alphanumeric() {
            true => c.to_ascii_lowercase(),
            false => '_',
        })
        .collect();
    if !name.starts_with(|c: char| c.is_ascii_lowercase()) {
        name.insert_str(0, "action_");
    }
    debug_assert!(name.len() > 64 || validate_name(&name).is_ok());
    name
}

fn validate_name(name: &str) -> Result<(), InputError> {
    let mut chars = name.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase());
    let rest_ok = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    match first_ok && rest_ok && name.len() <= 64 {
        true => Ok(()),
        false => Err(InputError::ActionName {
            name: name.to_owned(),
        }),
    }
}
