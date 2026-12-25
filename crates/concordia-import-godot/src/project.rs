//! `project.godot`: sections and keys, with typed views of the settings importers need.

use std::num::NonZeroU32;

use crate::res_path::ResPath;
use crate::text::{
    GodotVariant, ParseError, ParseErrorKind, Property, PropertyList, Span, TextDocument,
    parse_document,
};
use crate::typed;

/// A parsed `project.godot`.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectSettings {
    /// `config_version=` (5 for Godot 4).
    pub config_version: Option<i64>,
    /// Every section and key, as written.
    pub text: TextDocument,
}

/// One `[input]` action.
#[derive(Debug, Clone, PartialEq)]
pub struct InputAction {
    /// The action name, e.g. `move_up`.
    pub name: String,
    /// `"deadzone"`.
    pub deadzone: Option<f64>,
    /// `"events"`, in order.
    pub events: Vec<InputEvent>,
    /// The setting's line.
    pub span: Span,
}

/// One input event of an action, an `Object(InputEvent..., ...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct InputEvent {
    /// The Godot class, e.g. `InputEventKey`.
    pub class: String,
    /// The fields importers map, by event class.
    pub kind: InputEventKind,
    /// Every property, as written.
    pub properties: Vec<(String, GodotVariant)>,
}

/// The mapped fields of an input event.
#[derive(Debug, Clone, PartialEq)]
pub enum InputEventKind {
    /// `InputEventKey`.
    Key {
        /// `keycode` (layout-dependent; 0 when unset).
        keycode: i64,
        /// `physical_keycode` (layout-independent; 0 when unset).
        physical_keycode: i64,
        /// `key_label`.
        key_label: i64,
        /// `unicode`.
        unicode: i64,
        /// The modifier flags.
        modifiers: Modifiers,
    },
    /// `InputEventMouseButton`.
    MouseButton {
        /// `button_index` (`MouseButton`).
        button_index: i64,
        /// The modifier flags.
        modifiers: Modifiers,
    },
    /// `InputEventJoypadButton`.
    JoypadButton {
        /// `button_index` (`JoyButton`).
        button_index: i64,
    },
    /// `InputEventJoypadMotion`.
    JoypadMotion {
        /// `axis` (`JoyAxis`).
        axis: i64,
        /// `axis_value`: the direction, -1 or 1.
        axis_value: f64,
    },
    /// Any other event class; see `properties`.
    Other,
}

/// Modifier keys an event requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    /// `alt_pressed`.
    pub alt: bool,
    /// `shift_pressed`.
    pub shift: bool,
    /// `ctrl_pressed`.
    pub ctrl: bool,
    /// `meta_pressed`.
    pub meta: bool,
}

/// One `[autoload]` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Autoload {
    /// The global name.
    pub name: String,
    /// The script or scene (`res://` or `uid://`).
    pub path: String,
    /// True when written with `*`: a global singleton variable.
    pub singleton: bool,
    /// The setting's line.
    pub span: Span,
}

/// `[display]` window size and stretch settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DisplaySettings {
    /// `window/size/viewport_width`.
    pub viewport_width: Option<i64>,
    /// `window/size/viewport_height`.
    pub viewport_height: Option<i64>,
    /// `window/size/window_width_override`.
    pub window_width_override: Option<i64>,
    /// `window/size/window_height_override`.
    pub window_height_override: Option<i64>,
    /// `window/stretch/mode`: `disabled`, `canvas_items` or `viewport`.
    pub stretch_mode: Option<String>,
    /// `window/stretch/aspect`: `ignore`, `keep`, `keep_width`, `keep_height` or `expand`.
    pub stretch_aspect: Option<String>,
    /// `window/stretch/scale`.
    pub stretch_scale: Option<f64>,
    /// `window/stretch/scale_mode`: `fractional` or `integer`.
    pub stretch_scale_mode: Option<String>,
    /// `[rendering]` `viewport/hdr_2d`: the 2D canvas blends linear colour (default off).
    pub hdr_2d: Option<bool>,
}

/// One `[layer_names]` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerName {
    /// The layer family, e.g. `3d_physics`, `2d_render`, `avoidance`.
    pub category: String,
    /// The 1-based layer number.
    pub layer: NonZeroU32,
    /// The name.
    pub name: String,
    /// The setting's line.
    pub span: Span,
}

