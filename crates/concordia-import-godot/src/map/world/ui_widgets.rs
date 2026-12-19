//! The `Control`s M21 21.25 maps onto widgets the engine already has (Unreal's UMG has each):
//! `TextureProgressBar` (`UProgressBar` with fill images), `TextureButton` (`UButton` with brush
//! images), `NinePatchRect` (a box brush), `ScrollContainer` (`UScrollBox`), `TabContainer`
//! (`UWidgetSwitcher` under tabs) and a `Sprite2D` inside a UI tree (`UImage`). Godot's defaults
//! are from its class reference (4.x).

use concordia_interchange::{
    IxComponent, IxUiElement, IxUiFill, IxUiImageStates, IxUiLayout, IxUiNinePatch, IxUiPlacement,
    IxUiPointer, IxUiScrollBar, IxUiTabStyles, IxUiTextureProgress, IxUiWidget, Severity,
};

use super::style::linear;
use super::ui::{C, canvas_material, element, image, image_mode, merge_box, range, show, vec2};
use crate::map::mappers::{boolean, float, int};
use crate::map::registry::NodeMapper;
use crate::map::view::{MappedNode, NodeView};
use crate::text::GodotVariant;

/// `TextureButton.stretch_mode`'s default, `STRETCH_KEEP`.
const BUTTON_STRETCH: i64 = 2;
/// `ScrollContainer.ScrollMode`: disabled, auto, always show, never show, reserve.
const SCROLL_DISABLED: i64 = 0;
const SCROLL_ALWAYS: i64 = 2;
const SCROLL_NEVER_SHOW: i64 = 3;
const SCROLL_RESERVE: i64 = 4;

/// Maps `TextureProgressBar`: a bar of pictures.
pub(crate) struct TextureProgressBar;

impl NodeMapper for TextureProgressBar {
    fn name(&self) -> &'static str {
        "texture_progress_bar"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let (value, min, max) = range(node, out);
        let bar = IxUiTextureProgress {
            value,
            min,
            max,
            fill: fill(node, out),
            under: image(node, out, "texture_under"),
            progress: image(node, out, "texture_progress"),
            over: image(node, out, "texture_over"),
            tint: color(node, "tint_progress"),
            radial_start_deg: float(node, out, C, "radial_initial_angle", 0.0),
            radial_sweep_deg: float(node, out, C, "radial_fill_degrees", 360.0),
        };
        unmapped_bar_state(node, out);
        show(out, IxUiWidget::TextureProgress(bar));
    }
}

/// `fill_mode`: Godot's nine modes are the engine's, in order.
fn fill(node: &NodeView<'_>, out: &mut MappedNode) -> IxUiFill {
    match int(node, out, C, "fill_mode", 0) {
        1 => IxUiFill::RightToLeft,
        2 => IxUiFill::TopToBottom,
        3 => IxUiFill::BottomToTop,
        4 => IxUiFill::Clockwise,
        5 => IxUiFill::CounterClockwise,
        6 => IxUiFill::BilinearH,
        7 => IxUiFill::BilinearV,
        8 => IxUiFill::ClockwiseAndCounter,
        _ => IxUiFill::LeftToRight,
    }
}

/// A colour property (white when unset), linear.
fn color(node: &NodeView<'_>, key: &str) -> [f64; 4] {
    match node.get(key) {
        Some(GodotVariant::Color(c)) => linear(*c),
        _ => [1.0; 4],
    }
}

/// Reports a bar's state the engine's bar doesn't draw: tinted under and over pictures, a moved
/// radial centre and stretched pictures.
fn unmapped_bar_state(node: &NodeView<'_>, out: &mut MappedNode) {
    for key in ["tint_under", "tint_over"] {
        if color(node, key) != [1.0; 4] {
            let message = "the engine tints the progress picture only";
            out.note(Severity::Approximated, C, key, "progress_tint", message);
        }
    }
    if vec2(node, "radial_center_offset") != [0.0; 2] {
        let message = "the engine's radial fill turns about the box's centre";
        out.note(
            Severity::Approximated,
            C,
            "radial_center_offset",
            "radial_center",
            message,
        );
    }
    if boolean(node, out, C, "nine_patch_stretch", false) {
        let message = "the engine stretches the bar's pictures whole, not as nine parts";
        out.note(
            Severity::Approximated,
            C,
            "nine_patch_stretch",
            "nine_patch_stretch",
            message,
        );
    }
}

/// Maps `TextureButton`: a pressable picture (its resting texture).
pub(crate) struct TextureButton;

