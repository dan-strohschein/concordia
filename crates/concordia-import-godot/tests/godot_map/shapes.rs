//! Every Godot 3D shape maps or is approximated (M5 5.4b), file-saved shapes load, and nested
//! bodies are hoisted to the root.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;

use crate::support::*;

const SHAPES: &str = r#"[gd_scene format=3]

[ext_resource type="Shape3D" path="res://shapes/pebble.tres" id="1_pebble"]

[sub_resource type="CylinderShape3D" id="Cyl"]
height = 3.0
radius = 0.25

[sub_resource type="ConvexPolygonShape3D" id="Hull"]
points = PackedVector3Array(0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1)

[sub_resource type="ConcavePolygonShape3D" id="Soup"]
data = PackedVector3Array(-1, 0, -1, 1, 0, -1, 1, 0, 1, -1, 0, -1, 1, 0, 1, -1, 0, 1)

[sub_resource type="HeightMapShape3D" id="Height"]
map_width = 2
map_depth = 2
map_data = PackedFloat32Array(0, 1, 2, 3)

[sub_resource type="WorldBoundaryShape3D" id="Bound"]

[sub_resource type="SeparationRayShape3D" id="Ray"]
length = 2.0

[node name="Shapes" type="Node3D"]

[node name="Post" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Post"]
shape = SubResource("Cyl")

[node name="Rock" type="RigidBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Rock"]
shape = SubResource("Hull")

[node name="Floor" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Floor"]
shape = SubResource("Soup")

[node name="Hill" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Hill"]
shape = SubResource("Height")

[node name="Edge" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Edge"]
shape = SubResource("Bound")

[node name="Feeler" type="CharacterBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Feeler"]
shape = SubResource("Ray")

[node name="Pebble" type="RigidBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Pebble"]
shape = ExtResource("1_pebble")
"#;

const PEBBLE: &str = r#"[gd_resource type="SphereShape3D" format=3]

[resource]
radius = 0.125
"#;

fn shape_of<'d>(doc: &'d IxDocument, path: &str) -> &'d IxShape {
    let n = node(scene(doc, "scenes/shapes.tscn"), path);
    let IxComponent::Collider(c) = component(n, "Collider") else {
        unreachable!()
    };
    &c.shape
}

#[test]
fn all_godot_shapes_map_or_approximate() {
    let p = Project::new();
    p.write("shapes/pebble.tres", PEBBLE);
    p.write("scenes/shapes.tscn", SHAPES);
    let doc = p.read();
    assert_eq!(
        *shape_of(&doc, "Post"),
        IxShape::Cylinder {
            radius: 0.25,
            half_height: 1.5,
            axis: IxShapeAxis::Y
        }
    );
    let IxShape::ConvexPoints { points } = shape_of(&doc, "Rock") else {
        panic!("hull")
    };
    assert_eq!(points.len(), 4);
    let IxShape::Triangles { vertices, indices } = shape_of(&doc, "Floor") else {
        panic!("soup")
    };
    assert_eq!((vertices.len(), indices.len()), (6, 2));
    let IxShape::Triangles { vertices, indices } = shape_of(&doc, "Hill") else {
        panic!("heightmap")
    };
    assert_eq!((vertices.len(), indices.len()), (4, 2));
    assert!(vertices.iter().any(|v| v[1] == 3.0), "{vertices:?}");
    assert!(matches!(shape_of(&doc, "Edge"), IxShape::Box { .. }));
    assert!(matches!(shape_of(&doc, "Feeler"), IxShape::Capsule { .. }));
    assert_eq!(*shape_of(&doc, "Pebble"), IxShape::Sphere { radius: 0.125 });
    for approximated in ["Edge/Shape", "Feeler/Shape"] {
        assert!(
            entries(&doc.report.entries, approximated)
                .iter()
                .any(|e| e.severity == Severity::Approximated && e.feature == "shape"),
            "{approximated}: {:#?}",
            doc.report.entries
        );
    }
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    assert!(
        !plan
            .report
            .entries
            .iter()
            .any(|e| e.feature == "mesh_collider"),
        "no shape is left for an agent"
    );
}

const NESTED: &str = r#"[gd_scene format=3]

[sub_resource type="BoxShape3D" id="Box"]

[node name="Yard" type="Node3D"]

[node name="Cart" type="Node3D" parent="."]
transform = Transform3D(2, 0, 0, 0, 2, 0, 0, 0, 2, 10, 0, 0)

[node name="Crate" type="RigidBody3D" parent="Cart"]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0.5, 0)

[node name="Shape" type="CollisionShape3D" parent="Cart/Crate"]
shape = SubResource("Box")

[node name="Label" type="Node3D" parent="Cart/Crate"]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 1, 0)
"#;

