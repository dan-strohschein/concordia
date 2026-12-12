extends Node3D
## Bounces once when the timer fires.

var _bounce: Tween


func bounce() -> void:
	if _bounce and _bounce.is_valid():
		_bounce.kill()
	_bounce = create_tween()
	_bounce.tween_property(self, "position", Vector3.UP, 0.25).as_relative().set_trans(Tween.TRANS_QUAD).set_ease(Tween.EASE_OUT)
	_bounce.chain().tween_property(self, "position", Vector3.DOWN, 0.25).as_relative()
	_bounce.chain().tween_callback(_landed)


func _landed() -> void:
	pass
