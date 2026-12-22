//! M21 21.77: UI fidelity, end to end. Fonts (theme overrides, `LabelSettings`, themes), a
//! control's rotation, style-box content margins, shrink alignment in a slot, a texture button's
//! state pictures, per-state tab looks and a subtract-blended `CanvasItemMaterial` map onto the
//! engine's `UiStyle.font`, `UiNode.render`, `UiNode.padding`, `UiNode.align_*`,
//! `UiImage.states`, `UiTabs.styles` and a black `self_modulate`.

use concordia_assets::AssetRef;
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_ui::{Align, Length, UiImage, UiNode, UiStyle, UiTabs};

use crate::engine::*;
use crate::support::*;

const THEME: &str = r#"[gd_resource type="Theme" format=3]

[ext_resource type="FontFile" path="res://fonts/display.ttf" id="1_f"]

[resource]
default_font = ExtResource("1_f")
Label/font_sizes/font_size = 18
Button/fonts/font = ExtResource("1_f")
"#;

const SCENE: &str = r#"[gd_scene format=3]

[ext_resource type="FontFile" path="res://fonts/display.ttf" id="1_f"]
[ext_resource type="Texture2D" path="res://ui/rest.png" id="2_r"]
[ext_resource type="Texture2D" path="res://ui/hover.png" id="3_h"]
[ext_resource type="Texture2D" path="res://ui/tab_on.png" id="4_t"]
[ext_resource type="Theme" path="res://ui/hud_theme.tres" id="5_th"]

[sub_resource type="LabelSettings" id="LS_a"]
font = ExtResource("1_f")
font_size = 20
line_spacing = 2.0

[sub_resource type="StyleBoxFlat" id="SB_panel"]
bg_color = Color(0.1, 0.1, 0.1, 1)
content_margin_left = 12.0
content_margin_top = 8.0
content_margin_right = 12.0
content_margin_bottom = 8.0

[sub_resource type="StyleBoxTexture" id="SB_tab"]
texture = ExtResource("4_t")
texture_margin_left = 10.0

[sub_resource type="StyleBoxFlat" id="SB_off"]
bg_color = Color(0.2, 0.2, 0.2, 1)

[sub_resource type="CanvasItemMaterial" id="CIM_sub"]
blend_mode = 2
light_mode = 1

[node name="Hud" type="Control"]
theme = ExtResource("5_th")

[node name="Title" type="Label" parent="."]
theme_override_fonts/font = ExtResource("1_f")
text = "Skills"

[node name="Xp" type="Label" parent="."]
label_settings = SubResource("LS_a")
text = "10"

[node name="Info" type="RichTextLabel" parent="."]
theme_override_fonts/normal_font = ExtResource("1_f")
theme_override_fonts/bold_font = ExtResource("1_f")
text = "hi"

[node name="Badge" type="TextureRect" parent="."]
offset_left = 59.0
offset_top = 102.0
offset_right = 99.0
offset_bottom = 146.0
rotation = 1.5707964
pivot_offset = Vector2(20, 22)
texture = ExtResource("2_r")

[node name="Level" type="Label" parent="Badge"]
rotation = 3.1415927
text = "01"

[node name="Tooltip" type="PanelContainer" parent="."]
theme_override_styles/panel = SubResource("SB_panel")

[node name="Slot" type="PanelContainer" parent="."]
material = SubResource("CIM_sub")
custom_minimum_size = Vector2(60, 60)

[node name="Margin" type="MarginContainer" parent="Slot"]
custom_minimum_size = Vector2(54, 54)
size_flags_horizontal = 4
size_flags_vertical = 8

[node name="Close" type="TextureButton" parent="."]
texture_normal = ExtResource("2_r")
texture_hover = ExtResource("3_h")

[node name="Tabs" type="TabContainer" parent="."]
theme_override_colors/font_selected_color = Color(1, 0, 0, 1)
theme_override_colors/font_unselected_color = Color(0, 1, 0, 1)
theme_override_colors/font_hovered_color = Color(0, 0, 1, 1)
theme_override_fonts/font = ExtResource("1_f")
theme_override_styles/tab_selected = SubResource("SB_tab")
theme_override_styles/tab_unselected = SubResource("SB_off")

