//! Godot looks in interchange terms: colours (sRGB → linear), `StyleBoxFlat`s → `IxUiStyle`, and
//! `StyleBoxTexture`s → nine-part pictures.

use concordia_interchange::{IxAsset, IxAssetKind, IxId, IxUiNinePatch, IxUiStyle};

use super::res::Res;
use crate::map::value::{file_asset, file_id, srgb_to_linear};
use crate::res_path::ResPath;
use crate::text::GodotVariant;

/// A style box's content margins, in `IxUiElement::padding` order (M21 21.77; Unreal's Border
/// padding). An unset (−1) margin takes the box's own (M21 21.80, Godot's class reference): a
/// `StyleBoxFlat`'s border width, a `StyleBoxTexture`'s texture margin, else 0.
const CONTENT_KEYS: [&str; 4] = [
    "content_margin_left",
    "content_margin_top",
    "content_margin_right",
    "content_margin_bottom",
];

/// A font file as a look's font and its asset (M21 21.77); `Err` says why it doesn't map.
pub(crate) fn font_file(path: &ResPath) -> Result<(IxId, IxAsset), String> {
    let none = std::collections::BTreeSet::new();
    match super::referenced::importable_kind(path, &none) {
        Some(IxAssetKind::Font) => Ok((file_id(path), file_asset(path, IxAssetKind::Font))),
        _ => Err(format!(
            "{path} is not a font file the engine imports (TTF, OTF); the theme's font draws"
        )),
    }
}

/// A Godot `Color` (nonlinear sRGB, linear alpha) as linear RGBA.
pub(crate) fn linear(c: [f64; 4]) -> [f64; 4] {
    [
        srgb_to_linear(c[0]),
        srgb_to_linear(c[1]),
        srgb_to_linear(c[2]),
        c[3],
    ]
}

/// `StyleBoxFlat` properties `stylebox` reads (`corner_detail` is the arc's segment count; the
/// engine draws exact arcs).
pub(crate) const FLAT_KEYS: [&str; 13] = [
    "bg_color",
    "draw_center",
    "border_color",
    "border_blend",
    "border_width_left",
    "border_width_top",
    "border_width_right",
    "border_width_bottom",
    "corner_radius_top_left",
    "corner_radius_top_right",
    "corner_radius_bottom_right",
    "corner_radius_bottom_left",
    "corner_detail",
];

/// `StyleBoxTexture` properties `stylebox` reads.
const TEXTURE_KEYS: [&str; 10] = [
    "texture",
    "texture_margin_left",
    "texture_margin_top",
    "texture_margin_right",
    "texture_margin_bottom",
    "region_rect",
    "modulate_color",
    "draw_center",
    "axis_stretch_horizontal",
    "axis_stretch_vertical",
];

/// What a style box gives a look, and what of it doesn't map.
pub(crate) struct StyleBox {
    /// The look.
    pub style: IxUiStyle,
    /// A `StyleBoxTexture`'s picture, with the image asset it needs.
    pub nine_patch: Option<(IxUiNinePatch, IxAsset)>,
    /// Properties (or the whole box, `""`) with no engine equivalent, with why.
    pub unmapped: Vec<(String, String)>,
    /// The content margins, `[left, top, right, bottom]` (`None` for a box with no engine look).
    pub content: [Option<f64>; 4],
}

/// A `StyleBoxFlat`, `StyleBoxTexture` or `StyleBoxEmpty` as a look.
pub(crate) fn stylebox(r: &Res<'_>) -> StyleBox {
    let mut unmapped = Vec::new();
    let mut nine_patch = None;
    let (style, known): (IxUiStyle, &[&str]) = match r.type_name {
        "StyleBoxEmpty" => (
            IxUiStyle {
                background: Some([0.0; 4]),
                ..IxUiStyle::default()
            },
            &[],
        ),
        "StyleBoxFlat" => (flat(r, &mut unmapped), &FLAT_KEYS),
        "StyleBoxTexture" => {
            match texture(r) {
                Ok(n) => nine_patch = Some(n),
                Err(why) => unmapped.push((String::new(), why)),
            }
            (IxUiStyle::default(), &TEXTURE_KEYS)
        }
        other => {
            unmapped.push((
                String::new(),
                format!("{other} has no engine look (flat and texture boxes map); the theme's look applies"),
            ));
            return StyleBox {
                style: IxUiStyle::default(),
                nine_patch: None,
                unmapped,
                content: [None; 4],
            };
        }
    };
    for p in r.properties {
        let key = p.key.as_str();
        if !known.contains(&key)
            && !CONTENT_KEYS.contains(&key)
            && !unmapped.iter().any(|(k, _)| *k == p.key)
        {
            unmapped.push((
                p.key.clone(),
                "a box's fill, border, corners and picture map; this setting has no engine style"
                    .to_owned(),
            ));
        }
    }
    StyleBox {
        style,
        nine_patch,
        unmapped,
        content: content_margins(r),
    }
}

