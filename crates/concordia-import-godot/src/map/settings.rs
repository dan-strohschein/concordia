//! `project.godot` settings beside the scenes: the input map, autoloads, display stretch,
//! layer names and the physics tick.

use std::collections::BTreeMap;

use concordia_interchange::{
    IxAspect, IxInputAction, IxInputBinding, IxModifier, IxMouseButton, IxScriptLanguage,
    IxScriptRef, IxStretch, IxTextureFilter, IxUiBlendSpace, IxUiScaling, ReportCategory,
    ReportEntry, Severity, SourceRef,
};

use super::scene::entry;
use super::value::{FILTER_LINEAR_MIPMAPS, texture_filter, texture_filter_note};
use crate::project::{
    Autoload, DisplaySettings, InputAction, InputEvent, InputEventKind, LayerName, Modifiers,
    ProjectSettings,
};
use crate::text::GodotVariant;

const FILE: &str = "godot:res://project.godot";

/// What the project settings add to the document.
#[derive(Debug, Default)]
pub(crate) struct ProjectParts {
    /// Input actions, in file order.
    pub input: Vec<IxInputAction>,
    /// UI scaling.
    pub ui: Option<IxUiScaling>,
    /// Autoloaded scripts.
    pub scripts: Vec<IxScriptRef>,
    /// `3d_physics` layer names by engine layer (layer n at n − 1; gaps empty).
    pub layer_names: Vec<String>,
    /// Seconds per physics tick, when the project sets the rate.
    pub fixed_timestep: Option<f64>,
    /// Report entries.
    pub entries: Vec<ReportEntry>,
}

/// Maps the settings the engine has a place for; the rest is reported.
pub(crate) fn project_parts(settings: &ProjectSettings) -> ProjectParts {
    let mut parts = ProjectParts::default();
    match settings.input_actions() {
        Ok(actions) => {
            for a in &actions {
                let action = input_action(a, &mut parts.entries);
                parts.input.push(action);
            }
        }
        Err(e) => parts.entries.push(unreadable("input", &e.to_string())),
    }
    match settings.display() {
        Ok(d) => parts.ui = Some(ui_scaling(&d, &mut parts.entries)),
        Err(e) => parts.entries.push(unreadable("display", &e.to_string())),
    }
    match settings.autoloads() {
        Ok(autoloads) => {
            for a in &autoloads {
                parts.scripts.extend(autoload(a, &mut parts.entries));
            }
        }
        Err(e) => parts.entries.push(unreadable("autoload", &e.to_string())),
    }
    match settings.layer_names() {
        Ok(names) => parts.layer_names = layer_names(&names, &mut parts.entries),
        Err(e) => parts
            .entries
            .push(unreadable("layer_names", &e.to_string())),
    }
    match settings.physics() {
        Ok(p) => parts.fixed_timestep = tick(p.ticks_per_second, &mut parts.entries),
        Err(e) => parts.entries.push(unreadable("physics", &e.to_string())),
    }
    parts
}

fn at(object: &str, property: &str) -> SourceRef {
    SourceRef {
        file: FILE.to_owned(),
        object: object.to_owned(),
        property_path: property.to_owned(),
    }
}

fn unreadable(section: &str, error: &str) -> ReportEntry {
    entry(
        Severity::Dropped,
        ReportCategory::Document,
        at(section, ""),
        section,
        format!("[{section}] could not be read ({error}); it is not imported"),
    )
}

fn input_action(a: &InputAction, entries: &mut Vec<ReportEntry>) -> IxInputAction {
    IxInputAction {
        name: a.name.clone(),
        deadzone: a.deadzone,
        bindings: a
            .events
            .iter()
            .filter_map(|e| binding(&a.name, e, entries))
            .collect(),
    }
}

fn binding(action: &str, e: &InputEvent, entries: &mut Vec<ReportEntry>) -> Option<IxInputBinding> {
    let mut dropped = |why: String| {
        entries.push(entry(
            Severity::Dropped,
            ReportCategory::Document,
            at(action, "events"),
            "input_event",
            why,
        ));
        None
    };
    match &e.kind {
        InputEventKind::Key {
            keycode,
            physical_keycode,
            modifiers,
            ..
        } => {
            let godot = if *physical_keycode != 0 {
                *physical_keycode
            } else {
                *keycode
            };
            match key_code(godot, location(e)) {
                Some(code) => Some(IxInputBinding::Key {
                    code,
                    modifiers: ix_modifiers(*modifiers),
                }),
                None => dropped(format!("Godot key {godot} has no engine key")),
            }
        }
        InputEventKind::MouseButton {
            button_index,
            modifiers,
        } => match mouse_button(*button_index) {
            Some(button) => Some(IxInputBinding::MouseButton {
                button,
                modifiers: ix_modifiers(*modifiers),
            }),
            None => dropped(format!(
                "Godot mouse button {button_index} has no engine button"
            )),
        },
        InputEventKind::JoypadButton { button_index } => match u32::try_from(*button_index) {
            Ok(button) => Some(IxInputBinding::GamepadButton { button }),
            Err(_) => dropped(format!("joypad button {button_index} is out of range")),
        },
        InputEventKind::JoypadMotion { axis, axis_value } => match u32::try_from(*axis) {
            Ok(axis) => Some(IxInputBinding::GamepadAxis {
                axis,
                direction: axis_value.signum(),
            }),
            Err(_) => dropped(format!("joypad axis {axis} is out of range")),
        },
        InputEventKind::Other => dropped(format!("{} events have no engine binding", e.class)),
    }
}

