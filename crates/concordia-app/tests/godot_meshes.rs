//! M21 21.4 acceptance: a Godot scene of primitive meshes and an inline `ArrayMesh`, imported
//! through `import.run`, opens and draws every mesh. The render is kept in `target/m21/21.4/`
//! (untracked) for review.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use concordia_api::Engine;
use concordia_app::Project;
use serde_json::{Value, json};

use crate::anim::device_factory;

const ACTOR: &str = "agent:test";
const DEST: &str = "imported/prims";

/// A floor quad as an `ArrayMesh` surface (uncompressed, format version 2): positions, normals
/// up, clockwise indices.
fn floor_surface() -> String {
    let corners: [[f32; 3]; 4] = [
        [-6.0, 0.0, -6.0],
        [6.0, 0.0, -6.0],
        [6.0, 0.0, 6.0],
        [-6.0, 0.0, 6.0],
    ];
    let mut vertex: Vec<u8> = corners
        .iter()
        .flat_map(|p| p.iter().flat_map(|c| c.to_le_bytes()))
        .collect();
    // Octahedral +Y is (0.5, 1.0).
    for _ in 0..4 {
        vertex.extend(32767u16.to_le_bytes());
        vertex.extend(65535u16.to_le_bytes());
    }
    let index: Vec<u8> = [0u16, 1, 2, 0, 2, 3]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let list = |b: &[u8]| {
        let items: Vec<String> = b.iter().map(u8::to_string).collect();
        format!("PackedByteArray({})", items.join(", "))
    };
    let format = 1u64 | 2 | 4096 | (1 << 35);
    format!(
        "{{\n\"aabb\": AABB(-6, 0, -6, 12, 0, 12),\n\"format\": {format},\n\"index_count\": 6,\n\"index_data\": {},\n\"material\": SubResource(\"Stone\"),\n\"primitive\": 3,\n\"vertex_count\": 4,\n\"vertex_data\": {}\n}}",
        list(&index),
        list(&vertex)
    )
}

fn scene() -> String {
    let node = |name: &str, mesh: &str, at: [f32; 3]| {
        format!(
            "[node name=\"{name}\" type=\"MeshInstance3D\" parent=\".\"]\ntransform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, {}, {}, {})\nmesh = SubResource(\"{mesh}\")\n\n",
            at[0], at[1], at[2]
        )
    };
    let mut text = format!(
        "[gd_scene format=3]\n\n[sub_resource type=\"StandardMaterial3D\" id=\"Stone\"]\nalbedo_color = Color(0.6, 0.6, 0.55, 1)\n\n[sub_resource type=\"StandardMaterial3D\" id=\"Red\"]\nalbedo_color = Color(0.8, 0.1, 0.1, 1)\n\n[sub_resource type=\"ArrayMesh\" id=\"Floor\"]\n_surfaces = [{}]\n\n[sub_resource type=\"BoxMesh\" id=\"Box\"]\nmaterial = SubResource(\"Red\")\n\n[sub_resource type=\"SphereMesh\" id=\"Sphere\"]\n\n[sub_resource type=\"CapsuleMesh\" id=\"Capsule\"]\nheight = 1.5\nradius = 0.3\n\n[sub_resource type=\"CylinderMesh\" id=\"Cylinder\"]\nheight = 1.0\ntop_radius = 0.2\n\n[sub_resource type=\"PrismMesh\" id=\"Prism\"]\n\n[sub_resource type=\"TorusMesh\" id=\"Torus\"]\ninner_radius = 0.3\nouter_radius = 0.5\n\n[sub_resource type=\"QuadMesh\" id=\"Quad\"]\n\n[sub_resource type=\"PlaneMesh\" id=\"Plane\"]\nsize = Vector2(1, 1)\n\n[node name=\"Root\" type=\"Node3D\"]\n\n[node name=\"Camera\" type=\"Camera3D\" parent=\".\"]\ntransform = Transform3D(1, 0, 0, 0, 0.894, 0.447, 0, -0.447, 0.894, 0, 3.5, 7)\n\n[node name=\"Sun\" type=\"DirectionalLight3D\" parent=\".\"]\ntransform = Transform3D(0.866, -0.25, 0.433, 0, 0.866, 0.5, -0.5, -0.433, 0.75, 0, 5, 0)\n\n",
        floor_surface()
    );
    let placed = [
        ("Floor", "Floor", [0.0, 0.0, 0.0]),
        ("Box", "Box", [-3.0, 0.5, 0.0]),
        ("Sphere", "Sphere", [-1.5, 0.5, 0.0]),
        ("Capsule", "Capsule", [0.0, 0.75, 0.0]),
        ("Cylinder", "Cylinder", [1.5, 0.5, 0.0]),
        ("Prism", "Prism", [3.0, 0.5, 0.0]),
        ("Torus", "Torus", [-1.5, 0.25, 2.0]),
        ("Quad", "Quad", [0.0, 0.5, 2.0]),
        ("Plane", "Plane", [1.5, 0.01, 2.0]),
    ];
    for (name, mesh, at) in placed {
        text.push_str(&node(name, mesh, at));
    }
    text
}

