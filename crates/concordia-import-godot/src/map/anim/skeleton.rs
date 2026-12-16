//! Skeletons (M21 21.5): a `Skeleton3D`'s bones as an `IxSkeleton` (names parents first, with
//! their rests), the skeleton a skinned mesh follows or an animation mixer drives (by its
//! `NodePath`s and track paths), and a model mesh's skin.

use std::collections::BTreeSet;

use concordia_interchange::{
    IxBoneRest, IxId, IxMeshRef, IxSkeleton, IxTrs, ReportCategory, Severity,
};

use crate::map::registry::NodeMapper;
use crate::map::value::{file_id, trs};
use crate::map::view::{MappedNode, NodeView, Resolved, relative_path};
use crate::text::GodotVariant;

/// Godot's class name.
pub(crate) const SKELETON: &str = "Skeleton3D";
/// `MeshInstance3D.skeleton` and `AnimationMixer.root_node` default to the parent.
const PARENT: &str = "..";
/// How far a saved bone pose may differ from its rest and still count as at rest.
const AT_REST: f64 = 1e-5;

/// One bone of a `Skeleton3D`, in Godot's index order.
pub(crate) struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    /// `bones/<i>/rest` (none: missing or unreadable).
    pub rest: Option<IxTrs>,
}

/// `bones/<i>/name`, `parent` and `rest` of a `Skeleton3D`, in index order.
pub(crate) fn bones(skeleton: &NodeView<'_>) -> Vec<Bone> {
    let mut out = Vec::new();
    for i in 0.. {
        let Some(name) = skeleton
            .get(&format!("bones/{i}/name"))
            .and_then(GodotVariant::as_str)
        else {
            break;
        };
        let parent = skeleton
            .get(&format!("bones/{i}/parent"))
            .and_then(GodotVariant::as_int)
            .and_then(|p| usize::try_from(p).ok())
            // Godot allows a parent after its child (measured, 4.7), never the bone itself.
            .filter(|p| *p != i);
        let rest = match skeleton.get(&format!("bones/{i}/rest")) {
            Some(GodotVariant::Transform3D(v)) => trs(v),
            None => Some(IxTrs::IDENTITY),
            Some(_) => None,
        };
        out.push(Bone {
            name: name.to_owned(),
            parent,
            rest,
        });
    }
    out
}

/// The interchange id of the skeleton at `path` in the scene `node` belongs to.
pub(crate) fn skeleton_id(node: &NodeView<'_>, path: &str) -> IxId {
    let scene = node.scene_id().map_or_else(String::new, |s| s.to_string());
    IxId::new(format!("{scene}#{path}"))
}

/// The skin of `mesh` when it is an instanced model's (`skin/<n>` of the model file).
pub(crate) fn model_skin(mesh: &NodeView<'_>) -> Option<IxMeshRef> {
    match mesh.resource("skin")? {
        Resolved::Internal { file, resource } if mesh.ctx.models.contains(file) => {
            Some(IxMeshRef {
                asset: file_id(file),
                sub_path: resource.id.clone(),
            })
        }
        _ => None,
    }
}

/// The path of the `Skeleton3D` that `NodePath` property `key` (default `..`) names from `node`.
pub(crate) fn skeleton_at(node: &NodeView<'_>, key: &str) -> Result<String, String> {
    let written = match node.get(key) {
        Some(GodotVariant::NodePath(p)) => p.as_str(),
        Some(_) => return Err(format!("{key} is not a NodePath")),
        None => PARENT,
    };
    if written.is_empty() {
        return Err(format!("{key} is empty"));
    }
    let path = relative_path(node.path, written)
        .ok_or_else(|| format!("{key} {written:?} leaves the scene"))?;
    match node.at(&path) {
        Some(n) if n.type_name == SKELETON => Ok(path),
        Some(n) => Err(format!(
            "{key} {written:?} names a {}, not a {SKELETON}",
            n.type_name
        )),
        None => Err(format!("{key} {written:?} names no node")),
    }
}

/// The `Skeleton3D` a mixer drives: the one its bone tracks name (`<node>:<bone>`, from the
/// mixer's `root_node`), else the only one under that root.
pub(crate) fn driven_skeleton(
    mixer: &NodeView<'_>,
    track_nodes: &BTreeSet<String>,
) -> Result<String, String> {
    let written = match mixer.get("root_node") {
        Some(GodotVariant::NodePath(p)) if !p.is_empty() => p.as_str(),
        _ => PARENT,
    };
    let root = relative_path(mixer.path, written)
        .filter(|r| mixer.at(r).is_some())
        .ok_or_else(|| format!("root_node {written:?} names no node"))?;
    let mut named = BTreeSet::new();
    for track in track_nodes {
        let path = relative_path(&root, track)
            .filter(|p| mixer.at(p).is_some_and(|n| n.type_name == SKELETON));
        named.insert(path.ok_or_else(|| {
            format!(
                "bone tracks name {track:?}, which is no {SKELETON} under root_node {written:?}"
            )
        })?);
    }
    let found: Vec<String> = match named.is_empty() {
        true => skeletons_under(mixer, &root),
        false => named.into_iter().collect(),
    };
    match found.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(format!("no {SKELETON} is under root_node {written:?}")),
        many => Err(format!(
            "it drives {} skeletons ({}); an engine player drives one",
            many.len(),
            many.join(", ")
        )),
    }
}