/// `location`: 0 any, 1 left, 2 right (modifier keys).
fn location(e: &InputEvent) -> i64 {
    e.properties
        .iter()
        .find_map(|(k, v)| match (k.as_str(), v) {
            ("location", GodotVariant::Int(l)) => Some(*l),
            _ => None,
        })
        .unwrap_or(0)
}

fn ix_modifiers(m: Modifiers) -> Vec<IxModifier> {
    [
        (m.shift, IxModifier::Shift),
        (m.ctrl, IxModifier::Control),
        (m.alt, IxModifier::Alt),
        (m.meta, IxModifier::Super),
    ]
    .into_iter()
    .filter_map(|(on, m)| on.then_some(m))
    .collect()
}

/// Godot's `MouseButton` values; the horizontal wheel has no counterpart.
fn mouse_button(index: i64) -> Option<IxMouseButton> {
    Some(match index {
        1 => IxMouseButton::Left,
        2 => IxMouseButton::Right,
        3 => IxMouseButton::Middle,
        4 => IxMouseButton::WheelUp,
        5 => IxMouseButton::WheelDown,
        8 => IxMouseButton::Back,
        9 => IxMouseButton::Forward,
        _ => return None,
    })
}

/// Godot's `KEY_SPECIAL` bit: keys without a character.
const SPECIAL: i64 = 1 << 22;

/// A Godot `Key` as a UI Events `code` name (US layout positions).
fn key_code(key: i64, location: i64) -> Option<String> {
    let named = match key {
        65..=90 => return Some(format!("Key{}", char::from(key as u8))),
        48..=57 => return Some(format!("Digit{}", key - 48)),
        32 => "Space",
        39 => "Quote",
        44 => "Comma",
        45 => "Minus",
        46 => "Period",
        47 => "Slash",
        59 => "Semicolon",
        61 => "Equal",
        91 => "BracketLeft",
        92 => "Backslash",
        93 => "BracketRight",
        96 => "Backquote",
        _ => return special(key - SPECIAL, location),
    };
    Some(named.to_owned())
}

fn special(offset: i64, location: i64) -> Option<String> {
    let side = if location == 2 { "Right" } else { "Left" };
    let named = match offset {
        1 => "Escape",
        2 => "Tab",
        4 => "Backspace",
        5 => "Enter",
        6 => "NumpadEnter",
        7 => "Insert",
        8 => "Delete",
        9 => "Pause",
        10 => "PrintScreen",
        13 => "Home",
        14 => "End",
        15 => "ArrowLeft",
        16 => "ArrowUp",
        17 => "ArrowRight",
        18 => "ArrowDown",
        19 => "PageUp",
        20 => "PageDown",
        21 => return Some(format!("Shift{side}")),
        22 => return Some(format!("Control{side}")),
        23 => return Some(format!("Meta{side}")),
        24 => return Some(format!("Alt{side}")),
        25 => "CapsLock",
        26 => "NumLock",
        27 => "ScrollLock",
        28..=62 => return Some(format!("F{}", offset - 27)),
        129 => "NumpadMultiply",
        130 => "NumpadDivide",
        131 => "NumpadSubtract",
        132 => "NumpadDecimal",
        133 => "NumpadAdd",
        134..=143 => return Some(format!("Numpad{}", offset - 134)),
        _ => return None,
    };
    Some(named.to_owned())
}

/// Godot's defaults: a 1152×648 viewport, no stretch, aspect `keep`.
fn ui_scaling(d: &DisplaySettings, entries: &mut Vec<ReportEntry>) -> IxUiScaling {
    let mut approximated = |property: &str, why: String| {
        entries.push(entry(
            Severity::Approximated,
            ReportCategory::Document,
            at("display", property),
            "ui_scaling",
            why,
        ));
    };
    let size = |v: Option<i64>, default: f64| v.filter(|v| *v > 0).map_or(default, |v| v as f64);
    let stretch = match d.stretch_mode.as_deref() {
        None | Some("disabled") => IxStretch::Disabled,
        Some("canvas_items") => IxStretch::Scale,
        Some(other) => {
            approximated(
                "window/stretch/mode",
                format!("stretch mode {other} scales the UI canvas (canvas_items)"),
            );
            IxStretch::Scale
        }
    };
    let aspect = match d.stretch_aspect.as_deref() {
        None | Some("keep") => IxAspect::Keep,
        Some("ignore") => IxAspect::Ignore,
        Some("keep_width") => IxAspect::KeepWidth,
        Some("keep_height") => IxAspect::KeepHeight,
        Some("expand") => IxAspect::Expand,
        Some(other) => {
            approximated(
                "window/stretch/aspect",
                format!("unknown aspect {other}; keep is used"),
            );
            IxAspect::Keep
        }
    };
    if d.stretch_scale.is_some_and(|s| s != 1.0) {
        approximated(
            "window/stretch/scale",
            format!("an extra UI scale of {:?} is not applied", d.stretch_scale),
        );
    }
    if d.stretch_scale_mode.as_deref() == Some("integer") {
        approximated(
            "window/stretch/scale_mode",
            "integer scaling is not kept; the UI scales fractionally".to_owned(),
        );
    }
    IxUiScaling {
        canvas: [
            size(d.viewport_width, 1152.0),
            size(d.viewport_height, 648.0),
        ],
        stretch,
        aspect,
        blend_space: ui_blend_space(d.hdr_2d, entries),
    }
}

