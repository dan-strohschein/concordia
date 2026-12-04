//! `Control` trees → interchange UI elements: the base `control` mapper places the box (anchors
//! or its container's flow) and applies inline overrides; the widget and container mappers that
//! run after it fill in what the box shows and how it lays out its children.

use concordia_interchange::{
    IxAsset, IxAssetKind, IxComponent, IxUiAspect, IxUiElement, IxUiGrow, IxUiImageMode,
    IxUiLayout, IxUiPlacement, IxUiPointer, IxUiRoot, IxUiStyle, IxUiText, IxUiTextAlign,
    IxUiTextVAlign, IxUiWidget, ReportCategory, Severity,
};

use super::res::Res;
use super::style::{linear, stylebox};
use crate::map::mappers::{boolean, float, int};
use crate::map::registry::NodeMapper;
use crate::map::value::file_id;
use crate::map::view::{MappedNode, NodeView, Resolved};
use crate::project::DisplaySettings;
use crate::text::GodotVariant;

const C: ReportCategory = ReportCategory::Ui;

/// Godot's default canvas when the project names none.
const DEFAULT_CANVAS: [f64; 2] = [1152.0, 648.0];

/// The element the `control` mapper made, for the mappers that run after it.
fn element(out: &mut MappedNode) -> Option<&mut IxUiElement> {
    out.components.iter_mut().rev().find_map(|c| match c {
        IxComponent::Ui(u) => Some(u),
        _ => None,
    })
}

/// Maps the `Control` base: placement, visibility, input, theme and inline overrides.
pub(crate) struct Control;

impl NodeMapper for Control {
    fn name(&self) -> &'static str {
        "control"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let in_container = node
            .parent_type
            .is_some_and(|t| node.ctx.is_a(t, "Container"));
        let is_root = !node
            .parent_type
            .is_some_and(|t| node.ctx.is_a(t, "Control"));
        let element = IxUiElement {
            root: is_root.then(|| root(node.ctx.display)),
            placement: match in_container {
                true => in_flow(node, out),
                false => anchored(node, out),
            },
            layout: IxUiLayout::Free,
            padding: [0.0; 4],
            visible: boolean(node, out, C, "visible", true),
            clip: boolean(node, out, C, "clip_contents", false),
            pointer: pointer(node, out),
            z: int(node, out, C, "z_index", 0).clamp(-4096, 4096) as i32,
            widget: IxUiWidget::None,
            style: overrides(node, out),
            theme: theme(node, out),
            class: node.type_name.to_owned(),
        };
        out.components.push(IxComponent::Ui(element));
    }
}

/// A UI root from the project's `[display]` settings.
fn root(display: &DisplaySettings) -> IxUiRoot {
    let size = |v: Option<i64>, d: f64| v.filter(|v| *v > 0).map_or(d, |v| v as f64);
    IxUiRoot {
        canvas: [
            size(display.viewport_width, DEFAULT_CANVAS[0]),
            size(display.viewport_height, DEFAULT_CANVAS[1]),
        ],
        stretch: matches!(
            display.stretch_mode.as_deref(),
            Some("canvas_items" | "viewport")
        ),
        aspect: match display.stretch_aspect.as_deref() {
            Some("ignore") => IxUiAspect::Ignore,
            Some("keep_width") => IxUiAspect::KeepWidth,
            Some("keep_height") => IxUiAspect::KeepHeight,
            Some("expand") => IxUiAspect::Expand,
            _ => IxUiAspect::Keep,
        },
    }
}

/// A child of a container: laid out by it, with its minimum size and expand flags.
fn in_flow(node: &NodeView<'_>, out: &mut MappedNode) -> IxUiPlacement {
    let flags = |key: &str, out: &mut MappedNode| {
        let f = int(node, out, C, key, 1);
        if f & !3 != 0 {
            out.note(
                Severity::Approximated,
                C,
                key,
                key,
                "shrink alignment flags have no engine equivalent; the child fills its slot",
            );
        }
        f & 2 != 0
    };
    IxUiPlacement::InFlow {
        min_size: vec2(node, "custom_minimum_size"),
        expand_h: flags("size_flags_horizontal", out),
        expand_v: flags("size_flags_vertical", out),
    }
}