impl NodeMapper for TextureButton {
    fn name(&self) -> &'static str {
        "texture_button"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let image = image(node, out, "texture_normal");
        let mode = image_mode(node, out, BUTTON_STRETCH);
        // Each state's picture (M21 21.77; Unreal's `FButtonStyle` brushes).
        let states = IxUiImageStates {
            hovered: super::ui::image(node, out, "texture_hover"),
            pressed: super::ui::image(node, out, "texture_pressed"),
            disabled: super::ui::image(node, out, "texture_disabled"),
            focused: super::ui::image(node, out, "texture_focused"),
        };
        if states.focused.is_some() {
            let message = "the focused picture replaces the state's picture (Godot draws it over)";
            out.note(
                Severity::Approximated,
                C,
                "texture_focused",
                "button_state_texture",
                message,
            );
        }
        if node.get("texture_click_mask").is_some() {
            let message = "the whole box takes clicks; the click mask is not applied";
            out.note(
                Severity::Approximated,
                C,
                "texture_click_mask",
                "click_mask",
                message,
            );
        }
        show(
            out,
            IxUiWidget::ImageButton {
                image,
                mode,
                states,
            },
        );
    }
}

/// Maps `NinePatchRect`: a picture cut into nine parts.
pub(crate) struct NinePatchRect;

impl NodeMapper for NinePatchRect {
    fn name(&self) -> &'static str {
        "nine_patch_rect"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let Some(image) = image(node, out, "texture") else {
            return;
        };
        let margin = |side: &str, out: &mut MappedNode| {
            float(node, out, C, &format!("patch_margin_{side}"), 0.0).max(0.0)
        };
        let patch = IxUiNinePatch {
            image,
            region: match node.get("region_rect") {
                Some(GodotVariant::Rect2(r)) if r[2] > 0.0 && r[3] > 0.0 => Some(*r),
                _ => None,
            },
            margins: [
                margin("left", out),
                margin("top", out),
                margin("right", out),
                margin("bottom", out),
            ],
            tile_h: tiles(node, out, "axis_stretch_horizontal"),
            tile_v: tiles(node, out, "axis_stretch_vertical"),
            draw_center: boolean(node, out, C, "draw_center", true),
            tint: color(node, "self_modulate"),
        };
        show(out, IxUiWidget::NinePatch(patch));
    }
}

/// An `AxisStretchMode` (stretch, tile, tile fit) as tiling; tile fit is reported.
fn tiles(node: &NodeView<'_>, out: &mut MappedNode, key: &str) -> bool {
    let mode = int(node, out, C, key, 0);
    if mode == 2 {
        let message = "tile fit stretches the tiles to whole repeats; the engine tiles at size";
        out.note(Severity::Approximated, C, key, "axis_stretch", message);
    }
    mode != 0
}

/// Maps `ScrollContainer`: its children scroll inside its box.
pub(crate) struct ScrollContainer;

impl NodeMapper for ScrollContainer {
    fn name(&self) -> &'static str {
        "scroll_container"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let widget = IxUiWidget::Scroll {
            horizontal: scroll_bar(node, out, "horizontal_scroll_mode"),
            vertical: scroll_bar(node, out, "vertical_scroll_mode"),
            offset: [
                float(node, out, C, "scroll_horizontal", 0.0).max(0.0),
                float(node, out, C, "scroll_vertical", 0.0).max(0.0),
            ],
        };
        if let Some(e) = element(out) {
            e.clip = true;
        }
        show(out, widget);
    }
}

/// A `ScrollMode` (default auto) as the engine's bar; hidden-but-scrolling and reserved bars are
/// reported.
fn scroll_bar(node: &NodeView<'_>, out: &mut MappedNode, key: &str) -> IxUiScrollBar {
    match int(node, out, C, key, 1) {
        SCROLL_DISABLED => IxUiScrollBar::Never,
        SCROLL_ALWAYS => IxUiScrollBar::Always,
        mode @ (SCROLL_NEVER_SHOW | SCROLL_RESERVE) => {
            let message = match mode {
                SCROLL_NEVER_SHOW => "a hidden bar that still scrolls shows when content overflows",
                _ => "a reserved bar shows always",
            };
            out.note(Severity::Approximated, C, key, "scroll_mode", message);
            match mode {
                SCROLL_NEVER_SHOW => IxUiScrollBar::Auto,
                _ => IxUiScrollBar::Always,
            }
        }
        _ => IxUiScrollBar::Auto,
    }
}

/// Maps `TabContainer`: its `Control` children are the pages, titled by their names.
pub(crate) struct TabContainer;

