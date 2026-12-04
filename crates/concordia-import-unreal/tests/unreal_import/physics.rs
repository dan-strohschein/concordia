//! Collision from body setups, complex-as-simple, simulated bodies with physical materials and
//! collision profiles.

use concordia_interchange::{
    IxBodyKind, IxCollider, IxCombine, IxComponent, IxNode, IxShape, IxShapeAxis, Severity,
};
use serde_json::Value;

use crate::common::*;

fn collider(n: &IxNode) -> &IxCollider {
    find(n, |c| match c {
        IxComponent::Collider(c) => Some(c),
        _ => None,
    })
}

#[test]
fn simple_collision_shapes_mapped_from_body_setup() {
    let doc = sample();
    let crate1 = collider(node(&doc, "Crate_1"));
    assert_eq!(
        crate1.shape,
        IxShape::Box {
            half_extents: [50.0; 3]
        }
    );
    assert!(!crate1.is_sensor);
    assert_eq!(
        collider(node(&doc, "Pillar_1")).shape,
        IxShape::Capsule {
            radius: 30.0,
            half_height: 120.0,
            axis: IxShapeAxis::Z
        }
    );
    assert_eq!(
        collider(node(&doc, "Orb_1")).shape,
        IxShape::Sphere { radius: 50.0 }
    );
    // Colliders don't scale with their entity: the world scale is baked into the shape.
    assert_eq!(
        collider(node(&doc, "Crate_3")).shape,
        IxShape::Box {
            half_extents: [25.0; 3]
        }
    );
    // The engine cube collides as the box it draws.
    assert_eq!(
        collider(node(&doc, "Marker_1")).shape,
        IxShape::Box {
            half_extents: [25.0; 3]
        }
    );
    // Shape components are colliders too: the door's trigger is a sensor box.
    let trigger = collider(node(&doc, "BP_Door_C_1/Trigger"));
    assert_eq!(
        trigger.shape,
        IxShape::Box {
            half_extents: [150.0, 150.0, 100.0]
        }
    );
    assert!(
        trigger.is_sensor,
        "QUERY_ONLY collision only detects overlaps"
    );
}

#[test]
fn complex_as_simple_becomes_trimesh() {
    let doc = sample();
    let ground = collider(node(&doc, "Ground"));
    let IxShape::Triangles { vertices, indices } = &ground.shape else {
        panic!("{ground:?}")
    };
    assert!(!indices.is_empty());
    assert!(
        indices
            .iter()
            .flatten()
            .all(|&i| (i as usize) < vertices.len())
    );
    // In Unreal space (cm): the 40 m × 40 m × 50 cm slab.
    let max = |k: usize| vertices.iter().map(|v| v[k]).fold(f64::MIN, f64::max);
    let min = |k: usize| vertices.iter().map(|v| v[k]).fold(f64::MAX, f64::min);
    assert!(close(max(0), 2000.0, 1e-3) && close(min(0), -2000.0, 1e-3));
    assert!(close(max(1), 2000.0, 1e-3) && close(min(1), -2000.0, 1e-3));
    assert!(close(max(2), 25.0, 1e-3) && close(min(2), -25.0, 1e-3));
    // Lowered, it is the engine's triangle mesh.
    let plan = lowered(&doc, &sample_root());
    let scene = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("Courtyard.scene.ron"))
        .unwrap();
    let concordia_interchange::lower::PlannedContent::Text(text) = &scene.content else {
        panic!()
    };
    assert!(text.contains("TriMesh"), "the ground is a triangle mesh");
}

#[test]
fn simulated_physics_body_mapped_with_physical_material() {
    let doc = sample();
    let stack = node(&doc, "Stack_1");
    let body = find(stack, |c| match c {
        IxComponent::RigidBody(b) => Some(b),
        _ => None,
    });
    assert_eq!(body.kind, IxBodyKind::Dynamic);
    assert_eq!(body.mass, Some(20.0));
    assert!(close(body.linear_damping, 0.01, 1e-12));
    assert_eq!(body.gravity_scale, 1.0);
    let wood = "unreal:/Game/Physics/PM_Wood.PM_Wood";
    assert_eq!(collider(stack).material.as_ref().unwrap().as_str(), wood);
    let pm = doc
        .physics
        .materials
        .iter()
        .find(|m| m.id.as_str() == wood)
        .expect("the physical material is in the document");
    assert_eq!((pm.friction, pm.restitution), (0.6, 0.2));
    assert_eq!(pm.friction_combine, IxCombine::Default);
    // A movable mesh that doesn't simulate is kinematic; a static one has no body.
    let door = node(&doc, "BP_Door_C_1/DoorMesh");
    let body = find(door, |c| match c {
        IxComponent::RigidBody(b) => Some(b),
        _ => None,
    });
    assert_eq!(body.kind, IxBodyKind::Kinematic);
    assert!(
        !node(&doc, "Crate_1")
            .components
            .iter()
            .any(|c| matches!(c, IxComponent::RigidBody(_)))
    );
    // Overriding the combine mode is kept.
    let dir = edited(|root| {
        edit_json(root, "physics/Physics/PM_Wood.json", |p| {
            p["properties"]["override_friction_combine_mode"] = Value::from(true);
            p["properties"]["friction_combine_mode"] = Value::from("MIN");
        })
    });
    let doc = read(dir.path());
    let pm = doc
        .physics
        .materials
        .iter()
        .find(|m| m.id.as_str() == wood)
        .unwrap();
    assert_eq!(pm.friction_combine, IxCombine::Minimum);
}

#[test]
fn collision_profile_maps_to_layers() {
    let doc = sample();
    assert_eq!(
        doc.physics.layer_names[..6],
        [
            "WorldStatic",
            "WorldDynamic",
            "Pawn",
            "PhysicsBody",
            "Vehicle",
            "Destructible"
        ]
    );
    assert_eq!(
        node(&doc, "Crate_1").layer,
        Some(0),
        "BlockAll is WorldStatic"
    );
    assert_eq!(
        node(&doc, "BP_Door_C_1/Trigger").layer,
        Some(1),
        "Trigger is WorldDynamic"
    );
    for (profile, layer) in [
        ("PhysicsActor", Some(3)),
        ("Pawn", Some(2)),
        ("MyProfile", Some(0)),
    ] {
        let dir = edited(|root| {
            edit_json(root, LEVEL_FILE, |level| {
                level_node(level, "Crate_1")["components"][1]["Unknown"]["raw"]["properties"]["collision_profile_name"] =
                    Value::from(profile);
            })
        });
        let doc = read(dir.path());
        assert_eq!(node(&doc, "Crate_1").layer, layer, "{profile}");
        if profile == "MyProfile" {
            assert!(
                entries(&doc, "collision_profile")
                    .iter()
                    .any(|e| e.severity == Severity::Approximated)
            );
        }
    }
    // No collision: no collider.
    let dir = edited(|root| {
        edit_json(root, LEVEL_FILE, |level| {
            let p =
                &mut level_node(level, "Crate_1")["components"][1]["Unknown"]["raw"]["properties"];
            p["collision_profile_name"] = Value::from("NoCollision");
            p["collision_enabled"] = Value::from("NO_COLLISION");
        })
    });
    let doc = read(dir.path());
    assert!(
        !node(&doc, "Crate_1")
            .components
            .iter()
            .any(|c| matches!(c, IxComponent::Collider(_)))
    );
}
