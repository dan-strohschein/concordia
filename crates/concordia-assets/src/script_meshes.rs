//! Imported meshes for gameplay scripts (M21 21.39, ADR-0454): the play world's `MeshService`.
//! A script reads a mesh's bounds, its surfaces (Unreal's sections, Godot's surfaces) with the
//! materials the import gave them, and a surface's streams (Unreal's `UStaticMesh::GetBounds`,
//! `GetNumSections`, `GetMaterial`, mesh description reads; Godot's `Mesh.get_aabb`,
//! `get_surface_count`, `surface_get_material`, `surface_get_arrays`). Answers come from the
//! import artifacts through [`ScriptTextures`]' read handle; imported content is fixed during
//! play, so replays read the same.

use std::collections::BTreeMap;

use concordia_core::math::Vec3;
use concordia_script_protocol::asset::MeshArrays;
use concordia_script_protocol::mesh::{MeshInfo, MeshSurface, SkinBind, SkinInfo};
use concordia_script_protocol::query::MeshService;

use crate::data::{MeshData, SkinData};
use crate::db::AssetDb;
use crate::importer::AssetKind;
use crate::{AssetRef, MeshRenderer, ScriptTextures};
use concordia_scene::PrefabDoc;

impl MeshService for ScriptTextures {
    fn mesh(&self, reference: &AssetRef) -> Result<MeshInfo, String> {
        refuse_transient(reference)?;
        self.with_db(|db| {
            let parts = parts_of(db, reference)?;
            let model = model_of(db, reference);
            let materials = model.as_ref().map(materials_of).unwrap_or_default();
            let surfaces = parts
                .iter()
                .map(|part| {
                    let mesh = db.load_mesh(part).map_err(|e| e.to_string())?;
                    let material = materials.get(part).cloned();
                    Ok(surface(part.clone(), material, &mesh))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let mut info =
                MeshInfo::of(surfaces).ok_or_else(|| format!("{reference} holds no mesh"))?;
            if let Some(doc) = &model {
                let whole = matches!(reference, AssetRef::Asset { sub: None, .. });
                info.nodes = crate::script_mesh_nodes::nodes_of(doc, &parts, whole);
            }
            Ok(info)
        })?
    }

    fn mesh_arrays(&self, reference: &AssetRef) -> Result<MeshArrays, String> {
        refuse_transient(reference)?;
        self.with_db(|db| {
            let parts = parts_of(db, reference)?;
            match parts.as_slice() {
                [one] => db
                    .load_mesh(one)
                    .map(arrays)
                    .map_err(|e| format!("{one}: {e}")),
                many => Err(format!(
                    "{reference} has {} surfaces; read one (`{}`)",
                    many.len(),
                    many.first().map(AssetRef::to_string).unwrap_or_default()
                )),
            }
        })?
    }

    fn skin(&self, reference: &AssetRef) -> Result<SkinInfo, String> {
        self.with_db(|db| {
            let data: SkinData = db
                .load(reference, AssetKind::Skin)
                .map_err(|e| format!("{reference} is not an imported skin: {e}"))?;
            if data.joint_names.len() != data.inverse_bind.len() {
                return Err(format!(
                    "{reference}: {} joint names for {} binds",
                    data.joint_names.len(),
                    data.inverse_bind.len()
                ));
            }
            let parents = model_of(db, reference)
                .map(|doc| crate::script_mesh_nodes::bind_parents(&doc, &data.joints))
                .unwrap_or_default();
            let binds = data
                .joint_names
                .into_iter()
                .zip(data.inverse_bind)
                .enumerate()
                .map(|(i, (name, inverse_bind))| SkinBind {
                    name,
                    inverse_bind,
                    parent: parents.get(i).copied().flatten(),
                })
                .collect();
            Ok(SkinInfo { binds })
        })?
    }
}

/// Transient meshes are the script's own: it has their arrays.
fn refuse_transient(reference: &AssetRef) -> Result<(), String> {
    match reference {
        AssetRef::Transient(_) => Err(format!(
            "{reference} is a transient mesh: keep the arrays the script made it from"
        )),
        _ => Ok(()),
    }
}

/// The single meshes `reference` covers, in sub-asset order: a built-in, an asset's every
/// `mesh/…` part, one mesh's parts (`#mesh/<name>`), or one part.
fn parts_of(db: &AssetDb, reference: &AssetRef) -> Result<Vec<AssetRef>, String> {
    let AssetRef::Asset { id, sub } = reference else {
        return Ok(vec![reference.clone()]);
    };
    let whole = AssetRef::Asset { id: *id, sub: None };
    let all = db
        .mesh_selection(&whole)
        .map(|s| s.all)
        .map_err(|_| format!("{reference} is not an imported mesh or model"))?;
    let parts: Vec<String> = match sub.as_deref() {
        None => all,
        Some(sub) => {
            let prefix = format!("{sub}/");
            all.into_iter()
                .filter(|p| p == sub || p.starts_with(&prefix))
                .collect()
        }
    };
    match (parts.is_empty(), sub) {
        (true, None) => Ok(vec![whole]),
        (true, Some(sub)) => Err(format!("{whole} has no mesh {sub:?}")),
        (false, _) => Ok(parts
            .into_iter()
            .map(|p| AssetRef::Asset {
                id: *id,
                sub: Some(p),
            })
            .collect()),
    }
}

/// A model's prefab (none for a mesh that isn't a model, or a prefab that can't be read).
fn model_of(db: &mut AssetDb, reference: &AssetRef) -> Option<PrefabDoc> {
    let AssetRef::Asset { id, .. } = reference else {
        return None;
    };
    let mut registry = concordia_reflect::TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).ok()?;
    crate::register_types(&mut registry).ok()?;
    let model = AssetRef::Asset { id: *id, sub: None };
    db.load_prefab_doc(&model, &registry).ok()
}

/// The material each mesh part of a model is drawn with, from its prefab.
fn materials_of(doc: &PrefabDoc) -> BTreeMap<AssetRef, AssetRef> {
    doc.entities
        .iter()
        .filter_map(|e| e.components.get("MeshRenderer")?.to_json().ok())
        .filter_map(|json| serde_json::from_value::<MeshRenderer>(json).ok())
        .map(|r| (r.mesh, r.material))
        .collect()
}

/// A surface's summary.
fn surface(mesh: AssetRef, material: Option<AssetRef>, data: &MeshData) -> MeshSurface {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    MeshSurface {
        mesh,
        vertices: count(data.positions.len()),
        indices: count(data.indices.len()),
        min: Vec3::from_array(data.aabb.0),
        max: Vec3::from_array(data.aabb.1),
        name: material.as_ref().map(slot_name).unwrap_or_default(),
        material,
    }
}

/// A surface's slot name (M21 21.53): its imported material's name (the model importers name
/// each material sub-asset `material/<source name>`), empty for built-in or other materials.
fn slot_name(material: &AssetRef) -> String {
    match material {
        AssetRef::Asset { sub: Some(sub), .. } => {
            sub.strip_prefix("material/").unwrap_or_default().to_owned()
        }
        _ => String::new(),
    }
}

/// A mesh's streams as the protocol's arrays, skin streams included (M21 21.50).
fn arrays(m: MeshData) -> MeshArrays {
    MeshArrays {
        custom0: m.custom0,
        custom1: m.custom1,
        custom2: m.custom2,
        custom3: m.custom3,
        joints: m.joints,
        weights: m.weights,
        positions: m.positions,
        normals: m.normals,
        tangents: m.tangents,
        uv0: m.uv0,
        uv1: m.uv1,
        colors: m.colors,
        indices: m.indices,
    }
}
