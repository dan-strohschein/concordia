//! M21 21.28 acceptance: a GDScript that handles input events (`_unhandled_input`,
//! `is_action_pressed`, `set_input_as_handled`), polls a joypad and projects between the world
//! and the screen (`unproject_position`, `project_ray_*`, the mouse position and viewport size)
//! resolves every one of those calls to a `Mapped` entry.

use concordia_translate::gdscript::{ApiStatus, structure};
use concordia_translate::maps::Maps;

const PLAYER: &str = r#"extends Node3D

@onready var camera: Camera3D = $Camera

var paused := false

func _unhandled_input(event: InputEvent) -> void:
	if event.is_action_pressed("pause"):
		paused = not paused
		get_viewport().set_input_as_handled()
	if event.is_action_released("fire"):
		print(event.as_text())

func _process(_delta: float) -> void:
	var screen := camera.unproject_position(Vector3(1, 0, 2))
	var behind := camera.is_position_behind(Vector3(1, 0, 2))
	var mouse := get_viewport().get_mouse_position()
	var size := get_viewport().get_visible_rect().size
	var from := camera.project_ray_origin(mouse)
	var dir := camera.project_ray_normal(mouse)
	var move := Input.get_vector("left", "right", "up", "down")
	if Input.is_joy_button_pressed(0, JOY_BUTTON_A):
		print(screen, behind, size, from, dir, move)
"#;

const CALLS: [&str; 12] = [
    "InputEvent.is_action_pressed",
    "InputEvent.is_action_released",
    "InputEvent.as_text",
    "Viewport.set_input_as_handled",
    "Node.get_viewport",
    "Camera3D.unproject_position",
    "Camera3D.is_position_behind",
    "Camera3D.project_ray_origin",
    "Camera3D.project_ray_normal",
    "Viewport.get_mouse_position",
    "Input.get_vector",
    "Input.is_joy_button_pressed",
];

#[test]
fn an_input_handling_and_projecting_script_maps_every_call() {
    let maps = Maps::builtin().unwrap();
    let s = structure(PLAYER, &maps.api).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    for expected in CALLS {
        let call = s
            .api_calls
            .iter()
            .find(|c| c.godot == expected)
            .unwrap_or_else(|| panic!("{expected} not found in {:#?}", s.api_calls));
        assert_eq!(call.status, ApiStatus::Mapped, "{expected}");
    }
    let visible = s
        .api_calls
        .iter()
        .find(|c| c.godot == "Viewport.get_visible_rect")
        .map(|c| c.status);
    assert_eq!(visible, Some(ApiStatus::Mapped), "{:#?}", s.api_calls);
}

/// The callbacks and the event properties a handler reads have entries an agent can follow.
#[test]
fn input_callbacks_and_event_properties_have_mapped_entries() {
    let maps = Maps::builtin().unwrap();
    for key in [
        "Node._input",
        "Node._unhandled_input",
        "Node._unhandled_key_input",
        "InputEventKey.keycode",
        "InputEventMouseButton.button_index",
        "InputEventMouse.position",
        "InputEventMouseMotion.relative",
        "InputEventJoypadButton.button_index",
        "InputEventJoypadMotion.axis_value",
        "InputEventAction.action",
    ] {
        let (class, member) = key.rsplit_once('.').unwrap();
        let entry = maps
            .api
            .resolve_member(class, member)
            .unwrap_or_else(|| panic!("no entry for {key}"));
        assert_eq!(entry.status, ApiStatus::Mapped, "{key}");
    }
    assert!(maps.idioms.get("input_event").is_some());
}