/// A free child: anchors, offsets and grow directions.
fn anchored(node: &NodeView<'_>, out: &mut MappedNode) -> IxUiPlacement {
    let sides = |prefix: &str, out: &mut MappedNode| {
        ["left", "top", "right", "bottom"]
            .map(|s| float(node, out, C, &format!("{prefix}_{s}"), 0.0))
    };
    if vec2(node, "custom_minimum_size") != [0.0; 2] {
        out.note(
            Severity::Approximated,
            C,
            "custom_minimum_size",
            "custom_minimum_size",
            "an anchored box's size comes from its anchors and offsets in the engine",
        );
    }
    IxUiPlacement::Anchored {
        anchors: sides("anchor", out),
        offsets: sides("offset", out),
        grow_h: grow(node, out, "grow_horizontal"),
        grow_v: grow(node, out, "grow_vertical"),
    }
}

fn grow(node: &NodeView<'_>, out: &mut MappedNode, key: &str) -> IxUiGrow {
    match int(node, out, C, key, 1) {
        0 => IxUiGrow::Begin,
        2 => IxUiGrow::Both,
        _ => IxUiGrow::End,
    }
}

fn vec2(node: &NodeView<'_>, key: &str) -> [f64; 2] {
    match node.get(key) {
        Some(GodotVariant::Vector2(v)) => *v,
        _ => [0.0; 2],
    }
}

/// `mouse_filter`: 0 stop, 1 pass, 2 ignore (by default Labels ignore, and pictures and
/// containers other than panels pass, as measured in Godot 4.7).
fn pointer(node: &NodeView<'_>, out: &mut MappedNode) -> IxUiPointer {
    let is = |base: &str| node.ctx.is_a(node.type_name, base);
    let default = if is("Label") {
        2
    } else if (is("Container") && !is("PanelContainer")) || is("TextureRect") {
        1
    } else {
        0
    };
    let filter = int(node, out, C, "mouse_filter", default);
    if filter == 1 && node.get("mouse_filter").is_some() {
        out.note(
            Severity::Approximated,
            C,
            "mouse_filter",
            "mouse_filter",
            "a box that handles the pointer and passes it on is Auto in the engine",
        );
    }
    match filter {
        1 => IxUiPointer::Pass,
        2 => IxUiPointer::Ignore,
        _ => IxUiPointer::Stop,
    }
}

/// The theme file the control sets (its descendants inherit it).
fn theme(node: &NodeView<'_>, out: &mut MappedNode) -> Option<concordia_interchange::IxId> {
    node.get("theme")?;
    match node.resource("theme") {
        Some(Resolved::External { path, .. }) => Some(file_id(&path)),
        _ => {
            out.reject(
                C,
                "theme",
                "only themes saved as .tres files map; an embedded theme is kept in provenance",
            );
            None
        }
    }
}

/// Inline `theme_override_*` values as the element's own look.
fn overrides(node: &NodeView<'_>, out: &mut MappedNode) -> Option<IxUiStyle> {
    let mut style = IxUiStyle::default();
    let container = node.ctx.is_a(node.type_name, "Container");
    for p in node.properties {
        let Some(item) = p.key.strip_prefix("theme_override_") else {
            continue;
        };
        match item.split_once('/') {
            Some(("colors", "font_color")) => {
                if let GodotVariant::Color(c) = &p.value {
                    style.color = Some(linear(*c));
                }
            }
            Some(("font_sizes", "font_size")) => {
                style.font_size = crate::map::value::number(&p.value)
            }
            Some(("styles", name)) if BOX_STYLES.contains(&name) => {
                merge_box(node, &p.key, &mut style, out);
            }
            Some(("constants", _)) if container => {}
            _ => out.reject(
                C,
                &p.key,
                "this theme override has no inline engine style (a font colour, font size and the \
                 box's normal look map)",
            ),
        }
    }
    (style != IxUiStyle::default()).then_some(style)
}