/// `[physics]` settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PhysicsSettings {
    /// `common/physics_ticks_per_second`.
    pub ticks_per_second: Option<i64>,
    /// `common/max_physics_steps_per_frame`.
    pub max_steps_per_frame: Option<i64>,
    /// `3d/default_gravity`.
    pub default_gravity_3d: Option<f64>,
    /// `3d/default_gravity_vector`.
    pub default_gravity_vector_3d: Option<[f64; 3]>,
    /// `3d/physics_engine`.
    pub physics_engine_3d: Option<String>,
    /// `2d/default_gravity`.
    pub default_gravity_2d: Option<f64>,
}

/// `[audio]` settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AudioSettings {
    /// `buses/default_bus_layout`.
    pub default_bus_layout: Option<ResPath>,
    /// `general/3d_panning_strength`.
    pub panning_strength_3d: Option<f64>,
}

impl ProjectSettings {
    /// Parses a `project.godot`.
    pub fn parse(src: &str) -> Result<Self, ParseError> {
        let text = parse_document(src)?;
        let config_version = typed::int(&text.preamble, "config_version")?;
        Ok(Self {
            config_version,
            text,
        })
    }

    /// The setting named as Godot names it, `section/key` (e.g. `application/config/name`).
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Property> {
        let (section, key) = name.split_once('/')?;
        self.section(section)?.entry(key)
    }

    /// The keys of `[name]`, or none when the section is absent.
    #[must_use]
    pub fn section(&self, name: &str) -> Option<&[Property]> {
        self.text.section(name).map(|s| s.properties.as_slice())
    }

    fn keys(&self, name: &str) -> &[Property] {
        self.section(name).unwrap_or_default()
    }

    /// The `[input]` actions, in order.
    pub fn input_actions(&self) -> Result<Vec<InputAction>, ParseError> {
        self.keys("input").iter().map(InputAction::read).collect()
    }

    /// The `[autoload]` entries, in order.
    pub fn autoloads(&self) -> Result<Vec<Autoload>, ParseError> {
        self.keys("autoload").iter().map(Autoload::read).collect()
    }

    /// The `[display]` window and stretch settings, and `[rendering]`'s 2D HDR switch.
    pub fn display(&self) -> Result<DisplaySettings, ParseError> {
        let k = self.keys("display");
        Ok(DisplaySettings {
            viewport_width: typed::int(k, "window/size/viewport_width")?,
            viewport_height: typed::int(k, "window/size/viewport_height")?,
            window_width_override: typed::int(k, "window/size/window_width_override")?,
            window_height_override: typed::int(k, "window/size/window_height_override")?,
            stretch_mode: typed::string(k, "window/stretch/mode")?,
            stretch_aspect: typed::string(k, "window/stretch/aspect")?,
            stretch_scale: typed::float(k, "window/stretch/scale")?,
            stretch_scale_mode: typed::string(k, "window/stretch/scale_mode")?,
            hdr_2d: typed::boolean(self.keys("rendering"), "viewport/hdr_2d")?,
        })
    }

    /// `[rendering]` `textures/decals/filter`: how every decal's textures are filtered (Godot's
    /// `texture_filter` values; default 3, linear with mipmaps).
    pub fn decal_filter(&self) -> Result<Option<i64>, ParseError> {
        typed::int(self.keys("rendering"), "textures/decals/filter")
    }

    /// The `[layer_names]` entries, in order.
    pub fn layer_names(&self) -> Result<Vec<LayerName>, ParseError> {
        self.keys("layer_names")
            .iter()
            .map(LayerName::read)
            .collect()
    }

    /// The `[physics]` settings.
    pub fn physics(&self) -> Result<PhysicsSettings, ParseError> {
        let k = self.keys("physics");
        Ok(PhysicsSettings {
            ticks_per_second: typed::int(k, "common/physics_ticks_per_second")?,
            max_steps_per_frame: typed::int(k, "common/max_physics_steps_per_frame")?,
            default_gravity_3d: typed::float(k, "3d/default_gravity")?,
            default_gravity_vector_3d: typed::vector3(k, "3d/default_gravity_vector")?,
            physics_engine_3d: typed::string(k, "3d/physics_engine")?,
            default_gravity_2d: typed::float(k, "2d/default_gravity")?,
        })
    }

    /// The `[audio]` settings.
    pub fn audio(&self) -> Result<AudioSettings, ParseError> {
        let k = self.keys("audio");
        Ok(AudioSettings {
            default_bus_layout: typed::res_path(k, "buses/default_bus_layout")?,
            panning_strength_3d: typed::float(k, "general/3d_panning_strength")?,
        })
    }
}

