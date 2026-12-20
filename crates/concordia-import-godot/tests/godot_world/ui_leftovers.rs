//! M21 21.80: the UI leftovers of 21.77. Unset (−1) style-box content margins fall back to the
//! box's own (Godot's class reference: a `StyleBoxFlat`'s border widths, a `StyleBoxTexture`'s
//! texture margins); tab boxes' margins pad the tabs (`TabLook.padding`); `line_spacing` from
//! `LabelSettings`, a theme override and a theme maps to `UiStyle.line_spacing`; a shrink flag
//! along a box container's own axis maps without a report.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_ui::{Align, UiNode, UiStyle, UiTabs};

use crate::engine::*;
use crate::support::*;

const THEME: &str = r#"[gd_resource type="Theme" format=3]

[resource]
Label/constants/line_spacing = 7
"#;

const SCENE: &str = r#"[gd_scene format=3]

[ext_resource type="Texture2D" path="res://ui/tab.png" id="1_t"]
[ext_resource type="Theme" path="res://ui/leftovers_theme.tres" id="2_th"]

[sub_resource type="StyleBoxFlat" id="SB_bordered"]
bg_color = Color(0.1, 0.1, 0.1, 1)
border_width_left = 3
border_width_top = 3
border_width_right = 3
border_width_bottom = 3
content_margin_left = 9.0

[sub_resource type="StyleBoxTexture" id="SB_tab_on"]
texture = ExtResource("1_t")
texture_margin_left = 6.0
texture_margin_top = 4.0
texture_margin_right = 6.0
texture_margin_bottom = 4.0
content_margin_top = 2.0

[sub_resource type="StyleBoxEmpty" id="SB_tab_off"]

[sub_resource type="LabelSettings" id="LS_tight"]
line_spacing = -2.0

[node name="Root" type="Control"]
theme = ExtResource("2_th")

[node name="Panel" type="PanelContainer" parent="."]
theme_override_styles/panel = SubResource("SB_bordered")

[node name="Tabs" type="TabContainer" parent="."]
theme_override_styles/tab_selected = SubResource("SB_tab_on")
theme_override_styles/tab_unselected = SubResource("SB_tab_off")

[node name="Page" type="Control" parent="Tabs"]

[node name="Tight" type="Label" parent="."]
label_settings = SubResource("LS_tight")
text = "a
b"

[node name="Loose" type="Label" parent="."]
theme_override_constants/line_spacing = 12
text = "a
b"

[node name="Row" type="HBoxContainer" parent="."]

[node name="Centred" type="Control" parent="Row"]
custom_minimum_size = Vector2(20, 20)
size_flags_horizontal = 6
"#;

fn project() -> Project {
    let p = Project::new();
    p.bytes("ui/tab.png", b"\x89PNG fixture bytes");
    p.write("ui/leftovers_theme.tres", THEME);
    p.write("ui/leftovers.tscn", SCENE);
    p
}

fn ui<'s>(level: &'s IxScene, path: &str) -> &'s IxUiElement {
    match component(node(level, path), "Ui") {
        IxComponent::Ui(u) => u,
        _ => unreachable!(),
    }
}

fn entries<'d>(doc: &'d IxDocument, object: &str) -> Vec<&'d ReportEntry> {
    doc.report
        .entries
        .iter()
        .filter(|e| e.source_ref.object == object)
        .collect()
}

#[test]
fn unset_margins_tab_padding_line_spacing_and_main_axis_shrink_map() {
    let p = project();
    let doc = p.read();
    let level = scene(&doc, "ui/leftovers.tscn");

    // A flat box's unset margins are its border widths; the set one stays.
    assert_eq!(ui(level, "Panel").padding, [9.0, 3.0, 3.0, 3.0]);
    // Tab boxes: a texture box's unset margins are its texture margins; an empty box pads none.
    let IxUiWidget::Tabs { styles, .. } = &ui(level, "Tabs").widget else {
        panic!("{:?}", ui(level, "Tabs").widget);
    };
    assert_eq!(styles.selected.padding, Some([6.0, 2.0, 6.0, 4.0]));
    assert_eq!(styles.unselected.padding, Some([0.0; 4]));
    // Line spacing: label settings, a theme override, a theme constant.
    let spacing = |path: &str| ui(level, path).style.as_ref().and_then(|s| s.line_spacing);
    assert_eq!(spacing("Tight"), Some(-2.0));
    assert_eq!(spacing("Loose"), Some(12.0));
    assert_eq!(
        doc.ui_themes[0].classes["Label"].base.line_spacing,
        Some(7.0)
    );
    // Expand plus shrink-centre along the row: centred in its share, nothing reported.
    let IxUiPlacement::InFlow {
        expand_h, align_h, ..
    } = ui(level, "Row/Centred").placement
    else {
        panic!("{:?}", ui(level, "Row/Centred").placement);
    };
    assert!(expand_h);
    assert_eq!(align_h, IxUiAlign::Center);
    for path in ["Panel", "Tabs", "Tight", "Loose", "Row/Centred"] {
        let found = entries(&doc, path);
        assert!(found.is_empty(), "{path}: {found:#?}");
    }
    let themed = doc
        .report
        .entries
        .iter()
        .any(|e| e.feature.contains("line_spacing"));
    assert!(!themed, "{:#?}", doc.report.entries);

    // Lowered onto the engine's components.
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "leftovers");
    let loose = get::<UiStyle>(entity(&s, "Loose"), "UiStyle");
    assert_eq!(loose.line_spacing, Some(12.0));
    let tabs = get::<UiTabs>(entity(&s, "Tabs"), "UiTabs");
    let pad = tabs.styles.selected.padding.unwrap();
    assert_eq!(
        [pad.left, pad.top, pad.right, pad.bottom],
        [6.0, 2.0, 6.0, 4.0]
    );
    let centred = get::<UiNode>(entity(&s, "Centred"), "UiNode");
    assert_eq!(centred.align_h, Align::Center);
    assert!(centred.grow > 0.0);
}
