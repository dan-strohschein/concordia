extends Node3D
## A door that swings open about its hinge once a body enters its trigger.

signal opened

@export var hinge: Node3D
@export var trigger: Area3D
@export var open_yaw_degrees: float = -100.0
@export var speed_degrees_per_second: float = 90.0

var is_open: bool = false


func _ready() -> void:
	trigger.body_entered.connect(_on_body_entered)


func _physics_process(delta: float) -> void:
	if not is_open:
		return
	var target := deg_to_rad(open_yaw_degrees)
	hinge.rotation.y = move_toward(hinge.rotation.y, target, deg_to_rad(speed_degrees_per_second) * delta)


func _on_body_entered(_body: Node3D) -> void:
	if is_open:
		return
	is_open = true
	opened.emit()
