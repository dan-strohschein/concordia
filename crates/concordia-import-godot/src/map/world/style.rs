//! Godot looks in interchange terms: colours (sRGB → linear) and `StyleBox`es → `IxUiStyle`.

use concordia_interchange::IxUiStyle;

use super::res::Res;
use crate::map::value::srgb_to_linear;

/// A Godot `Color` (nonlinear sRGB, linear alpha) as linear RGBA.
pub(crate) fn linear(c: [f64; 4]) -> [f64; 4] {
    [
        srgb_to_linear(c[0]),
        srgb_to_linear(c[1]),
        srgb_to_linear(c[2]),
        c[3],
    ]
}

/// `StyleBoxFlat` properties `stylebox` reads.
pub(crate) const FLAT_KEYS: [&str; 11] = [
    "bg_color",
    "draw_center",
    "border_color",
    "border_width_left",
    "border_width_top",
    "border_width_right",
    "border_width_bottom",
    "corner_radius_top_left",
    "corner_radius_top_right",
    "corner_radius_bottom_right",
    "corner_radius_bottom_left",
];

/// What a style box gives a look, and what of it doesn't map.
pub(crate) struct StyleBox {
    /// The look.
    pub style: IxUiStyle,
    /// Properties (or the whole box, `""`) with no engine equivalent, with why.
    pub unmapped: Vec<(String, String)>,
}

/// A `StyleBoxFlat` (or `StyleBoxEmpty`) as a look.
pub(crate) fn stylebox(r: &Res<'_>) -> StyleBox {
    let mut unmapped = Vec::new();
    let style = match r.type_name {
        "StyleBoxEmpty" => IxUiStyle {
            background: Some([0.0; 4]),
            ..IxUiStyle::default()
        },
        "StyleBoxFlat" => flat(r, &mut unmapped),
        other => {
            unmapped.push((
                String::new(),
                format!("{other} has no engine look (flat boxes only); the theme's look applies"),
            ));
            return StyleBox {
                style: IxUiStyle::default(),
                unmapped,
            };
        }
    };
    for p in r.properties {
        let known = FLAT_KEYS.contains(&p.key.as_str());
        if !known && !unmapped.iter().any(|(k, _)| *k == p.key) {
            unmapped.push((
                p.key.clone(),
                "a flat box's fill, border and corners map; this setting has no engine style"
                    .to_owned(),
            ));
        }
    }
    StyleBox { style, unmapped }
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
    IxUiStyle {
        background,
        border_width: (width > 0.0).then_some(width),
        border_color: (width > 0.0).then(|| linear(r.color("border_color", [0.8, 0.8, 0.8, 1.0]))),
        radius: radius.iter().any(|c| *c > 0.0).then_some(radius),
        ..IxUiStyle::default()
    }
}
