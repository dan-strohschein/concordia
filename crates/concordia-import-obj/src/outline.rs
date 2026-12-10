//! The outline a scene importer reads (Godot's instanced `.obj`): the prefab's nodes, named and
//! split into parts as the import names them, without reading the `.mtl` files.

use std::path::Path;

use concordia_assets::AssetError;
use concordia_import_model::{ModelOutline, OutlineReader, unique_names};

use crate::{ObjImporter, group, parse, prefab, stem};

impl OutlineReader for ObjImporter {
    fn outline_extensions(&self) -> &'static [&'static str] {
        &["obj"]
    }

    fn outline(&self, bytes: &[u8]) -> Result<ModelOutline, String> {
        outline(bytes, "obj")
    }

    fn outline_at(&self, path: &Path, bytes: &[u8]) -> Result<ModelOutline, String> {
        outline(bytes, stem(path))
    }
}

/// The outline of an OBJ whose faces outside any object or group are named `stem`. Each
/// `usemtl` name stands for a material its libraries define (they aren't read here).
fn outline(bytes: &[u8], stem: &str) -> Result<ModelOutline, String> {
    let library = used_materials(bytes);
    let read = |_: &str| -> Result<Vec<u8>, AssetError> { Ok(library.clone().into_bytes()) };
    let parsed = parse::parse(bytes, &read)?;
    let meshes = group::group(&parsed.models);
    if meshes.is_empty() {
        return Err("OBJ: the file has no faces".into());
    }
    let names = group::mesh_names(&meshes, stem);
    let materials = unique_names(parsed.materials.iter().map(|m| Some(m.name.as_str())));
    Ok(ModelOutline {
        tree: prefab::tree(&meshes, &names, &materials),
        ..Default::default()
    })
}

/// An MTL text defining each material a `usemtl` statement names, once, in order of first use.
fn used_materials(bytes: &[u8]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for name in parse::statements(bytes, "usemtl") {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
        .iter()
        .map(|name| format!("newmtl {name}\n"))
        .collect()
}