/// Every `Skeleton3D` at or below `root`, in scene order.
fn skeletons_under(node: &NodeView<'_>, root: &str) -> Vec<String> {
    let prefix = format!("{root}/");
    node.scene
        .iter()
        .filter(|n| root == "." || n.path == root || n.path.starts_with(&prefix))
        .filter(|n| n.type_name.as_deref() == Some(SKELETON))
        .map(|n| n.path.clone())
        .collect()
}

/// Maps `Skeleton3D` to an `IxSkeleton` named by its skinned meshes and players.
pub(crate) struct Skeleton3d;

impl NodeMapper for Skeleton3d {
    fn name(&self) -> &'static str {
        "skeleton"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let bones = bones(node);
        let order = match parents_first(&bones) {
            Ok(order) => order,
            Err(why) => {
                out.reject(ReportCategory::Animation, "bones", why);
                return;
            }
        };
        report_poses(node, &bones, out);
        let position = |i: usize| order.iter().position(|&o| o == i);
        let rests: Option<Vec<IxBoneRest>> = order
            .iter()
            .map(|&i| {
                Some(IxBoneRest {
                    parent: bones[i].parent.and_then(position).map(|p| p as u32),
                    transform: bones[i].rest?,
                })
            })
            .collect();
        if rests.is_none() {
            out.note(
                Severity::Approximated,
                ReportCategory::Animation,
                "bones",
                "bone_rest",
                "a bone's rest is not a readable transform; meshes held as data are drawn \
                 unskinned on this skeleton",
            );
        }
        out.skeletons.push(IxSkeleton {
            id: skeleton_id(node, node.path),
            name: node.path.rsplit('/').next().unwrap_or(node.path).to_owned(),
            source: None,
            bones: order.iter().map(|&i| bones[i].name.clone()).collect(),
            rests: rests.unwrap_or_default(),
        });
    }
}

/// Bone indices with every parent before its children (Godot's order where it allows).
fn parents_first(bones: &[Bone]) -> Result<Vec<usize>, String> {
    let mut placed = vec![false; bones.len()];
    let mut order = Vec::with_capacity(bones.len());
    while order.len() < bones.len() {
        let before = order.len();
        for (i, b) in bones.iter().enumerate() {
            let ready = b.parent.is_none_or(|p| p >= bones.len() || placed[p]);
            if !placed[i] && ready {
                placed[i] = true;
                order.push(i);
            }
        }
        if order.len() == before {
            return Err(
                "the bones' parents form a cycle; the skeleton is kept in provenance".to_owned(),
            );
        }
    }
    let names: BTreeSet<&str> = bones.iter().map(|b| b.name.as_str()).collect();
    match names.len() == bones.len() && !names.contains("") {
        true => Ok(order),
        false => Err(
            "bone names must be unique and non-empty; the skeleton is kept in provenance"
                .to_owned(),
        ),
    }
}

/// A saved bone pose away from its rest shows in Godot until something animates it; the engine
/// starts at rest.
fn report_poses(node: &NodeView<'_>, bones: &[Bone], out: &mut MappedNode) {
    let moved: Vec<&str> = bones
        .iter()
        .enumerate()
        .filter(|(i, b)| !pose_at_rest(node, *i, b.rest.as_ref()))
        .map(|(_, b)| b.name.as_str())
        .collect();
    if !moved.is_empty() {
        out.note(
            Severity::Approximated,
            ReportCategory::Animation,
            "bones",
            "bone_pose",
            format!(
                "bones {} are saved away from their rest; the engine poses them at rest until a \
                 player animates them",
                moved.join(", ")
            ),
        );
    }
}

/// Whether bone `i`'s saved `position`, `rotation` and `scale` (each optional) match `rest`.
fn pose_at_rest(node: &NodeView<'_>, i: usize, rest: Option<&IxTrs>) -> bool {
    let rest = rest.cloned().unwrap_or(IxTrs::IDENTITY);
    let close = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(x, y)| (x - y).abs() <= AT_REST);
    let part = |k: &str| node.get(&format!("bones/{i}/{k}"));
    let position = match part("position") {
        Some(GodotVariant::Vector3(v)) => close(v, &rest.translation),
        _ => true,
    };
    let rotation = match part("rotation") {
        Some(GodotVariant::Quaternion(q)) => {
            let neg = q.map(|c| -c);
            close(q, &rest.rotation) || close(&neg, &rest.rotation)
        }
        _ => true,
    };
    let scale = match part("scale") {
        Some(GodotVariant::Vector3(v)) => close(v, &rest.scale),
        _ => true,
    };
    position && rotation && scale
}
