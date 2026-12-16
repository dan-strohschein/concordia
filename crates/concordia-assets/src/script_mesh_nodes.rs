//! A model's nodes for gameplay scripts (M21 21.53, ADR-0488): each node's name, parent, local
//! transform and transform within the model, and the surfaces it draws (Unreal's component
//! `GetRelativeTransform`; Godot's imported `MeshInstance3D` nodes), read from the model's prefab.
//! A node's extra mesh parts (child entities `<node> primitive <p>`) fold into its surfaces.
//! A skin's binds get their parent bind from the same prefab (M21 21.55).

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_core::math::Mat4;
use concordia_scene::PrefabDoc;
use concordia_scene::builtin::{Name, Parent, Transform};
use concordia_script_protocol::mesh::MeshNode;
use concordia_script_protocol::query::BonePose;
use serde::de::DeserializeOwned;

use crate::{AssetRef, MeshRenderer};

/// One prefab entity's parts that matter here.
struct Entry {
    name: String,
    parent: Option<EntityId>,
    local: Transform,
    mesh: Option<AssetRef>,
}

/// The nodes of the model `doc`, parents before children and the root left out: every one when
/// `whole`, else those drawing any of `parts`.
pub(crate) fn nodes_of(doc: &PrefabDoc, parts: &[AssetRef], whole: bool) -> Vec<MeshNode> {
    let entries: BTreeMap<EntityId, Entry> =
        doc.entities.iter().map(|e| (e.id, entry(e))).collect();
    let mut nodes: Vec<(EntityId, MeshNode)> = Vec::new();
    for id in in_tree_order(doc.root, &entries) {
        let e = &entries[&id];
        if let Some(owner) = folded_into(e, &entries) {
            if let (Some(mesh), Some((_, node))) =
                (&e.mesh, nodes.iter_mut().find(|(i, _)| *i == owner))
            {
                node.surfaces.push(mesh.clone());
            }
            continue;
        }
        nodes.push((id, node(e, doc.root, &entries)));
    }
    nodes
        .into_iter()
        .map(|(_, n)| n)
        .filter(|n| whole || n.surfaces.iter().any(|s| parts.contains(s)))
        .collect()
}

/// Each joint's parent bind (M21 21.55): the index in `joints` of its nearest ancestor that is
/// also a joint, walking the model's prefab (Unreal's `FReferenceSkeleton::GetParentIndex`).
pub(crate) fn bind_parents(doc: &PrefabDoc, joints: &[EntityId]) -> Vec<Option<u32>> {
    let parents: BTreeMap<EntityId, EntityId> = doc
        .entities
        .iter()
        .filter_map(|e| Some((e.id, component::<Parent>(e, "Parent")?.0)))
        .collect();
    let index: BTreeMap<EntityId, u32> = (0u32..)
        .zip(joints.iter().copied())
        .map(|(i, id)| (id, i))
        .collect();
    joints
        .iter()
        .map(|joint| {
            let mut at = parents.get(joint);
            for _ in 0..parents.len() {
                let id = at?;
                if let Some(i) = index.get(id) {
                    return Some(*i);
                }
                at = parents.get(id);
            }
            None
        })
        .collect()
}

fn entry(e: &concordia_scene::EntityDoc) -> Entry {
    Entry {
        name: component::<Name>(e, "Name")
            .map(|n| n.0)
            .unwrap_or_default(),
        parent: component::<Parent>(e, "Parent").map(|p| p.0),
        local: component::<Transform>(e, "Transform").unwrap_or_default(),
        mesh: component::<MeshRenderer>(e, "MeshRenderer").map(|r| r.mesh),
    }
}

fn component<T: DeserializeOwned>(e: &concordia_scene::EntityDoc, name: &str) -> Option<T> {
    let json = e.components.get(name)?.to_json().ok()?;
    serde_json::from_value(json).ok()
}

/// Entity ids from the root down, parents before children, siblings by name.
fn in_tree_order(root: EntityId, entries: &BTreeMap<EntityId, Entry>) -> Vec<EntityId> {
    let mut children: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
    for (id, e) in entries {
        if let Some(parent) = e.parent {
            children.entry(parent).or_default().push(*id);
        }
    }
    let mut order = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if id != root {
            order.push(id);
        }
        if order.len() > entries.len() {
            break;
        }
        let mut kids = children.remove(&id).unwrap_or_default();
        kids.sort_by(|a, b| entries[b].name.cmp(&entries[a].name));
        stack.extend(kids);
    }
    order
}

/// The node an extra mesh part entity (`<node> primitive <p>`) belongs to, if `e` is one.
fn folded_into(e: &Entry, entries: &BTreeMap<EntityId, Entry>) -> Option<EntityId> {
    let parent = e.parent?;
    let owner = entries.get(&parent)?;
    let rest = e
        .name
        .strip_prefix(&owner.name)?
        .strip_prefix(" primitive ")?;
    let is_part =
        e.mesh.is_some() && rest.parse::<u32>().is_ok() && e.local == Transform::default();
    is_part.then_some(parent)
}

fn node(e: &Entry, root: EntityId, entries: &BTreeMap<EntityId, Entry>) -> MeshNode {
    let parent = e
        .parent
        .filter(|p| *p != root)
        .and_then(|p| entries.get(&p))
        .map(|p| p.name.clone());
    MeshNode {
        name: e.name.clone(),
        parent,
        local: pose(matrix(&e.local)),
        model: pose(in_model(e, root, entries)),
        surfaces: e.mesh.iter().cloned().collect(),
    }
}

/// `e`'s transform composed with its ancestors' up to (not including) the model's root.
fn in_model(e: &Entry, root: EntityId, entries: &BTreeMap<EntityId, Entry>) -> Mat4 {
    let mut m = matrix(&e.local);
    let mut at = e.parent;
    for _ in 0..entries.len() {
        let Some(id) = at.filter(|p| *p != root) else {
            break;
        };
        let Some(p) = entries.get(&id) else {
            break;
        };
        m = matrix(&p.local) * m;
        at = p.parent;
    }
    m
}

fn matrix(t: &Transform) -> Mat4 {
    Mat4::from_scale_rotation_translation(t.scale, t.rotation, t.translation)
}

fn pose(m: Mat4) -> BonePose {
    let (scale, rotation, translation) = m.to_scale_rotation_translation();
    BonePose {
        translation,
        rotation,
        scale,
    }
}
