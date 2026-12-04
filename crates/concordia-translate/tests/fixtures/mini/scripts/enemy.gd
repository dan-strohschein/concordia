extends BaseActor
## An enemy that walks at the hero.


func _physics_process(_delta: float) -> void:
	step(Vector3.FORWARD)