impl NodeMapper for TabContainer {
    fn name(&self) -> &'static str {
        "tab_container"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let titles = pages(node);
        let last = titles.len().saturating_sub(1) as i64;
        let selected = int(node, out, C, "current_tab", 0).clamp(0, last) as u32;
        if !boolean(node, out, C, "tabs_visible", true) {
            let message = "the engine always draws the tab row";
            out.note(
                Severity::Approximated,
                C,
                "tabs_visible",
                "tabs_visible",
                message,
            );
        }
        let styles = tab_styles(node, out);
        if let Some(e) = element(out) {
            e.layout = IxUiLayout::Stack;
        }
        show(
            out,
            IxUiWidget::Tabs {
                selected,
                titles,
                styles,
            },
        );
    }
}

/// Whether theme override `item` styles a `TabContainer`'s tab titles.
pub(super) fn is_tab_item(item: &str) -> bool {
    item.starts_with("styles/tab_")
        || matches!(
            item,
            "colors/font_selected_color"
                | "colors/font_unselected_color"
                | "colors/font_hovered_color"
                | "colors/font_disabled_color"
        )
}

/// The tab titles' looks (M21 21.77; CommonUI's tab button style): the `tab_selected`,
/// `tab_unselected` and `tab_hovered` boxes and font colours; the disabled and focus looks and
/// the boxes' content margins (the engine's tab padding is fixed) are reported.
fn tab_styles(node: &NodeView<'_>, out: &mut MappedNode) -> IxUiTabStyles {
    let mut styles = IxUiTabStyles::default();
    let mut padded = false;
    for p in node.properties {
        let Some(item) = p.key.strip_prefix("theme_override_") else {
            continue;
        };
        if !is_tab_item(item) {
            continue;
        }
        let look = match item {
            "styles/tab_selected" | "colors/font_selected_color" => &mut styles.selected,
            "styles/tab_unselected" | "colors/font_unselected_color" => &mut styles.unselected,
            "styles/tab_hovered" | "colors/font_hovered_color" => &mut styles.hovered,
            _ => {
                let why = "the engine's tabs have selected, unselected and hovered looks";
                out.reject(C, &p.key, why);
                continue;
            }
        };
        match &p.value {
            GodotVariant::Color(c) => look.style.color = Some(linear(*c)),
            _ => {
                let content = merge_box(node, &p.key, &mut look.style, &mut look.image, out);
                padded |= content.iter().any(Option::is_some) || look.image.is_some();
            }
        }
    }
    if padded {
        out.note(
            Severity::Approximated,
            C,
            "theme_override_styles",
            "tab_padding",
            "the engine pads tab titles by a fixed amount; the tab boxes' content and texture \
             margins don't size them",
        );
    }
    styles
}

/// The names of `node`'s `Control` children, in order (Godot titles tabs by them).
fn pages(node: &NodeView<'_>) -> Vec<String> {
    let prefix = match node.path {
        "." => String::new(),
        p => format!("{p}/"),
    };
    node.scene
        .iter()
        .filter(|n| {
            n.path
                .strip_prefix(&prefix)
                .is_some_and(|rest| !rest.is_empty() && rest != "." && !rest.contains('/'))
        })
        .filter(|n| {
            n.type_name
                .as_deref()
                .is_some_and(|t| node.ctx.is_a(t, "Control"))
        })
        .map(|n| n.name.clone())
        .collect()
}

/// Maps `OptionButton` (M21 21.58; Unreal's `UComboBoxString`): its items' texts and icons
/// (`popup/item_<n>/text`, `popup/item_<n>/icon`) and the selection.
pub(crate) struct OptionButton;

impl NodeMapper for OptionButton {
    fn name(&self) -> &'static str {
        "option_button"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let count = int(node, out, C, "item_count", 0).clamp(0, MAX_ITEMS) as usize;
        let mut options = Vec::with_capacity(count);
        let mut icons = Vec::with_capacity(count);
        for i in 0..count {
            let text = node
                .get(&format!("popup/item_{i}/text"))
                .and_then(GodotVariant::as_str)
                .unwrap_or_default();
            options.push(text.to_owned());
            let key = format!("popup/item_{i}/icon");
            icons.push(node.get(&key).and_then(|_| image(node, out, &key)));
        }
        while icons.last().is_some_and(Option::is_none) {
            icons.pop();
        }
        let selected = u32::try_from(int(node, out, C, "selected", -1))
            .ok()
            .filter(|&i| (i as usize) < options.len());
        show(
            out,
            IxUiWidget::Dropdown {
                options,
                selected,
                icons,
            },
        );
    }
}

/// The most `OptionButton` items read.
const MAX_ITEMS: i64 = 256;

/// Maps `SpinBox` (M21 21.58; Unreal's `SSpinBox` with a unit display): its range, step, value
/// and display prefix and suffix.
pub(crate) struct SpinBox;

