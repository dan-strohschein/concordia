class_name BaseActor
extends CharacterBody3D
## Shared movement for actors.

@export var speed: float = 3.0


func step(direction: Vector3) -> void:
	velocity = direction * speed
	move_and_slide()
