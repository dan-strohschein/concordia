extends CharacterBody3D
## Moves the player from a scripted input file, one physics tick at a time.
## Each line of the file is `<tick> <action> press|release` (ticks from 1; `#` starts a comment).

@export_file("*.inputs") var input_path: String = ""
@export var speed: float = 4.0
@export var animation_tree: AnimationTree

var _tick: int = 0
var _events: Dictionary = {}

@onready var _gravity: float = ProjectSettings.get_setting("physics/3d/default_gravity")


func _ready() -> void:
	if input_path != "":
		_events = _read_events(input_path)


func _physics_process(delta: float) -> void:
	_tick += 1
	for event: Array in _events.get(_tick, []):
		if event[1]:
			Input.action_press(event[0])
		else:
			Input.action_release(event[0])
	var input := Input.get_vector("move_left", "move_right", "move_forward", "move_back")
	velocity.x = input.x * speed
	velocity.z = input.y * speed
	velocity.y = 0.0 if is_on_floor() else velocity.y - _gravity * delta
	move_and_slide()
	_animate(input != Vector2.ZERO)


func _animate(moving: bool) -> void:
	if animation_tree == null:
		return
	animation_tree.set("parameters/locomotion/conditions/moving", moving)
	animation_tree.set("parameters/locomotion/conditions/stopped", not moving)


func _read_events(path: String) -> Dictionary:
	var events := {}
	for line in FileAccess.get_file_as_string(path).split("\n"):
		var words := line.get_slice("#", 0).split(" ", false)
		if words.size() != 3:
			continue
		var tick := words[0].to_int()
		if not events.has(tick):
			events[tick] = []
		events[tick].append([words[1], words[2] == "press"])
	return events
