//! `Node`: `process_mode`: the pause modes (M21 21.27) and `DISABLED`, ticks off while visible
//! (M21 21.48; it was the inactive state of 21.6, ADR-0442, which also hid the node).

use concordia_interchange::{IxComponent, IxPauseMode, ReportCategory};

use super::int;
use crate::map::registry::NodeMapper;
use crate::map::view::{MappedNode, NodeView};

/// Godot's `PROCESS_MODE_INHERIT`.
const INHERIT: i64 = 0;
/// Godot's `PROCESS_MODE_PAUSABLE`.
const PAUSABLE: i64 = 1;
/// Godot's `PROCESS_MODE_WHEN_PAUSED`.
const WHEN_PAUSED: i64 = 2;
/// Godot's `PROCESS_MODE_ALWAYS`.
const ALWAYS: i64 = 3;
/// Godot's `PROCESS_MODE_DISABLED`.
const DISABLED: i64 = 4;

/// Maps `process_mode` onto a `PauseMode` its subtree inherits; `DISABLED` stops its ticks and
/// keeps it visible, with its bodies and sounds.
pub(crate) struct Node;

impl NodeMapper for Node {
    fn name(&self) -> &'static str {
        "node"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        if node.get("process_mode").is_none() {
            return;
        }
        let pause = |mode| IxComponent::PauseMode(mode);
        match int(node, out, ReportCategory::Node, "process_mode", INHERIT) {
            INHERIT => {}
            PAUSABLE => out.components.push(pause(IxPauseMode::Pausable)),
            WHEN_PAUSED => out.components.push(pause(IxPauseMode::WhenPaused)),
            ALWAYS => out.components.push(pause(IxPauseMode::Always)),
            DISABLED => out.components.push(pause(IxPauseMode::Disabled)),
            other => out.reject(
                ReportCategory::Node,
                "process_mode",
                format!("process_mode {other} is not a Godot process mode; INHERIT is used"),
            ),
        }
    }
}
