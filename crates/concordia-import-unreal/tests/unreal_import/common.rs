//! Shared helpers: the sample bundle, edited copies with a refreshed manifest, and lookups.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_import_gltf::GltfImporter;
use concordia_import_unreal::UnrealFormat;
use concordia_interchange::{
    IxComponent, IxDocument, IxFormat, IxMaterial, IxNode, LowerOptions, ReportEntry, lower,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The level's id prefix for actors.
pub const LEVEL: &str = "unreal:/Game/Courtyard.Courtyard";
/// Actor ids start with this.
pub const ACTOR: &str = "unreal:/Game/Courtyard.Courtyard:PersistentLevel.";

pub fn sample_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/unreal/sample.ixbundle")
}

pub fn format() -> UnrealFormat {
    UnrealFormat::new(vec![Arc::new(GltfImporter)])
}

pub fn read(root: &Path) -> IxDocument {
    format()
        .read(root)
        .unwrap_or_else(|e| panic!("{}: {e}", root.display()))
}

pub fn sample() -> IxDocument {
    read(&sample_root())
}

/// A copy of the sample bundle with `edit` applied and the manifest's sizes and hashes refreshed.
pub fn edited(edit: impl FnOnce(&Path)) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&sample_root(), dir.path());
    edit(dir.path());
    rehash(dir.path());
    dir
}

fn copy_dir(from: &Path, to: &Path) {
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

/// Refreshes every listed file's size and hash.
pub fn rehash(root: &Path) {
    edit_json(root, "bundle.json", |m| {
        let Some(files) = m["files"].as_array_mut() else {
            return;
        };
        for f in files {
            let bytes = std::fs::read(root.join(f["path"].as_str().unwrap())).unwrap();
            let hash: String = Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            f["sha256"] = Value::String(hash);
            f["size"] = Value::from(bytes.len());
        }
    });
}

/// Rewrites a bundle JSON file.
pub fn edit_json(root: &Path, relative: &str, edit: impl FnOnce(&mut Value)) {
    let path = root.join(relative);
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    edit(&mut value);
    std::fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
}

/// The level file's raw node with id `ACTOR + name`.
pub fn level_node<'v>(level: &'v mut Value, name: &str) -> &'v mut Value {
    let id = format!("{ACTOR}{name}");
    level["scenes"][0]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["id"] == id.as_str())
        .unwrap_or_else(|| panic!("{id} is in the level"))
}

pub const LEVEL_FILE: &str = "levels/Courtyard.level.json";

/// The node with id `id` (an actor name, or `<actor>/<component>`).
pub fn node<'d>(doc: &'d IxDocument, id: &str) -> &'d IxNode {
    let full = format!("{ACTOR}{id}");
    doc.scenes
        .iter()
        .flat_map(|s| &s.nodes)
        .find(|n| n.id.as_str() == full)
        .unwrap_or_else(|| {
            let ids: Vec<&str> = doc.scenes[0].nodes.iter().map(|n| n.id.as_str()).collect();
            panic!("no node {full}; nodes: {ids:#?}")
        })
}

/// The first component of `node` matching `pick`.
pub fn find<'d, T>(node: &'d IxNode, pick: impl Fn(&'d IxComponent) -> Option<T>) -> T {
    node.components
        .iter()
        .find_map(pick)
        .unwrap_or_else(|| panic!("{}: {:#?}", node.id, node.components))
}

pub fn material<'d>(doc: &'d IxDocument, id: &str) -> &'d IxMaterial {
    doc.materials
        .iter()
        .find(|m| m.id.as_str() == id)
        .unwrap_or_else(|| panic!("no material {id}"))
}

/// The document's own report entries with `feature`.
pub fn entries<'d>(doc: &'d IxDocument, feature: &str) -> Vec<&'d ReportEntry> {
    doc.report
        .entries
        .iter()
        .filter(|e| e.feature == feature)
        .collect()
}

pub fn lowered(doc: &IxDocument, root: &Path) -> concordia_interchange::ImportPlan {
    lower(
        doc,
        &LowerOptions::new("imported/unreal", root, "unreal").unwrap(),
    )
    .unwrap()
}

pub fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}
