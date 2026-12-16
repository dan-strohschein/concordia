class_name Spawner
extends Node
## Named only as a variable's type.


func spawn_one() -> Node:
	var made := Node.new()
	add_child(made)
	return made
