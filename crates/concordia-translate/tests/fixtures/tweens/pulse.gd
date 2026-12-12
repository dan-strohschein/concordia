extends Node3D

var _pulse: Tween


func pulse() -> void:
	if _pulse and _pulse.is_valid():
		_pulse.kill()
	_pulse = create_tween().set_parallel(true).set_ignore_time_scale(true)
	_pulse.tween_property(self, "scale", Vector3.ONE * 1.5, 0.2).set_trans(Tween.TRANS_BACK).set_ease(Tween.EASE_OUT)
	_pulse.tween_method(_set_glow, 0.0, 1.0, 0.2).set_delay(0.05)
	_pulse.chain().tween_interval(0.1)
	_pulse.chain().tween_callback(_done.bind(3))
	_pulse.set_loops(2)
	_pulse.finished.connect(_on_finished)


func fade() -> void:
	var tween := create_tween()
	tween.tween_property(self, "position", Vector3.UP, 0.5).as_relative().from(Vector3.ZERO)
	tween.parallel().tween_method(_set_glow, 1.0, 0.0, 0.5)
	tween.chain().tween_callback(queue_free)


func _set_glow(_v: float) -> void:
	pass


func _done(_n: int) -> void:
	pass


func _on_finished() -> void:
	pass
