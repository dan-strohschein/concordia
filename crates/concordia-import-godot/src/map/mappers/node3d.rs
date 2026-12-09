//! `Node3D`: the local transform and visibility.

use concordia_interchange::ReportCategory;

use super::boolean;
use crate::map::registry::NodeMapper;
use crate::map::value::trs;
use crate::map::view::{MappedNode, NodeView};
use crate::text::GodotVariant;

/// Maps `transform` and `visible`.
pub(crate) struct Node3d;

impl NodeMapper for Node3d {
    fn name(&self) -> &'static str {
        "node3d"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        match node.get("transform") {
            None => {}
            Some(GodotVariant::Transform3D(v)) => match trs(v) {
                Some(t) => out.transform = Some(t),
                None => out.reject(
                    ReportCategory::Node,
                    "transform",
                    "the transform is not finite or its basis is degenerate; identity is used",
                ),
            },
            Some(_) => out.reject(
                ReportCategory::Node,
                "transform",
                "transform should be a Transform3D; identity is used",
            ),
        }
        if node.get("visible").is_some() {
            out.visible = Some(boolean(node, out, ReportCategory::Node, "visible", true));
        }
    }
}
