extends "base.gd"
## The only script a scene attaches; the rest are reached from it.

const Util = preload("helpers/util.gd")

var helper := Util.new()
var spawner: Spawner


func _ready() -> void:
	var total := Lib.sum([1, 2])
	Bus.announce(total)
	helper.tidy()
	spawner.spawn_one()
	spawner.queue_free()
	greet()
	var biggest := maxi(total, 3)
	var made := Lib.new()
	made.sum([biggest])
