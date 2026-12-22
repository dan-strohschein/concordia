//! UI: a `Control` tree becomes `concordia-ui` widgets (anchors, containers, labels, buttons,
//! pictures, colour boxes, panels, progress bars), a `Theme` becomes a `.theme.ron`, and
//! controls the engine has no widget for are reported.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_ui::{
    Anchored, Aspect, AxisStretch, Grow, Layout, Length, Position, Stretch, UiImage, UiNinePatch,
    UiNode, UiProgress, UiRoot, UiStyle, UiText, UiThemed,
};

use crate::engine::*;
use crate::support::*;

const THEME: &str = r#"[gd_resource type="Theme" format=3]

[sub_resource type="StyleBoxFlat" id="StyleBoxFlat_normal"]
bg_color = Color(0.2, 0.2, 0.2, 1)
corner_radius_top_left = 3
corner_radius_top_right = 3
corner_radius_bottom_right = 3
corner_radius_bottom_left = 3

[sub_resource type="StyleBoxFlat" id="StyleBoxFlat_hover"]
bg_color = Color(0.4, 0.4, 0.4, 1)
shadow_size = 4

[resource]
default_font_size = 18
Button/colors/font_color = Color(0.9, 0.9, 0.9, 1)
Button/colors/font_hover_color = Color(1, 1, 1, 1)
Button/font_sizes/font_size = 20
Button/styles/normal = SubResource("StyleBoxFlat_normal")
Button/styles/hover = SubResource("StyleBoxFlat_hover")
Label/colors/font_color = Color(1, 1, 0.8, 1)
Label/constants/outline_size = 2
"#;

const HUD: &str = r#"[gd_scene format=3]

[ext_resource type="Theme" path="res://ui/hud_theme.tres" id="1_theme"]
[ext_resource type="Texture2D" path="res://textures/icon.png" id="2_icon"]

[sub_resource type="StyleBoxFlat" id="StyleBoxFlat_box"]
bg_color = Color(0.1, 0.2, 0.3, 0.8)
border_width_left = 2
border_width_top = 2
border_width_right = 2
border_width_bottom = 2
border_color = Color(1, 1, 1, 1)

[node name="World" type="Node3D"]

[node name="HUD" type="Control" parent="."]
layout_mode = 3
anchors_preset = 15
anchor_right = 1.0
anchor_bottom = 1.0
grow_horizontal = 2
grow_vertical = 2
mouse_filter = 2
theme = ExtResource("1_theme")

[node name="Score" type="Label" parent="HUD"]
layout_mode = 0
offset_left = 16.0
offset_top = 16.0
offset_right = 216.0
offset_bottom = 48.0
text = "Score: 0"
horizontal_alignment = 1

[node name="Health" type="ProgressBar" parent="HUD"]
layout_mode = 0
offset_left = 16.0
offset_top = 56.0
offset_right = 216.0
offset_bottom = 80.0
value = 80.0
show_percentage = false

[node name="Menu" type="VBoxContainer" parent="HUD"]
layout_mode = 1
anchors_preset = 8
anchor_left = 0.5
anchor_top = 0.5
anchor_right = 0.5
anchor_bottom = 0.5
offset_left = -100.0
offset_top = -60.0
offset_right = 100.0
offset_bottom = 60.0
grow_horizontal = 2
grow_vertical = 2
theme_override_constants/separation = 8

[node name="Play" type="Button" parent="HUD/Menu"]
layout_mode = 2
size_flags_horizontal = 3
text = "Play"

[node name="Icon" type="TextureRect" parent="HUD/Menu"]
layout_mode = 2
custom_minimum_size = Vector2(32, 32)
texture = ExtResource("2_icon")
stretch_mode = 5

[node name="Swatch" type="ColorRect" parent="HUD/Menu"]
layout_mode = 2
custom_minimum_size = Vector2(0, 8)
color = Color(1, 0, 0, 1)

[node name="Row" type="HBoxContainer" parent="HUD/Menu"]
layout_mode = 2

[node name="Quit" type="Button" parent="HUD/Menu/Row"]
layout_mode = 2
text = "Quit"
theme_override_font_sizes/font_size = 14

[node name="Box" type="PanelContainer" parent="HUD"]
layout_mode = 0
offset_left = 900.0
offset_top = 16.0
offset_right = 1000.0
offset_bottom = 116.0
theme_override_styles/panel = SubResource("StyleBoxFlat_box")

