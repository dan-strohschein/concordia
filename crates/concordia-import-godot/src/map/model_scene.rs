//! A model file (glTF, FBX) as the scene Godot's importer makes of it, so instances of it and
//! their overrides flatten like any scene's: a `Node3D` root, a node per model node, meshes as
//! `MeshInstance3D`s, skin joints gathered into one `Skeleton3D` (skinned meshes under it),
//! and an `AnimationPlayer` when the file has clips.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use concordia_import_model::{ModelNode, ModelOutline};
use glam::{DMat3, DQuat, DVec3};

use super::mappers::SURFACES;
use crate::text::{Format, GodotVariant, emit_variant};

/// The skeleton node's name, as Godot's importer writes it.
pub(crate) const SKELETON: &str = "Skeleton3D";
/// The animation player's name, as Godot's importer writes it.
pub(crate) const PLAYER: &str = "AnimationPlayer";

/// The tscn text of `outline`'s scene; its root is named `root_name`.
pub(crate) fn model_scene(root_name: &str, outline: &ModelOutline) -> String {
    let mut text = String::from("[gd_scene format=3]\n\n");
    write_meshes(&mut text, outline);
    let _ = writeln!(
        text,
        "[node name={:?} type=\"Node3D\"]\n",
        node_name(root_name)
    );
    for entry in layout(outline) {
        match entry {
            Entry::Node { index, path } => {
                write_node(&mut text, &path, &outline.tree.nodes[index]);
            }
            Entry::Skeleton { path } => write_typed(&mut text, &path, "Skeleton3D"),
        }
    }
    if !outline.clips.is_empty() {
        write_typed(&mut text, PLAYER, "AnimationPlayer");
    }
    text
}

/// One `ArrayMesh` sub-resource per mesh, listing its parts' sub-paths.
fn write_meshes(text: &mut String, outline: &ModelOutline) {
    let mut meshes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for part in outline.tree.nodes.iter().flat_map(|n| &n.parts) {
        meshes
            .entry(mesh_id(&part.mesh))
            .or_default()
            .push(part.mesh.clone());
    }
    for (id, parts) in meshes {
        let mut unique = parts;
        unique.dedup();
        let _ = writeln!(
            text,
            "[sub_resource type=\"ArrayMesh\" id={id:?}]\n{SURFACES} = {}\n",
            emit_variant(&GodotVariant::PackedStringArray(unique), Format::V4)
        );
    }
    let skins: BTreeSet<&str> = outline
        .tree
        .nodes
        .iter()
        .flat_map(|n| &n.parts)
        .filter_map(|p| p.skin.as_deref())
        .collect();
    for skin in skins {
        let _ = writeln!(text, "[sub_resource type=\"Skin\" id={skin:?}]\n");
    }
}

/// `mesh/<name>/<part>` → `mesh/<name>`.
fn mesh_id(part: &str) -> String {
    part.rsplit_once('/')
        .map_or(part, |(mesh, _)| mesh)
        .to_owned()
}

fn write_node(text: &mut String, path: &str, node: &ModelNode) {
    let kind = if node.parts.is_empty() {
        "Node3D"
    } else {
        "MeshInstance3D"
    };
    write_header(text, path, kind);
    let _ = writeln!(text, "transform = {}", transform(node));
    if let Some(part) = node.parts.first() {
        let _ = writeln!(text, "mesh = SubResource({:?})", mesh_id(&part.mesh));
        if let Some(skin) = &part.skin {
            let _ = writeln!(text, "skin = SubResource({skin:?})");
        }
    }
    text.push('\n');
}

fn write_typed(text: &mut String, path: &str, kind: &str) {
    write_header(text, path, kind);
    text.push('\n');
}

/// `[node name=... type=... parent=...]` for the node at `path` (never the root).
fn write_header(text: &mut String, path: &str, kind: &str) {
    let (parent, name) = path.rsplit_once('/').unwrap_or((".", path));
    let _ = writeln!(
        text,
        "[node name={name:?} type=\"{kind}\" parent={parent:?}]"
    );
}

