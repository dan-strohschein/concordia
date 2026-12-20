//! `Control` trees → interchange UI elements: the base `control` mapper places the box (anchors
//! or its container's flow) and applies inline overrides; the widget and container mappers that
//! run after it fill in what the box shows and how it lays out its children.

use concordia_interchange::{
    IxAsset, IxAssetKind, IxComponent, IxId, IxTextOutline, IxTextShadow, IxUiAlign, IxUiElement,
    IxUiFocusMode, IxUiGrow, IxUiImageMode, IxUiLayout, IxUiNinePatch, IxUiPlacement, IxUiPointer,
    IxUiRender, IxUiStyle, IxUiText, IxUiTextAlign, IxUiTextVAlign, IxUiWidget, ReportCategory,
    Severity,
};

use super::bbcode;
use super::res::Res;
use super::style::{font_file, linear, overlay, stylebox};
use crate::map::mappers::{boolean, float, int};
use crate::map::registry::NodeMapper;
use crate::map::value::{file_asset, file_id};
use crate::map::view::{MappedNode, NodeView, Resolved};
use crate::text::GodotVariant;

pub(super) const C: ReportCategory = ReportCategory::Ui;

/// Sets what the element shows; a texture box it already draws is reported (one widget a box).
pub(super) fn show(out: &mut MappedNode, widget: IxUiWidget) {
    let Some(e) = element(out) else {
        return;
    };
    let covered = matches!(e.widget, IxUiWidget::NinePatch(_));
    e.widget = widget;
    if covered {
        out.note(
            Severity::Dropped,
            C,
            "theme_override_styles",
            "theme_override_styles",
            "the engine draws one widget a box; the texture style box behind this one is not drawn",
        );
    }
}

/// The element the `control` mapper made, for the mappers that run after it.
pub(super) fn element(out: &mut MappedNode) -> Option<&mut IxUiElement> {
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
        let Overrides {
            style,
            nine_patch,
            padding,
        } = overrides(node, out);
        let blend = canvas_blend(
            node,
            box_colour(node, style.as_ref().and_then(|s| s.background)),
            out,
        );
        let element = IxUiElement {
            root: is_root,
            placement: match in_container {
                true => in_flow(node, out),
                false => anchored(node, out),
            },
            layout: IxUiLayout::Free,
            padding,
            visible: boolean(node, out, C, "visible", true),
            clip: boolean(node, out, C, "clip_contents", false),
            pointer: pointer(node, out),
            z: int(node, out, C, "z_index", 0).clamp(-4096, 4096) as i32,
            widget: nine_patch.map_or(IxUiWidget::None, IxUiWidget::NinePatch),
            style,
            theme: theme(node, out),
            class: node.type_name.to_owned(),
            render: render(node, out),
            modulate: modulate(node, "modulate"),
            self_modulate: tinted(modulate(node, "self_modulate"), blend),
            focus: focus_mode(node, out),
            material: canvas_material(node, out),
        };
        out.components.push(IxComponent::Ui(element));
    }
}

/// The material filling the box (M21 21.59): `CanvasItem.material` when set (a `canvas_item`
/// shader translates to a `Ui`-domain material). A `CanvasItemMaterial` is read by
/// [`canvas_blend`] instead.
pub(super) fn canvas_material(node: &NodeView<'_>, out: &mut MappedNode) -> Option<IxId> {
    node.get("material")?;
    if canvas_item_material(node).is_some() {
        return None;
    }
    crate::map::mappers::material(node, out, "material")
}

fn canvas_item_material<'a>(node: &NodeView<'a>) -> Option<Res<'a>> {
    Res::of_node(node, "material").filter(|r| r.type_name == "CanvasItemMaterial")
}

/// `CanvasItemMaterial.blend_mode`'s subtract.
const BLEND_SUB: i64 = 2;

