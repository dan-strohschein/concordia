//! What a Godot project holds, counted by type with how each maps (`import.scan`'s counts).

use std::collections::BTreeMap;
use std::path::PathBuf;

use concordia_interchange::{IxInventoryCategory, IxInventoryItem, IxMapStatus};

use super::table::{MapStatus, NodeTable};
use crate::document::ResourceDocument;

/// Resource types 5.4 maps fully, and in part.
const MAPPED: &[&str] = &[
    "StandardMaterial3D",
    "ORMMaterial3D",
    "BoxShape3D",
    "SphereShape3D",
    "CapsuleShape3D",
    "CylinderShape3D",
    "ConvexPolygonShape3D",
    "ConcavePolygonShape3D",
    "HeightMapShape3D",
];
const PARTIAL: &[&str] = &[
    "ShaderMaterial",
    "WorldBoundaryShape3D",
    "SeparationRayShape3D",
];

type Counts = BTreeMap<(IxInventoryCategory, String), (u32, IxMapStatus)>;

/// Counts scene nodes, resources (embedded and files), scripts, shaders and asset files.
pub(crate) fn inventory<'a>(
    scenes: impl IntoIterator<Item = &'a ResourceDocument>,
    resources: impl IntoIterator<Item = &'a ResourceDocument>,
    files: &[PathBuf],
    table: &NodeTable,
) -> Vec<IxInventoryItem> {
    let mut counts = Counts::new();
    let mut add = |category, name: &str, status| {
        counts
            .entry((category, name.to_owned()))
            .or_insert((0, status))
            .0 += 1;
    };
    for doc in scenes {
        for t in doc.nodes.iter().filter_map(|n| n.type_name.as_deref()) {
            add(IxInventoryCategory::Node, t, node_status(t, table));
        }
        for s in &doc.sub_resources {
            add(
                IxInventoryCategory::Resource,
                &s.type_name,
                resource_status(&s.type_name),
            );
        }
    }
    for doc in resources {
        let types = doc
            .header
            .resource_type
            .iter()
            .chain(doc.sub_resources.iter().map(|s| &s.type_name));
        for t in types {
            add(IxInventoryCategory::Resource, t, resource_status(t));
        }
    }
    for file in files {
        let ext = file
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if let Some((category, name, status)) = file_kind(&ext) {
            add(category, name, status);
        }
    }
    counts
        .into_iter()
        .map(
            |((category, source_type), (count, status))| IxInventoryItem {
                category,
                source_type,
                count,
                status,
            },
        )
        .collect()
}

fn node_status(godot_type: &str, table: &NodeTable) -> IxMapStatus {
    match table.get(godot_type).map(|e| e.status) {
        Some(MapStatus::Mapped) => IxMapStatus::Mapped,
        Some(MapStatus::Partial) => IxMapStatus::Partial,
        _ => IxMapStatus::Unmapped,
    }
}

fn resource_status(t: &str) -> IxMapStatus {
    if MAPPED.contains(&t) {
        IxMapStatus::Mapped
    } else if PARTIAL.contains(&t) {
        IxMapStatus::Partial
    } else {
        IxMapStatus::Unmapped
    }
}

/// Files counted by extension: scripts become translation units (5.7), shaders stand-ins.
fn file_kind(ext: &str) -> Option<(IxInventoryCategory, &'static str, IxMapStatus)> {
    use IxInventoryCategory::{Asset, Script, Shader};
    Some(match ext {
        "gd" => (Script, "GDScript", IxMapStatus::Partial),
        "cs" => (Script, "C#", IxMapStatus::Partial),
        "gdshader" => (Shader, "Shader", IxMapStatus::Partial),
        "glb" | "gltf" => (Asset, "glTF", IxMapStatus::Mapped),
        "fbx" => (Asset, "FBX", IxMapStatus::Mapped),
        "obj" => (Asset, "OBJ", IxMapStatus::Mapped),
        "png" | "jpg" | "jpeg" | "webp" | "tga" | "bmp" | "exr" | "hdr" => {
            (Asset, "Image", IxMapStatus::Mapped)
        }
        "wav" | "ogg" => (Asset, "Audio", IxMapStatus::Mapped),
        "mp3" => (Asset, "MP3 audio", IxMapStatus::Unmapped),
        _ => return None,
    })
}
