//! `Node`: `process_mode`, the inactive state (M21 21.6, ADR-0442).

use concordia_interchange::{ReportCategory, Severity};

use super::int;
use crate::map::registry::NodeMapper;
use crate::map::view::{MappedNode, NodeView};

/// Godot's `PROCESS_MODE_INHERIT`.
const INHERIT: i64 = 0;
/// Godot's `PROCESS_MODE_PAUSABLE`.
const PAUSABLE: i64 = 1;
/// Godot's `PROCESS_MODE_DISABLED`.
const DISABLED: i64 = 4;

/// Maps `process_mode`: `DISABLED` makes the node (and so its subtree) inactive.
pub(crate) struct Node;

impl NodeMapper for Node {
    fn name(&self) -> &'static str {
        "node"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        if node.get("process_mode").is_none() {
            return;
        }
        match int(node, out, ReportCategory::Node, "process_mode", INHERIT) {
            INHERIT | PAUSABLE => {}
            DISABLED => out.active = Some(false),
            2 | 3 => out.note(
                Severity::Approximated,
                ReportCategory::Node,
                "process_mode",
                "process_mode",
                "pause-dependent process modes (WHEN_PAUSED, ALWAYS) have no equivalent; the node \
                 runs like PROCESS_MODE_INHERIT",
            ),
            other => out.reject(
                ReportCategory::Node,
                "process_mode",
                format!("process_mode {other} is not a Godot process mode; INHERIT is used"),
            ),
        }
    }
}
