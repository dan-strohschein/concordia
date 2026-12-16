//! A model's nodes and surface slot names as scripts read them (M21 21.53, ADR-0488, gap 66):
//! `MeshService::mesh` names each surface after its glTF material (Unreal's `MaterialSlotName`,
//! Godot's `surface_get_name`) and lists each node with its parent and its transform relative to
//! the parent and within the model (Unreal's `GetRelativeTransform`).

mod common;

use common::Project;
use concordia_assets::{AssetsModule, ScriptTextures};
use concordia_core::math::{Quat, Vec3};
use concordia_import_gltf::GltfImporter;
use concordia_script_protocol::query::MeshService;

fn close(a: Vec3, b: Vec3) -> bool {
    a.abs_diff_eq(b, 1e-5)
}

#[test]
fn a_script_reads_a_model_s_nodes_and_surface_slot_names() {
    let mut p = Project::new();
    let report = p.fixture("slots.gltf").unwrap();
    let service = ScriptTextures::new(
        AssetsModule::new(p.dir.path()).with_importer(std::sync::Arc::new(GltfImporter)),
    );
    let model = format!("asset:{}", report.id).parse().unwrap();
    let info = service.mesh(&model).unwrap();

    let names: Vec<&str> = info.surfaces.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        ["Paint", "Glass", ""],
        "slot names, in sub-asset order"
    );
    assert_eq!(
        info.surface_named("Glass").map(|s| &s.mesh),
        Some(&Project::sub(&report, "mesh/Body/1"))
    );

    let nodes: Vec<(&str, Option<&str>)> = info
        .nodes
        .iter()
        .map(|n| (n.name.as_str(), n.parent.as_deref()))
        .collect();
    assert_eq!(
        nodes,
        [("Car", None), ("Wheel", Some("Car"))],
        "parents first"
    );
    let car = info.node("Car").unwrap();
    assert_eq!(
        car.surfaces,
        [
            Project::sub(&report, "mesh/Body/0"),
            Project::sub(&report, "mesh/Body/1")
        ],
        "a node's extra primitives fold into its surfaces"
    );
    assert!(close(car.local.translation, Vec3::new(1.0, 0.0, 0.0)));
    let wheel = info.node("Wheel").unwrap();
    assert_eq!(wheel.surfaces, [Project::sub(&report, "mesh/Hub/0")]);
    assert!(close(wheel.local.translation, Vec3::new(0.0, 2.0, 0.0)));
    assert!(
        close(wheel.model.translation, Vec3::new(1.0, 2.0, 0.0)),
        "{:?}",
        wheel.model
    );
    assert!(close(wheel.model.scale, Vec3::splat(2.0)));
    assert!(wheel.model.rotation.abs_diff_eq(Quat::IDENTITY, 1e-5));

    // One mesh of the model: its surfaces, and only the nodes drawing them.
    let hub_mesh = format!("asset:{}#mesh/Hub", report.id).parse().unwrap();
    let hub = service.mesh(&hub_mesh).unwrap();
    assert_eq!(hub.surfaces.len(), 1);
    let drawn: Vec<&str> = hub.nodes.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(drawn, ["Wheel"]);
}
