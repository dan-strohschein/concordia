//! `project.godot` settings (M5 5.4b): the input map, autoloads, display stretch, layer names
//! and the physics tick.

use concordia_input::{
    AxisSide, Binding, GamepadAxis, GamepadButton, InputMap, KeyCode, Modifier, MouseButton,
};
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;

use crate::support::*;

const PROJECT: &str = r#"config_version=5

[application]

config/name="Fixture"
config/features=PackedStringArray("4.7")

[autoload]

GameState="*res://scripts/game_state.gd"
Music="res://scripts/music.gd"
Hud="*res://scenes/hud.tscn"

[display]

window/size/viewport_width=1280
window/size/viewport_height=720
window/stretch/mode="canvas_items"
window/stretch/aspect="expand"

[input]

move_forward={
"deadzone": 0.2,
"events": [Object(InputEventKey,"resource_local_to_scene":false,"resource_name":"","device":-1,"window_id":0,"alt_pressed":false,"shift_pressed":false,"ctrl_pressed":false,"meta_pressed":false,"pressed":false,"keycode":0,"physical_keycode":87,"key_label":0,"unicode":119,"location":0,"echo":false,"script":null)
, Object(InputEventKey,"resource_local_to_scene":false,"resource_name":"","device":-1,"window_id":0,"alt_pressed":false,"shift_pressed":false,"ctrl_pressed":false,"meta_pressed":false,"pressed":false,"keycode":4194320,"physical_keycode":0,"key_label":0,"unicode":0,"location":0,"echo":false,"script":null)
, Object(InputEventJoypadMotion,"resource_local_to_scene":false,"resource_name":"","device":-1,"axis":1,"axis_value":-1.0,"script":null)
]
}
quick_save={
"deadzone": 0.5,
"events": [Object(InputEventKey,"resource_local_to_scene":false,"resource_name":"","device":-1,"window_id":0,"alt_pressed":false,"shift_pressed":false,"ctrl_pressed":true,"meta_pressed":false,"pressed":false,"keycode":0,"physical_keycode":4194336,"key_label":0,"unicode":0,"location":0,"echo":false,"script":null)
]
}
attack={
"deadzone": 0.5,
"events": [Object(InputEventMouseButton,"resource_local_to_scene":false,"resource_name":"","device":-1,"window_id":0,"alt_pressed":false,"shift_pressed":false,"ctrl_pressed":false,"meta_pressed":false,"button_mask":0,"position":Vector2(0, 0),"global_position":Vector2(0, 0),"factor":1.0,"button_index":1,"canceled":false,"pressed":true,"double_click":false,"script":null)
, Object(InputEventJoypadButton,"resource_local_to_scene":false,"resource_name":"","device":-1,"button_index":2,"pressure":0.0,"pressed":true,"script":null)
]
}

[layer_names]

3d_physics/layer_1="world"
3d_physics/layer_3="props"
3d_render/layer_1="visible"

[physics]

common/physics_ticks_per_second=30
3d/physics_engine="Jolt Physics"
"#;

fn project() -> Project {
    let p = Project::new();
    p.write("project.godot", PROJECT);
    p.write("scripts/game_state.gd", "extends Node\nvar score := 0\n");
    p.write("scripts/music.gd", "extends Node\n");
    p.write(
        "scenes/hud.tscn",
        "[gd_scene format=3]\n\n[node name=\"Hud\" type=\"Control\"]\n",
    );
    p
}

fn find<'r>(doc: &'r IxDocument, object: &str, feature: &str) -> &'r ReportEntry {
    doc.report
        .entries
        .iter()
        .find(|e| e.source_ref.object == object && e.feature == feature)
        .unwrap_or_else(|| panic!("no {object} {feature}: {:#?}", doc.report.entries))
}

