//! Decals (interchange 1.24, M21 21.18): an `IxDecal` lowers to the engine's `Decal`, and the
//! material it names lowers in the Decal domain.

mod common;

use std::path::Path;

use common::*;
use concordia_assets::{MaterialDomain, MaterialNode};
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_render_types::Decal;
use serde_json::json;

const DEST: &str = "imported/level1";
const SCENE: &str = "imported/level1/scenes/godot-level.scene.ron";

fn lowered(d: &IxDocument) -> ImportPlan {
    let plan = lower(d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(d, &plan);
    plan
}

/// The `Decal` on the entity named `name`.
fn decal_of(plan: &ImportPlan, name: &str) -> Decal {
    let s = concordia_scene::read_scene(text(plan, SCENE), &registry()).unwrap();
    let e = s
        .entities
        .iter()
        .find(|e| e.components["Name"].to_json().unwrap() == json!(name))
        .unwrap_or_else(|| panic!("no entity named {name}"));
    serde_json::from_value(e.components["Decal"].to_json().unwrap()).unwrap()
}

fn decal_doc(decal: IxDecal, coat: bool) -> IxDocument {
    let mut d = doc();
    let mut model = pbr();
    model.clearcoat = coat.then_some(IxClearcoat {
        factor: 0.5,
        roughness: 0.1,
    });
    d.materials.push(material("mat:splat", Some(model)));
    d.materials.push(material("mat:wall", Some(pbr())));
    d.scenes.push(scene(
        "godot:level",
        vec![with(node("Splat", None), IxComponent::Decal(decal))],
    ));
    d
}

#[test]
fn decal_lowers_to_the_engine_component_with_a_decal_material() {
    let decal = IxDecal {
        size: [4.0, 1.0, 2.0],
        material: Some(id("mat:splat")),
        sort_order: 3,
        albedo_mix: 0.5,
        modulate: [1.0, 0.5, 0.25, 0.75],
        normal_fade: 0.4,
        distance_fade: Some([20.0, 5.0]),
        ..IxDecal::default()
    };
    let plan = lowered(&decal_doc(decal, true));
    let out = decal_of(&plan, "Splat");
    assert_eq!(out.size, [4.0, 1.0, 2.0]);
    assert_eq!(out.sort_order, 3);
    assert_eq!(out.albedo_mix, 0.5);
    assert_eq!(out.modulate, [1.0, 0.5, 0.25, 0.75]);
    assert_eq!(out.normal_fade, 0.4);
    let fade = out.distance_fade.expect("a distance fade");
    assert_eq!((fade.begin, fade.length), (20.0, 5.0));
    assert!(!out.filtered_edges, "hard sides unless the source asks");
    out.validate().unwrap();
    let splat = concordia_assets::read_material(text(
        &plan,
        "imported/level1/materials/mat-splat.material.ron",
    ))
    .unwrap();
    assert_eq!(splat.domain, MaterialDomain::Decal);
    splat.validate().unwrap();
    assert_eq!(splat.nodes.len(), 1, "the coat is left out: {splat:?}");
    assert!(matches!(splat.nodes[&splat.root], MaterialNode::Slab(_)));
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.feature == "decal_material" && e.severity == Severity::Approximated),
        "the dropped coat is reported: {:?}",
        plan.report.entries
    );
    let wall = concordia_assets::read_material(text(
        &plan,
        "imported/level1/materials/mat-wall.material.ron",
    ))
    .unwrap();
    assert_eq!(
        wall.domain,
        MaterialDomain::Surface,
        "only materials decals name"
    );
}

#[test]
fn decal_values_out_of_range_are_clamped_and_reported() {
    let decal = IxDecal {
        size: [0.0, 1.0, 1.0],
        material: Some(id("mat:missing")),
        albedo_mix: 2.0,
        cull_mask: Some(1),
        ..IxDecal::default()
    };
    let plan = lowered(&decal_doc(decal, false));
    let out = decal_of(&plan, "Splat");
    out.validate().unwrap();
    assert_eq!(out.albedo_mix, 1.0);
    assert!(out.size[0] > 0.0);
    assert_eq!(
        out.material,
        Decal::default().material,
        "the built-in decal"
    );
    for feature in ["size[0]", "albedo_mix", "material", "cull_mask"] {
        assert!(
            plan.report
                .entries
                .iter()
                .any(|e| e.feature == feature || e.source_ref.property_path.ends_with(feature)),
            "{feature} is reported: {:?}",
            plan.report.entries
        );
    }
}

#[test]
fn decal_round_trips_through_json_and_scales_with_the_document() {
    let mut d = decal_doc(
        IxDecal {
            size: [200.0, 100.0, 50.0],
            distance_fade: Some([1000.0, 500.0]),
            ..IxDecal::default()
        },
        false,
    );
    let back = from_json(&to_json(&d).unwrap()).unwrap().document;
    assert_eq!(back, d);
    d.coordinate_system.meters_per_unit = 0.01;
    let out = decal_of(&lowered(&d), "Splat");
    assert_eq!(out.size, [2.0, 1.0, 0.5]);
    let fade = out.distance_fade.unwrap();
    assert_eq!((fade.begin, fade.length), (10.0, 5.0));
}

/// `filtered_edges` (since 1.78, M21 21.123) carries over to the engine's decal.
#[test]
fn filtered_edges_lower_to_the_decal() {
    let decal = IxDecal {
        material: Some(id("mat:splat")),
        filtered_edges: true,
        ..IxDecal::default()
    };
    let plan = lowered(&decal_doc(decal, false));
    assert!(decal_of(&plan, "Splat").filtered_edges);
}