/// `rendering/viewport/hdr_2d` as the UI's blend space (M21 21.96): off (Godot's default) blends
/// the 2D canvas in sRGB-encoded colour, on in linear.
fn ui_blend_space(hdr_2d: Option<bool>, entries: &mut Vec<ReportEntry>) -> IxUiBlendSpace {
    let (space, message) = match hdr_2d.unwrap_or(false) {
        false => (
            IxUiBlendSpace::Srgb,
            "hdr_2d is off: the UI blends sRGB-encoded colour, as Godot's 2D canvas does",
        ),
        true => (
            IxUiBlendSpace::Linear,
            "hdr_2d is on: the UI blends linear colour, as Godot's HDR 2D canvas does",
        ),
    };
    entries.push(entry(
        Severity::Info,
        ReportCategory::Document,
        at("rendering", "viewport/hdr_2d"),
        "ui_blend_space",
        message.to_owned(),
    ));
    space
}

/// `rendering/textures/decals/filter` (M21 21.123) as the filter of every decal's textures: the
/// nearest ones (0, 2, 4) read nearest, so decals keep hard sides; the rest filter linearly, and
/// decals (`IxDecal::filtered_edges`) fade over half a texel at their sides as Godot's do.
pub(crate) fn decal_filter(
    settings: &ProjectSettings,
    entries: &mut Vec<ReportEntry>,
) -> IxTextureFilter {
    let godot = match settings.decal_filter() {
        Ok(f) => f.unwrap_or(FILTER_LINEAR_MIPMAPS),
        Err(e) => {
            entries.push(unreadable("rendering", &e.to_string()));
            FILTER_LINEAR_MIPMAPS
        }
    };
    if let Some(why) = texture_filter_note(godot) {
        entries.push(entry(
            Severity::Info,
            ReportCategory::Material,
            at("rendering", "textures/decals/filter"),
            "decal_filter",
            why,
        ));
    }
    texture_filter(godot)
}

/// An autoloaded script is a translation unit marked with its global name; scenes can't be.
fn autoload(a: &Autoload, entries: &mut Vec<ReportEntry>) -> Option<IxScriptRef> {
    let path = a.path.strip_prefix("res://").unwrap_or(&a.path);
    let language = match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("gd") => IxScriptLanguage::GdScript,
        Some("cs") => IxScriptLanguage::CSharp,
        _ => {
            entries.push(entry(
                Severity::NeedsAgent,
                ReportCategory::Script,
                at(&a.name, "path"),
                "autoload",
                format!(
                    "autoload {} is {}, not a script; add the scene to the game's startup world \
                     by hand",
                    a.name, a.path
                ),
            ));
            return None;
        }
    };
    if !a.singleton {
        entries.push(entry(
            Severity::Info,
            ReportCategory::Script,
            at(&a.name, "path"),
            "autoload",
            format!(
                "autoload {} has no global name (no *); its unit is not a singleton",
                a.name
            ),
        ));
    }
    Some(IxScriptRef {
        unit_id: path.to_owned(),
        language,
        source_path: path.to_owned(),
        field_values: BTreeMap::new(),
        singleton: a.singleton.then(|| a.name.clone()),
    })
}

/// `3d_physics` names by layer; other families have no engine layers to name.
fn layer_names(names: &[LayerName], entries: &mut Vec<ReportEntry>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        if n.category != "3d_physics" {
            entries.push(entry(
                Severity::Dropped,
                ReportCategory::Document,
                at(&format!("{}/layer_{}", n.category, n.layer), ""),
                "layer_names",
                format!(
                    "the engine has no named {} layers; {:?} is not kept",
                    n.category, n.name
                ),
            ));
            continue;
        }
        let i = n.layer.get() as usize - 1;
        if out.len() <= i {
            out.resize(i + 1, String::new());
        }
        out[i] = n.name.clone();
    }
    out
}

fn tick(ticks_per_second: Option<i64>, entries: &mut Vec<ReportEntry>) -> Option<f64> {
    match ticks_per_second {
        Some(t) if t > 0 => Some(1.0 / t as f64),
        Some(t) => {
            entries.push(entry(
                Severity::Dropped,
                ReportCategory::Physics,
                at("physics", "common/physics_ticks_per_second"),
                "fixed_timestep",
                format!("{t} ticks per second is not a rate"),
            ));
            None
        }
        None => None,
    }
}
