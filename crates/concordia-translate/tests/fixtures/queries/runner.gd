extends CharacterBody3D

const JUMP_VELOCITY := 4.5

@onready var skeleton: Skeleton3D = $Skeleton3D
@onready var ray: RayCast3D = $RayCast3D


func _physics_process(_delta: float) -> void:
	if is_on_floor():
		velocity.y = JUMP_VELOCITY
	move_and_slide()
	if is_on_wall():
		print(get_wall_normal())


func sees(target: Vector3) -> bool:
	var space := get_world_3d().direct_space_state
	var query := PhysicsRayQueryParameters3D.create(global_position, target)
	var hit := space.intersect_ray(query)
	return hit.is_empty()


func hand() -> Transform3D:
	var bone := skeleton.find_bone("hand")
	return skeleton.get_bone_global_pose(bone)


func blocked() -> bool:
	ray.force_raycast_update()
	return ray.is_colliding()
