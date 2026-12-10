//! OBJ meshes → a `ModelTree`: one node per object or group under the prefab's root, at the origin.

use concordia_assets::{AssetError, ImportOutput, SubIds};
use concordia_import_model::{MeshPart, ModelNode, ModelTree, write_prefab};
use concordia_scene::builtin::Transform;

use crate::group::ObjMesh;
use crate::mesh::part_sub;

/// Writes the prefab; `names` are the meshes' and `materials` the materials' unique names.
pub(crate) fn prefab(
    meshes: &[ObjMesh],
    names: &[String],
    materials: &[String],
    stem: &str,
    sub_ids: &SubIds,
    out: &mut ImportOutput,
) -> Result<(), AssetError> {
    write_prefab(&tree(meshes, names, materials), stem, sub_ids, out).map(|_| ())
}

/// The prefab's nodes: one per mesh, at the origin.
pub(crate) fn tree(meshes: &[ObjMesh], names: &[String], materials: &[String]) -> ModelTree {
    let nodes: Vec<ModelNode> = meshes
        .iter()
        .zip(names)
        .map(|(mesh, name)| ModelNode {
            name: name.clone(),
            transform: Transform::default(),
            children: Vec::new(),
            parts: parts(mesh, name, materials),
        })
        .collect();
    ModelTree {
        roots: (0..nodes.len()).collect(),
        nodes,
    }
}

/// One renderer per part, with its material (the default when it has none or an unknown one).
fn parts(mesh: &ObjMesh, name: &str, materials: &[String]) -> Vec<MeshPart> {
    mesh.parts
        .iter()
        .enumerate()
        .map(|(p, part)| MeshPart {
            mesh: part_sub(name, p),
            material: part
                .material
                .and_then(|m| materials.get(m))
                .map(|m| format!("material/{m}")),
            skin: None,
        })
        .collect()
}
