//! A model file (glTF, FBX) as the scene Godot's importer makes of it, so instances of it and
//! their overrides flatten like any scene's: a `Node3D` root, a node per model node, meshes as
//! `MeshInstance3D`s, skin joints gathered into one `Skeleton3D` (skinned meshes under it),
//! and an `AnimationPlayer` when the file has clips. The skeleton lists its bones and the player
//! its clips the way Godot saves them (`bones/<i>/*`, a library of `Animation`s), each clip
//! marked with its sub-path ([`MODEL_CLIP`]) so 5.5's mappers can name it. A surface whose glTF
//! material the import replaces with an external `.tres` overrides it there (M21 21.64).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use concordia_import_model::{ModelNode, ModelOutline};
use glam::{DMat3, DQuat, DVec3};

use super::mappers::{SURFACE_MATERIALS, SURFACES};
use crate::res_path::ResPath;
use crate::text::{Format, GodotVariant, emit_variant};

/// The skeleton node's name, as Godot's importer writes it.
pub(crate) const SKELETON: &str = "Skeleton3D";
/// The animation player's name, as Godot's importer writes it.
pub(crate) const PLAYER: &str = "AnimationPlayer";
/// The key a model scene's `Animation` resources hold their clip's sub-path in.
pub(crate) const MODEL_CLIP: &str = "model_clip";
/// The type of a model scene's material sub-resources: a material the model file carries,
/// drawn as its importer's `material/<name>` sub-asset (Godot's imported surface material).
pub(crate) const MODEL_MATERIAL: &str = "ModelMaterial";
/// The model scene's animation library resource id.
const LIBRARY: &str = "AnimationLibrary";

/// The tscn text of `outline`'s scene; its root is named `root_name`, its clips carry the
/// import's loop modes by clip name (`loops`), and surfaces drawing a glTF material named in
/// `externals` draw that `.tres` instead.
pub(crate) fn model_scene(
    root_name: &str,
    outline: &ModelOutline,
    loops: &BTreeMap<String, i64>,
    externals: &BTreeMap<String, ResPath>,
) -> String {
    let mut text = String::from("[gd_scene format=3]\n\n");
    let externals = write_externals(&mut text, externals);
    write_meshes(&mut text, outline);
    write_library(&mut text, outline, loops);
    let _ = writeln!(
        text,
        "[node name={:?} type=\"Node3D\"]\n",
        node_name(root_name)
    );
    for entry in layout(outline) {
        match entry {
            Entry::Node { index, path } => {
                write_node(&mut text, &path, &outline.tree.nodes[index], &externals);
            }
            Entry::Skeleton { path } => {
                write_header(&mut text, &path, "Skeleton3D");
                write_bones(&mut text, outline);
            }
        }
    }
    if !outline.clips.is_empty() {
        write_header(&mut text, PLAYER, "AnimationPlayer");
        let _ = writeln!(text, "libraries = {{&\"\": SubResource(\"{LIBRARY}\")}}\n");
    }
    text
}

/// One `Animation` per clip, marked with its sub-path (and the loop mode the import sets on it),
/// and the library holding them by name.
fn write_library(text: &mut String, outline: &ModelOutline, loops: &BTreeMap<String, i64>) {
    if outline.clips.is_empty() {
        return;
    }
    let mut entries = Vec::new();
    for clip in &outline.clips {
        let sub = format!("clip/{clip}");
        let name = emit_variant(&GodotVariant::String(clip.clone()), Format::V4);
        let loop_mode = loops
            .get(clip)
            .map_or_else(String::new, |m| format!("loop_mode = {m}\n"));
        let length = outline
            .clip_lengths
            .get(clip)
            .map_or_else(String::new, |l| format!("length = {l}\n"));
        let _ = writeln!(
            text,
            "[sub_resource type=\"Animation\" id={sub:?}]\nresource_name = {name}\n{length}{loop_mode}{MODEL_CLIP} = {}\n",
            emit_variant(&GodotVariant::String(sub.clone()), Format::V4)
        );
        entries.push(format!("&{name}: SubResource({sub:?})"));
    }
    let _ = writeln!(
        text,
        "[sub_resource type=\"AnimationLibrary\" id=\"{LIBRARY}\"]\n_data = {{{}}}\n",
        entries.join(", ")
    );
}

