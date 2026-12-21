//! M21 21.25: importer quick wins. `Timer` → the engine's `Timer`; `TextureProgressBar`,
//! `TextureButton`, `NinePatchRect`, `ScrollContainer`, `TabContainer` and a `Sprite2D` in a UI
//! tree → existing `concordia-ui` widgets; scene `[connection]`s → `SignalLinks` on the emitter;
//! `project.godot`'s input map and collision masks → `concordia.toml` keys. Each output is read
//! back through the engine's own types.

use std::time::{Duration, Instant};

use concordia_interchange::lower::{MANIFEST, PlannedContent};
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_scene::builtin::SignalLinks;
use concordia_ui::{
    FillMode, ScrollBar, UiButton, UiImage, UiNinePatch, UiNode, UiProgress, UiScroll, UiTabs,
};

use crate::engine::*;
use crate::support::*;

const HUD: &str = r#"[gd_scene format=3]

[ext_resource type="Texture2D" path="res://art/bar.png" id="1_bar"]
[ext_resource type="Script" path="res://hud.gd" id="2_hud"]

[node name="HUD" type="Control"]
layout_mode = 3
anchor_right = 1.0
anchor_bottom = 1.0
script = ExtResource("2_hud")

[node name="HP" type="TextureProgressBar" parent="."]
layout_mode = 0
offset_right = 64.0
offset_bottom = 32.0
value = 40.0
fill_mode = 4
texture_under = ExtResource("1_bar")
texture_progress = ExtResource("1_bar")
texture_over = ExtResource("1_bar")
tint_progress = Color(1, 0, 0, 1)
tint_under = Color(0.5, 0.5, 0.5, 1)
radial_initial_angle = 90.0
radial_fill_degrees = 180.0

[node name="Close" type="TextureButton" parent="."]
layout_mode = 0
offset_right = 32.0
offset_bottom = 32.0
texture_normal = ExtResource("1_bar")
texture_hover = ExtResource("1_bar")

[node name="Frame" type="NinePatchRect" parent="."]
layout_mode = 0
offset_right = 200.0
offset_bottom = 100.0
texture = ExtResource("1_bar")
patch_margin_left = 8
patch_margin_top = 4
patch_margin_right = 8
patch_margin_bottom = 4
axis_stretch_horizontal = 1
draw_center = false

[node name="List" type="ScrollContainer" parent="."]
layout_mode = 0
offset_right = 100.0
offset_bottom = 100.0
horizontal_scroll_mode = 0
vertical_scroll_mode = 2
scroll_vertical = 12

[node name="Rows" type="VBoxContainer" parent="List"]
layout_mode = 2

[node name="Tabs" type="TabContainer" parent="."]
layout_mode = 0
offset_right = 300.0
offset_bottom = 200.0
current_tab = 1

[node name="Gear" type="Control" parent="Tabs"]
layout_mode = 2

[node name="Bag" type="Control" parent="Tabs"]
layout_mode = 2

[node name="Icon" type="Sprite2D" parent="."]
position = Vector2(100, 50)
scale = Vector2(2, 2)
texture = ExtResource("1_bar")

[node name="Tick" type="Timer" parent="."]
wait_time = 0.5
autostart = true

[node name="Once" type="Timer" parent="."]
wait_time = 2.0
one_shot = true

[node name="World" type="Node3D" parent="."]

[node name="Loose" type="Sprite2D" parent="World"]
texture = ExtResource("1_bar")

[node name="Floor" type="StaticBody3D" parent="World"]
collision_layer = 1
collision_mask = 3

[connection signal="pressed" from="Close" to="." method="_on_close_pressed"]
[connection signal="timeout" from="Tick" to="." method="_on_tick" flags=4 binds=[3]]
[connection signal="timeout" from="Once" to="Tabs/Bag" method="queue_free" flags=1]
"#;