fn source() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.godot"),
        "config_version=5\n\n[application]\n\nconfig/name=\"Prims\"\nconfig/features=PackedStringArray(\"4.7\")\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(dir.path().join("scenes/prims.tscn"), scene()).unwrap();
    dir
}

fn call(engine: &mut Engine, s: concordia_core::id::SessionId, method: &str, p: Value) -> Value {
    engine
        .call(s, method, p.clone())
        .unwrap_or_else(|e| panic!("{method} {p}: {e:?}"))
}

fn shots_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/m21/21.4")
}

#[test]
fn imported_primitives_and_array_meshes_draw() {
    if device_factory().is_none() {
        return;
    }
    let project_dir = tempfile::tempdir().unwrap();
    std::fs::write(
        project_dir.path().join("concordia.toml"),
        "[assets]\n\n[render]\n",
    )
    .unwrap();
    let godot = source();
    let project = Project::load(project_dir.path()).unwrap();
    let mut engine = Engine::new(project.engine_config().unwrap()).unwrap();
    let s = engine.open_session();
    call(
        &mut engine,
        s,
        "scene.new",
        json!({"path": "scenes/start.scene.ron", "name": "Start", "actor": ACTOR}),
    );
    let run = call(
        &mut engine,
        s,
        "import.run",
        json!({"format": "godot", "source": godot.path().to_string_lossy(), "dest": DEST, "actor": ACTOR}),
    );
    assert_eq!(run["entries"]["blocked"], 0, "{run}");
    let report =
        std::fs::read_to_string(project_dir.path().join(DEST).join("import-report.ron")).unwrap();
    for line in report.lines().filter(|l| l.contains("feature: \"mesh")) {
        assert!(!line.contains("Dropped"), "{line}");
    }
    call(
        &mut engine,
        s,
        "scene.open",
        json!({"path": format!("{DEST}/scenes/prims.scene.ron"), "discard": true}),
    );
    let shot = call(
        &mut engine,
        s,
        "capture.screenshot",
        json!({"width": 640, "height": 360}),
    );
    let stats = call(&mut engine, s, "render.stats", json!({}));
    let draws = stats["frame"]["draws"].as_u64().unwrap();
    assert!(draws >= 9, "every mesh draws: {stats:#}");
    let png = base64::engine::general_purpose::STANDARD
        .decode(shot["image"]["data_base64"].as_str().unwrap())
        .unwrap();
    std::fs::create_dir_all(shots_dir()).unwrap();
    std::fs::write(shots_dir().join("primitives.png"), &png).unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut rgba).unwrap();
    let pixels = rgba.as_chunks::<4>().0;
    let covered = pixels.iter().filter(|p| **p != pixels[0]).count() * 100 / pixels.len();
    assert!(
        covered > 20,
        "the floor and shapes cover the view: {covered}%"
    );
}
