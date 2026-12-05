//! tobj models → meshes (one per object or group name) and parts (one per material), in file order.

use std::collections::BTreeMap;

use concordia_import_model::unique_names;

/// tobj's name for faces outside any `o`/`g` (or under an empty one).
const UNNAMED: &str = "unnamed_object";

/// One mesh: an object or group name and its material parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObjMesh {
    /// The `o`/`g` name (tobj's `unnamed_object` for faces outside any).
    pub(crate) name: String,
    /// Parts in order of their material's first use.
    pub(crate) parts: Vec<ObjPart>,
}

/// One part: every face of a mesh drawn with one material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObjPart {
    /// The material index (`None`: no `usemtl`, or one the libraries don't define).
    pub(crate) material: Option<usize>,
    /// The tobj models whose faces it holds, in file order.
    pub(crate) models: Vec<usize>,
}

/// Groups models by name, then by material; empty models are skipped.
pub(crate) fn group(models: &[tobj::Model]) -> Vec<ObjMesh> {
    let mut meshes: Vec<ObjMesh> = Vec::new();
    let mut by_name: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, model) in models.iter().enumerate() {
        if model.mesh.indices.is_empty() {
            continue;
        }
        let m = *by_name.entry(&model.name).or_insert_with(|| {
            meshes.push(ObjMesh {
                name: model.name.clone(),
                parts: Vec::new(),
            });
            meshes.len() - 1
        });
        let parts = &mut meshes[m].parts;
        let material = model.mesh.material_id;
        match parts.iter_mut().find(|p| p.material == material) {
            Some(part) => part.models.push(index),
            None => parts.push(ObjPart {
                material,
                models: vec![index],
            }),
        }
    }
    meshes
}

/// Unique mesh names; faces outside any object or group are named after the file (`stem`).
pub(crate) fn mesh_names(meshes: &[ObjMesh], stem: &str) -> Vec<String> {
    unique_names(meshes.iter().map(|m| match m.name.as_str() {
        UNNAMED => Some(stem),
        name => Some(name),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(name: &str, material: Option<usize>, triangles: usize) -> tobj::Model {
        let mesh = tobj::Mesh {
            indices: vec![0; triangles * 3],
            material_id: material,
            ..Default::default()
        };
        tobj::Model::new(mesh, name.to_owned())
    }

    #[test]
    fn names_then_materials_in_first_use_order() {
        let models = [
            model("b", Some(1), 1),
            model("a", None, 1),
            model("b", Some(0), 1),
            model("empty", Some(0), 0),
            model("b", Some(1), 1),
        ];
        let meshes = group(&models);
        let part = |material, models: &[usize]| ObjPart {
            material,
            models: models.to_vec(),
        };
        assert_eq!(
            meshes,
            [
                ObjMesh {
                    name: "b".into(),
                    parts: vec![part(Some(1), &[0, 4]), part(Some(0), &[2])],
                },
                ObjMesh {
                    name: "a".into(),
                    parts: vec![part(None, &[1])],
                },
            ]
        );
    }
}
