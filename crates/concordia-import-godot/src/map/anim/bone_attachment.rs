//! `BoneAttachment3D` → `BoneAttachment` (M21 21.39): the node follows a bone of its skeleton
//! (the parent, or `external_skeleton` when `use_external_skeleton`), as Unreal attaches a
//! component to a socket. Godot's defaults (class reference, 4.x): no external skeleton, no pose
//! override; the bone is `bone_name`, else `bone_idx`.

use concordia_interchange::{IxBoneAttachment, IxComponent, ReportCategory, Severity};

use super::skeleton::{bones, skeleton_at, skeleton_id};
use crate::map::registry::NodeMapper;
use crate::map::view::{MappedNode, NodeView};
use crate::text::GodotVariant;

const C: ReportCategory = ReportCategory::Animation;

/// Maps `BoneAttachment3D`.
pub(crate) struct BoneAttachment;

impl NodeMapper for BoneAttachment {
    fn name(&self) -> &'static str {
        "bone_attachment"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let external = matches!(
            node.get("use_external_skeleton"),
            Some(GodotVariant::Bool(true))
        );
        let key = match external {
            true => "external_skeleton",
            false => "parent",
        };
        let skeleton = skeleton_at(node, key);
        let Some(bone) = bone_name(node, skeleton.as_deref().ok()) else {
            out.reject(C, "bone_name", "the attachment names no bone; it stays put");
            return;
        };
        if let Err(why) = &skeleton {
            let message = format!(
                "its skeleton isn't in this scene ({why}); it follows the pose of its parent"
            );
            out.note(Severity::Approximated, C, key, "bone_skeleton", message);
        }
        if matches!(node.get("override_pose"), Some(GodotVariant::Bool(true))) {
            let message = "the attachment follows its bone; driving the bone from the node \
                           (override_pose) is not imported";
            out.note(
                Severity::NeedsAgent,
                C,
                "override_pose",
                "override_pose",
                message,
            );
        }
        out.components
            .push(IxComponent::BoneAttachment(IxBoneAttachment {
                skeleton: skeleton.ok().map(|path| skeleton_id(node, &path)),
                bone,
            }));
    }
}

/// `bone_name`, else the name of bone `bone_idx` of the skeleton at `skeleton`.
fn bone_name(node: &NodeView<'_>, skeleton: Option<&str>) -> Option<String> {
    let named = node.get("bone_name").and_then(GodotVariant::as_str);
    if let Some(name) = named.filter(|n| !n.is_empty()) {
        return Some(name.to_owned());
    }
    let index = node
        .get("bone_idx")
        .and_then(GodotVariant::as_int)
        .and_then(|i| usize::try_from(i).ok())?;
    let skeleton = node.at(skeleton?)?;
    bones(&skeleton).into_iter().nth(index).map(|b| b.name)
}
