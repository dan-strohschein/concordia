//! `Timer` → `IxTimer` (M21 21.25): the engine's `Timer` counts simulated time, as Unreal's
//! `FTimerManager` timers count game time. Godot's defaults (class reference, 4.x): `wait_time`
//! 1 s, not one-shot, no autostart, idle processing, time scale honoured, not paused.

use concordia_interchange::{IxComponent, IxTimer, ReportCategory, Severity};

use super::{boolean, float, int};
use crate::map::registry::NodeMapper;
use crate::map::view::{MappedNode, NodeView};

const C: ReportCategory = ReportCategory::Component;
/// `Timer.TimerProcessCallback.TIMER_PROCESS_PHYSICS`.
const PROCESS_PHYSICS: i64 = 0;

/// Maps `Timer`.
pub(crate) struct Timer;

impl NodeMapper for Timer {
    fn name(&self) -> &'static str {
        "timer"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let wait_s = float(node, out, C, "wait_time", 1.0);
        if !(wait_s.is_finite() && wait_s > 0.0) {
            out.reject(
                C,
                "wait_time",
                "a timer's wait must be a positive number of seconds",
            );
            return;
        }
        let timer = IxTimer {
            wait_s,
            one_shot: boolean(node, out, C, "one_shot", false),
            autostart: boolean(node, out, C, "autostart", false),
        };
        unmapped_timer_state(node, out);
        out.components.push(IxComponent::Timer(timer));
    }
}

/// Reports what the engine's timer doesn't model: frame-rate processing, ignoring the time
/// scale and a saved pause.
fn unmapped_timer_state(node: &NodeView<'_>, out: &mut MappedNode) {
    if node.get("process_callback").is_some()
        && int(node, out, C, "process_callback", 1) != PROCESS_PHYSICS
    {
        let message = "the engine's timers count fixed simulation steps; Godot counted frames";
        out.note(
            Severity::Info,
            C,
            "process_callback",
            "timer_process",
            message,
        );
    }
    if boolean(node, out, C, "ignore_time_scale", false) {
        let message =
            "the engine's timers count scaled simulation time; this one ignored the scale";
        out.note(
            Severity::Approximated,
            C,
            "ignore_time_scale",
            "timer_time_scale",
            message,
        );
    }
    if boolean(node, out, C, "paused", false) {
        let message = "a paused timer is imported running; pause it from its script";
        out.note(Severity::Approximated, C, "paused", "timer_paused", message);
    }
}