#[test]
fn project_godot_input_map_maps_to_engine_bindings() {
    let p = project();
    let doc = p.read();
    let names: Vec<&str> = doc.input.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(
        names,
        ["move_forward", "quick_save", "attack"],
        "same names, same order"
    );
    let forward = &doc.input[0];
    assert_eq!(forward.deadzone, Some(0.2));
    assert_eq!(
        forward.bindings,
        [
            IxInputBinding::Key {
                code: "KeyW".into(),
                modifiers: vec![]
            },
            IxInputBinding::Key {
                code: "ArrowUp".into(),
                modifiers: vec![]
            },
            IxInputBinding::GamepadAxis {
                axis: 1,
                direction: -1.0
            },
        ]
    );
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let file = plan
        .files
        .iter()
        .find(|f| f.path == format!("{DEST}/project.input.ron"))
        .expect("the input map file");
    let concordia_interchange::lower::PlannedContent::Text(text) = &file.content else {
        panic!("text")
    };
    let map = InputMap::parse(text).unwrap();
    assert_eq!(
        map.actions["move_forward"].bindings,
        [
            Binding::Key(KeyCode::W),
            Binding::Key(KeyCode::ArrowUp),
            Binding::GamepadAxis {
                axis: GamepadAxis::LeftY,
                side: AxisSide::Positive,
                dead_zone: 0.2
            }
        ],
        "Godot's left stick up (axis 1, -1) is the engine's +y; the action's deadzone carries over"
    );
    assert_eq!(
        map.actions["quick_save"].bindings,
        [Binding::Chord {
            modifiers: vec![Modifier::Control],
            key: KeyCode::F5
        }]
    );
    assert_eq!(
        map.actions["attack"].bindings,
        [
            Binding::MouseButton(MouseButton::Left),
            Binding::GamepadButton(GamepadButton::West)
        ],
        "JOY_BUTTON_X (2) is the west face button"
    );
    let dropped: Vec<_> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.severity == Severity::Dropped && e.feature.starts_with("gamepad"))
        .collect();
    assert!(dropped.is_empty(), "joypad bindings are kept: {dropped:?}");
}

#[test]
fn project_godot_autoloads_become_singleton_resources() {
    let p = project();
    let doc = p.read();
    let unit = |id: &str| {
        doc.scripts
            .iter()
            .find(|s| s.unit_id == id)
            .unwrap_or_else(|| panic!("no unit {id}: {:?}", doc.scripts))
    };
    assert_eq!(
        unit("scripts/game_state.gd").singleton.as_deref(),
        Some("GameState")
    );
    assert_eq!(
        unit("scripts/music.gd").singleton,
        None,
        "without * the autoload has no global name"
    );
    assert_eq!(find(&doc, "Music", "autoload").severity, Severity::Info);
    assert_eq!(find(&doc, "Hud", "autoload").severity, Severity::NeedsAgent);
    let units = StubUnits.unit(unit("scripts/game_state.gd")).unwrap();
    assert!(units.text.contains("GameState"), "{}", units.text);
}

#[test]
fn project_display_stretch_settings_map_to_ui_scaling() {
    let p = project();
    let doc = p.read();
    let ui = doc.ui.expect("UI scaling");
    assert_eq!(ui.canvas, [1280.0, 720.0]);
    assert_eq!(ui.stretch, IxStretch::Scale);
    assert_eq!(ui.aspect, IxAspect::Expand);
    let root = ui_root(&ui).unwrap();
    assert_eq!(root.canvas, [1280.0, 720.0]);
    // Godot's defaults: 1152×648, no stretch, keep.
    let bare = Project::new().read().ui.expect("defaults");
    assert_eq!(bare.canvas, [1152.0, 648.0]);
    assert_eq!(bare.stretch, IxStretch::Disabled);
    assert_eq!(bare.aspect, IxAspect::Keep);
    // M21 21.96: `rendering/viewport/hdr_2d` (default off) is the UI's blend space.
    assert_eq!(bare.blend_space, IxUiBlendSpace::Srgb);
    let hdr = Project::new();
    hdr.write(
        "project.godot",
        "config_version=5\n\n[rendering]\n\nviewport/hdr_2d=true\n",
    );
    let doc = hdr.read();
    assert_eq!(doc.ui.expect("UI").blend_space, IxUiBlendSpace::Linear);
    let entry = find(&doc, "rendering", "ui_blend_space");
    assert_eq!(entry.severity, Severity::Info);
    assert_eq!(entry.source_ref.property_path, "viewport/hdr_2d");
}

