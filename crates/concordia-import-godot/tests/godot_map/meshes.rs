//! M21 21.4: inline `ArrayMesh` surfaces and primitive meshes become generated meshes. The
//! surface bytes are written here in Godot's layout (format version 2, uncompressed and
//! compressed), so every fixture is our own.

use std::time::Instant;

use concordia_assets::{PlaneFacing, Primitive};
use concordia_import_godot::map::array_mesh::{SurfaceError, decode_surfaces};
use concordia_import_godot::text::GodotVariant;
use concordia_interchange::lower::PlannedContent;
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::{IxComponent, IxDocument, IxMeshGeometry, ReportEntry, Severity};

use crate::support::{DEST, Project, node, scene};

/// The material Godot draws a surface with when it has none (21.122).
const GODOT_DEFAULT: &str = "godot:default_material";

const VERTEX: u64 = 1;
const NORMAL: u64 = 2;
const TANGENT: u64 = 4;
const COLOR: u64 = 8;
const TEX_UV: u64 = 16;
const INDEX: u64 = 4096;
const COMPRESS: u64 = 1 << 29;
const VERSION_2: u64 = 1 << 35;

/// Godot's octahedral encoding, 0..1 per coordinate.
fn oct(n: [f32; 3]) -> [f32; 2] {
    let l = n[0].abs() + n[1].abs() + n[2].abs();
    let n = n.map(|c| c / l);
    let (x, y) = match n[2] >= 0.0 {
        true => (n[0], n[1]),
        false => (
            (1.0 - n[1].abs()) * n[0].signum(),
            (1.0 - n[0].abs()) * n[1].signum(),
        ),
    };
    [x * 0.5 + 0.5, y * 0.5 + 0.5]
}

fn u16s(v: [f32; 2]) -> Vec<u8> {
    v.iter()
        .flat_map(|c| ((c * 65535.0).clamp(0.0, 65535.0) as u16).to_le_bytes())
        .collect()
}

fn tangent_oct(t: [f32; 3], sign: f32) -> [f32; 2] {
    let mut o = oct(t);
    o[1] = o[1].max(1.0 / 32767.0) * 0.5 + 0.5;
    if sign < 0.0 {
        o[1] = 1.0 - o[1];
    }
    o
}

fn bytes_text(b: &[u8]) -> String {
    let items: Vec<String> = b.iter().map(u8::to_string).collect();
    format!("PackedByteArray({})", items.join(", "))
}

/// A quad on XZ facing +Y: four vertices, two clockwise triangles (Godot's front faces).
struct Quad {
    positions: [[f32; 3]; 4],
    uvs: [[f32; 2]; 4],
}

const QUAD: Quad = Quad {
    positions: [
        [-1.0, 0.0, -1.0],
        [1.0, 0.0, -1.0],
        [1.0, 0.0, 1.0],
        [-1.0, 0.0, 1.0],
    ],
    uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
};
/// Clockwise seen from +Y.
const QUAD_INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];

/// The uncompressed surface dictionary of [`QUAD`] (normals up, tangents +X, red, indexed).
pub(crate) fn plain_surface(material: Option<&str>) -> String {
    let mut vertex = Vec::new();
    for p in QUAD.positions {
        vertex.extend(p.iter().flat_map(|c| c.to_le_bytes()));
    }
    for _ in 0..4 {
        vertex.extend(u16s(oct([0.0, 1.0, 0.0])));
        vertex.extend(u16s(tangent_oct([1.0, 0.0, 0.0], 1.0)));
    }
    let mut attributes = Vec::new();
    for uv in QUAD.uvs {
        attributes.extend([255, 0, 0, 255]);
        attributes.extend(uv.iter().flat_map(|c| c.to_le_bytes()));
    }
    let index: Vec<u8> = QUAD_INDICES.iter().flat_map(|i| i.to_le_bytes()).collect();
    let format = VERTEX | NORMAL | TANGENT | COLOR | TEX_UV | INDEX | VERSION_2;
    // Godot writes every surface's bounds and refuses a surface without them (21.122).
    let bounds = "\"aabb\": AABB(-1, 0, -1, 2, 0, 2),\n";
    surface(format, &vertex, &attributes, &index, 4, 6, material, bounds)
}

