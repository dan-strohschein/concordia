extends Node
## The autoload `Bus`.

signal announced(value: int)


func announce(value: int) -> void:
	announced.emit(value)