[node name="Margin" type="MarginContainer" parent="HUD/Box"]
layout_mode = 2
theme_override_constants/margin_left = 6
theme_override_constants/margin_top = 6
theme_override_constants/margin_right = 6
theme_override_constants/margin_bottom = 6

[node name="Grid" type="GridContainer" parent="HUD/Box/Margin"]
layout_mode = 2
columns = 2

[node name="A" type="Panel" parent="HUD/Box/Margin/Grid"]
custom_minimum_size = Vector2(16, 16)
layout_mode = 2

[node name="B" type="Panel" parent="HUD/Box/Margin/Grid"]
custom_minimum_size = Vector2(16, 16)
layout_mode = 2

[node name="Centre" type="CenterContainer" parent="HUD"]
layout_mode = 0
offset_right = 40.0
offset_bottom = 40.0
visible = false

[node name="Rich" type="RichTextLabel" parent="HUD"]
layout_mode = 0
offset_right = 40.0
offset_bottom = 40.0
text = "[b]hi[/b]"
"#;

fn hud_project() -> Project {
    let p = Project::new();
    p.write(
        "project.godot",
        "config_version=5\n\n[application]\n\nconfig/features=PackedStringArray(\"4.7\")\n\n[display]\n\nwindow/size/viewport_width=1280\nwindow/size/viewport_height=720\nwindow/stretch/mode=\"canvas_items\"\nwindow/stretch/aspect=\"expand\"\n",
    );
    p.write("ui/hud_theme.tres", THEME);
    p.bytes("textures/icon.png", b"\x89PNG fixture bytes");
    p.write("scenes/hud.tscn", HUD);
    p
}

fn ui<'s>(level: &'s IxScene, path: &str) -> &'s IxUiElement {
    match component(node(level, path), "Ui") {
        IxComponent::Ui(u) => u,
        _ => unreachable!(),
    }
}