/// [`QUAD`] compressed: positions in the AABB, the up/+X frame as axis +X and 90°.
pub(crate) fn compressed_surface() -> String {
    let aabb = [-1.0f32, 0.0, -1.0, 2.0, 0.0, 2.0];
    let mut vertex = Vec::new();
    for p in QUAD.positions {
        for k in 0..3 {
            let size = aabb[k + 3].max(1e-6);
            let q = ((p[k] - aabb[k]) / size * 65535.0).clamp(0.0, 65535.0) as u16;
            vertex.extend(q.to_le_bytes());
        }
        // 90° with a positive bitangent sign: (θ/π)·0.5 + 0.5.
        vertex.extend(((0.75f32 * 65535.0) as u16).to_le_bytes());
    }
    for _ in 0..4 {
        vertex.extend(u16s(oct([1.0, 0.0, 0.0])));
    }
    let mut attributes = Vec::new();
    for uv in QUAD.uvs {
        attributes.extend(u16s(uv));
    }
    let index: Vec<u8> = QUAD_INDICES.iter().flat_map(|i| i.to_le_bytes()).collect();
    let format = VERTEX | NORMAL | TANGENT | TEX_UV | INDEX | COMPRESS | VERSION_2;
    let extra = "\"aabb\": AABB(-1, 0, -1, 2, 0, 2),\n\"uv_scale\": Vector4(0, 0, 0, 0),\n";
    surface(format, &vertex, &attributes, &index, 4, 6, None, extra)
}

#[allow(clippy::too_many_arguments)]
fn surface(
    format: u64,
    vertex: &[u8],
    attributes: &[u8],
    index: &[u8],
    vertices: usize,
    indices: usize,
    material: Option<&str>,
    extra: &str,
) -> String {
    let material = material
        .map(|m| format!("\"material\": SubResource(\"{m}\"),\n"))
        .unwrap_or_default();
    format!(
        "{{\n{extra}\"attribute_data\": {},\n\"format\": {format},\n\"index_count\": {indices},\n\"index_data\": {},\n{material}\"primitive\": 3,\n\"vertex_count\": {vertices},\n\"vertex_data\": {}\n}}",
        bytes_text(attributes),
        bytes_text(index),
        bytes_text(vertex),
    )
}

const PRIMITIVES: &str = r#"[gd_scene load_steps=12 format=3]

[sub_resource type="StandardMaterial3D" id="Red"]
albedo_color = Color(1, 0, 0, 1)

[sub_resource type="StandardMaterial3D" id="Blue"]
albedo_color = Color(0, 0, 1, 1)

[sub_resource type="BoxMesh" id="Box"]
material = SubResource("Red")
size = Vector3(1, 2, 1)
subdivide_width = 1

[sub_resource type="BoxMesh" id="SameBox"]
size = Vector3(1, 2, 1)
subdivide_width = 1

[sub_resource type="SphereMesh" id="Sphere"]
radial_segments = 16
rings = 8

[sub_resource type="CapsuleMesh" id="Capsule"]
radius = 0.3
height = 1.5

[sub_resource type="CylinderMesh" id="Cone"]
top_radius = 0.0
height = 1.0

[sub_resource type="PlaneMesh" id="Floor"]
size = Vector2(12, 12)

[sub_resource type="QuadMesh" id="Quad"]
flip_faces = true

[sub_resource type="PrismMesh" id="Prism"]

[sub_resource type="TorusMesh" id="Torus"]

[node name="Root" type="Node3D"]

