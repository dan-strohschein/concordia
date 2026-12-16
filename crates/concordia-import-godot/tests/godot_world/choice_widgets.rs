//! M21 21.58: `OptionButton` → a dropdown with its items' texts and icons and the selection;
//! `SpinBox` → a spin box (with the text box that shows it) keeping its range, step and display
//! prefix and suffix. Each output is read back through the engine's own types.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_ui::{UiDropdown, UiSpinBox, UiTextBox};

use crate::engine::*;
use crate::support::*;

const PANEL: &str = r#"[gd_scene format=3]

[ext_resource type="Texture2D" path="res://art/rank.png" id="1_rank"]

[node name="Panel" type="Control"]
layout_mode = 3
anchor_right = 1.0
anchor_bottom = 1.0

[node name="Kind" type="OptionButton" parent="."]
layout_mode = 0
offset_right = 120.0
offset_bottom = 30.0
selected = 1
item_count = 3
popup/item_0/text = "Normal"
popup/item_0/id = 0
popup/item_1/text = "Elite"
popup/item_1/icon = ExtResource("1_rank")
popup/item_1/id = 1
popup/item_2/text = "Boss"
popup/item_2/id = 2

[node name="Fire" type="SpinBox" parent="."]
layout_mode = 0
offset_top = 40.0
offset_right = 120.0
offset_bottom = 70.0
min_value = -100.0
max_value = 100.0
step = 5.0
value = 25.0
suffix = "%"
"#;

fn png() -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 200, 0, 255]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn ui<'s>(level: &'s IxScene, path: &str) -> &'s IxUiElement {
    match component(node(level, path), "Ui") {
        IxComponent::Ui(u) => u,
        _ => unreachable!(),
    }
}

#[test]
fn option_buttons_and_spin_boxes_keep_icons_and_suffixes() {
    let p = Project::new();
    p.write("project.godot", "config_version=5\n");
    p.bytes("art/rank.png", &png());
    p.write("scenes/panel.tscn", PANEL);
    let doc = p.read();
    let level = scene(&doc, "scenes/panel.tscn");
    let IxUiWidget::Dropdown {
        options,
        selected,
        icons,
    } = &ui(level, "Kind").widget
    else {
        panic!("{:?}", ui(level, "Kind").widget)
    };
    assert_eq!(options, &["Normal", "Elite", "Boss"]);
    assert_eq!(*selected, Some(1));
    assert_eq!(icons.len(), 2, "trailing items without icons are left off");
    assert!(icons[0].is_none() && icons[1].is_some());
    assert_eq!(
        ui(level, "Fire").widget,
        IxUiWidget::SpinBox {
            value: 25.0,
            min: -100.0,
            max: 100.0,
            step: 5.0,
            prefix: String::new(),
            suffix: "%".into(),
        }
    );
    for kind in ["OptionButton", "SpinBox"] {
        assert!(
            !doc.report
                .entries
                .iter()
                .any(|e| e.feature == format!("Unknown:{kind}")),
            "{kind} is mapped"
        );
    }

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "panel");
    let dropdown: UiDropdown = get(entity(&s, "Kind"), "UiDropdown");
    dropdown.check().unwrap();
    assert_eq!(dropdown.selected, Some(1));
    assert!(dropdown.icon(0).is_none() && dropdown.icon(1).is_some());
    let spin: UiSpinBox = get(entity(&s, "Fire"), "UiSpinBox");
    spin.check().unwrap();
    assert_eq!(
        (spin.value, spin.min, spin.max, spin.step),
        (25.0, -100.0, 100.0, 5.0)
    );
    assert_eq!((spin.decimals, spin.suffix.as_str()), (0, "%"));
    let text: UiTextBox = get(entity(&s, "Fire"), "UiTextBox");
    assert_eq!(text.text, "25%");
}