/// Style boxes that are a control's resting look.
const BOX_STYLES: [&str; 3] = ["panel", "normal", "background"];

fn merge_box(node: &NodeView<'_>, key: &str, style: &mut IxUiStyle, out: &mut MappedNode) {
    let Some(r) = Res::of_node(node, key) else {
        out.reject(C, key, "the style box does not resolve");
        return;
    };
    let b = stylebox(&r);
    for (k, why) in b.unmapped {
        let at = match k.is_empty() {
            true => key.to_owned(),
            false => format!("{key}/{k}"),
        };
        out.note(Severity::Dropped, C, key, &at, why);
    }
    style.background = b.style.background.or(style.background);
    style.border_width = b.style.border_width.or(style.border_width);
    style.border_color = b.style.border_color.or(style.border_color);
    style.radius = b.style.radius.or(style.radius);
}

/// Maps `Label`: its text.
pub(crate) struct Label;

impl NodeMapper for Label {
    fn name(&self) -> &'static str {
        "label"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let text = text(node, out, IxUiTextAlign::Start);
        if let Some(e) = element(out) {
            e.widget = IxUiWidget::Text(text);
        }
    }
}

/// Maps `Button`: a pressable box with a centred label.
pub(crate) struct Button;

impl NodeMapper for Button {
    fn name(&self) -> &'static str {
        "button"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let text = text(node, out, IxUiTextAlign::Center);
        if let Some(e) = element(out) {
            e.widget = IxUiWidget::Button(text);
        }
    }
}

/// A label's or button's text and alignment (Godot's `alignment` is the button's).
fn text(node: &NodeView<'_>, out: &mut MappedNode, default: IxUiTextAlign) -> IxUiText {
    let key = match node.get("alignment") {
        Some(_) => "alignment",
        None => "horizontal_alignment",
    };
    let fallback = match default {
        IxUiTextAlign::Center => 1,
        _ => 0,
    };
    IxUiText {
        text: node
            .get("text")
            .and_then(GodotVariant::as_str)
            .unwrap_or_default()
            .to_owned(),
        align: match int(node, out, C, key, fallback) {
            1 => IxUiTextAlign::Center,
            2 => IxUiTextAlign::End,
            3 => IxUiTextAlign::Justify,
            _ => IxUiTextAlign::Start,
        },
        valign: match int(node, out, C, "vertical_alignment", 0) {
            1 => IxUiTextVAlign::Center,
            2 => IxUiTextVAlign::Bottom,
            _ => IxUiTextVAlign::Top,
        },
        wrap: int(node, out, C, "autowrap_mode", 0) != 0,
    }
}

/// Maps `TextureRect`: a picture and how it fits.
pub(crate) struct TextureRect;

impl NodeMapper for TextureRect {
    fn name(&self) -> &'static str {
        "texture_rect"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let image = match node.resource("texture") {
            Some(Resolved::External { path, .. }) => {
                let id = file_id(&path);
                out.assets.push(IxAsset {
                    id: id.clone(),
                    path: path.relative().to_owned(),
                    kind: IxAssetKind::Image,
                });
                Some(id)
            }
            Some(Resolved::Internal { .. }) => {
                out.reject(
                    C,
                    "texture",
                    "generated textures (gradients, atlases) have no engine image",
                );
                None
            }
            None => None,
        };
        // Godot's stretch modes are the engine's image modes, in order.
        let mode = match int(node, out, C, "stretch_mode", 0) {
            1 => IxUiImageMode::Tile,
            2 => IxUiImageMode::Keep,
            3 => IxUiImageMode::KeepCentered,
            4 => IxUiImageMode::KeepAspect,
            5 => IxUiImageMode::KeepAspectCentered,
            6 => IxUiImageMode::KeepAspectCovered,
            _ => IxUiImageMode::Scale,
        };
        if let Some(e) = element(out) {
            e.widget = IxUiWidget::Image { image, mode };
        }
    }
}