/// M21 21.95: an area under a moving node stays under it; its bits and pickability carry over.
const ATTACHED: &str = r#"[gd_scene format=3]

[sub_resource type="BoxShape3D" id="Box"]

[node name="Yard" type="Node3D"]

[node name="Cart" type="Node3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 10, 0, 0)

[node name="Sight" type="Area3D" parent="Cart"]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0)
collision_layer = 0
collision_mask = 2
input_ray_pickable = false

[node name="Shape" type="CollisionShape3D" parent="Cart/Sight"]
shape = SubResource("Box")
"#;

#[test]
fn an_area_under_a_node_follows_it_with_its_bits_and_pickability() {
    let p = Project::new();
    p.write("scenes/yard.tscn", ATTACHED);
    let doc = p.read();
    let sight = node(scene(&doc, "scenes/yard.tscn"), "Cart/Sight");
    assert!(!sight.pickable);
    assert_eq!(sight.collision.map(|b| (b.layers, b.mask)), Some((0, 2)));
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    assert!(
        !plan
            .report
            .entries
            .iter()
            .any(|e| e.feature == "hoisted_body" || e.message.contains("input_ray_pickable")),
        "{:?}",
        plan.report.entries
    );
    let file = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("yard.scene.ron"))
        .unwrap();
    let concordia_interchange::lower::PlannedContent::Text(text) = &file.content else {
        panic!("text")
    };
    let scene = concordia_scene::read_scene(text, &registry()).unwrap();
    let named = |name: &str| {
        scene
            .entities
            .iter()
            .find(|e| {
                e.components.get("Name").and_then(|c| c.to_json().ok())
                    == Some(serde_json::json!(name))
            })
            .unwrap()
    };
    let sight = named("Sight");
    assert_eq!(
        sight.components["Parent"].to_json().unwrap(),
        serde_json::json!(named("Cart").id.to_string())
    );
    assert!(sight.components.contains_key("NotPickable"));
    assert_eq!(
        sight.components["Collider"].to_json().unwrap()["groups"],
        serde_json::json!({"member": 0, "mask": 2})
    );
}

#[test]
fn nested_bodies_are_hoisted_with_world_transform() {
    let p = Project::new();
    p.write("scenes/yard.tscn", NESTED);
    let doc = p.read();
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let record = plan
        .provenance
        .records
        .iter()
        .find(|r| r.source.ends_with("Cart/Crate"))
        .unwrap_or_else(|| panic!("{:#?}", plan.provenance.records));
    assert_eq!(record.hoisted_from.as_deref(), Some("Cart"));
    let hoisted = plan
        .report
        .entries
        .iter()
        .find(|e| e.feature == "hoisted_body")
        .expect("reported");
    assert_eq!(hoisted.severity, Severity::Approximated);
    assert!(hoisted.message.contains("Cart"), "{}", hoisted.message);
    let file = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("yard.scene.ron"))
        .unwrap();
    let concordia_interchange::lower::PlannedContent::Text(text) = &file.content else {
        panic!("text")
    };
    let scene = concordia_scene::read_scene(text, &registry()).unwrap();
    let crate_entity = scene
        .entities
        .iter()
        .find(|e| {
            e.components.get("Name").and_then(|c| c.to_json().ok())
                == Some(serde_json::json!("Crate"))
        })
        .unwrap();
    assert!(!crate_entity.components.contains_key("Parent"));
    // M21 21.45: the cart owns the body it lost, so despawning the cart takes it.
    let cart = scene
        .entities
        .iter()
        .find(|e| {
            e.components.get("Name").and_then(|c| c.to_json().ok())
                == Some(serde_json::json!("Cart"))
        })
        .unwrap();
    assert_eq!(
        crate_entity.components["OwnedBy"].to_json().unwrap(),
        serde_json::json!(cart.id.to_string())
    );
    let t = crate_entity.components["Transform"].to_json().unwrap();
    // Cart at x 10 scaled 2: the crate at (1, 0.5, 0) is at (12, 1, 0), scale 2. Godot is
    // Y-up right-handed like the engine, so the numbers carry over.
    let tr: Vec<f64> = (0..3)
        .map(|i| t["translation"][i].as_f64().unwrap())
        .collect();
    assert!(
        close(tr[0], 12.0) && close(tr[1], 1.0) && close(tr[2], 0.0),
        "{t}"
    );
    assert!(close(t["scale"][0].as_f64().unwrap(), 2.0), "{t}");
}

const LAYOUTS: &str = r#"[gd_scene format=3]

[sub_resource type="HeightMapShape3D" id="Height"]
map_width = 3
map_depth = 2
map_data = PackedFloat32Array(0, 1, 2, 10, 11, 12)