#[test]
fn control_tree_maps_to_ui_widgets() {
    let p = hud_project();
    let doc = p.read();
    let level = scene(&doc, "scenes/hud.tscn");
    let entries = &doc.report.entries;

    // The interchange: anchors, flow, layouts and widgets as Godot lays them out.
    let hud = ui(level, "HUD");
    assert!(hud.root, "a Control under no Control tops a UI tree");
    assert_eq!(hud.pointer, IxUiPointer::Ignore);
    assert_eq!(hud.theme, Some(IxId::new("godot:res://ui/hud_theme.tres")));
    assert!(!ui(level, "HUD/Score").root, "only the top is a root");
    assert_eq!(
        ui(level, "HUD/Menu").layout,
        IxUiLayout::Column { gap: 8.0 }
    );
    assert_eq!(
        ui(level, "HUD/Menu/Row").layout,
        IxUiLayout::Row { gap: 4.0 }
    );
    assert_eq!(
        ui(level, "HUD/Box/Margin/Grid").layout,
        IxUiLayout::Grid {
            columns: 2,
            gap: [4.0, 4.0]
        }
    );
    assert_eq!(ui(level, "HUD/Box/Margin").padding, [6.0; 4]);
    assert_eq!(ui(level, "HUD/Centre").layout, IxUiLayout::Center);
    assert!(!ui(level, "HUD/Centre").visible);
    assert_eq!(
        ui(level, "HUD/Menu/Play").placement,
        IxUiPlacement::InFlow {
            min_size: [0.0, 0.0],
            expand_h: true,
            expand_v: false,
            align_h: IxUiAlign::Fill,
            align_v: IxUiAlign::Fill,
        }
    );
    assert_eq!(ui(level, "HUD/Menu/Play").class, "Button");
    let IxUiWidget::Text(rich) = &ui(level, "HUD/Rich").widget else {
        panic!("a RichTextLabel is text")
    };
    assert_eq!(rich.text, "[b]hi[/b]", "BBCode is off by default");
    assert!(rich.runs.is_empty());
    assert_reported(entries, "HUD/Health", "show_percentage", Severity::Info);
    let theme = doc
        .ui_themes
        .iter()
        .find(|t| t.id.as_str() == "godot:res://ui/hud_theme.tres")
        .expect("the theme is in the document");
    assert!(theme.classes.contains_key("Button"));
    assert!(
        doc.report
            .entries
            .iter()
            .any(|e| e.source_ref.file == "godot:res://ui/hud_theme.tres"
                && e.feature.contains("outline_size")),
        "theme items with no engine style are reported"
    );

    // Lowered: a snapshot of the widgets, then every one read back and checked by the engine.
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let icon = doc
        .assets
        .iter()
        .find(|a| a.id.as_str() == "godot:res://textures/icon.png")
        .expect("the picture is a document asset");
    assert_eq!(icon.kind, IxAssetKind::Image);
    assert_eq!(icon.generate_lods, None, "LODs are for models");
    insta::assert_snapshot!(
        "hud_scene",
        text(&plan, &format!("{DEST}/scenes/hud.scene.ron"))
    );
    let s = read_scene(&plan, "hud");
    let root: UiRoot = get(entity(&s, "HUD"), "UiRoot");
    assert_eq!(
        (root.stretch, root.aspect),
        (Stretch::Scale, Aspect::Expand),
        "the root takes the project's UI scaling"
    );
    assert_eq!(root.canvas, [1280.0, 720.0]);
    for e in &s.entities {
        if has(e, "UiNode") {
            get::<UiNode>(e, "UiNode").check().unwrap();
        }
    }
    let score: UiNode = get(entity(&s, "Score"), "UiNode");
    let Position::Anchored(Anchored { offsets, .. }) = score.position else {
        panic!("{score:?}")
    };
    assert_eq!(
        [offsets.left, offsets.top, offsets.right, offsets.bottom],
        [16.0, 16.0, 216.0, 48.0]
    );
    let menu: UiNode = get(entity(&s, "Menu"), "UiNode");
    let Position::Anchored(a) = menu.position else {
        panic!("{menu:?}")
    };
    assert_eq!((a.grow_h, a.grow_v), (Grow::Both, Grow::Both));
    assert!(matches!(menu.layout, Layout::Flex(_)));
    let icon: UiNode = get(entity(&s, "Icon"), "UiNode");
    assert_eq!(icon.min_width, Length::Px(32.0));
    let image: UiImage = get(entity(&s, "Icon"), "UiImage");
    image.check().unwrap();
    assert_eq!(
        path_of(&plan, &image.image),
        format!("{DEST}/assets/textures/icon.png")
    );
    let label: UiText = get(entity(&s, "Score"), "UiText");
    label.check().unwrap();
    assert_eq!(label.runs[0].text, "Score: 0");
    let play: UiText = get(entity(&s, "Play"), "UiText");
    assert_eq!(play.runs[0].text, "Play");
    assert!(has(entity(&s, "Play"), "UiButton"));
    let bar: UiProgress = get(entity(&s, "Health"), "UiProgress");
    bar.check().unwrap();
    assert_eq!((bar.value, bar.min, bar.max), (80.0, 0.0, 100.0));
    let swatch: UiStyle = get(entity(&s, "Swatch"), "UiStyle");
    swatch.check().unwrap();
    assert!(swatch.background.is_some());
    let quit: UiStyle = get(entity(&s, "Quit"), "UiStyle");
    assert_eq!(quit.font_size, Some(14.0));
    let themed: UiThemed = get(entity(&s, "Play"), "UiThemed");
    themed.check().unwrap();
    assert_eq!(themed.class, "Button");
    let theme_path = path_of(&plan, &themed.theme);
    assert!(theme_path.ends_with(".theme.ron"), "{theme_path}");
    let theme = concordia_ui::read_theme(text(&plan, &theme_path)).unwrap();
    let button = &theme.classes["Button"];
    assert_eq!(button.base.font_size, Some(20.0));
    assert!(button.base.background.is_some() && button.hover.background.is_some());
    assert_eq!(button.base.radius, Some([3.0; 4]));
    assert!(!has(entity(&s, "Score"), "UiThemed") || theme.classes.contains_key("Label"));
}

const EDGE_THEME: &str = r#"[gd_resource type="Theme" format=3]

[sub_resource type="StyleBoxFlat" id="StyleBoxFlat_hover"]
bg_color = Color(0.4, 0.4, 0.4, 1)

[sub_resource type="StyleBoxFlat" id="StyleBoxFlat_pressed"]
bg_color = Color(0, 0, 1, 1)