/// The skeleton's bones as Godot saves them: name, parent index (−1: none) and rest, in joint
/// order; a bone's parent is its nearest joint ancestor.
fn write_bones(text: &mut String, outline: &ModelOutline) {
    let tree = &outline.tree;
    let mut parent_of = BTreeMap::new();
    for (i, n) in tree.nodes.iter().enumerate() {
        for &c in &n.children {
            parent_of.insert(c, i);
        }
    }
    let order: Vec<usize> = outline
        .joints
        .iter()
        .copied()
        .filter(|&j| j < tree.nodes.len())
        .collect();
    for (b, &j) in order.iter().enumerate() {
        let mut up = parent_of.get(&j).copied();
        while let Some(p) = up.filter(|p| !outline.joints.contains(p)) {
            up = parent_of.get(&p).copied();
        }
        let parent = up
            .and_then(|p| order.iter().position(|&o| o == p))
            .map_or(-1, |p| p as i64);
        let node = &tree.nodes[j];
        let name = emit_variant(&GodotVariant::String(node.name.clone()), Format::V4);
        let _ = writeln!(
            text,
            "bones/{b}/name = {name}\nbones/{b}/parent = {parent}\nbones/{b}/rest = {}",
            transform(node)
        );
    }
    text.push('\n');
}

/// One material sub-resource per material the parts draw, and one `ArrayMesh` sub-resource per
/// mesh, listing its parts' sub-paths and their materials' sub-resource ids (`""`: none).
fn write_meshes(text: &mut String, outline: &ModelOutline) {
    let parts = || outline.tree.nodes.iter().flat_map(|n| &n.parts);
    let drawn: BTreeSet<&str> = parts().filter_map(|p| p.material.as_deref()).collect();
    for sub in drawn {
        let name = sub.strip_prefix("material/").unwrap_or(sub);
        let _ = writeln!(
            text,
            "[sub_resource type=\"{MODEL_MATERIAL}\" id={sub:?}]\nresource_name = {}\n",
            emit_variant(&GodotVariant::String(name.to_owned()), Format::V4)
        );
    }
    let mut meshes: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for part in parts() {
        let surfaces = meshes.entry(mesh_id(&part.mesh)).or_default();
        if !surfaces.iter().any(|(m, _)| *m == part.mesh) {
            surfaces.push((part.mesh.clone(), part.material.clone().unwrap_or_default()));
        }
    }
    for (id, surfaces) in meshes {
        let (paths, materials): (Vec<String>, Vec<String>) = surfaces.into_iter().unzip();
        let _ = writeln!(
            text,
            "[sub_resource type=\"ArrayMesh\" id={id:?}]\n{SURFACES} = {}\n{SURFACE_MATERIALS} = {}\n",
            emit_variant(&GodotVariant::PackedStringArray(paths), Format::V4),
            emit_variant(&GodotVariant::PackedStringArray(materials), Format::V4)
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

/// The external materials as `ext_resource`s; their ids by the material sub-path they replace.
fn write_externals(
    text: &mut String,
    externals: &BTreeMap<String, ResPath>,
) -> BTreeMap<String, String> {
    let mut ids = BTreeMap::new();
    for (k, (name, path)) in externals.iter().enumerate() {
        let id = format!("external_{k}");
        let _ = writeln!(
            text,
            "[ext_resource type=\"Material\" path={:?} id={id:?}]\n",
            path.to_string()
        );
        ids.insert(material_sub(name), id);
    }
    ids
}

/// The sub-path the model importer gives glTF material `name` (`material/<name>`).
fn material_sub(name: &str) -> String {
    format!("material/{}", name.replace('/', "_"))
}

/// The names in `externals` that no part of `outline` draws.
pub(crate) fn unmatched_materials<'e>(
    outline: &ModelOutline,
    externals: &'e BTreeMap<String, ResPath>,
) -> Vec<&'e str> {
    let drawn: BTreeSet<&str> = outline
        .tree
        .nodes
        .iter()
        .flat_map(|n| &n.parts)
        .filter_map(|p| p.material.as_deref())
        .collect();
    externals
        .keys()
        .filter(|name| !drawn.contains(material_sub(name).as_str()))
        .map(String::as_str)
        .collect()
}

fn write_node(
    text: &mut String,
    path: &str,
    node: &ModelNode,
    externals: &BTreeMap<String, String>,
) {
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
    for (k, part) in node.parts.iter().enumerate() {
        if let Some(id) = part.material.as_ref().and_then(|m| externals.get(m)) {
            let _ = writeln!(text, "surface_material_override/{k} = ExtResource({id:?})");
        }
    }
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
