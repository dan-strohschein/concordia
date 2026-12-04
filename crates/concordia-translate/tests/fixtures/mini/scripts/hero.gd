class_name Hero
extends "res://scripts/base_actor.gd"
## The player character: every construct the structure output reports.

#region Signals
signal hit(amount: int)
signal died
#endregion

enum State { IDLE, WALK = 3 }

const Fx = preload("res://scripts/fx.gd")
const MAX_HEALTH := 10

@export var Health: int = MAX_HEALTH
@export_range(0.0, 1.0) var armor: float = 0.25
@export var weapon: Weapon
@export var tags: Dictionary[String, int] = {}
@onready var gem: Node3D = $Gem/Mesh
@onready var tree: AnimationTree = $AnimationTree
@onready var agent: NavigationAgent3D = $Agent

static var spawned := 0
var state: State = State.IDLE


static func clamp_health(value: int) -> int:
	return clampi(value, 0, MAX_HEALTH)


func _ready() -> void:
	spawned += 1
	hit.connect(_on_hit)


func _physics_process(delta: float) -> void:
	var next := agent.get_next_path_position()
	step((next - global_position).normalized())
	var space := get_world_3d().direct_space_state
	var query := PhysicsRayQueryParameters3D.create(global_position, next)
	var _ray := space.intersect_ray(query)
	tree.get("parameters/playback").travel("walk")


func take_hit(amount: int) -> void:
	Health = clamp_health(Health - amount)
	hit.emit(amount)
	if Health == 0:
		emit_signal("died")
		Score.add(1)


func _on_hit(_amount: int) -> void:
	var tween := create_tween()
	tween.tween_property(gem, "scale", Vector3.ONE * 1.2, 0.1)
	Engine.time_scale = 0.5
	await get_tree().create_timer(0.2).timeout
	Engine.time_scale = 1.0
	await died
	queue_free()


class Stats extends RefCounted:
	var kills := 0

	func record() -> void:
		kills += 1