[resource]
Button/colors/font_color = Color(0.9, 0.9, 0.9, 1)
Button/colors/font_hover_color = Color(1, 0, 0, 1)
Button/styles/hover = SubResource("StyleBoxFlat_hover")
Button/styles/pressed = SubResource("StyleBoxFlat_pressed")
"#;

const EDGES: &str = r#"[gd_scene format=3]

[ext_resource type="Theme" path="res://ui/edge_theme.tres" id="1_theme"]

[sub_resource type="StyleBoxFlat" id="StyleBoxFlat_uneven"]
border_width_left = 1
border_width_top = 3

[sub_resource type="StyleBoxFlat" id="StyleBoxFlat_plain"]
bg_color = Color(0, 0, 0, 1)

[node name="Edges" type="Control"]
layout_mode = 3
anchors_preset = 15
anchor_right = 1.0
anchor_bottom = 1.0
theme = ExtResource("1_theme")

[node name="Under" type="Button" parent="."]
layout_mode = 0
z_index = -5000

[node name="Over" type="Button" parent="."]
layout_mode = 0
z_index = 7

[node name="Uneven" type="PanelContainer" parent="."]
layout_mode = 0
theme_override_styles/panel = SubResource("StyleBoxFlat_uneven")

[node name="Plain" type="PanelContainer" parent="."]
layout_mode = 0
theme_override_styles/panel = SubResource("StyleBoxFlat_plain")

[node name="List" type="GridContainer" parent="."]
layout_mode = 0
columns = 1
"#;

fn edges_project(stretch: &str) -> Project {
    let p = Project::new();
    p.write(
        "project.godot",
        &format!(
            "config_version=5\n\n[application]\n\nconfig/features=PackedStringArray(\"4.7\")\n\n\
             [display]\n\nwindow/stretch/mode=\"{stretch}\"\n"
        ),
    );
    p.write("ui/edge_theme.tres", EDGE_THEME);
    p.write("scenes/edges.tscn", EDGES);
    p
}