[sub_resource type="HeightMapShape3D" id="Thin"]
map_width = 1
map_depth = 2
map_data = PackedFloat32Array(0, 1)

[sub_resource type="ConcavePolygonShape3D" id="Soup"]
data = PackedVector3Array(-1, 0, -1, 1, 0, -1, 1, 0, 1)

[sub_resource type="ConcavePolygonShape3D" id="Torn"]
data = PackedVector3Array(-1, 0, -1, 1, 0, -1, 1, 0, 1, 5, 5, 5)

[sub_resource type="ConvexPolygonShape3D" id="NoPoints"]
points = PackedVector3Array()

[sub_resource type="CylinderShape3D" id="Cyl"]
height = 3.0

[sub_resource type="SeparationRayShape3D" id="Ray"]
length = 2.0

[sub_resource type="WorldBoundaryShape3D" id="Bound"]

[node name="Layouts" type="Node3D"]

[node name="Hill" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Hill"]
shape = SubResource("Height")

[node name="Ridge" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Ridge"]
shape = SubResource("Thin")

[node name="Floor" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Floor"]
shape = SubResource("Soup")

[node name="Rubble" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Rubble"]
shape = SubResource("Torn")

[node name="Husk" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Husk"]
shape = SubResource("NoPoints")

[node name="Post" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Post"]
shape = SubResource("Cyl")

[node name="Feeler" type="CharacterBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Feeler"]
shape = SubResource("Ray")

[node name="Edge" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Edge"]
shape = SubResource("Bound")
"#;

fn normal(v: &[[f64; 3]], t: [u32; 3]) -> glam::DVec3 {
    let p = |i: u32| glam::DVec3::from_array(v[i as usize]);
    (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]))
}

/// Shape values as Godot's class reference documents them: a height map is `map_width`
/// vertices along X by `map_depth` along Z, one metre apart, centred on the node, with
/// `map_data` row by row along X; Godot's front faces are clockwise, the engine's
/// counter-clockwise; a cylinder's radius defaults to 0.5; a ray's `length` runs along Z.
#[test]
fn shape_values_follow_godots_documented_layouts_and_defaults() {
    let p = Project::new();
    p.write("scenes/layouts.tscn", LAYOUTS);
    let doc = p.read();
    let scene = scene(&doc, "scenes/layouts.tscn");
    let shape = |path: &str| {
        let IxComponent::Collider(c) = component(node(scene, path), "Collider") else {
            unreachable!()
        };
        c.shape.clone()
    };
    let IxShape::Triangles { vertices, indices } = shape("Hill") else {
        panic!("heightmap")
    };
    let mut expected = vec![
        [-1.0, 0.0, -0.5],
        [0.0, 1.0, -0.5],
        [1.0, 2.0, -0.5],
        [-1.0, 10.0, 0.5],
        [0.0, 11.0, 0.5],
        [1.0, 12.0, 0.5],
    ];
    let mut got = vertices.clone();
    let key = |v: &[f64; 3]| (v[0].to_bits(), v[2].to_bits());
    got.sort_by_key(key);
    expected.sort_by_key(key);
    assert_eq!(got, expected, "x along width, z along depth, centred");
    assert_eq!(indices.len(), 4, "two cells, two triangles each");
    for t in &indices {
        assert!(normal(&vertices, *t).y > 0.0, "{t:?} faces up");
    }
    let IxShape::Triangles { vertices, indices } = shape("Floor") else {
        panic!("soup")
    };
    assert_eq!(indices.len(), 1);
    assert!(
        normal(&vertices, indices[0]).y > 0.0,
        "clockwise from above is Godot's upward face; the engine's is counter-clockwise"
    );
    assert_eq!(
        shape("Post"),
        IxShape::Cylinder {
            radius: 0.5,
            half_height: 1.5,
            axis: IxShapeAxis::Y
        }
    );
    assert_eq!(
        shape("Feeler"),
        IxShape::Capsule {
            radius: 0.05,
            half_height: 1.0,
            axis: IxShapeAxis::Z
        }
    );
    assert_eq!(
        shape("Edge"),
        IxShape::Box {
            half_extents: [1000.0, 0.5, 1000.0]
        }
    );
    for rejected in ["Ridge", "Rubble", "Husk"] {
        assert!(
            !kinds(node(scene, rejected)).contains(&"Collider"),
            "{rejected} has no valid shape"
        );
        assert!(
            entries(&doc.report.entries, &format!("{rejected}/Shape"))
                .iter()
                .any(|e| e.severity == Severity::Dropped),
            "{rejected}: {:#?}",
            doc.report.entries
        );
    }
}
