extends Area3D
## A collectable gem: bobs and spins; the player's overlap adds to the score and deactivates it.

signal collected

@export var score_value: int = 1
@export var bob_height: float = 0.15
@export var bob_hz: float = 0.5
@export var spin_degrees_per_second: float = 90.0
@export var loot: LootTable

var active: bool = true
var _tick: int = 0

@onready var _gem: Node3D = $Gem
@onready var _sound: AudioStreamPlayer3D = $Sound


func _ready() -> void:
	body_entered.connect(_on_body_entered)


func _physics_process(_delta: float) -> void:
	if not active:
		return
	_tick += 1
	var t := float(_tick) / Engine.physics_ticks_per_second
	_gem.position.y = bob_height * sin(TAU * bob_hz * t)
	_gem.rotation.y = wrapf(deg_to_rad(spin_degrees_per_second) * t, -PI, PI)


func _on_body_entered(_body: Node3D) -> void:
	if not active:
		return
	active = false
	GameState.add_score(score_value)
	set_deferred("monitoring", false)
	_gem.hide()
	_sound.play()
	collected.emit()
