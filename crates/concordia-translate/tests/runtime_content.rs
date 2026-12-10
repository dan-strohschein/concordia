//! M21 21.9 acceptance: a GDScript that builds a level at run time (MeshInstance3D, ArrayMesh,
//! SurfaceTool, StandardMaterial3D, ShaderMaterial, OmniLight3D) resolves every one of those
//! calls to a map entry an agent can follow: none is left `Unmapped` or `Unresolved`.

use concordia_translate::gdscript::{ApiStatus, structure};
use concordia_translate::maps::Maps;

const LEVEL: &str = r#"extends Node3D

var shader := preload("res://water.gdshader")

func _ready() -> void:
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	for z in 4:
		for x in 4:
			st.set_normal(Vector3.UP)
			st.set_uv(Vector2(x, z) / 4.0)
			st.set_color(Color.WHITE)
			st.add_vertex(Vector3(x, 0, z))
	for i in 3:
		st.add_index(i)
	st.generate_normals()
	var floor_mesh := st.commit()
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	var walls := ArrayMesh.new()
	walls.clear_surfaces()
	walls.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	var mat := StandardMaterial3D.new()
	mat.albedo_color = Color(0.8, 0.2, 0.1)
	mat.roughness = 0.4
	var water := ShaderMaterial.new()
	water.shader = shader
	water.set_shader_parameter("tint", Color.BLUE)
	var mi := MeshInstance3D.new()
	mi.mesh = floor_mesh
	mi.material_override = mat
	add_child(mi)
	for i in 3:
		var lamp := OmniLight3D.new()
		lamp.omni_range = 6.0
		add_child(lamp)
"#;

const CLASSES: [&str; 6] = [
    "MeshInstance3D",
    "ArrayMesh",
    "SurfaceTool",
    "StandardMaterial3D",
    "ShaderMaterial",
    "OmniLight3D",
];

#[test]
fn a_runtime_level_script_needs_no_agent_for_its_content_calls() {
    let maps = Maps::builtin().unwrap();
    let s = structure(LEVEL, &maps.api).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let content: Vec<_> = s
        .api_calls
        .iter()
        .filter(|c| {
            let class = c.godot.split('.').next().unwrap_or_default();
            CLASSES.contains(&class) || c.godot == "Node.add_child"
        })
        .collect();
    for expected in [
        "SurfaceTool.new",
        "SurfaceTool.begin",
        "SurfaceTool.set_normal",
        "SurfaceTool.set_uv",
        "SurfaceTool.set_color",
        "SurfaceTool.add_vertex",
        "SurfaceTool.add_index",
        "SurfaceTool.generate_normals",
        "SurfaceTool.commit",
        "ArrayMesh.new",
        "ArrayMesh.clear_surfaces",
        "ArrayMesh.add_surface_from_arrays",
        "StandardMaterial3D.new",
        "ShaderMaterial.new",
        "ShaderMaterial.set_shader_parameter",
        "MeshInstance3D.new",
        "OmniLight3D.new",
        "Node.add_child",
    ] {
        assert!(
            content.iter().any(|c| c.godot == expected),
            "{expected} not found in {:#?}",
            s.api_calls
        );
    }
    let open: Vec<_> = content
        .iter()
        .filter(|c| matches!(c.status, ApiStatus::Unmapped | ApiStatus::Unresolved))
        .map(|c| &c.godot)
        .collect();
    assert!(open.is_empty(), "calls an agent must map by hand: {open:?}");
    let entry = |key: &str| maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
    for property in [
        "MeshInstance3D.mesh",
        "GeometryInstance3D.material_override",
        "BaseMaterial3D.albedo_color",
        "BaseMaterial3D.roughness",
        "ShaderMaterial.shader",
        "OmniLight3D.omni_range",
    ] {
        assert_eq!(entry(property).status, ApiStatus::Mapped, "{property}");
    }
}