[node name="One" type="Control" parent="Tabs"]
"#;

const FONT: &str = "godot:res://fonts/display.ttf";

fn project() -> Project {
    let p = Project::new();
    p.bytes("fonts/display.ttf", b"\0\x01\0\0 fixture font bytes");
    for png in ["rest", "hover", "tab_on"] {
        p.bytes(&format!("ui/{png}.png"), b"\x89PNG fixture bytes");
    }
    p.write("ui/hud_theme.tres", THEME);
    p.write("ui/hud.tscn", SCENE);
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

fn font_of(level: &IxScene, path: &str) -> Option<String> {
    ui(level, path)
        .style
        .as_ref()
        .and_then(|s| s.font.as_ref())
        .map(|f| f.as_str().to_owned())
}

#[test]
fn ui_fonts_rotation_padding_alignment_states_tabs_and_blends_map() {
    let p = project();
    let doc = p.read();
    let level = scene(&doc, "ui/hud.tscn");
    let font = Some(FONT.to_owned());

    // Fonts: theme overrides, a rich label's normal font and label settings; bold is reported.
    assert_eq!(font_of(level, "Title"), font);
    assert_eq!(font_of(level, "Info"), font);
    assert_eq!(font_of(level, "Xp"), font);
    assert_eq!(
        ui(level, "Xp").style.as_ref().unwrap().font_size,
        Some(20.0)
    );
    assert!(
        doc.assets
            .iter()
            .any(|a| a.id.as_str() == FONT && a.kind == IxAssetKind::Font)
    );
    let info = entries(&doc, "Info");
    assert!(
        info.iter()
            .any(|e| e.feature == "theme_override_fonts/bold_font"),
        "{info:#?}"
    );
    assert!(
        !info.iter().any(|e| e.feature.ends_with("normal_font")),
        "{info:#?}"
    );
    // Line spacing maps since 21.80.
    let xp = entries(&doc, "Xp");
    assert!(xp.is_empty(), "{xp:#?}");
    assert_eq!(
        ui(level, "Xp").style.as_ref().unwrap().line_spacing,
        Some(2.0)
    );
    let theme = &doc.ui_themes[0];
    assert_eq!(
        theme.classes["Button"].base.font.as_ref().unwrap().as_str(),
        FONT
    );
    assert_eq!(
        theme.classes["Label"].base.font.as_ref().unwrap().as_str(),
        FONT
    );

    // Rotation: radians to clockwise degrees about the pivot; nothing left over.
    let badge = ui(level, "Badge").render.unwrap();
    assert!((badge.angle - 90.0).abs() < 1e-4, "{badge:?}");
    assert_eq!(badge.pivot_offset, [20.0, 22.0]);
    assert!((ui(level, "Badge/Level").render.unwrap().angle - 180.0).abs() < 1e-4);
    for path in ["Badge", "Badge/Level"] {
        let leftover = node(level, path)
            .components
            .iter()
            .any(|c| matches!(c, IxComponent::Unknown { .. }));
        assert!(!leftover, "{path}: {:#?}", node(level, path).components);
    }

    // Content margins pad the panel; shrink flags place the child in its slot.
    assert_eq!(ui(level, "Tooltip").padding, [12.0, 8.0, 12.0, 8.0]);
    let IxUiPlacement::InFlow {
        align_h, align_v, ..
    } = ui(level, "Slot/Margin").placement
    else {
        panic!("{:?}", ui(level, "Slot/Margin").placement);
    };
    assert_eq!((align_h, align_v), (IxUiAlign::Center, IxUiAlign::End));
    assert!(
        entries(&doc, "Slot/Margin").is_empty(),
        "{:#?}",
        entries(&doc, "Slot/Margin")
    );
    assert!(
        entries(&doc, "Tooltip").is_empty(),
        "{:#?}",
        entries(&doc, "Tooltip")
    );

    // The texture button's hover picture.
    let IxUiWidget::ImageButton { states, .. } = &ui(level, "Close").widget else {
        panic!("{:?}", ui(level, "Close").widget);
    };
    assert_eq!(
        states.hovered.as_ref().unwrap().as_str(),
        "godot:res://ui/hover.png"
    );
    assert!(
        entries(&doc, "Close").is_empty(),
        "{:#?}",
        entries(&doc, "Close")
    );

    // Per-state tab looks, padded by their boxes' content margins (21.80): the texture box's
    // unset margins are its texture margins, the flat box's its (zero) borders.
    let IxUiWidget::Tabs { styles, .. } = &ui(level, "Tabs").widget else {
        panic!("{:?}", ui(level, "Tabs").widget);
    };
    assert!(styles.selected.image.is_some());
    assert_eq!(styles.selected.style.color, Some([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(styles.unselected.style.color, Some([0.0, 1.0, 0.0, 1.0]));
    assert_eq!(styles.hovered.style.color, Some([0.0, 0.0, 1.0, 1.0]));
    assert!(styles.unselected.style.background.is_some());
    assert_eq!(font_of(level, "Tabs"), font);
    assert_eq!(styles.selected.padding, Some([10.0, 0.0, 0.0, 0.0]));
    assert_eq!(styles.unselected.padding, Some([0.0; 4]));
    let tabs = entries(&doc, "Tabs");
    assert!(tabs.is_empty(), "{tabs:#?}");

    // Subtract blend (M21 21.93): the box's own blend subtracts its colour (dst − c·a); no tint,
    // no material.
    let slot = ui(level, "Slot");
    assert_eq!(slot.blend, IxUiBlend::Subtract);
    assert_eq!(slot.self_modulate, None);
    assert_eq!(slot.material, None);
    let blend: Vec<_> = entries(&doc, "Slot")
        .into_iter()
        .filter(|e| e.feature == "ui_material")
        .collect();
    assert_eq!(blend.len(), 1, "{blend:#?}");
    // Approximated: the engine subtracts in linear colour, Godot's non-HDR canvas in sRGB.
    assert_eq!(blend[0].severity, Severity::Approximated);
    assert_eq!(blend[0].source_ref.property_path, "material");
    assert!(
        blend[0].message.contains("dst − c·a"),
        "{}",
        blend[0].message
    );

    // Lowered: every piece reaches the engine's components.
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "hud");
    let style = get::<UiStyle>(entity(&s, "Title"), "UiStyle");
    assert!(
        matches!(style.font, Some(AssetRef::Asset { .. })),
        "{style:?}"
    );
    let badge = get::<UiNode>(entity(&s, "Badge"), "UiNode");
    assert!((badge.render.angle - 90.0).abs() < 1e-4);
    assert_eq!(badge.render.pivot_offset, [20.0, 22.0]);
    let margin = get::<UiNode>(entity(&s, "Margin"), "UiNode");
    assert_eq!(
        (margin.align_h, margin.align_v),
        (Align::Center, Align::End)
    );
    let tooltip = get::<UiNode>(entity(&s, "Tooltip"), "UiNode");
    assert_eq!(
        [
            tooltip.padding.left,
            tooltip.padding.top,
            tooltip.padding.right,
            tooltip.padding.bottom
        ],
        [12.0, 8.0, 12.0, 8.0]
    );
    let close = get::<UiImage>(entity(&s, "Close"), "UiImage");
    assert!(close.states.hovered.is_some() && close.states.pressed.is_none());
    let tabs = get::<UiTabs>(entity(&s, "Tabs"), "UiTabs");
    assert!(tabs.styles.selected.image.is_some());
    assert_eq!(tabs.styles.hovered.style.color, Some([0.0, 0.0, 1.0, 1.0]));
    // M21 21.93: the slot subtracts, and keeps its 60 × 60 custom minimum though anchored.
    let slot = get::<UiNode>(entity(&s, "Slot"), "UiNode");
    assert_eq!(slot.blend, concordia_ui::UiBlend::Subtract);
    assert_eq!(slot.self_modulate, [1.0; 4]);
    assert_eq!(
        (slot.min_width, slot.min_height),
        (Length::Px(60.0), Length::Px(60.0))
    );
}

const MINIMUMS: &str = r#"[gd_scene format=3]

[ext_resource type="Texture2D" path="res://ui/rest.png" id="1_r"]

[sub_resource type="CanvasItemMaterial" id="CIM_add"]
blend_mode = 1

[sub_resource type="CanvasItemMaterial" id="CIM_mul"]
blend_mode = 3

[node name="Bar" type="Control"]

[node name="Xp" type="Label" parent="."]
custom_minimum_size = Vector2(100, 35)
offset_right = 40.0
offset_bottom = 20.0
text = "1"

[node name="Ignore" type="TextureRect" parent="."]
texture = ExtResource("1_r")
expand_mode = 1

[node name="FitW" type="TextureRect" parent="."]
texture = ExtResource("1_r")
expand_mode = 2

[node name="FitWP" type="TextureRect" parent="."]
texture = ExtResource("1_r")
expand_mode = 3

[node name="FitH" type="TextureRect" parent="."]
texture = ExtResource("1_r")
expand_mode = 4

[node name="FitHP" type="TextureRect" parent="."]
texture = ExtResource("1_r")
expand_mode = 5

[node name="Glow" type="ColorRect" parent="."]
material = SubResource("CIM_add")

[node name="Tint" type="ColorRect" parent="."]
material = SubResource("CIM_mul")
"#;

/// M21 21.93: an anchored box's `custom_minimum_size` is carried (and lowered to the node's
/// minimum, Info), each `expand_mode` is the picture's expand, an add blend is the box's add and
/// a multiply one still draws as a mix (Approximated).
#[test]
fn anchored_minimums_expand_modes_and_add_blends_map() {
    let p = project();
    p.write("ui/bar.tscn", MINIMUMS);
    let doc = p.read();
    let level = scene(&doc, "ui/bar.tscn");
    let xp = ui(level, "Xp");
    let IxUiPlacement::Anchored { min_size, .. } = xp.placement else {
        panic!("{:?}", xp.placement)
    };
    assert_eq!(min_size, [100.0, 35.0]);
    let notes = entries(&doc, "Xp");
    let min = notes
        .iter()
        .find(|e| e.feature == "custom_minimum_size")
        .expect("noted");
    assert_eq!(min.severity, Severity::Info);
    for (path, want) in [
        ("Ignore", IxUiImageExpand::Ignore),
        ("FitW", IxUiImageExpand::FitWidth),
        ("FitWP", IxUiImageExpand::FitWidthProportional),
        ("FitH", IxUiImageExpand::FitHeight),
        ("FitHP", IxUiImageExpand::FitHeightProportional),
    ] {
        let IxUiWidget::Image { expand, .. } = ui(level, path).widget else {
            panic!("{path}: {:?}", ui(level, path).widget)
        };
        assert_eq!(expand, want, "{path}");
        assert!(
            entries(&doc, path)
                .iter()
                .all(|e| e.feature != "expand_mode")
        );
    }
    assert_eq!(ui(level, "Glow").blend, IxUiBlend::Add);
    assert_eq!(ui(level, "Tint").blend, IxUiBlend::Mix);
    let severity = |path| {
        entries(&doc, path)
            .into_iter()
            .find(|e| e.feature == "ui_material")
            .map(|e| e.severity)
    };
    assert_eq!(severity("Glow"), Some(Severity::Approximated));
    assert_eq!(severity("Tint"), Some(Severity::Approximated));

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "bar");
    let node = get::<UiNode>(entity(&s, "Xp"), "UiNode");
    assert_eq!(
        (node.min_width, node.min_height),
        (Length::Px(100.0), Length::Px(35.0))
    );
    let fit = get::<UiImage>(entity(&s, "FitWP"), "UiImage");
    assert_eq!(fit.expand, concordia_ui::ImageExpand::FitWidthProportional);
    let glow = get::<UiNode>(entity(&s, "Glow"), "UiNode");
    assert_eq!(glow.blend, concordia_ui::UiBlend::Add);
}
