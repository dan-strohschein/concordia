//! `project.godot` sections, keys and input events.

use concordia_import_godot::ResPath;
use concordia_import_godot::project::{InputEventKind, Modifiers, ProjectSettings};
use concordia_import_godot::text::GodotVariant;

use crate::support::fixture;

#[test]
fn project_godot_sections_and_input_events_parse() {
    let project = ProjectSettings::parse(&fixture("project.godot")).expect("project.godot");
    assert_eq!(project.config_version, Some(5));
    let names: Vec<_> = project
        .text
        .sections
        .iter()
        .map(|s| s.tag.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "application",
            "audio",
            "autoload",
            "display",
            "input",
            "layer_names",
            "physics"
        ]
    );
    assert_eq!(
        project.get("application/config/name").map(|p| &p.value),
        Some(&GodotVariant::String("Fixture Game".into()))
    );
    assert!(project.get("application/config/missing").is_none());

    let actions = project.input_actions().expect("input");
    assert_eq!(
        actions.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        ["move_up", "attack"]
    );
    let up = &actions[0];
    assert_eq!(up.deadzone, Some(0.2));
    assert_eq!(up.events.len(), 2);
    assert_eq!(up.events[0].class, "InputEventKey");
    assert_eq!(
        up.events[0].kind,
        InputEventKind::Key {
            keycode: 0,
            physical_keycode: 87,
            key_label: 0,
            unicode: 119,
            modifiers: Modifiers::default(),
        }
    );
    assert_eq!(
        up.events[1].kind,
        InputEventKind::JoypadMotion {
            axis: 1,
            axis_value: -1.0
        }
    );
    let attack = &actions[1];
    assert_eq!(
        attack.events[0].kind,
        InputEventKind::MouseButton {
            button_index: 1,
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        }
    );
    assert_eq!(
        attack.events[1].kind,
        InputEventKind::JoypadButton { button_index: 2 }
    );
    assert!(
        attack.events[1]
            .properties
            .iter()
            .any(|(k, v)| k == "pressure" && *v == GodotVariant::Float(0.0))
    );

    let autoloads = project.autoloads().expect("autoload");
    let autos: Vec<_> = autoloads
        .iter()
        .map(|a| (a.name.as_str(), a.path.as_str(), a.singleton))
        .collect();
    assert_eq!(
        autos,
        [
            ("Game", "res://scripts/game.gd", true),
            ("Helpers", "res://scripts/helpers.gd", false)
        ]
    );

    let display = project.display().expect("display");
    assert_eq!(
        (display.viewport_width, display.viewport_height),
        (Some(640), Some(360))
    );
    assert_eq!(
        (
            display.window_width_override,
            display.window_height_override
        ),
        (Some(1280), Some(720))
    );
    assert_eq!(display.stretch_mode.as_deref(), Some("canvas_items"));
    assert_eq!(display.stretch_aspect.as_deref(), Some("expand"));
    assert_eq!(display.stretch_scale, Some(2.0));

    let layers = project.layer_names().expect("layer_names");
    let layers: Vec<_> = layers
        .iter()
        .map(|l| (l.category.as_str(), l.layer.get(), l.name.as_str()))
        .collect();
    assert_eq!(
        layers,
        [
            ("3d_physics", 1, "world"),
            ("3d_physics", 2, "player"),
            ("3d_render", 3, "effects")
        ]
    );

    let physics = project.physics().expect("physics");
    assert_eq!(physics.ticks_per_second, Some(120));
    assert_eq!(physics.default_gravity_3d, Some(12.5));
    assert_eq!(physics.default_gravity_vector_3d, Some([0.0, -1.0, 0.0]));

    let audio = project.audio().expect("audio");
    assert_eq!(
        audio.default_bus_layout,
        Some(ResPath::new("res://audio/bus_layout.tres").expect("path"))
    );
    assert_eq!(audio.panning_strength_3d, Some(0.75));
}

#[test]
fn project_settings_of_the_wrong_type_are_errors_with_spans() {
    let src = "config_version=5\n\n[display]\n\nwindow/size/viewport_width=\"wide\"\n";
    let project = ProjectSettings::parse(src).expect("parses");
    let err = project.display().unwrap_err();
    assert_eq!(err.span.line_col(src).line, 5);
    let bad_layer =
        ProjectSettings::parse("[layer_names]\n3d_physics/layer_0=\"x\"\n").expect("parses");
    assert!(bad_layer.layer_names().is_err());
    let bad_event =
        ProjectSettings::parse("[input]\njump={\n\"events\": [1]\n}\n").expect("parses");
    assert!(bad_event.input_actions().is_err());
}