/// Maps `ColorRect`: a box filled with its colour.
pub(crate) struct ColorRect;

impl NodeMapper for ColorRect {
    fn name(&self) -> &'static str {
        "color_rect"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let color = match node.get("color") {
            Some(GodotVariant::Color(c)) => *c,
            _ => [1.0; 4],
        };
        if let Some(e) = element(out) {
            let style = e.style.get_or_insert_with(IxUiStyle::default);
            style.background = Some(linear(color));
        }
    }
}

/// Maps `ProgressBar` (and `Range`'s value, min and max).
pub(crate) struct ProgressBar;

impl NodeMapper for ProgressBar {
    fn name(&self) -> &'static str {
        "progress_bar"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let min = float(node, out, C, "min_value", 0.0);
        let max = float(node, out, C, "max_value", 100.0);
        let value = float(node, out, C, "value", 0.0).clamp(min.min(max), max.max(min));
        match boolean(node, out, C, "show_percentage", true) {
            true => out.note(
                Severity::Approximated,
                C,
                "show_percentage",
                "show_percentage",
                "the engine's bar draws no percentage text; add a UiText child to show it",
            ),
            false => out.note(
                Severity::Info,
                C,
                "show_percentage",
                "show_percentage",
                "the percentage is hidden, as the engine's bar draws none",
            ),
        }
        if let Some(e) = element(out) {
            e.widget = IxUiWidget::Progress { value, min, max };
        }
    }
}

/// Maps the containers: how each lays out its children.
pub(crate) struct Container;

impl NodeMapper for Container {
    fn name(&self) -> &'static str {
        "container"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let constant = |name: &str, default: f64| {
            node.get(&format!("theme_override_constants/{name}"))
                .and_then(crate::map::value::number)
                .unwrap_or(default)
        };
        let is = |base: &str| node.ctx.is_a(node.type_name, base);
        let (layout, used): (IxUiLayout, &[&str]) = if is("VBoxContainer") {
            (
                IxUiLayout::Column {
                    gap: constant("separation", 4.0),
                },
                &["separation"],
            )
        } else if is("HBoxContainer") {
            (
                IxUiLayout::Row {
                    gap: constant("separation", 4.0),
                },
                &["separation"],
            )
        } else if is("GridContainer") {
            let columns = int(node, out, C, "columns", 1).clamp(1, 1024) as u32;
            let gap = [constant("h_separation", 4.0), constant("v_separation", 4.0)];
            (
                IxUiLayout::Grid { columns, gap },
                &["h_separation", "v_separation"],
            )
        } else if is("CenterContainer") {
            (IxUiLayout::Center, &[])
        } else if is("MarginContainer") {
            (IxUiLayout::Stack, &MARGINS)
        } else {
            (IxUiLayout::Stack, &[])
        };
        if node.get("alignment").is_some() {
            out.note(
                Severity::Approximated,
                C,
                "alignment",
                "alignment",
                "box alignment has no engine flex setting; children start at the beginning",
            );
        }
        for p in node.properties {
            let Some(name) = p.key.strip_prefix("theme_override_constants/") else {
                continue;
            };
            if !used.contains(&name) {
                out.reject(
                    C,
                    &p.key,
                    "this container constant has no engine layout setting",
                );
            }
        }
        let padding = match is("MarginContainer") {
            true => MARGINS.map(|m| constant(m, 0.0)),
            false => [0.0; 4],
        };
        if let Some(e) = element(out) {
            e.layout = layout;
            e.padding = padding;
        }
    }
}

/// `MarginContainer`'s constants, in `IxUiElement::padding` order.
const MARGINS: [&str; 4] = ["margin_left", "margin_top", "margin_right", "margin_bottom"];
