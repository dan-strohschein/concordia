//! Skin data scripts read (M21 21.50, ADR-0485, gap 62): `mesh_arrays` of an imported skinned
//! mesh carries its joint indices and weights, and `skin` returns the skin's binds (joint names
//! and inverse bind matrices, in joint order) as the import made them.

mod common;

use common::Project;
use concordia_assets::{AssetKind, AssetsModule, MeshData, MeshRenderer, ScriptTextures};
use concordia_core::math::Mat4;
use concordia_script_protocol::query::MeshService;

#[test]
fn a_script_reads_a_skinned_mesh_s_weights_and_its_skin_s_binds() {
    let mut p = Project::new();
    let report = p.gltf("SimpleSkin", "glTF", "SimpleSkin.gltf");
    let skin = p.skin(&report);
    let doc = p.prefab(&report);
    let renderer = doc
        .entities
        .iter()
        .find(|e| e.components.contains_key("Skinned"))
        .and_then(|e| {
            e.components["MeshRenderer"]
                .as_any()
                .downcast_ref::<MeshRenderer>()
        })
        .cloned()
        .expect("a skinned mesh renderer");
    let mesh: MeshData = p.db.load(&renderer.mesh, AssetKind::Mesh).unwrap();
    assert!(!mesh.joints.is_empty(), "the fixture is skinned");

    let service = ScriptTextures::new(
        AssetsModule::new(p.dir.path())
            .with_importer(std::sync::Arc::new(concordia_import_gltf::GltfImporter)),
    );
    let arrays = service.mesh_arrays(&renderer.mesh).unwrap();
    assert_eq!(arrays.joints, mesh.joints);
    assert_eq!(arrays.weights, mesh.weights);
    assert_eq!(arrays.positions.len(), arrays.joints.len());

    let skin_ref = Project::sub(&report, "skin/0");
    let info = service.skin(&skin_ref).unwrap();
    let names: Vec<&str> = info.binds.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, skin.joint_names);
    for (bind, inverse) in info.binds.iter().zip(&skin.inverse_bind) {
        assert_eq!(&bind.inverse_bind, inverse);
        let round = bind.bind_pose() * bind.ref_pose();
        assert!(round.abs_diff_eq(Mat4::IDENTITY, 1e-5), "{round}");
    }
    assert_eq!(info.find(names[0]), Some(0));
    assert!(
        service.skin(&renderer.mesh).is_err(),
        "a mesh is not a skin"
    );
}

/// M21 21.55 (gap 68): each bind carries its nearest bound ancestor (Unreal's
/// `FReferenceSkeleton::GetParentIndex`, Godot's `Skeleton3D.get_bone_parent`). SimpleSkin's two
/// joints are a chain: the root joint has no bound parent, the second's parent is the first.
#[test]
fn a_skins_binds_carry_their_parent_bind() {
    let mut p = Project::new();
    let report = p.gltf("SimpleSkin", "glTF", "SimpleSkin.gltf");
    let skin = p.skin(&report);
    assert_eq!(skin.joints.len(), 2, "the fixture's chain");
    let service = ScriptTextures::new(
        AssetsModule::new(p.dir.path())
            .with_importer(std::sync::Arc::new(concordia_import_gltf::GltfImporter)),
    );
    let info = service.skin(&Project::sub(&report, "skin/0")).unwrap();
    let parents: Vec<Option<u32>> = info.binds.iter().map(|b| b.parent).collect();
    assert_eq!(parents, [None, Some(0)]);
    assert_eq!(info.parent(1), Some(0));
    assert_eq!(info.parent(0), None);
    assert_eq!(info.parent(7), None, "no such bind");
}
