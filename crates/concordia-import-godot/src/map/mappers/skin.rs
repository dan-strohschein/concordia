//! How a `MeshInstance3D` is skinned (M21 21.5): an instanced model's mesh keeps the model's own
//! skin; a mesh held as data with bone weights binds to the `Skeleton3D` its `skeleton` path
//! names (Godot's default: the parent), through its `Skin` resource or, without one, every bone
//! at its rest. Both name the skeleton players drive.

use concordia_interchange::{IxId, IxMeshRef, IxSkinBind, ReportCategory, Severity};

use crate::map::anim::skeleton::{bones, model_skin, skeleton_at, skeleton_id};
use crate::map::value::matrix;
use crate::map::view::{MappedNode, NodeView};
use crate::map::world::res::Res;
use crate::text::GodotVariant;

const C: ReportCategory = ReportCategory::Animation;
/// `Transform3D()`: basis rows, then origin.
const IDENTITY: [f64; 12] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];

/// A skinned mesh's skin and skeleton.
pub(crate) struct Skinning {
    /// The skeleton it follows (none: drawn in its bind pose).
    pub skeleton: Option<IxId>,
    /// A model mesh's skin.
    pub skin: Option<IxMeshRef>,
    /// A data mesh's binds.
    pub binds: Vec<IxSkinBind>,
}

/// What the node draws, as far as skinning goes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Drawn {
    /// A mesh of an instanced model.
    Model,
    /// A mesh held as data; `weighted` when a surface has bone weights.
    Data { weighted: bool },
}

/// The node's skinning, or `None` when it draws unskinned (reported when that loses weights).
pub(crate) fn skinning(
    node: &NodeView<'_>,
    drawn: Drawn,
    out: &mut MappedNode,
) -> Option<Skinning> {
    match drawn {
        Drawn::Model => {
            let skin = model_skin(node)?;
            let skeleton = followed(node, out, Severity::NeedsAgent, "draws in its bind pose");
            Some(Skinning {
                skeleton,
                skin: Some(skin),
                binds: Vec::new(),
            })
        }
        Drawn::Data { weighted: false } => None,
        Drawn::Data { weighted: true } => {
            let skeleton = followed(node, out, Severity::Approximated, "is drawn unskinned")?;
            let path = skeleton_at(node, "skeleton").ok()?;
            let binds = binds(node, &path, out);
            Some(Skinning {
                skeleton: Some(skeleton),
                skin: None,
                binds,
            })
        }
    }
}

/// The id of the skeleton the mesh follows; a path that names none is reported.
fn followed(
    node: &NodeView<'_>,
    out: &mut MappedNode,
    severity: Severity,
    then: &str,
) -> Option<IxId> {
    match skeleton_at(node, "skeleton") {
        Ok(path) => Some(skeleton_id(node, &path)),
        Err(why) => {
            out.note(
                severity,
                C,
                "skeleton",
                "skeleton",
                format!("the skinned mesh follows no skeleton ({why}); it {then}"),
            );
            None
        }
    }
}

/// The binds of the mesh's `Skin` (none: every bone of the skeleton at `skeleton` at its rest).
fn binds(node: &NodeView<'_>, skeleton: &str, out: &mut MappedNode) -> Vec<IxSkinBind> {
    let Some(value) = node.get("skin") else {
        return Vec::new();
    };
    let skin = node
        .resource("skin")
        .and_then(|r| Res::from_resolved(&r, node.ctx))
        .filter(|r| r.type_name == "Skin");
    let read = match skin {
        Some(skin) => read_binds(&skin, node, skeleton),
        None if matches!(value, GodotVariant::Nil) => return Vec::new(),
        None => Err("it is not a Skin resource the import can read".to_owned()),
    };
    read.unwrap_or_else(|why| {
        out.note(
            Severity::Approximated,
            C,
            "skin",
            "skin",
            format!("the skin can't be read ({why}); every bone binds at its rest"),
        );
        Vec::new()
    })
}

/// A `Skin`'s `bind/<i>/name` (else `bone`, an index into the skeleton) and `pose`.
fn read_binds(
    skin: &Res<'_>,
    node: &NodeView<'_>,
    skeleton: &str,
) -> Result<Vec<IxSkinBind>, String> {
    let names: Vec<String> = node
        .at(skeleton)
        .map(|s| bones(&s).into_iter().map(|b| b.name).collect())
        .unwrap_or_default();
    let count = skin.int("bind_count", 0);
    let count = usize::try_from(count).map_err(|_| format!("bind_count is {count}"))?;
    (0..count)
        .map(|i| {
            let key = |k: &str| format!("bind/{i}/{k}");
            let by_name = skin
                .get(&key("name"))
                .and_then(GodotVariant::as_str)
                .filter(|n| !n.is_empty());
            let bone = match by_name {
                Some(n) => n.to_owned(),
                None => skin
                    .get(&key("bone"))
                    .and_then(GodotVariant::as_int)
                    .and_then(|b| usize::try_from(b).ok())
                    .and_then(|b| names.get(b).cloned())
                    .ok_or_else(|| format!("bind {i} names no bone of the skeleton"))?,
            };
            // An unsaved pose is Godot's default, the identity.
            let pose = match skin.get(&key("pose")) {
                Some(GodotVariant::Transform3D(v)) => *v,
                _ => IDENTITY,
            };
            let inverse_bind =
                matrix(&pose).ok_or_else(|| format!("bind {i}'s pose isn't finite"))?;
            Ok(IxSkinBind {
                bone,
                inverse_bind: Some(inverse_bind),
            })
        })
        .collect()
}