/// Godot's default panel colour (sRGB), which an unstyled `Panel` or `PanelContainer` draws: a
/// 0.1 grey at 0.6 opacity (M21 21.82, review D).
const DEFAULT_PANEL: [f64; 4] = [0.1, 0.1, 0.1, 0.6];

/// The box's own colour (linear) where it is known: its style's background, else Godot's default
/// panel for a panel; times its `self_modulate`.
fn box_colour(node: &NodeView<'_>, background: Option<[f64; 4]>) -> Option<[f64; 4]> {
    let panel = ["PanelContainer", "Panel"]
        .iter()
        .any(|t| node.ctx.is_a(node.type_name, t));
    let colour = background.or(panel.then(|| linear(DEFAULT_PANEL)))?;
    tinted(Some(colour), modulate(node, "self_modulate"))
}

/// The opacity scale of the black a subtract blend draws (M21 21.82): the luminance of the
/// colour subtracted (linear `colour`, sRGB-encoded as Godot's 2D blend sees it), so black at
/// `a × L` darkens white exactly as `dst − c·a` does; 1 when the colour isn't known.
pub(super) fn subtract_scale(colour: Option<[f64; 4]>) -> f64 {
    let Some(c) = colour else {
        return 1.0;
    };
    let luma = concordia_render_types::grading::luma([c[0] as f32, c[1] as f32, c[2] as f32]);
    f64::from(concordia_render_types::tonemap::srgb_encode(luma))
}

/// A `CanvasItemMaterial`'s blend as a colour multiply on the box's own colour (M21 21.77).
/// Subtract (`dst - c*a`) has no engine or Unreal UI blend: the box draws black at its opacity
/// scaled by the colour's luminance (M21 21.82), darkening what is under it to
/// `dst * (1 - a * L)` (reported Approximated).
fn canvas_blend(
    node: &NodeView<'_>,
    colour: Option<[f64; 4]>,
    out: &mut MappedNode,
) -> Option<[f64; 4]> {
    let r = canvas_item_material(node)?;
    let (severity, tint, message) = match r.int("blend_mode", 0) {
        0 => (
            Severity::Info,
            None,
            "a mix-blended canvas item material draws as the box does".to_owned(),
        ),
        BLEND_SUB => {
            let scale = subtract_scale(colour);
            let from = match colour {
                Some(_) => format!("its colour's luminance L = {scale:.3}"),
                None => "L = 1 (the box's colour isn't known at import)".to_owned(),
            };
            (
                Severity::Approximated,
                Some([0.0, 0.0, 0.0, scale]),
                format!(
                    "the engine's UI has no subtract blend (neither has Unreal's): the box draws \
                     black at its opacity times {from}, darkening what is under it to \
                     dst × (1 − a·L) where Godot subtracts its colour (dst − c·a): exact over \
                     white, lighter over dark backgrounds"
                ),
            )
        }
        _ => (
            Severity::Approximated,
            None,
            "add, multiply and premultiplied blends draw as a mix blend in the engine's UI"
                .to_owned(),
        ),
    };
    out.note(severity, C, "material", "ui_material", &message);
    for p in r.properties {
        if !matches!(p.key.as_str(), "blend_mode" | "light_mode") {
            let at = format!("material/{}", p.key);
            let why = "a canvas item material's blend maps; this setting has no engine UI style";
            out.note(Severity::Dropped, C, "material", &at, why);
        }
    }
    tint
}

/// A colour multiply and a blend's tint together.
fn tinted(own: Option<[f64; 4]>, blend: Option<[f64; 4]>) -> Option<[f64; 4]> {
    match (own, blend) {
        (Some(a), Some(b)) => Some([0, 1, 2, 3].map(|i| a[i] * b[i])),
        (a, b) => a.or(b),
    }
}

/// The node's `focus_mode` when set (Godot's `FOCUS_NONE`, `FOCUS_CLICK`, `FOCUS_ALL`; unset: the
/// engine's default, which focuses interactive widgets every way as Godot's buttons do).
fn focus_mode(node: &NodeView<'_>, out: &mut MappedNode) -> Option<IxUiFocusMode> {
    node.get("focus_mode")?;
    Some(match int(node, out, C, "focus_mode", 2) {
        0 => IxUiFocusMode::None,
        1 => IxUiFocusMode::Click,
        _ => IxUiFocusMode::All,
    })
}