/// A box's content margins, each unset (negative) one from the box's own margin on that side.
fn content_margins(r: &Res<'_>) -> [Option<f64>; 4] {
    let own = match r.type_name {
        "StyleBoxFlat" => "border_width",
        "StyleBoxTexture" => "texture_margin",
        _ => "",
    };
    let sides = ["left", "top", "right", "bottom"];
    std::array::from_fn(|i| {
        let set = r.float(CONTENT_KEYS[i], -1.0);
        Some(match (set >= 0.0, own.is_empty()) {
            (true, _) => set,
            (false, true) => 0.0,
            (false, false) => r.float(&format!("{own}_{}", sides[i]), 0.0).max(0.0),
        })
    })
}

/// Sets every field `from` sets (a style box's look over an element's or a theme state's).
pub(crate) fn overlay(into: &mut IxUiStyle, from: &IxUiStyle) {
    into.background = from.background.or(into.background);
    into.border_width = from.border_width.or(into.border_width);
    into.border_color = from.border_color.or(into.border_color);
    into.border_blend = from.border_blend.or(into.border_blend);
    into.radius = from.radius.or(into.radius);
    into.font_size = from.font_size.or(into.font_size);
    into.color = from.color.or(into.color);
    into.text_outline = from.text_outline.or(into.text_outline);
    into.text_shadow = from.text_shadow.or(into.text_shadow);
    into.font = from.font.clone().or(into.font.take());
    into.line_spacing = from.line_spacing.or(into.line_spacing);
}

fn flat(r: &Res<'_>, unmapped: &mut Vec<(String, String)>) -> IxUiStyle {
    let background = r
        .boolean("draw_center", true)
        .then(|| linear(r.color("bg_color", [0.6, 0.6, 0.6, 1.0])));
    let widths = ["left", "top", "right", "bottom"]
        .map(|side| r.float(&format!("border_width_{side}"), 0.0));
    let width = widths.iter().copied().fold(0.0, f64::max);
    if widths.iter().any(|w| *w != width) {
        unmapped.push((
            "border_width_left".to_owned(),
            format!("borders {widths:?} differ by side; the engine draws one width ({width})"),
        ));
    }
    let radius = ["top_left", "top_right", "bottom_right", "bottom_left"]
        .map(|corner| r.float(&format!("corner_radius_{corner}"), 0.0));
    let bordered = width > 0.0;
    IxUiStyle {
        background,
        border_width: bordered.then_some(width),
        border_color: bordered.then(|| linear(r.color("border_color", [0.8, 0.8, 0.8, 1.0]))),
        border_blend: (bordered && r.boolean("border_blend", false)).then_some(true),
        radius: radius.iter().any(|c| *c > 0.0).then_some(radius),
        ..IxUiStyle::default()
    }
}

/// A `StyleBoxTexture` as a nine-part picture of its image file.
fn texture(r: &Res<'_>) -> Result<(IxUiNinePatch, IxAsset), String> {
    let value = r.get("texture").ok_or("the texture box has no texture")?;
    let path = r
        .external_path(value)
        .ok_or("only an image file maps; a generated texture has no engine image")?;
    let margin = |side: &str| r.float(&format!("texture_margin_{side}"), 0.0).max(0.0);
    let region = match r.get("region_rect") {
        Some(GodotVariant::Rect2(rect)) if rect[2] > 0.0 && rect[3] > 0.0 => Some(*rect),
        _ => None,
    };
    let tile = |key: &str| r.int(key, 0) != 0;
    let patch = IxUiNinePatch {
        image: file_id(&path),
        region,
        margins: ["left", "top", "right", "bottom"].map(margin),
        tile_h: tile("axis_stretch_horizontal"),
        tile_v: tile("axis_stretch_vertical"),
        draw_center: r.boolean("draw_center", true),
        tint: linear(r.color("modulate_color", [1.0; 4])),
    };
    Ok((patch, file_asset(&path, IxAssetKind::Image)))
}