[node name="Box" type="MeshInstance3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, -3, 1, 0)
mesh = SubResource("Box")

[node name="SameBox" type="MeshInstance3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, -3, 1, -3)
mesh = SubResource("SameBox")
surface_material_override/0 = SubResource("Blue")

[node name="Sphere" type="MeshInstance3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, -1.5, 0.5, 0)
mesh = SubResource("Sphere")

[node name="Capsule" type="MeshInstance3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0.75, 0)
mesh = SubResource("Capsule")

[node name="Cone" type="MeshInstance3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 1.5, 0.5, 0)
mesh = SubResource("Cone")

[node name="Floor" type="MeshInstance3D" parent="."]
mesh = SubResource("Floor")

[node name="Quad" type="MeshInstance3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 3, 0.5, 0)
mesh = SubResource("Quad")

[node name="Prism" type="MeshInstance3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, -1.5, 0.5, 2)
mesh = SubResource("Prism")

[node name="Torus" type="MeshInstance3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 1.5, 0.25, 2)
mesh = SubResource("Torus")
"#;

/// The array mesh scene: two surfaces (plain with a material, compressed), drawn by `Ground`.
fn array_scene() -> String {
    format!(
        "[gd_scene load_steps=3 format=3]\n\n[sub_resource type=\"StandardMaterial3D\" id=\"Green\"]\nalbedo_color = Color(0, 1, 0, 1)\n\n[sub_resource type=\"ArrayMesh\" id=\"Inline\"]\n_surfaces = [{}, {}]\nblend_shape_mode = 0\n\n[node name=\"Root\" type=\"Node3D\"]\n\n[node name=\"Ground\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"Inline\")\n",
        plain_surface(Some("Green")),
        compressed_surface()
    )
}

fn project() -> Project {
    let p = Project::new();
    p.write("scenes/prims.tscn", PRIMITIVES);
    p.write("scenes/arrays.tscn", &array_scene());
    p
}

fn mesh_entries(entries: &[ReportEntry], severity: Severity) -> Vec<&ReportEntry> {
    entries
        .iter()
        .filter(|e| e.severity == severity)
        .filter(|e| e.feature.starts_with("mesh") || e.source_ref.property_path.starts_with("mesh"))
        .collect()
}

fn geometry<'d>(doc: &'d IxDocument, id: &str) -> &'d IxMeshGeometry {
    &doc.meshes
        .iter()
        .find(|m| m.id.as_str() == id)
        .unwrap_or_else(|| {
            panic!(
                "no mesh {id}: {:?}",
                doc.meshes.iter().map(|m| &m.id).collect::<Vec<_>>()
            )
        })
        .geometry
}

/// Each primitive keeps Godot's parameters (and defaults); `QuadMesh` is a plane facing +Z.
#[test]
fn primitives_keep_their_parameters() {
    let doc = project().read();
    let id = |sub: &str| format!("godot:res://scenes/prims.tscn::{sub}");
    assert_eq!(
        geometry(&doc, &id("Box")),
        &IxMeshGeometry::Primitive {
            shape: Primitive::Box {
                size: [1.0, 2.0, 1.0],
                subdivide: [1, 0, 0]
            },
            flip_faces: false
        }
    );
    assert_eq!(
        geometry(&doc, &id("Capsule")),
        &IxMeshGeometry::Primitive {
            shape: Primitive::Capsule {
                radius: 0.3,
                height: 1.5,
                radial_segments: 64,
                rings: 8
            },
            flip_faces: false
        }
    );
    assert_eq!(
        geometry(&doc, &id("Quad")),
        &IxMeshGeometry::Primitive {
            shape: Primitive::Plane {
                size: [1.0, 1.0],
                subdivide: [0, 0],
                center_offset: [0.0; 3],
                facing: PlaneFacing::Z
            },
            flip_faces: true
        }
    );
    assert!(matches!(
        geometry(&doc, &id("Torus")),
        IxMeshGeometry::Primitive {
            shape: Primitive::Torus {
                rings: 64,
                ring_segments: 32,
                ..
            },
            ..
        }
    ));
    let prims = scene(&doc, "scenes/prims.tscn");
    let IxComponent::MeshRenderer { materials, .. } = &node(prims, "Box").components[0] else {
        panic!("a mesh renderer")
    };
    assert_eq!(
        materials[0].as_str(),
        id("Red"),
        "the primitive's own material"
    );
    let IxComponent::MeshRenderer { materials, .. } = &node(prims, "SameBox").components[0] else {
        panic!("a mesh renderer")
    };
    assert_eq!(
        materials[0].as_str(),
        id("Blue"),
        "the surface override wins"
    );
    let IxComponent::MeshRenderer { materials, .. } = &node(prims, "Sphere").components[0] else {
        panic!("a mesh renderer")
    };
    assert_eq!(
        materials[0].as_str(),
        GODOT_DEFAULT,
        "no material: Godot's default"
    );
}

/// Godot's own clamps apply, each reported; parameters that make no mesh are refused.
#[test]
fn degenerate_primitives_are_clamped_or_refused_with_a_report() {
    let p = Project::new();
    p.write(
        "odd.tscn",
        "[gd_scene format=3]\n\n[sub_resource type=\"CapsuleMesh\" id=\"Fat\"]\nradius = 2.0\nheight = 1.0\nradial_segments = 1\n\n[sub_resource type=\"BoxMesh\" id=\"Flat\"]\nsize = Vector3(1, 0, 1)\n\n[node name=\"Root\" type=\"Node3D\"]\n\n[node name=\"Fat\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"Fat\")\n\n[node name=\"Flat\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"Flat\")\n",
    );
    let doc = p.read();
    assert_eq!(
        geometry(&doc, "godot:res://odd.tscn::Fat"),
        &IxMeshGeometry::Primitive {
            shape: Primitive::Capsule {
                radius: 0.5,
                height: 1.0,
                radial_segments: 3,
                rings: 8
            },
            flip_faces: false
        }
    );
    let approximated = mesh_entries(&doc.report.entries, Severity::Approximated);
    for feature in ["mesh/radius", "mesh/radial_segments"] {
        assert!(
            approximated.iter().any(|e| e.feature == feature),
            "{feature}: {approximated:?}"
        );
    }
    let flat = node(scene(&doc, "odd.tscn"), "Flat");
    assert!(
        !flat.components.iter().any(|c| c.kind() == "MeshRenderer"),
        "a zero-height box draws nothing"
    );
    assert!(
        doc.report
            .entries
            .iter()
            .any(|e| e.source_ref.object == "Flat"
                && e.severity == Severity::Dropped
                && e.message.contains("size")),
        "{:?}",
        doc.report.entries
    );
}

/// Both surfaces decode: the plain one exactly, the compressed one within quantization; Godot's
/// clockwise triangles come out counter-clockwise (facing +Y).
#[test]
fn array_mesh_surfaces_decode_plain_and_compressed() {
    let doc = project().read();
    let IxMeshGeometry::Surfaces(surfaces) =
        geometry(&doc, "godot:res://scenes/arrays.tscn::Inline")
    else {
        panic!("surfaces")
    };
    assert_eq!(surfaces.len(), 2);
    for (k, s) in surfaces.iter().enumerate() {
        assert_eq!(s.positions.len(), 4, "surface {k}");
        for (got, want) in s.positions.iter().zip(QUAD.positions) {
            for c in 0..3 {
                assert!(
                    (got[c] - want[c]).abs() < 1e-3,
                    "surface {k}: {got:?} vs {want:?}"
                );
            }
        }
        for n in &s.normals {
            assert!((n[1] - 1.0).abs() < 1e-3, "surface {k}: normal {n:?} is up");
        }
        for t in &s.tangents {
            assert!(
                (t[0] - 1.0).abs() < 1e-3 && t[3] == 1.0,
                "surface {k}: tangent {t:?}"
            );
        }
        for (got, want) in s.uv0.iter().zip(QUAD.uvs) {
            assert!((got[0] - want[0]).abs() < 1e-3 && (got[1] - want[1]).abs() < 1e-3);
        }
        assert_eq!(
            s.indices,
            [0, 2, 1, 0, 3, 2],
            "surface {k}: counter-clockwise from +Y"
        );
    }
    assert_eq!(surfaces[0].colors, vec![[1.0, 0.0, 0.0, 1.0]; 4]);
    let ground = node(scene(&doc, "scenes/arrays.tscn"), "Ground");
    let IxComponent::MeshRenderer { materials, .. } = &ground.components[0] else {
        panic!("a mesh renderer")
    };
    let ids: Vec<&str> = materials.iter().map(|m| m.as_str()).collect();
    assert_eq!(
        ids,
        ["godot:res://scenes/arrays.tscn::Green", GODOT_DEFAULT]
    );
}

/// Import and lowering: no Dropped mesh entries, one GLB per distinct surface (equal boxes
/// share one), the second surface drawn by a child entity, byte-identical on a second run.
#[test]
fn primitives_and_array_meshes_lower_to_generated_glbs() {
    let p = project();
    let doc = p.read();
    let dropped = mesh_entries(&doc.report.entries, Severity::Dropped);
    assert!(dropped.is_empty(), "{dropped:?}");
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let dropped = mesh_entries(&plan.report.entries, Severity::Dropped);
    assert!(dropped.is_empty(), "{dropped:?}");
    let glbs: Vec<_> = plan
        .files
        .iter()
        .filter(|f| f.path.starts_with(&format!("{DEST}/meshes/")))
        .collect();
    // Nine primitives (two equal boxes share one file) and two surfaces.
    assert_eq!(
        glbs.len(),
        8 + 2,
        "{:?}",
        glbs.iter().map(|f| &f.path).collect::<Vec<_>>()
    );
    for f in &glbs {
        assert!(
            matches!(&f.content, PlannedContent::Bytes(b) if b.starts_with(b"glTF")),
            "{}",
            f.path
        );
        assert!(f.asset.is_some(), "{} has a sidecar", f.path);
    }
    let scene_text = |name: &str| {
        let path = format!("{DEST}/scenes/{name}.scene.ron");
        match &plan.files.iter().find(|f| f.path == path).unwrap().content {
            PlannedContent::Text(t) => t.clone(),
            other => panic!("{other:?}"),
        }
    };
    let arrays = scene_text("arrays");
    assert!(arrays.contains("Ground_surface_1"), "{arrays}");
    assert_eq!(arrays.matches("MeshRenderer").count(), 2, "{arrays}");
    let prims = scene_text("prims");
    assert_eq!(prims.matches("MeshRenderer").count(), 9, "{prims}");
    assert!(!prims.contains("builtin:mesh"), "{prims}");
    let again = p.lower(&p.read());
    assert_eq!(plan.files, again.files, "a re-import writes the same bytes");
}

/// M21 21.6: a hidden `MeshInstance3D` with a two-surface `ArrayMesh` hides every surface: the
/// surface child inherits through `Parent`, and shows again with its node. A disabled one (M21
/// 21.48) stops ticking and stays drawn.
#[test]
fn a_hidden_multi_surface_mesh_hides_every_surface() {
    use concordia_scene::builtin::{Hidden, Inactive, Name, is_drawn, is_simulated};
    for (property, marker) in [
        ("visible = false", "Hidden"),
        ("process_mode = 4", "PauseMode"),
    ] {
        let p = Project::new();
        p.write(
            "scenes/arrays.tscn",
            &format!("{}{property}\n", array_scene()),
        );
        let plan = p.lower(&p.read());
        let path = format!("{DEST}/scenes/arrays.scene.ron");
        let file = plan.files.iter().find(|f| f.path == path).unwrap();
        let PlannedContent::Text(text) = &file.content else {
            panic!("text")
        };
        let reg = crate::support::registry();
        let doc = concordia_scene::read_scene(text, &reg).unwrap();
        let mut world = concordia_terra::World::new();
        concordia_scene::load_into_world(&doc, &mut world, &reg).unwrap();
        let named = |name: &str| {
            let found = world.iter::<Name>().find(|(_, n)| n.0 == name);
            found.unwrap_or_else(|| panic!("no {name} in {text}")).0
        };
        let (ground, surface) = (named("Ground"), named("Ground_surface_1"));
        assert!(text.contains(marker), "{text}");
        assert!(world.get::<Hidden>(surface).is_none() && world.get::<Inactive>(surface).is_none());
        if marker == "PauseMode" {
            assert!(!text.contains("Inactive"), "{text}");
            for id in [ground, surface] {
                assert!(
                    is_drawn(&world, id) && is_simulated(&world, id),
                    "{property}"
                );
            }
            continue;
        }
        for id in [ground, surface] {
            assert!(!is_drawn(&world, id), "{property}: {id:?} is drawn");
        }
        assert!(is_simulated(&world, surface), "{property}");
        world.remove::<Hidden>(ground).unwrap();
        assert!(
            is_drawn(&world, surface),
            "{property}: the surface shows with its node"
        );
    }
}

/// Malformed surfaces become report entries, never panics.
#[test]
fn malformed_surfaces_are_reported_not_panics() {
    let short = surface(VERTEX | VERSION_2, &[0; 10], &[], &[], 4, 0, None, "");
    let bad_index = surface(
        VERTEX | INDEX | VERSION_2,
        &[0; 48],
        &[],
        &[9, 0, 0, 0, 1, 0],
        4,
        3,
        None,
        "",
    );
    let future = surface(VERTEX | (3 << 35), &[0; 48], &[], &[], 4, 0, None, "");
    let lines = surface(VERTEX | VERSION_2, &[0; 48], &[], &[], 4, 0, None, "")
        .replace("\"primitive\": 3", "\"primitive\": 1");
    let text = format!(
        "[gd_scene format=3]\n\n[sub_resource type=\"ArrayMesh\" id=\"Bad\"]\n_surfaces = [{short}, {bad_index}, {future}, {lines}, 7]\n\n[node name=\"Root\" type=\"Node3D\"]\n\n[node name=\"Bad\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"Bad\")\n"
    );
    let p = Project::new();
    p.write("bad.tscn", &text);
    let doc = p.read();
    let dropped: Vec<&str> = doc
        .report
        .entries
        .iter()
        .filter(|e| e.source_ref.object == "Bad" && e.severity == Severity::Dropped)
        .map(|e| e.message.as_str())
        .collect();
    for want in [
        "holds 10 bytes",
        "index 9",
        "version 4",
        "primitive type 1",
        "surface 4",
    ] {
        assert!(
            dropped.iter().any(|m| m.contains(want)),
            "{want}: {dropped:?}"
        );
    }
    assert!(doc.meshes.is_empty());
}

/// Random bytes and formats never panic the decoder.
#[test]
fn random_surfaces_never_panic() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..2000 {
        let len = (next() % 96) as usize;
        let bytes = |n: usize, r: &mut dyn FnMut() -> u64| -> Vec<u8> {
            (0..n).map(|_| r() as u8).collect()
        };
        let vertex = bytes(len, &mut next);
        let attr = bytes((next() % 64) as usize, &mut next);
        let index = bytes((next() % 32) as usize, &mut next);
        let format = next() & ((1 << 37) - 1);
        let entry = |k: &str, v: GodotVariant| (GodotVariant::String(k.to_owned()), v);
        let surface = GodotVariant::Dictionary(vec![
            entry("format", GodotVariant::Int(format as i64)),
            entry("primitive", GodotVariant::Int((next() % 6) as i64)),
            entry("vertex_count", GodotVariant::Int((next() % 12) as i64 - 1)),
            entry("index_count", GodotVariant::Int((next() % 12) as i64)),
            entry("vertex_data", GodotVariant::PackedByteArray(vertex)),
            entry("attribute_data", GodotVariant::PackedByteArray(attr)),
            entry("index_data", GodotVariant::PackedByteArray(index)),
            entry("aabb", GodotVariant::Aabb([0.0, 0.0, 0.0, 1.0, 1.0, 1.0])),
        ]);
        for d in decode_surfaces(&GodotVariant::Array(vec![surface]))
            .into_iter()
            .flatten()
        {
            let n = d.surface.positions.len() as u32;
            assert!(d.surface.indices.iter().all(|&i| i < n));
        }
    }
    assert!(matches!(
        decode_surfaces(&GodotVariant::Int(3))[0],
        Err(SurfaceError::Missing(_))
    ));
}

/// Decoding a 100k-vertex uncompressed surface stays well under the bound (debug builds too).
#[test]
fn a_hundred_thousand_vertices_decode_quickly() {
    let n = 100_000usize;
    let mut vertex = Vec::with_capacity(n * 20);
    for i in 0..n {
        let p = [i as f32, (i % 7) as f32, (i % 13) as f32];
        vertex.extend(p.iter().flat_map(|c| c.to_le_bytes()));
    }
    for _ in 0..n {
        vertex.extend(u16s(oct([0.0, 1.0, 0.0])));
        vertex.extend(u16s(tangent_oct([1.0, 0.0, 0.0], 1.0)));
    }
    let attributes: Vec<u8> = (0..n)
        .flat_map(|i| [(i % 100) as f32 / 100.0, 0.5].map(f32::to_le_bytes))
        .flatten()
        .collect();
    let tris = (n - 2) / 3 * 3;
    let index: Vec<u8> = (0..tris as u32).flat_map(u32::to_le_bytes).collect();
    let entry = |k: &str, v: GodotVariant| (GodotVariant::String(k.to_owned()), v);
    let surface = GodotVariant::Dictionary(vec![
        entry(
            "format",
            GodotVariant::Int((VERTEX | NORMAL | TANGENT | TEX_UV | INDEX | VERSION_2) as i64),
        ),
        entry("primitive", GodotVariant::Int(3)),
        entry("vertex_count", GodotVariant::Int(n as i64)),
        entry("index_count", GodotVariant::Int(tris as i64)),
        entry("vertex_data", GodotVariant::PackedByteArray(vertex)),
        entry("attribute_data", GodotVariant::PackedByteArray(attributes)),
        entry("index_data", GodotVariant::PackedByteArray(index)),
        entry("aabb", GodotVariant::Aabb([0.0, 0.0, 0.0, 1.0, 1.0, 1.0])),
    ]);
    let surfaces = GodotVariant::Array(vec![surface]);
    let start = Instant::now();
    let decoded = decode_surfaces(&surfaces);
    let took = start.elapsed();
    let d = decoded[0].as_ref().unwrap();
    assert_eq!(d.surface.positions.len(), n);
    assert_eq!(d.surface.indices.len(), tris);
    assert!(
        took.as_millis() < 200,
        "decoding 100k vertices took {took:?}"
    );
}

/// An instanced model's mesh with two parts draws both (M21 cleanup; it drew the first): the
/// document names the mesh by its surfaces, and lowering draws the second on a child.
#[test]
fn an_instanced_models_mesh_draws_every_part() {
    let p = Project::new();
    p.two_part_gltf("models/panel.gltf");
    p.write(
        "scenes/wall.tscn",
        "[gd_scene load_steps=2 format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://models/panel.gltf\" id=\"1_panel\"]\n\n[node name=\"Wall\" type=\"Node3D\"]\n\n[node name=\"Panel\" parent=\".\" instance=ExtResource(\"1_panel\")]\n",
    );
    let doc = p.read();
    let model_mesh = doc
        .meshes
        .iter()
        .find_map(|m| match &m.geometry {
            IxMeshGeometry::Model { surfaces, .. } => Some(surfaces.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no model mesh: {:?}", doc.meshes));
    assert_eq!(model_mesh.len(), 2, "{model_mesh:?}");
    assert!(
        mesh_entries(&doc.report.entries, Severity::Approximated).is_empty(),
        "{:?}",
        doc.report.entries
    );
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let scene = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("wall.scene.ron"))
        .expect("the wall scene");
    let PlannedContent::Text(text) = &scene.content else {
        panic!("scene text")
    };
    for part in &model_mesh {
        assert!(text.contains(part.as_str()), "{part} drawn: {text}");
    }
    assert!(
        text.contains("_surface_1"),
        "a child draws the second part: {text}"
    );
}

/// M21 21.49: a `MeshInstance3D` with no mesh keeps its `material_override` (Unreal's mesh
/// component keeps `OverrideMaterials` with no mesh set): a renderer of the engine's empty mesh
/// with that material, so a script that builds the mesh later sets only `MeshRenderer.mesh`. One
/// with neither stays a plain node.
#[test]
fn a_meshless_instance_keeps_its_material_override() {
    let p = Project::new();
    p.write(
        "scenes/trail.tscn",
        "[gd_scene load_steps=2 format=3]\n\n[sub_resource type=\"StandardMaterial3D\" id=\"Glow\"]\nalbedo_color = Color(1, 0, 0, 1)\n\n[node name=\"Root\" type=\"Node3D\"]\n\n[node name=\"Trail\" type=\"MeshInstance3D\" parent=\".\"]\nmaterial_override = SubResource(\"Glow\")\n\n[node name=\"Bare\" type=\"MeshInstance3D\" parent=\".\"]\n",
    );
    let doc = p.read();
    let level = scene(&doc, "scenes/trail.tscn");
    let IxComponent::MeshRenderer {
        mesh, materials, ..
    } = crate::support::component(node(level, "Trail"), "MeshRenderer")
    else {
        panic!()
    };
    assert_eq!(mesh.asset.as_str(), concordia_assets::NO_MESH);
    assert_eq!(materials.len(), 1);
    assert!(materials[0].as_str().ends_with("Glow"), "{materials:?}");
    assert!(
        !crate::support::kinds(node(level, "Bare")).contains(&"MeshRenderer"),
        "no mesh and no override: nothing drawn"
    );
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let text = plan
        .files
        .iter()
        .find_map(
            |f| match (&f.content, f.path.ends_with("trail.scene.ron")) {
                (PlannedContent::Text(t), true) => Some(t.clone()),
                _ => None,
            },
        )
        .expect("the scene");
    assert!(text.contains("builtin:mesh/none"), "{text}");
}

/// M21 21.74: an ArrayMesh's `shadow_mesh` is a shadow-map stand-in; the engine shadows with the
/// mesh itself, so it is Info.
#[test]
fn shadow_meshes_are_info() {
    let p = Project::new();
    let scene = array_scene().replace(
        "blend_shape_mode = 0\n",
        "blend_shape_mode = 0\nshadow_mesh = SubResource(\"Green\")\n",
    );
    p.write("scenes/arrays.tscn", &scene);
    let doc = p.read();
    let shadow: Vec<&ReportEntry> = doc
        .report
        .entries
        .iter()
        .filter(|e| e.source_ref.property_path == "mesh/shadow_mesh")
        .collect();
    assert_eq!(shadow.len(), 1, "{:#?}", doc.report.entries);
    assert_eq!(shadow[0].severity, Severity::Info);
    assert!(shadow[0].message.contains("shadows with the mesh itself"));
}

/// M21 21.89 (ADR-0525): a surface Godot drew with coarser levels (`lods`) asks the engine for its
/// own levels (its generated file imports with `lods: true`); nothing is reported.
#[test]
fn an_array_mesh_with_lods_imports_with_generated_levels() {
    let p = Project::new();
    let scene = array_scene().replacen(
        "\"attribute_data\": ",
        "\"lods\": [0.0123, PackedByteArray(\"AAABAAIA\")],\n\"attribute_data\": ",
        1,
    );
    p.write("scenes/arrays.tscn", &scene);
    let doc = p.read();
    assert_eq!(doc.meshes.len(), 1);
    let IxMeshGeometry::Surfaces(surfaces) = geometry(&doc, doc.meshes[0].id.as_str()) else {
        panic!("surfaces")
    };
    let flags: Vec<bool> = surfaces.iter().map(|s| s.generate_lods).collect();
    assert_eq!(flags, [true, false]);
    let lods: Vec<_> = doc
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "mesh/lods")
        .collect();
    assert!(lods.is_empty(), "{lods:?}");
    let plan = p.lower(&doc);
    let settings: Vec<_> = plan
        .files
        .iter()
        .filter(|f| f.path.starts_with(&format!("{DEST}/meshes/")))
        .map(|f| f.asset.as_ref().and_then(|a| a.settings.clone()))
        .collect();
    assert_eq!(settings.len(), 2);
    assert_eq!(
        settings.iter().flatten().collect::<Vec<_>>(),
        [&serde_json::json!({ "lods": true })]
    );
}

/// The document material `id`'s PBR inputs.
fn pbr<'d>(doc: &'d IxDocument, id: &str) -> &'d concordia_interchange::IxPbr {
    let m = doc.materials.iter().find(|m| m.id.as_str() == id);
    let m = m.unwrap_or_else(|| panic!("no material {id}: {:?}", doc.materials));
    m.model.as_ref().expect("PBR inputs")
}

const BARE_AND_PLAIN: &str = "[gd_scene format=3]\n\n[sub_resource type=\"StandardMaterial3D\" id=\"Plain\"]\n\n[sub_resource type=\"BoxMesh\" id=\"Bare\"]\n\n[sub_resource type=\"BoxMesh\" id=\"Dressed\"]\nmaterial = SubResource(\"Plain\")\n\n[node name=\"Root\" type=\"Node3D\"]\n\n[node name=\"Bare\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"Bare\")\n\n[node name=\"Dressed\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"Dressed\")\n";

/// The first material of `name`'s mesh renderer.
fn drawn_with<'d>(doc: &'d IxDocument, name: &str) -> &'d str {
    let n = node(scene(doc, "scenes/bare.tscn"), name);
    let IxComponent::MeshRenderer { materials, .. } = &n.components[0] else {
        panic!("a mesh renderer")
    };
    materials[0].as_str()
}

/// M21 21.122: a mesh with no material draws Godot's default material, which is grey, not the
/// engine's white default (Mac round 4B: 0.555 of a default `StandardMaterial3D` on every
/// channel); the document carries it once, and lowering finds it.
#[test]
fn a_mesh_with_no_material_draws_godots_grey_default() {
    let p = Project::new();
    p.write("scenes/bare.tscn", BARE_AND_PLAIN);
    let doc = p.read();
    assert_eq!(drawn_with(&doc, "Bare"), GODOT_DEFAULT);
    let grey = pbr(&doc, GODOT_DEFAULT);
    assert_eq!(grey.base_color, [0.55, 0.55, 0.55, 1.0]);
    assert_eq!(
        (grey.roughness, grey.metallic, grey.specular),
        (0.8, 0.0, 0.5)
    );
    assert_eq!(grey.diffuse, concordia_interchange::IxDiffuse::Burley);
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    assert!(
        !plan
            .report
            .entries
            .iter()
            .any(|e| e.fallback_applied.as_deref() == Some("builtin:material/default")),
        "{:?}",
        plan.report.entries
    );
}

/// M21 21.122: a `StandardMaterial3D` left at its defaults stays white, rough and not metallic.
#[test]
fn a_default_standard_material_stays_white() {
    let p = Project::new();
    p.write("scenes/bare.tscn", BARE_AND_PLAIN);
    let doc = p.read();
    let plain = "godot:res://scenes/bare.tscn::Plain";
    assert_eq!(drawn_with(&doc, "Dressed"), plain);
    let white = pbr(&doc, plain);
    assert_eq!(white.base_color, [1.0; 4]);
    assert_eq!((white.roughness, white.metallic), (1.0, 0.0));
}

/// M21 21.122: Godot refuses an `ArrayMesh` surface whose dictionary has no `aabb` and draws
/// nothing for it (Mac round 4B); the importer drops it too, saying why.
#[test]
fn a_surface_without_bounds_is_dropped_as_godot_drops_it() {
    let bare = plain_surface(None).replace("\"aabb\": AABB(-1, 0, -1, 2, 0, 2),\n", "");
    assert!(!bare.contains("aabb"));
    let text = format!(
        "[gd_scene format=3]\n\n[sub_resource type=\"ArrayMesh\" id=\"Unbounded\"]\n_surfaces = [{bare}]\n\n[node name=\"Root\" type=\"Node3D\"]\n\n[node name=\"Sign\" type=\"MeshInstance3D\" parent=\".\"]\nmesh = SubResource(\"Unbounded\")\n"
    );
    let p = Project::new();
    p.write("scenes/sign.tscn", &text);
    let doc = p.read();
    let sign = node(scene(&doc, "scenes/sign.tscn"), "Sign");
    assert!(
        !sign.components.iter().any(|c| c.kind() == "MeshRenderer"),
        "Godot draws nothing: {:?}",
        sign.components
    );
    let dropped = mesh_entries(&doc.report.entries, Severity::Dropped);
    assert!(
        dropped.iter().any(|e| e.source_ref.object == "Sign"
            && e.message.contains("aabb")
            && e.message.contains("Godot")),
        "{dropped:?}"
    );
}
