extends Node
## The run's score (autoload `Score`).

signal changed(points: int)

var points: int = 0


func add(amount: int) -> void:
	points += amount
	changed.emit(points)