#[test]
fn control_tree_maps_to_ui_widgets_at_the_edges() {
    for (mode, stretch) in [
        ("viewport", Stretch::Scale),
        ("disabled", Stretch::Disabled),
    ] {
        let p = edges_project(mode);
        let doc = p.read();
        assert!(ui(scene(&doc, "scenes/edges.tscn"), ".").root);
        let s = read_scene(&p.lower(&doc), "edges");
        let root: UiRoot = get(entity(&s, "Edges"), "UiRoot");
        assert_eq!(root.stretch, stretch, "stretch mode {mode}");
    }

    let p = edges_project("viewport");
    let doc = p.read();
    let edges = scene(&doc, "scenes/edges.tscn");
    assert_eq!(
        ui(edges, "Under").z,
        -4096,
        "z_index clamps to Godot's range"
    );
    assert_eq!(ui(edges, "Over").z, 7);

    let uneven = ui(edges, "Uneven").style.clone().unwrap();
    assert_eq!(uneven.border_width, Some(3.0), "the widest side wins");
    assert!(
        doc.report
            .entries
            .iter()
            .any(|e| e.severity == Severity::Dropped && e.feature.ends_with("border_width_left")),
        "unequal borders are reported: {:#?}",
        doc.report.entries
    );
    let plain = ui(edges, "Plain").style.clone().unwrap();
    assert!(plain.background.is_some());
    assert_eq!(
        (plain.border_width, plain.border_color),
        (None, None),
        "a box with no border width draws none"
    );

    let theme = doc
        .ui_themes
        .iter()
        .find(|t| t.id.as_str() == "godot:res://ui/edge_theme.tres")
        .expect("the theme maps");
    let button = &theme.classes["Button"];
    let linear = |c: f64| ((c + 0.055) / 1.055).powf(2.4);
    let base = button.base.color.expect("font_color is the resting colour");
    assert!(near(base[0], linear(0.9)), "{base:?}");
    assert_eq!(button.hover.color, Some([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(button.pressed.background, Some([0.0, 0.0, 1.0, 1.0]));
    let hover = button.hover.background.expect("hover box");
    assert!(near(hover[2], linear(0.4)), "{hover:?}");

    let plan = p.lower(&doc);
    let s = read_scene(&plan, "edges");
    let Layout::Grid(list) = get::<UiNode>(entity(&s, "List"), "UiNode").layout else {
        panic!("a grid container lowers to a grid")
    };
    assert_eq!(list.columns.len(), 1, "one column stays one track");
}

const RICH: &str = r#"[gd_scene format=3]

[ext_resource type="Texture2D" path="res://textures/frame.png" id="1_frame"]

[sub_resource type="StyleBoxFlat" id="StyleBoxFlat_soft"]
bg_color = Color(0, 0, 0, 1)
border_width_left = 4
border_width_top = 4
border_width_right = 4
border_width_bottom = 4
border_color = Color(1, 1, 1, 1)
border_blend = true
corner_detail = 5

[sub_resource type="StyleBoxTexture" id="StyleBoxTexture_frame"]
texture = ExtResource("1_frame")
texture_margin_left = 8.0
texture_margin_top = 6.0
axis_stretch_horizontal = 1
modulate_color = Color(1, 1, 1, 0.5)

[sub_resource type="LabelSettings" id="LabelSettings_big"]
font_size = 30
font_color = Color(1, 0, 0, 1)
outline_size = 2

[node name="World" type="Node3D"]

[node name="Root" type="Control" parent="."]
layout_mode = 3

[node name="Rich" type="RichTextLabel" parent="Root"]
layout_mode = 0
offset_right = 200.0
offset_bottom = 40.0
bbcode_enabled = true
text = "[center]Hi [b]bold[/b] [i][color=#00ff00]green[/color][/i] [u]u[/u][s]s[/s] [font_size=20]big[/font_size] [url=https://example.com]link[/url] [wave]w[/wave] [lb]x[rb] [nope][/center]"

[node name="Soft" type="Panel" parent="Root"]
layout_mode = 0
offset_right = 50.0
offset_bottom = 50.0
theme_override_styles/panel = SubResource("StyleBoxFlat_soft")

[node name="Framed" type="Panel" parent="Root"]
layout_mode = 0
offset_right = 50.0
offset_bottom = 50.0
metadata/_tab_index = 1
theme_override_styles/panel = SubResource("StyleBoxTexture_frame")

[node name="Big" type="Label" parent="Root"]
layout_mode = 0
text = "Big"
label_settings = SubResource("LabelSettings_big")

[node name="Scaled" type="MarginContainer" parent="Root"]
layout_mode = 0
offset_left = 10.0
offset_top = 10.0
offset_right = 30.0
offset_bottom = 20.0
scale = Vector2(2, 3)
rotation = 1.5707964
pivot_offset = Vector2(5, 4)
modulate = Color(1, 0.5, 1, 1)
self_modulate = Color(1, 1, 1, 0.5)

[node name="Pic" type="TextureRect" parent="Root"]
layout_mode = 0
texture = ExtResource("1_frame")
expand_mode = 1

[node name="Spot" type="Marker3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 2, 3)
gizmo_extents = 0.5
"#;

fn rich_project() -> Project {
    let p = Project::new();
    p.bytes("textures/frame.png", b"\x89PNG fixture bytes");
    p.write("scenes/rich.tscn", RICH);
    p
}

#[test]
fn rich_text_style_boxes_and_cheap_properties_map() {
    let p = rich_project();
    let doc = p.read();
    let level = scene(&doc, "scenes/rich.tscn");
    let entries = &doc.report.entries;

    // BBCode → runs; [center] centres the label; [wave] keeps its text; unknown tags are text.
    let IxUiWidget::Text(rich) = &ui(level, "Root/Rich").widget else {
        panic!("{:?}", ui(level, "Root/Rich").widget)
    };
    assert_eq!(rich.align, IxUiTextAlign::Center);
    let joined: String = rich.runs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(joined, "Hi bold green us big link w [x] [nope]");
    let run = |t: &str| {
        rich.runs
            .iter()
            .find(|r| r.text == t)
            .unwrap_or_else(|| panic!("{t}: {:#?}", rich.runs))
    };
    assert!(run("bold").bold);
    let green = run("green");
    assert!(green.italic && green.color == Some([0.0, 1.0, 0.0, 1.0]));
    assert!(run("u").underline && run("s").strikethrough);
    assert_eq!(run("big").size, Some(20.0));
    assert_eq!(run("link").link.as_deref(), Some("https://example.com"));
    // [wave] is an animated effect now (M21 21.43), reported with its unit conversion.
    assert!(matches!(
        run("w").effects[..],
        [IxUiTextEffect::Wave { .. }]
    ));
    assert_reported(
        entries,
        "Root/Rich",
        "bbcode_effects",
        Severity::Approximated,
    );

    // StyleBoxFlat border_blend and corner_detail map; StyleBoxTexture is a nine-part picture.
    let soft = ui(level, "Root/Soft").style.clone().unwrap();
    assert_eq!(
        (soft.border_width, soft.border_blend),
        (Some(4.0), Some(true))
    );
    assert!(!reported(
        entries,
        "Root/Soft",
        "theme_override_styles/panel/border_blend",
        Severity::Dropped
    ));
    assert!(!reported(
        entries,
        "Root/Soft",
        "theme_override_styles/panel/corner_detail",
        Severity::Dropped
    ));
    let IxUiWidget::NinePatch(frame) = &ui(level, "Root/Framed").widget else {
        panic!("{:?}", ui(level, "Root/Framed").widget)
    };
    assert_eq!(frame.image, IxId::new("godot:res://textures/frame.png"));
    assert_eq!(frame.margins, [8.0, 6.0, 0.0, 0.0]);
    assert!(frame.tile_h && !frame.tile_v);
    assert_eq!(frame.tint[3], 0.5);

    // LabelSettings' size, colour and outline (M21 21.40: half the stroke reaches out; its
    // colour defaults to white); no shadow while its colour is transparent.
    let big = ui(level, "Root/Big").style.clone().unwrap();
    assert_eq!(
        (big.font_size, big.color),
        (Some(30.0), Some([1.0, 0.0, 0.0, 1.0]))
    );
    let outline = big.text_outline.expect("the outline maps");
    assert_eq!((outline.width, outline.color), (1.0, [1.0; 4]));
    assert_eq!(big.text_shadow, None);
    assert!(!reported(
        entries,
        "Root/Big",
        "label_settings/outline_size",
        Severity::Dropped
    ));

    // M21 21.49: scale, rotation and pivot are the box's render transform (laid out unscaled,
    // drawn magnified and turned about the pivot), and modulates its colour multiplies (sRGB
    // 0.5 is linear 0.214).
    let scaled = ui(level, "Root/Scaled");
    let IxUiPlacement::Anchored { offsets, .. } = scaled.placement else {
        panic!()
    };
    assert_eq!(offsets, [10.0, 10.0, 30.0, 20.0]);
    let render = scaled.render.expect("a render transform");
    assert_eq!(
        (render.scale, render.pivot_offset),
        ([2.0, 3.0], [5.0, 4.0])
    );
    assert!((render.angle - 90.0).abs() < 1e-4, "{}", render.angle);
    let m = scaled.modulate.expect("modulate");
    assert!(
        (m[1] - 0.214).abs() < 1e-3 && m[0] == 1.0 && m[3] == 1.0,
        "{m:?}"
    );
    assert_eq!(
        scaled.self_modulate,
        Some([1.0, 1.0, 1.0, 0.5]),
        "alpha stays linear"
    );
    assert!(!reported(
        entries,
        "Root/Scaled",
        "scale",
        Severity::Approximated
    ));
    // M21 21.93: expand mode 1 (IGNORE_SIZE) is the picture's expand, unreported.
    let IxUiWidget::Image { expand, .. } = ui(level, "Root/Pic").widget else {
        panic!("{:?}", ui(level, "Root/Pic").widget)
    };
    assert_eq!(expand, IxUiImageExpand::Ignore);
    assert!(!entries.iter().any(|e| e.feature == "expand_mode"));

    // Marker3D is a plain point; editor metadata is not reported.
    let spot = node(level, "Spot");
    assert_eq!(spot.transform.translation, [1.0, 2.0, 3.0]);
    for (object, feature) in [
        ("Spot", "Unknown:Marker3D"),
        ("Root/Framed", "Unknown:Panel:properties"),
        ("Root/Scaled", "Unknown:MarginContainer:properties"),
        ("Root/Big", "Unknown:Label:properties"),
        ("Root/Pic", "Unknown:TextureRect:properties"),
    ] {
        assert!(
            !reported(entries, object, feature, Severity::Dropped),
            "{object}: {feature}"
        );
    }

    // Lowered: styled runs, a blended border and the nine-patch reach the engine.
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    assert_reported(
        &plan.report.entries,
        "Root/Rich",
        "text_link",
        Severity::Approximated,
    );
    let s = read_scene(&plan, "rich");
    let text: UiText = get(entity(&s, "Rich"), "UiText");
    text.check().unwrap();
    let r = |t: &str| text.runs.iter().find(|r| r.text == t).unwrap();
    assert_eq!(r("bold").weight, Some(700.0));
    assert_eq!(r("green").italic, Some(true));
    assert!(r("s").strikethrough && r("u").underline);
    assert_eq!(r("big").size, Some(20.0));
    let style: UiStyle = get(entity(&s, "Soft"), "UiStyle");
    style.check().unwrap();
    assert!(style.border.expect("border").blend);
    // M21 21.49: the render transform pivots at the box's top left plus `pivot_offset`, and
    // the modulates reach the node.
    let scaled: UiNode = get(entity(&s, "Scaled"), "UiNode");
    scaled.check().unwrap();
    assert_eq!(
        (
            scaled.render.scale,
            scaled.render.pivot,
            scaled.render.pivot_offset
        ),
        ([2.0, 3.0], [0.0, 0.0], [5.0, 4.0])
    );
    assert!((scaled.render.angle - 90.0).abs() < 1e-3);
    assert_eq!(scaled.self_modulate, [1.0, 1.0, 1.0, 0.5]);
    assert!((scaled.modulate[1] - 0.214).abs() < 1e-3);
    let patch: UiNinePatch = get(entity(&s, "Framed"), "UiNinePatch");
    patch.check().unwrap();
    assert_eq!(patch.margins, [8, 6, 0, 0]);
    assert_eq!(
        (patch.axis_h, patch.axis_v),
        (AxisStretch::Tile, AxisStretch::Stretch)
    );
    assert_eq!(
        path_of(&plan, &patch.image),
        format!("{DEST}/assets/textures/frame.png")
    );
}

const EFFECTS: &str = r#"[gd_scene format=3]

[node name="World" type="Node3D"]

[node name="Root" type="Control" parent="."]
layout_mode = 3

[node name="Fx" type="RichTextLabel" parent="Root"]
layout_mode = 0
offset_right = 300.0
offset_bottom = 40.0
bbcode_enabled = true
text = "[wave amp=40 freq=6.2832]a[/wave][tornado radius=6 freq=3.1416]b[/tornado][shake rate=10 level=8]c[/shake][rainbow freq=2 sat=0.5 val=0.9 speed=0.5]d[/rainbow][pulse freq=2 color=#ffffff80 ease=-1]e[/pulse][fade start=2 length=5]f[/fade][wave][rainbow]g[/rainbow][/wave][code]h[/code]"
"#;

/// M21 21.43: every BBCode effect tag becomes an interchange effect with Godot's units
/// converted (wave `amp`/10 px and angular `freq`/2π Hz; tornado radius in px; shake level/2 px;
/// rainbow 100/`freq` px per hue cycle at `speed` Hz; pulse colour linear, `ease` dropped; fade
/// glyph counts), nested tags stack, defaults fill missing options, and other tags still report.
#[test]
fn rich_text_effect_tags_map_to_animated_effects() {
    let p = Project::new();
    p.write("scenes/fx.tscn", EFFECTS);
    let doc = p.read();
    let level = scene(&doc, "scenes/fx.tscn");
    let IxUiWidget::Text(rich) = &ui(level, "Root/Fx").widget else {
        panic!("{:?}", ui(level, "Root/Fx").widget)
    };
    let effects = |t: &str| {
        rich.runs
            .iter()
            .find(|r| r.text == t)
            .unwrap_or_else(|| panic!("{t}: {:#?}", rich.runs))
            .effects
            .clone()
    };
    let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
    let IxUiTextEffect::Wave {
        amplitude,
        frequency,
        wavelength,
    } = effects("a")[0]
    else {
        panic!("{:?}", effects("a"))
    };
    assert!(near(amplitude, 4.0) && near(frequency, 1.0) && near(wavelength, 100.0));
    let IxUiTextEffect::Tornado {
        radius, frequency, ..
    } = effects("b")[0]
    else {
        panic!("{:?}", effects("b"))
    };
    assert!(near(radius, 6.0) && near(frequency, 0.5));
    assert_eq!(
        effects("c"),
        vec![IxUiTextEffect::Shake {
            level: 4.0,
            rate: 10.0
        }]
    );
    assert_eq!(
        effects("d"),
        vec![IxUiTextEffect::Rainbow {
            frequency: 0.5,
            wavelength: 50.0,
            saturation: 0.5,
            value: 0.9
        }]
    );
    let IxUiTextEffect::Pulse { frequency, color } = effects("e")[0] else {
        panic!("{:?}", effects("e"))
    };
    assert!(near(frequency, 2.0) && near(color[3], 128.0 / 255.0) && near(color[0], 1.0));
    assert_eq!(
        effects("f"),
        vec![IxUiTextEffect::Fade {
            start: 2,
            length: 5
        }]
    );
    // Nested tags stack, outermost first, with Godot's defaults.
    let g = effects("g");
    assert!(
        matches!(
            g[..],
            [IxUiTextEffect::Wave { .. }, IxUiTextEffect::Rainbow { .. }]
        ),
        "{g:?}"
    );
    let IxUiTextEffect::Wave { amplitude, .. } = g[0] else {
        unreachable!()
    };
    assert!(near(amplitude, 5.0), "amp=50 by default: {amplitude}");
    assert!(effects("h").is_empty());
    let entries = &doc.report.entries;
    assert_reported(entries, "Root/Fx", "bbcode_effects", Severity::Approximated);
    assert_reported(entries, "Root/Fx", "bbcode", Severity::Approximated);
}

/// M21 21.51 (gap 64): a control's `focus_mode` becomes its `UiFocus.mode` (Unreal's
/// `SetIsFocusable`); unset, the engine's default focuses an interactive widget every way.
#[test]
fn control_focus_mode_maps_to_the_widgets_focus_mode() {
    let p = Project::new();
    p.write(
        "scenes/menu.tscn",
        r#"[gd_scene format=3]

[node name="Root" type="Control"]

[node name="Never" type="Button" parent="."]
focus_mode = 0
text = "a"

[node name="Click" type="Button" parent="."]
focus_mode = 1
text = "b"

[node name="All" type="Button" parent="."]
focus_mode = 2
text = "c"

[node name="Plain" type="Button" parent="."]
text = "d"
"#,
    );
    let doc = p.read();
    let level = scene(&doc, "scenes/menu.tscn");
    assert_eq!(ui(level, "Never").focus, Some(IxUiFocusMode::None));
    assert_eq!(ui(level, "Click").focus, Some(IxUiFocusMode::Click));
    assert_eq!(ui(level, "All").focus, Some(IxUiFocusMode::All));
    assert_eq!(ui(level, "Plain").focus, None);
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.source_ref.property_path.ends_with("focus_mode")),
        "{:#?}",
        doc.report.entries
    );
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "menu");
    let mode = |name: &str| get::<concordia_ui::UiFocus>(entity(&s, name), "UiFocus").mode;
    assert_eq!(mode("Never"), concordia_ui::FocusMode::None);
    assert_eq!(mode("Click"), concordia_ui::FocusMode::Click);
    assert_eq!(mode("All"), concordia_ui::FocusMode::All);
    assert!(!has(entity(&s, "Plain"), "UiFocus"));
}

/// M21 21.55 (gap 70): `focus_mode = FOCUS_ALL` on a container keeps its `UiFocus`, so the
/// row is a focus stop in play (Unreal's `SetIsFocusable(true)`).
#[test]
fn a_containers_focus_mode_makes_it_a_focus_stop() {
    let p = Project::new();
    p.write(
        "scenes/rows.tscn",
        r#"[gd_scene format=3]

[node name="Root" type="Control"]

[node name="Row" type="HBoxContainer" parent="."]
focus_mode = 2

[node name="Box" type="VBoxContainer" parent="."]
"#,
    );
    let doc = p.read();
    let level = scene(&doc, "scenes/rows.tscn");
    assert_eq!(ui(level, "Row").focus, Some(IxUiFocusMode::All));
    assert_eq!(ui(level, "Box").focus, None);
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "rows");
    let row = get::<concordia_ui::UiFocus>(entity(&s, "Row"), "UiFocus");
    assert_eq!(row.mode, concordia_ui::FocusMode::All);
    assert!(!has(entity(&s, "Box"), "UiFocus"));
}
