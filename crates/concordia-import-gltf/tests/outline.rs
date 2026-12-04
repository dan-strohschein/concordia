//! Model outlines (M5 5.4a): the node tree, joints and clips a scene importer sees are the ones
//! the full import writes, named the same way.

mod common;

use std::collections::BTreeSet;

use common::Project;
use concordia_assets::{AssetKind, SkinData};
use concordia_import_gltf::GltfImporter;
use concordia_import_model::OutlineReader;

/// Every node, mesh part, joint and clip of the outline matches what the import produced.
#[test]
fn gltf_outline_matches_the_imported_prefab_skin_and_clips() {
    let mut p = Project::new();
    let report = p.sample("Fox", "glTF-Binary", "Fox.glb");
    let bytes = std::fs::read(common::samples().join("Fox/glTF-Binary/Fox.glb")).unwrap();
    let outline = GltfImporter.outline(&bytes).unwrap();

    let prefab = concordia_import_gltf::load_prefab(&mut p.db, &report).unwrap();
    let entity_names: BTreeSet<String> = prefab
        .entities
        .iter()
        .filter(|e| e.id != prefab.root)
        .filter_map(|e| e.name.clone())
        .collect();
    let node_names: BTreeSet<String> = outline.tree.nodes.iter().map(|n| n.name.clone()).collect();
    assert_eq!(node_names, entity_names, "outline nodes are the prefab's");

    for part in outline.tree.nodes.iter().flat_map(|n| &n.parts) {
        assert!(
            report.sub_assets.contains_key(&part.mesh),
            "{} is a mesh sub-asset",
            part.mesh
        );
    }
    assert!(outline.tree.nodes.iter().any(|n| !n.parts.is_empty()));

    let skin: SkinData =
        p.db.load(&Project::sub(&report, "skin/0"), AssetKind::Skin)
            .unwrap();
    let joints: Vec<String> = outline
        .joints
        .iter()
        .map(|&j| outline.tree.nodes[j].name.clone())
        .collect();
    assert_eq!(
        joints.iter().collect::<BTreeSet<_>>(),
        skin.joint_names.iter().collect::<BTreeSet<_>>(),
        "joints are the skin's"
    );
    assert_eq!(
        outline.clips,
        ["Survey", "Walk", "Run"],
        "clips in file order"
    );
    assert_eq!(GltfImporter.outline_extensions(), ["gltf", "glb"]);
}

/// A file that isn't glTF is an error, never a panic.
#[test]
fn gltf_outline_of_garbage_is_an_error() {
    let err = GltfImporter.outline(b"not a model").unwrap_err();
    assert!(!err.is_empty());
}