/// A child of a container: laid out by it, with its minimum size, expand flags and its place in
/// its slot (M21 21.77: the shrink flags, Unreal's slot alignment; along a box container's own
/// axis an expanding child takes it within its share, M21 21.80).
fn in_flow(node: &NodeView<'_>, out: &mut MappedNode) -> IxUiPlacement {
    let flags = |key: &str, out: &mut MappedNode| {
        let f = int(node, out, C, key, SIZE_FILL);
        (f & SIZE_EXPAND != 0, slot_align(f))
    };
    let (expand_h, align_h) = flags("size_flags_horizontal", out);
    let (expand_v, align_v) = flags("size_flags_vertical", out);
    IxUiPlacement::InFlow {
        min_size: vec2(node, "custom_minimum_size"),
        expand_h,
        expand_v,
        align_h,
        align_v,
    }
}

/// Godot's `SIZE_FILL`, `SIZE_EXPAND`, `SIZE_SHRINK_CENTER` and `SIZE_SHRINK_END` bits.
const SIZE_FILL: i64 = 1;
const SIZE_EXPAND: i64 = 2;
const SIZE_SHRINK_CENTER: i64 = 4;
const SIZE_SHRINK_END: i64 = 8;

/// A size-flags value's place in the slot: fill, else centre, end or (no bit) begin.
fn slot_align(flags: i64) -> IxUiAlign {
    if flags & SIZE_FILL != 0 {
        IxUiAlign::Fill
    } else if flags & SIZE_SHRINK_CENTER != 0 {
        IxUiAlign::Center
    } else if flags & SIZE_SHRINK_END != 0 {
        IxUiAlign::End
    } else {
        IxUiAlign::Start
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

pub(super) fn vec2(node: &NodeView<'_>, key: &str) -> [f64; 2] {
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

/// What a control's inline `theme_override_*` values give its box.
struct Overrides {
    /// Its own look.
    style: Option<IxUiStyle>,
    /// The picture a texture box draws.
    nine_patch: Option<IxUiNinePatch>,
    /// The resting style box's content margins (M21 21.77).
    padding: [f64; 4],
}

/// Inline `theme_override_*` values as the element's own look, the picture a texture box draws
/// and its content margins (a `TabContainer`'s tab items are its mapper's).
fn overrides(node: &NodeView<'_>, out: &mut MappedNode) -> Overrides {
    let mut style = IxUiStyle::default();
    let mut nine_patch = None;
    let mut padding = [0.0; 4];
    let mut fx = TextFx::theme();
    let container = node.ctx.is_a(node.type_name, "Container");
    let tabs = node.ctx.is_a(node.type_name, "TabContainer");
    for p in node.properties {
        let Some(item) = p.key.strip_prefix("theme_override_") else {
            continue;
        };
        if fx.read(item, &p.value) || (tabs && super::ui_widgets::is_tab_item(item)) {
            continue;
        }
        match item.split_once('/') {
            Some(("colors", "font_color")) => {
                if let GodotVariant::Color(c) = &p.value {
                    style.color = Some(linear(*c));
                }
            }
            Some(("font_sizes", "font_size")) => {
                style.font_size = crate::map::value::number(&p.value)
            }
            Some(("fonts", "font" | "normal_font")) => {
                style.font = font(node, out, &p.key).or(style.font.take());
            }
            Some(("styles", name)) if BOX_STYLES.contains(&name) => {
                let content = merge_box(node, &p.key, &mut style, &mut nine_patch, out);
                for (side, m) in padding.iter_mut().zip(content) {
                    *side = m.unwrap_or(*side);
                }
            }
            Some(("constants", _)) if container => {}
            _ => out.reject(
                C,
                &p.key,
                "this theme override has no inline engine style (a font, font colour, font size, \
                 text outline and shadow, line spacing, and the box's normal look map)",
            ),
        }
    }
    fx.apply(&mut style);
    Overrides {
        style: (style != IxUiStyle::default()).then_some(style),
        nine_patch,
        padding,
    }
}

/// The font file the resource property `key` names, its asset added (M21 21.77); another font
/// resource is reported.
pub(super) fn font(node: &NodeView<'_>, out: &mut MappedNode, key: &str) -> Option<IxId> {
    let found = match node.resource(key)? {
        Resolved::External { path, .. } => font_file(&path),
        Resolved::Internal { .. } => Err(EMBEDDED_FONT.to_owned()),
    };
    font_found(found, key, out)
}

/// Why an embedded font resource doesn't map.
const EMBEDDED_FONT: &str = "an embedded font resource (FontVariation, SystemFont) has no engine font; the theme's font draws";

/// A found font's id with its asset added, else the reason reported against `key`.
fn font_found(
    found: Result<(IxId, IxAsset), String>,
    key: &str,
    out: &mut MappedNode,
) -> Option<IxId> {
    match found {
        Ok((id, asset)) => {
            out.assets.push(asset);
            Some(id)
        }
        Err(why) => {
            out.reject(C, key, why);
            None
        }
    }
}

/// Godot's text outline and shadow (M21 21.40), from theme overrides or `LabelSettings`: an
/// `outline_size` is the stroke's full width centred on the glyph's edge, so the outline reaches
/// half of it out; a shadow draws only when its colour isn't fully transparent.
#[derive(Debug, Clone, PartialEq)]
struct TextFx {
    outline_size: f64,
    outline_color: [f64; 4],
    shadow_color: [f64; 4],
    shadow_offset: [f64; 2],
    shadow_outline: f64,
    line_spacing: Option<f64>,
}

impl TextFx {
    /// The theme's defaults (`outline_size` 0, black outline, transparent shadow at 1, 1).
    fn theme() -> Self {
        Self {
            outline_size: 0.0,
            outline_color: [0.0, 0.0, 0.0, 1.0],
            shadow_color: [0.0; 4],
            shadow_offset: [1.0, 1.0],
            shadow_outline: 1.0,
            line_spacing: None,
        }
    }

    /// `LabelSettings`' defaults (a white outline).
    fn label_settings() -> Self {
        Self {
            outline_color: [1.0; 4],
            ..Self::theme()
        }
    }

    /// Reads theme override `item` (`colors/font_outline_color`, ...); whether it was one.
    fn read(&mut self, item: &str, value: &GodotVariant) -> bool {
        let number = crate::map::value::number(value);
        let color = match value {
            GodotVariant::Color(c) => Some(linear(*c)),
            _ => None,
        };
        match (item, number, color) {
            ("constants/outline_size", Some(n), _) => self.outline_size = n,
            ("constants/shadow_offset_x", Some(n), _) => self.shadow_offset[0] = n,
            ("constants/shadow_offset_y", Some(n), _) => self.shadow_offset[1] = n,
            ("constants/shadow_outline_size", Some(n), _) => self.shadow_outline = n,
            ("constants/line_spacing", Some(n), _) => self.line_spacing = Some(n),
            ("colors/font_outline_color", _, Some(c)) => self.outline_color = c,
            ("colors/font_shadow_color", _, Some(c)) => self.shadow_color = c,
            _ => return false,
        }
        true
    }

    /// Reads `LabelSettings` property `key`; whether it was one.
    fn read_settings(&mut self, key: &str, value: &GodotVariant) -> bool {
        match (key, value) {
            ("outline_size" | "shadow_size", v) => {
                let Some(n) = crate::map::value::number(v) else {
                    return false;
                };
                match key {
                    "outline_size" => self.outline_size = n,
                    _ => self.shadow_outline = n,
                }
            }
            ("outline_color", GodotVariant::Color(c)) => self.outline_color = linear(*c),
            ("shadow_color", GodotVariant::Color(c)) => self.shadow_color = linear(*c),
            ("shadow_offset", GodotVariant::Vector2([x, y])) => self.shadow_offset = [*x, *y],
            ("line_spacing", v) => match crate::map::value::number(v) {
                Some(n) => self.line_spacing = Some(n),
                None => return false,
            },
            _ => return false,
        }
        true
    }

    /// Sets the style's outline and shadow when they draw, and its line spacing when set.
    fn apply(&self, style: &mut IxUiStyle) {
        style.line_spacing = self.line_spacing.or(style.line_spacing);
        if self.outline_size > 0.0 {
            style.text_outline = Some(IxTextOutline {
                width: self.outline_size / 2.0,
                color: self.outline_color,
            });
        }
        if self.shadow_color[3] > 0.0 {
            style.text_shadow = Some(IxTextShadow {
                offset: self.shadow_offset,
                color: self.shadow_color,
                outline: (self.shadow_outline / 2.0).max(0.0),
            });
        }
    }
}

/// Style boxes that are a control's resting look.
const BOX_STYLES: [&str; 3] = ["panel", "normal", "background"];

/// The style box `key` names over `style` (and `nine_patch` for a texture box), its unmapped
/// settings reported; its content margins.
pub(super) fn merge_box(
    node: &NodeView<'_>,
    key: &str,
    style: &mut IxUiStyle,
    nine_patch: &mut Option<IxUiNinePatch>,
    out: &mut MappedNode,
) -> [Option<f64>; 4] {
    let Some(r) = Res::of_node(node, key) else {
        out.reject(C, key, "the style box does not resolve");
        return [None; 4];
    };
    let b = stylebox(&r);
    for (k, why) in b.unmapped {
        let at = match k.is_empty() {
            true => key.to_owned(),
            false => format!("{key}/{k}"),
        };
        out.note(Severity::Dropped, C, key, &at, why);
    }
    overlay(style, &b.style);
    if let Some((patch, image)) = b.nine_patch {
        out.assets.push(image);
        *nine_patch = Some(patch);
    }
    b.content
}

/// Maps `Label`: its text.
pub(crate) struct Label;

impl NodeMapper for Label {
    fn name(&self) -> &'static str {
        "label"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let text = text(node, out, IxUiTextAlign::Start);
        label_settings(node, out);
        show(out, IxUiWidget::Text(text));
    }
}

/// Maps `RichTextLabel`: its BBCode as styled runs (plain text when `bbcode_enabled` is off).
pub(crate) struct RichTextLabel;

impl NodeMapper for RichTextLabel {
    fn name(&self) -> &'static str {
        "rich_text_label"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let mut text = text(node, out, IxUiTextAlign::Start);
        // Rich text wraps at words unless told otherwise (AUTOWRAP_WORD_SMART).
        text.wrap = int(node, out, C, "autowrap_mode", 3) != 0;
        if boolean(node, out, C, "bbcode_enabled", false) {
            rich(&mut text, out);
        }
        show(out, IxUiWidget::Text(text));
    }
}

/// Parses the label's BBCode into runs, reporting what doesn't map.
fn rich(text: &mut IxUiText, out: &mut MappedNode) {
    let parsed = bbcode::parse(&text.text);
    if parsed.centered {
        text.align = IxUiTextAlign::Center;
    }
    if parsed.partly_centered {
        out.note(
            Severity::Approximated,
            C,
            "text",
            "bbcode_center",
            "[center] covers part of the text; the engine centres the whole label",
        );
    }
    if !parsed.unmapped.is_empty() {
        let list: Vec<&str> = parsed.unmapped.iter().map(String::as_str).collect();
        out.note(
            Severity::Approximated,
            C,
            "text",
            "bbcode",
            format!(
                "BBCode [{}] has no engine text style; the text is kept unstyled",
                list.join("], [")
            ),
        );
    }
    if !parsed.effects.is_empty() {
        let list: Vec<&str> = parsed.effects.iter().map(String::as_str).collect();
        out.note(
            Severity::Approximated,
            C,
            "text",
            "bbcode_effects",
            format!(
                "BBCode [{}] became animated text effects with Godot's units converted ([wave] amp/10 px, angular freq/2π Hz; [shake] level/2 px; [rainbow] 100/freq px per hue cycle, speed Hz; [pulse] ease dropped)",
                list.join("], [")
            ),
        );
    }
    text.runs = parsed.runs;
}

/// A `LabelSettings` resource's font, font size, colour, outline and shadow as the element's
/// text style; its spacing is reported.
fn label_settings(node: &NodeView<'_>, out: &mut MappedNode) {
    if node.get("label_settings").is_none() {
        return;
    }
    let Some(r) = Res::of_node(node, "label_settings") else {
        out.reject(C, "label_settings", "the label settings do not resolve");
        return;
    };
    let size = r.get("font_size").and_then(crate::map::value::number);
    let color = match r.get("font_color") {
        Some(GodotVariant::Color(c)) => Some(linear(*c)),
        _ => None,
    };
    let mut fx = TextFx::label_settings();
    let mut font = None;
    for p in r.properties {
        if p.key == "font" {
            let found = r
                .external_path(&p.value)
                .map_or_else(|| Err(EMBEDDED_FONT.to_owned()), |path| font_file(&path));
            font = font_found(found, "label_settings/font", out);
            continue;
        }
        if matches!(p.key.as_str(), "font_size" | "font_color")
            || fx.read_settings(&p.key, &p.value)
        {
            continue;
        }
        let at = format!("label_settings/{}", p.key);
        out.note(
            Severity::Dropped,
            C,
            "label_settings",
            &at,
            "label settings' font, font size, colour, outline, shadow and line spacing map; this \
             setting has no engine text style",
        );
    }
    if let Some(e) = element(out) {
        let style = e.style.get_or_insert_with(IxUiStyle::default);
        style.font_size = size.or(style.font_size);
        style.color = color.or(style.color);
        style.font = font.or(style.font.take());
        fx.apply(style);
    }
}

/// Godot's `expand_mode`: KEEP_SIZE (the picture's size is the minimum) is the engine's;
/// the others are reported.
fn expand_mode(node: &NodeView<'_>, out: &mut MappedNode) {
    let mode = int(node, out, C, "expand_mode", 0);
    if mode != 0 {
        out.note(
            Severity::Approximated,
            C,
            "expand_mode",
            "expand_mode",
            format!(
                "expand mode {mode}: the engine measures a picture at its texture's size \
                 (KEEP_SIZE); the box's own size still stretches it"
            ),
        );
    }
}

/// A `Control`'s `scale`, `rotation` and `pivot_offset` as its render transform (M21 21.49;
/// Unreal's `FWidgetTransform` about a pivot): the box is laid out unscaled and drawn (and hit)
/// magnified and turned, as Godot draws it.
fn render(node: &NodeView<'_>, out: &mut MappedNode) -> Option<IxUiRender> {
    let scale = match node.get("scale") {
        Some(GodotVariant::Vector2(s)) if s.iter().all(|v| v.is_finite() && *v != 0.0) => *s,
        Some(_) => {
            out.reject(C, "scale", "a zero or non-finite scale draws nothing");
            [1.0; 2]
        }
        None => [1.0; 2],
    };
    let angle = float(node, out, C, "rotation", 0.0).to_degrees();
    if scale == [1.0; 2] && angle == 0.0 {
        return None;
    }
    Some(IxUiRender {
        scale,
        angle,
        pivot_offset: vec2(node, "pivot_offset"),
    })
}

/// A `CanvasItem` colour (`modulate`, `self_modulate`) other than white, linear.
fn modulate(node: &NodeView<'_>, key: &str) -> Option<[f64; 4]> {
    match node.get(key) {
        Some(GodotVariant::Color(c)) if *c != [1.0; 4] => Some(linear(*c)),
        _ => None,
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
        show(out, IxUiWidget::Button(text));
    }
}

/// `Control.layout_direction`'s right-to-left value.
const LAYOUT_RTL: i64 = 3;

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
    // Right-to-left text mirrors left and right alignment (M21 21.73).
    let rtl = int(node, out, C, "layout_direction", 0) == LAYOUT_RTL;
    IxUiText {
        text: node
            .get("text")
            .and_then(GodotVariant::as_str)
            .unwrap_or_default()
            .to_owned(),
        align: match (int(node, out, C, key, fallback), rtl) {
            (1, _) => IxUiTextAlign::Center,
            (2, false) | (0, true) => IxUiTextAlign::End,
            (3, _) => IxUiTextAlign::Justify,
            _ => IxUiTextAlign::Start,
        },
        valign: match int(node, out, C, "vertical_alignment", 0) {
            1 => IxUiTextVAlign::Center,
            2 => IxUiTextVAlign::Bottom,
            _ => IxUiTextVAlign::Top,
        },
        wrap: int(node, out, C, "autowrap_mode", 0) != 0,
        runs: Vec::new(),
    }
}

