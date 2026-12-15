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

impl MeshService for ScriptTextures {
    fn mesh(&self, reference: &AssetRef) -> Result<MeshInfo, String> {
        refuse_transient(reference)?;
        self.with_db(|db| {
            let parts = parts_of(db, reference)?;
            let materials = materials_of(db, reference);
            let surfaces = parts
                .into_iter()
                .map(|part| {
                    let mesh = db.load_mesh(&part).map_err(|e| e.to_string())?;
                    let material = materials.get(&part).cloned();
                    Ok(surface(part, material, &mesh))
                })
                .collect::<Result<Vec<_>, String>>()?;
            MeshInfo::of(surfaces).ok_or_else(|| format!("{reference} holds no mesh"))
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
            let binds = data
                .joint_names
                .into_iter()
                .zip(data.inverse_bind)
                .map(|(name, inverse_bind)| SkinBind { name, inverse_bind })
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

/// The material each mesh part of a model is drawn with, from its prefab (empty for a mesh that
/// isn't a model, or a prefab that can't be read).
fn materials_of(db: &mut AssetDb, reference: &AssetRef) -> BTreeMap<AssetRef, AssetRef> {
    let AssetRef::Asset { id, .. } = reference else {
        return BTreeMap::new();
    };
    let mut registry = concordia_reflect::TypeRegistry::new();
    let registered = concordia_scene::builtin::register(&mut registry)
        .and_then(|()| crate::register_types(&mut registry));
    let model = AssetRef::Asset { id: *id, sub: None };
    let Ok(doc) = registered.map_err(|e| e.to_string()).and_then(|()| {
        db.load_prefab_doc(&model, &registry)
            .map_err(|e| e.to_string())
    }) else {
        return BTreeMap::new();
    };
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
        material,
        vertices: count(data.positions.len()),
        indices: count(data.indices.len()),
        min: Vec3::from_array(data.aabb.0),
        max: Vec3::from_array(data.aabb.1),
    }
}

/// A mesh's streams as the protocol's arrays, skin streams included (M21 21.50).
fn arrays(m: MeshData) -> MeshArrays {
    MeshArrays {
        custom0: m.custom0,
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
