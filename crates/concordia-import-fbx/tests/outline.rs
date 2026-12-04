//! Model outlines (M5 5.4a): the node tree, joints and clips a scene importer sees are the ones
//! the full import writes, named the same way.

mod common;

use std::collections::BTreeSet;

use common::{Project, fixture};
use concordia_assets::{AssetKind, SkinData};
use concordia_import_fbx::FbxImporter;
use concordia_import_model::OutlineReader;

/// Nodes and mesh parts are the prefab's; joints are the skin's.
#[test]
fn fbx_outline_matches_the_imported_prefab_and_skin() {
    let mut p = Project::new();
    let report = p.fixture("skinned.fbx").unwrap();
    let outline = FbxImporter
        .outline(&std::fs::read(fixture("skinned.fbx")).unwrap())
        .unwrap();
    let model = p.model(&report);
    let names: BTreeSet<String> = model
        .entities
        .values()
        .filter_map(|e| e.name.clone())
        .collect();
    for node in &outline.tree.nodes {
        assert!(
            names.contains(&node.name),
            "{} is a prefab entity",
            node.name
        );
        for part in &node.parts {
            assert!(report.sub_assets.contains_key(&part.mesh), "{}", part.mesh);
        }
    }
    let meshes: BTreeSet<String> = model
        .entities
        .values()
        .filter_map(|e| e.mesh.clone())
        .collect();
    let parts = outline.tree.nodes.iter().flat_map(|n| &n.parts).count();
    assert_eq!(parts, meshes.len(), "one outline part per drawn mesh");
    let skin: SkinData = p.load(&report, "skin/0", AssetKind::Skin);
    let joints: BTreeSet<&str> = outline
        .joints
        .iter()
        .map(|&j| outline.tree.nodes[j].name.as_str())
        .collect();
    assert_eq!(
        joints,
        skin.joint_names.iter().map(String::as_str).collect(),
        "joints are the skin's"
    );
    assert_eq!(FbxImporter.outline_extensions(), ["fbx"]);
}

/// Clips are the animation stacks, named as the import names them.
#[test]
fn fbx_outline_lists_animation_stacks() {
    let outline = FbxImporter
        .outline(&std::fs::read(fixture("anim_stacks.fbx")).unwrap())
        .unwrap();
    assert_eq!(outline.clips, ["Armature|Idle", "Armature|Walk"]);
}

/// A file that isn't FBX is an error, never a panic.
#[test]
fn fbx_outline_of_garbage_is_an_error() {
    assert!(FbxImporter.outline(b"not a model").is_err());
}