/// Maps `TextureRect`: a picture and how it fits.
pub(crate) struct TextureRect;

impl NodeMapper for TextureRect {
    fn name(&self) -> &'static str {
        "texture_rect"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let image = image(node, out, "texture");
        let mode = image_mode(node, out, 0);
        expand_mode(node, out);
        show(out, IxUiWidget::Image { image, mode });
    }
}

/// The image file the texture property `key` names, as an asset; a generated texture is
/// rejected.
pub(super) fn image(node: &NodeView<'_>, out: &mut MappedNode, key: &str) -> Option<IxId> {
    match node.resource(key)? {
        Resolved::External { path, .. } => {
            out.assets.push(file_asset(&path, IxAssetKind::Image));
            Some(file_id(&path))
        }
        Resolved::Internal { .. } => {
            out.reject(
                C,
                key,
                "generated textures (gradients, atlases) have no engine image",
            );
            None
        }
    }
}

/// `stretch_mode` (default `default`): Godot's stretch modes are the engine's image modes, in
/// order.
pub(super) fn image_mode(node: &NodeView<'_>, out: &mut MappedNode, default: i64) -> IxUiImageMode {
    match int(node, out, C, "stretch_mode", default) {
        1 => IxUiImageMode::Tile,
        2 => IxUiImageMode::Keep,
        3 => IxUiImageMode::KeepCentered,
        4 => IxUiImageMode::KeepAspect,
        5 => IxUiImageMode::KeepAspectCentered,
        6 => IxUiImageMode::KeepAspectCovered,
        _ => IxUiImageMode::Scale,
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
        let (value, min, max) = range(node, out);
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
        show(out, IxUiWidget::Progress { value, min, max });
    }
}

/// A `Range`'s value, min and max (Godot's defaults 0, 0 and 100), the value inside them.
pub(super) fn range(node: &NodeView<'_>, out: &mut MappedNode) -> (f64, f64, f64) {
    let min = float(node, out, C, "min_value", 0.0);
    let max = float(node, out, C, "max_value", 100.0);
    let value = float(node, out, C, "value", 0.0).clamp(min.min(max), max.max(min));
    (value, min, max)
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
        let margins = match is("MarginContainer") {
            true => MARGINS.map(|m| constant(m, 0.0)),
            false => [0.0; 4],
        };
        if let Some(e) = element(out) {
            e.layout = layout;
            // A margin container's margins add to its panel's content margins.
            for (side, m) in e.padding.iter_mut().zip(margins) {
                *side += m;
            }
        }
    }
}

/// `MarginContainer`'s constants, in `IxUiElement::padding` order.
const MARGINS: [&str; 4] = ["margin_left", "margin_top", "margin_right", "margin_bottom"];