/// A 16 × 8 picture.
fn png() -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbaImage::from_pixel(16, 8, image::Rgba([255, 255, 255, 255]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn hud_project() -> Project {
    let p = Project::new();
    p.write(
        "project.godot",
        "config_version=5\n\n[application]\n\nconfig/features=PackedStringArray(\"4.7\")\n\n[input]\n\njump={\n\"deadzone\": 0.2,\n\"events\": [Object(InputEventKey,\"resource_local_to_scene\":false,\"resource_name\":\"\",\"device\":-1,\"window_id\":0,\"alt_pressed\":false,\"shift_pressed\":false,\"ctrl_pressed\":false,\"meta_pressed\":false,\"pressed\":false,\"keycode\":0,\"physical_keycode\":32,\"key_label\":0,\"unicode\":32,\"location\":0,\"echo\":false,\"script\":null)\n]\n}\n",
    );
    p.bytes("art/bar.png", &png());
    p.write("hud.gd", "extends Control\n");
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
fn ui_nodes_map_onto_existing_widgets() {
    let p = hud_project();
    let doc = p.read();
    let level = scene(&doc, "scenes/hud.tscn");
    let entries = &doc.report.entries;
    let IxUiWidget::TextureProgress(bar) = &ui(level, "HP").widget else {
        panic!("a TextureProgressBar is a picture bar")
    };
    assert_eq!((bar.value, bar.min, bar.max), (40.0, 0.0, 100.0));
    assert_eq!(bar.fill, IxUiFill::Clockwise);
    assert!(bar.under.is_some() && bar.progress.is_some() && bar.over.is_some());
    assert_eq!((bar.radial_start_deg, bar.radial_sweep_deg), (90.0, 180.0));
    assert_reported(entries, "HP", "progress_tint", Severity::Approximated);
    let IxUiWidget::ImageButton {
        image: Some(_),
        mode: IxUiImageMode::Keep,
        states,
    } = &ui(level, "Close").widget
    else {
        panic!("{:?}", ui(level, "Close").widget)
    };
    // M21 21.77: the hover picture maps (Unreal's `FButtonStyle` brushes), so it isn't reported.
    assert!(states.hovered.is_some());
    assert!(
        !entries
            .iter()
            .any(|e| e.source_ref.object == "Close" && e.feature == "button_state_texture")
    );
    let IxUiWidget::NinePatch(frame) = &ui(level, "Frame").widget else {
        panic!("a NinePatchRect is a nine-part picture")
    };
    assert_eq!(frame.margins, [8.0, 4.0, 8.0, 4.0]);
    assert!(frame.tile_h && !frame.tile_v && !frame.draw_center);
    assert_eq!(
        ui(level, "List").widget,
        IxUiWidget::Scroll {
            horizontal: IxUiScrollBar::Never,
            vertical: IxUiScrollBar::Always,
            offset: [0.0, 12.0]
        }
    );
    assert!(ui(level, "List").clip, "a scroll box clips its content");
    assert_eq!(
        ui(level, "Tabs").widget,
        IxUiWidget::Tabs {
            selected: 1,
            titles: vec!["Gear".into(), "Bag".into()],
            styles: IxUiTabStyles::default(),
        }
    );
    let icon = ui(level, "Icon");
    assert_eq!(
        icon.placement,
        IxUiPlacement::Anchored {
            anchors: [0.0; 4],
            offsets: [84.0, 42.0, 116.0, 58.0],
            grow_h: IxUiGrow::End,
            grow_v: IxUiGrow::End,
            min_size: [0.0; 2],
        },
        "a centred 16×8 sprite at (100, 50) scaled 2×"
    );
    assert_reported(entries, "World/Loose", "sprite2d", Severity::Dropped);
    for kind in [
        "TextureProgressBar",
        "TextureButton",
        "NinePatchRect",
        "ScrollContainer",
        "TabContainer",
        "Sprite2D",
        "Timer",
    ] {
        assert!(
            !entries
                .iter()
                .any(|e| e.feature == format!("Unknown:{kind}")),
            "{kind} is mapped"
        );
    }

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "hud");
    let progress: UiProgress = get(entity(&s, "HP"), "UiProgress");
    progress.check().unwrap();
    assert_eq!(progress.fill, FillMode::Clockwise);
    assert!(progress.under.is_some() && progress.progress.is_some() && progress.over.is_some());
    assert!(progress.track.is_none() && progress.bar.is_none());
    assert_eq!(progress.radial.sweep_deg, 180.0);
    assert!(has(entity(&s, "Close"), "UiButton"));
    let _: UiButton = get(entity(&s, "Close"), "UiButton");
    let close: UiImage = get(entity(&s, "Close"), "UiImage");
    close.check().unwrap();
    let nine: UiNinePatch = get(entity(&s, "Frame"), "UiNinePatch");
    nine.check().unwrap();
    assert_eq!(nine.margins, [8, 4, 8, 4]);
    let scroll: UiScroll = get(entity(&s, "List"), "UiScroll");
    scroll.check().unwrap();
    assert_eq!(
        (scroll.horizontal, scroll.vertical),
        (ScrollBar::Never, ScrollBar::Always)
    );
    assert_eq!(scroll.offset, [0.0, 12.0]);
    let tabs: UiTabs = get(entity(&s, "Tabs"), "UiTabs");
    tabs.check().unwrap();
    assert_eq!((tabs.selected, tabs.titles.len()), (1, 2));
    let sprite: UiImage = get(entity(&s, "Icon"), "UiImage");
    sprite.check().unwrap();
    get::<UiNode>(entity(&s, "Icon"), "UiNode").check().unwrap();
}

#[test]
fn timers_become_engine_timers() {
    let p = hud_project();
    let doc = p.read();
    let level = scene(&doc, "scenes/hud.tscn");
    assert_eq!(
        component(node(level, "Tick"), "Timer"),
        &IxComponent::Timer(IxTimer {
            wait_s: 0.5,
            one_shot: false,
            autostart: true
        })
    );
    let plan = p.lower(&doc);
    let s = read_scene(&plan, "hud");
    let tick: concordia_terra::Timer = get(entity(&s, "Tick"), "Timer");
    assert_eq!(
        (tick.remaining, tick.period, tick.done),
        (0.5, Some(0.5), false)
    );
    let once: concordia_terra::Timer = get(entity(&s, "Once"), "Timer");
    assert_eq!((once.remaining, once.period), (2.0, None));
    assert!(once.done, "a timer that doesn't autostart waits stopped");
    assert_reported(
        &plan.report.entries,
        "Once",
        "Timer.autostart",
        Severity::Info,
    );
}

#[test]
fn connections_become_signal_links() {
    let p = hud_project();
    let doc = p.read();
    let level = scene(&doc, "scenes/hud.tscn");
    let IxComponent::SignalLinks(close) = component(node(level, "Close"), "SignalLinks") else {
        unreachable!()
    };
    assert_eq!(
        close,
        &vec![IxSignalLink {
            signal: "pressed".into(),
            target: "..".into(),
            method: "_on_close_pressed".into(),
            binds: Vec::new(),
            one_shot: false,
            deferred: false,
        }]
    );
    let IxComponent::SignalLinks(once) = component(node(level, "Once"), "SignalLinks") else {
        unreachable!()
    };
    assert_eq!(
        (once[0].target.as_str(), once[0].deferred),
        ("../Tabs/Bag", true)
    );
    let IxComponent::SignalLinks(tick) = component(node(level, "Tick"), "SignalLinks") else {
        unreachable!()
    };
    assert_eq!(
        (tick[0].binds.clone(), tick[0].one_shot),
        (vec!["3".to_owned()], true)
    );
    let entries = &doc.report.entries;
    let wired: Vec<_> = entries
        .iter()
        .filter(|e| e.feature == "connection")
        .collect();
    assert_eq!(wired.len(), 3, "{wired:#?}");
    // M21 21.92: `pressed` is handled on the input tick, as in Godot (Info; 21.91 was a tick late,
    // Approximated); the timers' `timeout` fires on Godot's tick (Info).
    let severity = |signal: &str| {
        let at = format!("signal:{signal}");
        let of: Vec<_> = wired
            .iter()
            .filter(|e| e.source_ref.property_path == at)
            .map(|e| e.severity)
            .collect();
        of
    };
    assert_eq!(severity("pressed"), vec![Severity::Info]);
    assert_eq!(severity("timeout"), vec![Severity::Info, Severity::Info]);
    assert!(wired.iter().any(|e| e.message.contains("UiPressed")));

    let plan = p.lower(&doc);
    let s = read_scene(&plan, "hud");
    let links: SignalLinks = get(entity(&s, "Close"), "SignalLinks");
    assert_eq!(links.links.len(), 1);
    assert_eq!(
        links.links[0].target,
        entity(&s, "HUD").id,
        "the target is the receiver's entity"
    );
    let to_bag: SignalLinks = get(entity(&s, "Once"), "SignalLinks");
    assert_eq!(to_bag.links[0].target, entity(&s, "Bag").id);
    assert_eq!(to_bag.links[0].method, "queue_free");
}

#[test]
fn project_settings_go_to_concordia_toml() {
    let p = hud_project();
    let doc = p.read();
    let plan = p.lower(&doc);
    let file = plan
        .files
        .iter()
        .find(|f| f.path == MANIFEST)
        .expect("concordia.toml is planned");
    let PlannedContent::TomlKeys(keys) = &file.content else {
        panic!("{:?}", file.content)
    };
    assert!(keys.iter().any(|k| k.table == "input"
        && k.key == "map"
        && k.value.as_str() == Some(&format!("{DEST}/project.input.ron"))));
    // M21 21.95: Godot's layers and masks go on each collider, so no layer pairs are set.
    assert!(
        !keys
            .iter()
            .any(|k| k.table == "physics" && k.key == "layer_pairs"),
        "{keys:?}"
    );
    let e = &plan.report.entries;
    assert!(
        !e.iter().any(|x| x.feature == "input_map"),
        "no NeedsAgent for the input map"
    );
    assert!(
        !e.iter()
            .any(|x| x.feature == "layer_pairs" && x.severity == Severity::NeedsAgent)
    );
    let text = concordia_interchange::lower::set_keys("", keys).unwrap();
    let parsed: toml::Table = toml::from_str(&text).unwrap();
    assert_eq!(
        parsed["input"]["map"].as_str(),
        Some(format!("{DEST}/project.input.ron").as_str())
    );
}

#[test]
fn quick_win_nodes_import_fast() {
    let p = hud_project();
    let start = Instant::now();
    for _ in 0..10 {
        let doc = p.read();
        let _ = p.lower(&doc);
    }
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "ten imports of a small HUD took {:?}",
        start.elapsed()
    );
}