/// A node's local transform as Godot text (basis rows, then origin).
fn transform(node: &ModelNode) -> String {
    let t = &node.transform;
    let rotation = DQuat::from_array(t.rotation.to_array().map(f64::from));
    let scale = DVec3::from_array(t.scale.to_array().map(f64::from));
    let basis = DMat3::from_quat(rotation) * DMat3::from_diagonal(scale);
    let rows = basis.transpose().to_cols_array();
    let mut v = [0.0; 12];
    v[..9].copy_from_slice(&rows);
    v[9..].copy_from_slice(&t.translation.to_array().map(f64::from));
    emit_variant(&GodotVariant::Transform3D(v.map(round)), Format::V4)
}

/// Rounds away float noise from f32 → f64 (Godot stores 32-bit floats).
fn round(v: f64) -> f64 {
    f64::from(v as f32)
}

/// A name Godot accepts: `.`, `:`, `@`, `/`, `"` and `%` become `_`.
fn node_name(name: &str) -> String {
    name.chars()
        .map(|c| if ".:@/\"%".contains(c) { '_' } else { c })
        .collect()
}

/// One node of the model scene, in the order it is written (parents first).
enum Entry {
    /// A model node at `path`.
    Node { index: usize, path: String },
    /// The skeleton holding the joints.
    Skeleton { path: String },
}

/// Where each model node goes: joints become the skeleton's bones (not nodes); skinned meshes,
/// and anything else hanging off a joint, go under the skeleton.
fn layout(outline: &ModelOutline) -> Vec<Entry> {
    let tree = &outline.tree;
    let joints = &outline.joints;
    let mut parent_of = BTreeMap::new();
    for (i, n) in tree.nodes.iter().enumerate() {
        for &c in &n.children {
            parent_of.insert(c, i);
        }
    }
    let tops: BTreeSet<Option<usize>> = joints
        .iter()
        .filter(|j| !parent_of.get(*j).is_some_and(|p| joints.contains(p)))
        .map(|j| parent_of.get(j).copied())
        .collect();
    let anchor = match tops.into_iter().collect::<Vec<_>>()[..] {
        [Some(p)] => Some(p),
        _ => None,
    };
    let skinned = |i: usize| tree.nodes[i].parts.iter().any(|p| p.skin.is_some());
    let mut out = Vec::new();
    let mut skeleton = None;
    if !joints.is_empty() && anchor.is_none() {
        skeleton = Some(SKELETON.to_owned());
        out.push(Entry::Skeleton {
            path: SKELETON.to_owned(),
        });
    }
    let mut deferred = Vec::new();
    let mut seen = BTreeSet::new();
    let mut stack: Vec<(usize, String)> = tree
        .roots
        .iter()
        .rev()
        .map(|&r| (r, ".".to_owned()))
        .collect();
    while let Some((i, parent)) = stack.pop() {
        if i >= tree.nodes.len() || !seen.insert(i) {
            continue;
        }
        let children = |here: &str| -> Vec<(usize, String)> {
            tree.nodes[i]
                .children
                .iter()
                .rev()
                .map(|&c| (c, here.to_owned()))
                .collect()
        };
        if joints.contains(&i) {
            for (c, _) in children("") {
                if joints.contains(&c) {
                    stack.push((c, String::new()));
                } else {
                    deferred.push(c);
                }
            }
            continue;
        }
        if !joints.is_empty() && skinned(i) {
            deferred.push(i);
            seen.remove(&i);
            continue;
        }
        let path = join(&parent, &node_name(&tree.nodes[i].name));
        out.push(Entry::Node {
            index: i,
            path: path.clone(),
        });
        if Some(i) == anchor {
            let p = join(&path, SKELETON);
            skeleton = Some(p.clone());
            out.push(Entry::Skeleton { path: p });
        }
        stack.extend(children(&path));
    }
    let under = skeleton.unwrap_or_else(|| ".".to_owned());
    let mut stack: Vec<(usize, String)> = deferred
        .into_iter()
        .rev()
        .map(|i| (i, under.clone()))
        .collect();
    while let Some((i, parent)) = stack.pop() {
        if i >= tree.nodes.len() || !seen.insert(i) {
            continue;
        }
        let path = join(&parent, &node_name(&tree.nodes[i].name));
        out.push(Entry::Node {
            index: i,
            path: path.clone(),
        });
        stack.extend(
            tree.nodes[i]
                .children
                .iter()
                .rev()
                .map(|&c| (c, path.clone())),
        );
    }
    out
}

fn join(parent: &str, name: &str) -> String {
    match parent {
        "." => name.to_owned(),
        _ => format!("{parent}/{name}"),
    }
}
