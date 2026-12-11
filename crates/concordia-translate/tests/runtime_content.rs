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

const SURFACES: &str = r#"extends Node3D

func _ready() -> void:
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	var rooms := ArrayMesh.new()
	rooms.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	rooms.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	var red := StandardMaterial3D.new()
	var green := StandardMaterial3D.new()
	rooms.surface_set_material(0, red)
	rooms.surface_set_material(1, green)
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	st.set_material(red)
	st.commit(rooms)
	var mi := MeshInstance3D.new()
	mi.mesh = rooms
	for i in rooms.get_surface_count():
		mi.set_surface_override_material(i, rooms.surface_get_material(i))
	print(mi.get_surface_override_material(0))
"#;

#[test]
fn a_multi_surface_mesh_script_maps_every_surface_call() {
    let maps = Maps::builtin().unwrap();
    let s = structure(SURFACES, &maps.api).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let status = |key: &str| {
        s.api_calls
            .iter()
            .find(|c| c.godot.ends_with(key))
            .map(|c| c.status)
            .unwrap_or_else(|| panic!("{key} not found in {:#?}", s.api_calls))
    };
    for key in [
        "ArrayMesh.add_surface_from_arrays",
        ".surface_set_material",
        ".surface_get_material",
        ".get_surface_count",
        "SurfaceTool.set_material",
        "SurfaceTool.commit",
        "MeshInstance3D.set_surface_override_material",
        "MeshInstance3D.get_surface_override_material",
    ] {
        assert_eq!(status(key), ApiStatus::Mapped, "{key}");
    }
    let entry = |key: &str| maps.api.entry(key).unwrap_or_else(|| panic!("{key}"));
    assert_eq!(
        entry("ArrayMesh.surface_update_vertex_region").status,
        ApiStatus::Partial,
        "raw vertex bytes have no exact counterpart"
    );
}

const LABELS: &str = r#"extends Node3D

@export var icon: Texture2D

func _ready() -> void:
	for i in 3:
		var tag := Label3D.new()
		tag.text = "+%d" % i
		tag.font_size = 48
		tag.modulate = Color.YELLOW
		tag.billboard = 1
		tag.no_depth_test = true
		add_child(tag)
	var marker := Sprite3D.new()
	marker.texture = icon
	marker.pixel_size = 0.02
	add_child(marker)
"#;

/// M21 21.19: floating labels and markers made at run time map onto `TextRender` and `Billboard`.
#[test]
fn label_and_sprite_construction_and_properties_are_mapped() {
    let maps = Maps::builtin().unwrap();
    let s = structure(LABELS, &maps.api).unwrap();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    for expected in ["Label3D.new", "Sprite3D.new"] {
        let call = s
            .api_calls
            .iter()
            .find(|c| c.godot == expected)
            .unwrap_or_else(|| panic!("{expected} not found in {:#?}", s.api_calls));
        assert_eq!(call.status, ApiStatus::Mapped, "{expected}");
    }
    let member = |class: &str, name: &str| {
        maps.api
            .resolve_member(class, name)
            .unwrap_or_else(|| panic!("{class}.{name}"))
    };
    for name in [
        "text",
        "font_size",
        "pixel_size",
        "modulate",
        "billboard",
        "no_depth_test",
        "horizontal_alignment",
    ] {
        assert_eq!(
            member("Label3D", name).status,
            ApiStatus::Mapped,
            "Label3D.{name}"
        );
    }
    for name in [
        "texture",
        "pixel_size",
        "modulate",
        "billboard",
        "centered",
        "offset",
        "region_rect",
        "frame",
        "no_depth_test",
        "shaded",
    ] {
        assert_eq!(
            member("Sprite3D", name).status,
            ApiStatus::Mapped,
            "Sprite3D.{name}"
        );
    }
    assert_eq!(
        member("Label3D", "outline_modulate").status,
        ApiStatus::Unmapped,
        "the outline is not drawn"
    );
}