impl NodeMapper for SpinBox {
    fn name(&self) -> &'static str {
        "spin_box"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let (value, min, max) = range(node, out);
        let step = float(node, out, C, "step", 1.0);
        let affix = |key: &str| {
            node.get(key)
                .and_then(GodotVariant::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let (prefix, suffix) = (affix("prefix"), affix("suffix"));
        show(
            out,
            IxUiWidget::SpinBox {
                value,
                min,
                max,
                step,
                prefix,
                suffix,
            },
        );
    }
}

/// Maps a `Sprite2D` whose parent is a `Control`: a picture box at its position and size (an
/// anchored element). One outside a UI tree has no engine equivalent and is reported.
pub(crate) struct Sprite2dInUi;

impl NodeMapper for Sprite2dInUi {
    fn name(&self) -> &'static str {
        "sprite2d"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        if !node
            .parent_type
            .is_some_and(|t| node.ctx.is_a(t, "Control"))
        {
            let message = "a 2D sprite outside a UI tree has no engine equivalent";
            out.note(Severity::Dropped, C, "texture", "sprite2d", message);
            return;
        }
        let Some((image, pixels)) = crate::map::mappers::sprite_texture(node, out) else {
            return;
        };
        let (region, size) = crate::map::mappers::sprite_frame(node, out, pixels);
        if region != [0.0, 0.0, 1.0, 1.0] {
            let message = "a UI picture shows its whole texture; the region or frame is not cut";
            out.note(
                Severity::Approximated,
                C,
                "region_rect",
                "sprite_region",
                message,
            );
        }
        unmapped_sprite_state(node, out);
        let element = IxUiElement {
            root: false,
            placement: sprite_box(node, out, size),
            layout: IxUiLayout::Free,
            padding: [0.0; 4],
            visible: boolean(node, out, C, "visible", true),
            clip: false,
            pointer: IxUiPointer::Ignore,
            z: int(node, out, C, "z_index", 0).clamp(-4096, 4096) as i32,
            widget: IxUiWidget::Image {
                image: Some(image),
                mode: concordia_interchange::IxUiImageMode::Scale,
            },
            style: None,
            theme: None,
            class: node.type_name.to_owned(),
            render: None,
            modulate: None,
            self_modulate: None,
            focus: None,
            material: canvas_material(node, out),
        };
        out.components.push(IxComponent::Ui(element));
    }
}

/// The sprite's box from its parent's top-left: `position` plus the scaled `offset`, centred on
/// the position when `centered` (the default).
fn sprite_box(node: &NodeView<'_>, out: &mut MappedNode, size: [f64; 2]) -> IxUiPlacement {
    let position = vec2(node, "position");
    let offset = vec2(node, "offset");
    let scale = match node.get("scale") {
        Some(GodotVariant::Vector2(s)) => s.map(f64::abs),
        _ => [1.0; 2],
    };
    let centered = boolean(node, out, C, "centered", true);
    let corner = |axis: usize| {
        let shift = if centered { size[axis] / 2.0 } else { 0.0 };
        position[axis] + scale[axis] * (offset[axis] - shift)
    };
    let (x, y) = (corner(0), corner(1));
    IxUiPlacement::Anchored {
        anchors: [0.0; 4],
        offsets: [x, y, x + size[0] * scale[0], y + size[1] * scale[1]],
        grow_h: concordia_interchange::IxUiGrow::End,
        grow_v: concordia_interchange::IxUiGrow::End,
    }
}

/// Reports sprite state a UI picture doesn't draw: rotation, flips, a negative scale and tints.
fn unmapped_sprite_state(node: &NodeView<'_>, out: &mut MappedNode) {
    let checks: [(&str, bool, &str); 5] = [
        (
            "rotation",
            float(node, out, C, "rotation", 0.0) != 0.0,
            "UI pictures are not rotated",
        ),
        (
            "flip_h",
            boolean(node, out, C, "flip_h", false),
            "the picture is not mirrored",
        ),
        (
            "flip_v",
            boolean(node, out, C, "flip_v", false),
            "the picture is not mirrored",
        ),
        (
            "scale",
            matches!(node.get("scale"), Some(GodotVariant::Vector2(s)) if s.iter().any(|v| *v < 0.0)),
            "a negative scale is drawn unmirrored",
        ),
        (
            "modulate",
            color(node, "modulate") != [1.0; 4] || color(node, "self_modulate") != [1.0; 4],
            "the picture is drawn untinted",
        ),
    ];
    for (key, set, message) in checks {
        if set {
            out.note(Severity::Approximated, C, key, "sprite2d", message);
        }
    }
}