#[test]
fn layer_names_and_the_physics_tick_go_to_physics_settings() {
    let doc = project().read();
    assert_eq!(doc.physics.layer_names, ["world", "", "props"]);
    assert!((doc.physics.fixed_timestep.unwrap() - 1.0 / 30.0).abs() < 1e-9);
    assert_eq!(
        find(&doc, "3d_render/layer_1", "layer_names").severity,
        Severity::Dropped
    );
}

const EDGES: &str = r#"config_version=5

[application]

config/name="Edges"
config/features=PackedStringArray("4.7")

[display]

window/size/viewport_width=0
window/size/viewport_height=-5
window/stretch/mode="canvas_items"
window/stretch/scale=2.0

[input]

back={
"deadzone": 0.5,
"events": [Object(InputEventMouseButton,"resource_local_to_scene":false,"resource_name":"","device":-1,"window_id":0,"alt_pressed":false,"shift_pressed":false,"ctrl_pressed":false,"meta_pressed":false,"button_mask":0,"position":Vector2(0, 0),"global_position":Vector2(0, 0),"factor":1.0,"button_index":8,"canceled":false,"pressed":true,"double_click":false,"script":null)
, Object(InputEventMouseButton,"resource_local_to_scene":false,"resource_name":"","device":-1,"window_id":0,"alt_pressed":false,"shift_pressed":false,"ctrl_pressed":false,"meta_pressed":false,"button_mask":0,"position":Vector2(0, 0),"global_position":Vector2(0, 0),"factor":1.0,"button_index":9,"canceled":false,"pressed":true,"double_click":false,"script":null)
]
}
slot={
"deadzone": 0.5,
"events": [Object(InputEventKey,"resource_local_to_scene":false,"resource_name":"","device":-1,"window_id":0,"alt_pressed":false,"shift_pressed":false,"ctrl_pressed":false,"meta_pressed":true,"pressed":false,"keycode":0,"physical_keycode":49,"key_label":0,"unicode":0,"location":0,"echo":false,"script":null)
]
}

[physics]

common/physics_ticks_per_second=0
"#;

/// Edge values, against Godot's documentation: `MouseButton` 8 and 9 are the extra buttons
/// (back, forward), `KEY_0` is 48, `meta_pressed` is the Super/Command key, a tick rate of 0
/// isn't a rate, a viewport size must be positive (else Godot's 1152×648), and an extra
/// `window/stretch/scale` isn't applied.
#[test]
fn input_display_and_tick_edges_follow_godots_documentation() {
    let p = Project::new();
    p.write("project.godot", EDGES);
    let doc = p.read();
    let action = |name: &str| doc.input.iter().find(|a| a.name == name).unwrap();
    assert_eq!(
        action("back").bindings,
        [
            IxInputBinding::MouseButton {
                button: IxMouseButton::Back,
                modifiers: vec![]
            },
            IxInputBinding::MouseButton {
                button: IxMouseButton::Forward,
                modifiers: vec![]
            },
        ]
    );
    assert_eq!(
        action("slot").bindings,
        [IxInputBinding::Key {
            code: "Digit1".into(),
            modifiers: vec![IxModifier::Super]
        }]
    );
    assert_eq!(doc.physics.fixed_timestep, None);
    assert_eq!(
        find(&doc, "physics", "fixed_timestep").severity,
        Severity::Dropped
    );
    let ui = doc.ui.unwrap();
    assert_eq!(ui.canvas, [1152.0, 648.0]);
    let scale = doc
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.property_path == "window/stretch/scale")
        .expect("the extra scale is reported");
    assert_eq!(scale.severity, Severity::Approximated);
}
