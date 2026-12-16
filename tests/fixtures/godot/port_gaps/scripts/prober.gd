extends Node3D
## Probes the ground below it and pauses the game on request.


func ground_below() -> float:
	var space := get_world_3d().direct_space_state
	var query := PhysicsRayQueryParameters3D.create(global_position, global_position + Vector3.DOWN * 10.0)
	var hit: Dictionary = space.intersect_ray(query)
	if hit.is_empty():
		return -1.0
	return global_position.y - hit.position.y


func set_paused(on: bool) -> void:
	var tree: SceneTree = get_tree()
	tree.paused = on