impl InputAction {
    fn read(p: &Property) -> Result<Self, ParseError> {
        let at = |kind| ParseError::new(kind, p.span);
        if p.value.as_dictionary().is_none() {
            return Err(typed::wrong_type(p, "a dictionary"));
        }
        let deadzone = match p.value.get("deadzone") {
            None => None,
            Some(v) => Some(
                v.as_float()
                    .ok_or_else(|| at(wrong(&p.key, "a number", v)))?,
            ),
        };
        let events = match p.value.get("events") {
            None => Vec::new(),
            Some(v) => v
                .as_array()
                .ok_or_else(|| at(wrong(&p.key, "an events array", v)))?
                .iter()
                .map(|e| InputEvent::read(e).map_err(&at))
                .collect::<Result<_, _>>()?,
        };
        Ok(Self {
            name: p.key.clone(),
            deadzone,
            events,
            span: p.span,
        })
    }
}

fn wrong(name: &str, expected: &'static str, found: &GodotVariant) -> ParseErrorKind {
    ParseErrorKind::WrongType {
        name: name.to_owned(),
        expected,
        found: found.type_name(),
    }
}

impl InputEvent {
    fn read(value: &GodotVariant) -> Result<Self, ParseErrorKind> {
        let GodotVariant::Object { class, properties } = value else {
            return Err(wrong("events", "an Object(InputEvent...)", value));
        };
        let int = |key: &str| field(value, key, GodotVariant::as_int, "an integer");
        let kind = match class.as_str() {
            "InputEventKey" => InputEventKind::Key {
                keycode: int("keycode")?,
                physical_keycode: int("physical_keycode")?,
                key_label: int("key_label")?,
                unicode: int("unicode")?,
                modifiers: Modifiers::read(value)?,
            },
            "InputEventMouseButton" => InputEventKind::MouseButton {
                button_index: int("button_index")?,
                modifiers: Modifiers::read(value)?,
            },
            "InputEventJoypadButton" => InputEventKind::JoypadButton {
                button_index: int("button_index")?,
            },
            "InputEventJoypadMotion" => InputEventKind::JoypadMotion {
                axis: int("axis")?,
                axis_value: field(value, "axis_value", GodotVariant::as_float, "a number")?,
            },
            _ => InputEventKind::Other,
        };
        Ok(Self {
            class: class.clone(),
            kind,
            properties: properties.clone(),
        })
    }
}

/// An object field read with `read`, or its default when absent.
fn field<T: Default>(
    object: &GodotVariant,
    key: &str,
    read: impl Fn(&GodotVariant) -> Option<T>,
    expected: &'static str,
) -> Result<T, ParseErrorKind> {
    match object.get(key) {
        None => Ok(T::default()),
        Some(v) => read(v).ok_or_else(|| wrong(key, expected, v)),
    }
}

impl Modifiers {
    fn read(event: &GodotVariant) -> Result<Self, ParseErrorKind> {
        let flag = |key: &str| field(event, key, GodotVariant::as_bool, "a bool");
        Ok(Self {
            alt: flag("alt_pressed")?,
            shift: flag("shift_pressed")?,
            ctrl: flag("ctrl_pressed")?,
            meta: flag("meta_pressed")?,
        })
    }
}

impl Autoload {
    fn read(p: &Property) -> Result<Self, ParseError> {
        let text = p
            .value
            .as_str()
            .ok_or_else(|| typed::wrong_type(p, "a path string"))?;
        let (singleton, path) = text
            .strip_prefix('*')
            .map_or((false, text), |rest| (true, rest));
        if !(path.starts_with("res://") || path.starts_with("uid://")) {
            return Err(ParseError::new(
                ParseErrorKind::InvalidResPath(path.to_owned()),
                p.span,
            ));
        }
        Ok(Self {
            name: p.key.clone(),
            path: path.to_owned(),
            singleton,
            span: p.span,
        })
    }
}

impl LayerName {
    fn read(p: &Property) -> Result<Self, ParseError> {
        let malformed = || {
            ParseError::new(
                ParseErrorKind::Expected {
                    expected: "a <category>/layer_<n> key with n >= 1",
                    found: format!("{:?}", p.key),
                },
                p.span,
            )
        };
        let (category, layer) = p.key.split_once('/').ok_or_else(malformed)?;
        let layer = layer
            .strip_prefix("layer_")
            .and_then(|n| n.parse::<u32>().ok())
            .and_then(NonZeroU32::new)
            .ok_or_else(malformed)?;
        let name = p
            .value
            .as_str()
            .ok_or_else(|| typed::wrong_type(p, "a string"))?;
        Ok(Self {
            category: category.to_owned(),
            layer,
            name: name.to_owned(),
            span: p.span,
        })
    }
}
