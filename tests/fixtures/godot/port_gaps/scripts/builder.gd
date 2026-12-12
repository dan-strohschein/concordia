extends Node3D
## Builds a ramp mesh, its material and a scatter of stones at run time; the timer reseeds them.

@export var stone: Mesh

var _stones: MultiMesh


func _ready() -> void:
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	for corner in [Vector3(0, 0, 0), Vector3(1, 0, 0), Vector3(0, 1, 0)]:
		st.set_normal(Vector3.BACK)
		st.set_color(Color.WHITE)
		st.add_vertex(corner)
	var ramp := st.commit()
	var mat := StandardMaterial3D.new()
	mat.albedo_color = Color(0.1, 0.9, 0.2)
	mat.roughness = 0.5
	var mi := MeshInstance3D.new()
	mi.mesh = ramp
	mi.material_override = mat
	add_child(mi)
	_stones = MultiMesh.new()
	_stones.transform_format = MultiMesh.TRANSFORM_3D
	_stones.use_colors = true
	_stones.mesh = stone
	_stones.instance_count = 8
	_scatter()
	var field := MultiMeshInstance3D.new()
	field.multimesh = _stones
	add_child(field)


func _scatter() -> void:
	for i in _stones.instance_count:
		_stones.set_instance_transform(i, Transform3D(Basis(), Vector3(i, 0, -2)))
		_stones.set_instance_color(i, Color(0.6, 0.6, 0.6))


func _on_timer_timeout() -> void:
	_scatter()
