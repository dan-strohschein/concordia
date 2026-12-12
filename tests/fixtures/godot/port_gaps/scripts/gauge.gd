extends Control
## A round gauge painted by hand.

var level := 0.5


func set_level(value: float) -> void:
	level = value
	queue_redraw()


func _draw() -> void:
	var middle := size * 0.5
	draw_rect(Rect2(Vector2.ZERO, size), Color(0, 0, 0, 0.5))
	draw_arc(middle, 20.0, 0.0, TAU * level, 32, Color.GOLD, 3.0, true)
	draw_circle(middle, 4.0, Color.WHITE)
	draw_line(middle, middle + Vector2(0, -18), Color.RED, 2.0)
