//! `<dest>/asset-registry.ron` (M21 21.36): each source file and what the import made of it,
//! so scripts resolve a source path (`res://items/sword.tres`) exactly and list a folder by
//! class (Unreal's Asset Registry). Sub-objects (ids with `::` or `#`) are left out: a source
//! folder lists files; a material named `<file>#NAME` (a script's shader code, M21 21.55) is kept.

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::{
    AssetEntry, AssetRegistryDoc, REGISTRY_FILE, REGISTRY_VERSION, write_registry,
};

use super::{PlannedContent, PlannedFile};
use crate::error::IxError;
use crate::model::{IxAsset, IxDocument};

/// The registry file for the planned `files`, or none when nothing has a source file.
pub(crate) fn registry_file(
    doc: &IxDocument,
    assets: &[(&IxAsset, String)],
    files: &[PlannedFile],
    dest: &str,
) -> Result<Option<PlannedFile>, IxError> {
    let entries = entries(doc, assets, files);
    if entries.is_empty() {
        return Ok(None);
    }
    let text = write_registry(&AssetRegistryDoc {
        version: REGISTRY_VERSION,
        entries,
    })
    .map_err(IxError::Write)?;
    Ok(Some(PlannedFile {
        path: format!("{dest}/{REGISTRY_FILE}"),
        content: PlannedContent::Text(text),
        asset: None,
        origin: None,
    }))
}

/// Entries for planned files made from a whole source file.
fn entries(
    doc: &IxDocument,
    assets: &[(&IxAsset, String)],
    files: &[PlannedFile],
) -> Vec<AssetEntry> {
    let classes = classes(doc);
    let planned: BTreeSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let made = files.iter().filter_map(|f| {
        let origin = f.origin.as_deref()?;
        let class = classes
            .get(origin)?
            .iter()
            .find(|(suffix, _)| f.path.ends_with(suffix))?;
        Some(entry(origin, &f.path, &class.1))
    });
    let copied = assets
        .iter()
        .filter(|(_, path)| planned.contains(path.as_str()))
        .map(|(a, path)| entry(a.id.as_str(), path, &format!("{:?}", a.kind)));
    made.chain(copied)
        .filter(|e| is_file_source(&e.source) || is_named_material(e))
        .collect()
}

/// For each source id lowered to its own file: the output suffix and the class it registers as.
fn classes(doc: &IxDocument) -> BTreeMap<&str, Vec<(&'static str, String)>> {
    let mut out: BTreeMap<&str, Vec<(&'static str, String)>> = BTreeMap::new();
    for d in &doc.data {
        out.entry(d.id.as_str())
            .or_default()
            .push((".data.ron", d.type_name.clone()));
    }
    for s in &doc.scenes {
        out.entry(s.id.as_str())
            .or_default()
            .push((".scene.ron", "Scene".into()));
    }
    for p in &doc.prefabs {
        out.entry(p.id.as_str())
            .or_default()
            .push((".prefab.ron", "Prefab".into()));
    }
    for m in &doc.materials {
        out.entry(m.id.as_str())
            .or_default()
            .push((".material.ron", "Material".into()));
    }
    for e in &doc.effects {
        out.entry(e.id.as_str())
            .or_default()
            .push((".vfx.ron", "VfxEffect".into()));
    }
    for m in &doc.meshes {
        out.entry(m.id.as_str())
            .or_default()
            .push((".glb", "Mesh".into()));
    }
    for t in &doc.baked_textures {
        out.entry(t.id.as_str())
            .or_default()
            .push((".png", "Texture".into()));
    }
    out
}

fn entry(source: &str, path: &str, class: &str) -> AssetEntry {
    AssetEntry {
        source: source.to_owned(),
        path: path.to_owned(),
        class: class.to_owned(),
    }
}

/// Whether `e` is a material a file holds by name rather than as a sub-resource (M21 21.55:
/// `<script>.gd#NAME`, a script's shader-code constant), registered so scripts resolve it.
fn is_named_material(e: &AssetEntry) -> bool {
    e.class == "Material" && !e.source.contains("::")
}

/// Whether `source` names a whole file (no sub-object part).
fn is_file_source(source: &str) -> bool {
    !source.contains("::") && !source.contains('#')
}
