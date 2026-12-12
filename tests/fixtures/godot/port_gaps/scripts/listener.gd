extends Node3D
## Hears jumps from the keyboard or a pad and finds the stage on screen.

@onready var camera: Camera3D = $"../Camera"

var jumps := 0


func _unhandled_input(event: InputEvent) -> void:
	if event.is_action_pressed("jump"):
		jumps += 1
		get_viewport().set_input_as_handled()


func _process(_delta: float) -> void:
	var stage := camera.unproject_position(Vector3.ZERO)
	if Input.is_joy_button_pressed(0, JOY_BUTTON_A):
		print(stage)
