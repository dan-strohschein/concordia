//! A scene's `[connection]`s as `SignalLinks` on their emitting nodes (M21 21.25): each link
//! names its receiver by a path from the emitter and its handler method, so translated scripts
//! bind their handlers to the engine signal the source signal became (Unreal: a delegate bound
//! to a function). Flags are Godot's `Object.ConnectFlags`.

use std::collections::BTreeMap;

use concordia_interchange::{
    IxComponent, IxId, IxNode, IxSignalLink, ReportCategory, ReportEntry, Severity, SourceRef,
};

use super::scene::entry;
use crate::instance::FlatConnection;
use crate::text::{Format, emit_variant};

/// `CONNECT_DEFERRED` and `CONNECT_ONE_SHOT`.
const DEFERRED: i64 = 1;
const ONE_SHOT: i64 = 4;

/// Input-driven signals (M21 21.92, ADR-0527): raised from the input at the tick's start.
const INPUT_TICK: &str = "raised by ui.interact at the start of the tick that reads the input, \
                          before the tick's scripts, so handlers run in the input's frame as \
                          Godot's do";

/// The cursor trace (M21 21.92, ADR-0527): an input system before the tick's scripts.
const CURSOR_TICK: &str = "raised by physics.cursor_over at the start of the tick that reads the \
                           pointer, against the last step's poses, before the tick's scripts, \
                           so handlers run in the input's frame as Godot's do";

/// Physics-step signals (M21 21.92, ADR-0527): Godot emits them while flushing the physics
/// frame's results; their handlers run before the next physics frame's `_physics_process`.
const STEP: &str = "handled on the tick after the step that raised it, before that tick's \
                    scripts and step: where Godot runs its handler, before the next physics \
                    frame's _physics_process";

/// A Godot signal the engine raises itself (M21 21.91): what translated handlers bind to, how
/// close it is, and how it differs from Godot.
#[derive(Clone, Copy)]
struct EngineSignal {
    signal: &'static str,
    receives: &'static str,
    /// Approximated with this bound, or Info with this evidence.
    note: Fidelity,
}

/// Info with this evidence, or Approximated with this measured difference.
#[derive(Clone, Copy)]
enum Fidelity {
    Same(&'static str),
    /// No listed signal is bounded since 21.98 (`visibility_changed` became Info).
    #[allow(dead_code)]
    Bound(&'static str),
}

use Fidelity::{Bound, Same};

/// The engine signal for each Godot signal, measured in `concordia-physics` `pointer_sleep`,
/// `concordia-ui` `node_signals`, `concordia-nav` and `concordia-terra` timer tests.
const ENGINE_SIGNALS: &[EngineSignal] = &[
    EngineSignal {
        signal: "pressed",
        receives: "the UiPressed signal on the emitter (on release over it, Godot's default \
                   action_mode)",
        note: Same(INPUT_TICK),
    },
    EngineSignal {
        signal: "toggled",
        receives: "the UiToggled signal on the emitter",
        note: Same(INPUT_TICK),
    },
    EngineSignal {
        signal: "value_changed",
        receives: "the UiValueChanged signal on the emitter",
        note: Same(INPUT_TICK),
    },
    EngineSignal {
        signal: "tab_changed",
        receives: "the UiSelected signal on the emitter",
        note: Same(INPUT_TICK),
    },
    EngineSignal {
        signal: "focus_entered",
        receives: "the UiFocusChanged signal on the emitter",
        note: Same(INPUT_TICK),
    },
    EngineSignal {
        signal: "focus_exited",
        receives: "the UiFocusChanged signal on the emitter",
        note: Same(INPUT_TICK),
    },
    EngineSignal {
        signal: "gui_input",
        receives: "the UiPointerInput signal (motion, every mouse button down/up, wheel; from \
                   the topmost node up through pass-through ancestors as mouse_filter does, and \
                   from the pressed node until the last button is up) and the UiKeyInput \
                   signal (keys, to the focused control, then up its parents until one whose \
                   UiKeyAccept takes the key, as accept_event stops it)",
        note: Same(INPUT_TICK),
    },
    EngineSignal {
        signal: "visibility_changed",
        receives: "the UiVisibilityChanged signal on a control (its visibility in the tree)",
        note: Same(
            "raised by ui.visibility after the phase whose commands change visible, so a \
             handler in a later phase (FrameEnd for a PostPhysics change) runs on that tick, \
             as Godot's runs inside the change; one that already ran this tick gets it once at \
             its next run",
        ),
    },
    EngineSignal {
        signal: "timeout",
        receives: "the emitter's Timer firing (Timer::fired)",
        note: Same(
            "it fires on the tick its wait time runs out, as Godot's timer does at a \
                    fixed frame rate (a 0.5 s timer at 60 Hz: tick 30 in both)",
        ),
    },
    EngineSignal {
        signal: "body_entered",
        receives: "the OverlapBegan signal on an area emitter (ContactBegan on a body)",
        note: Same(STEP),
    },
    EngineSignal {
        signal: "body_shape_entered",
        receives: "the OverlapBegan signal on the emitter: other is the body (its entity id \
                   stands for the RID), other_shape its shape index and shape the area's",
        note: Same(STEP),
    },
    EngineSignal {
        signal: "area_entered",
        receives: "the OverlapBegan signal on the emitter (other_sensor)",
        note: Same(STEP),
    },
    EngineSignal {
        signal: "body_exited",
        receives: "the OverlapEnded signal on an area emitter (ContactEnded on a body)",
        note: Same(STEP),
    },
    EngineSignal {
        signal: "area_exited",
        receives: "the OverlapEnded signal on the emitter (other_sensor)",
        note: Same(STEP),
    },
    EngineSignal {
        signal: "sleeping_state_changed",
        receives: "the SleepChanged signal on the body (Unreal's OnComponentSleep/Wake; \
                   after 0.5 s at rest, Godot's default, or on waking)",
        note: Same(STEP),
    },
    EngineSignal {
        signal: "target_reached",
        receives: "the NavArrived signal on the agent when partial is false (Unreal's \
                   move-completed)",
        note: Same(
            "raised by the follow step that comes within target_desired_distance and \
             handled on the next tick before its scripts; Godot raises it in the next physics \
             frame's get_next_path_position, before the script moves on",
        ),
    },
];

/// `mouse_entered`/`mouse_exited` on a control (hover along the hit path) or a physics object
/// (the cursor trace).
fn pointer_signal(c: &FlatConnection, control: bool) -> Option<EngineSignal> {
    let entered = match c.signal.as_str() {
        "mouse_entered" => true,
        "mouse_exited" => false,
        _ => return None,
    };
    Some(match (control, entered) {
        (true, _) => EngineSignal {
            signal: "",
            receives: "the UiHoverChanged signal on the control (hovered true on entering it or \
                       a child, false on leaving them all)",
            note: Same(INPUT_TICK),
        },
        (false, true) => EngineSignal {
            signal: "",
            receives: "the CursorOver signal on the object (Unreal's OnBeginCursorOver; the \
                       view needs CursorOverEvents, Godot's physics picking)",
            note: Same(CURSOR_TICK),
        },
        (false, false) => EngineSignal {
            signal: "",
            receives: "the CursorOut signal on the object (Unreal's OnEndCursorOver; the view \
                       needs CursorOverEvents, Godot's physics picking)",
            note: Same(CURSOR_TICK),
        },
    })
}

/// Adds each connection to its emitter's `SignalLinks` (`nodes` by flattened path in `index`),
/// with one entry each; a connection from a node the scene lacks is reported Dropped.
pub(crate) fn link_signals(
    scene: &IxId,
    connections: &[FlatConnection],
    nodes: &mut [IxNode],
    index: &BTreeMap<&str, usize>,
    entries: &mut Vec<ReportEntry>,
) {
    for c in connections {
        let at = SourceRef {
            file: scene.to_string(),
            object: c.from.clone(),
            property_path: format!("signal:{}", c.signal),
        };
        let Some(&i) = index.get(c.from.as_str()) else {
            let why = format!(
                "signal {} comes from {}, which the scene lacks",
                c.signal, c.from
            );
            entries.push(entry(
                Severity::Dropped,
                ReportCategory::Script,
                at,
                "connection",
                why,
            ));
            continue;
        };
        let control = nodes[i]
            .components
            .iter()
            .any(|k| matches!(k, IxComponent::Ui(_)));
        add_link(&mut nodes[i], link(c));
        let (severity, why) = message(c, control);
        entries.push(entry(
            severity,
            ReportCategory::Script,
            at,
            "connection",
            why,
        ));
    }
}

/// The link a connection becomes.
fn link(c: &FlatConnection) -> IxSignalLink {
    let flags = c.flags.unwrap_or(0);
    IxSignalLink {
        signal: c.signal.clone(),
        target: relative_path(&c.from, &c.to),
        method: c.method.clone(),
        binds: c
            .binds
            .iter()
            .map(|b| emit_variant(b, Format::V4))
            .collect(),
        one_shot: flags & ONE_SHOT != 0,
        deferred: flags & DEFERRED != 0,
    }
}

/// Appends `link` to the node's `SignalLinks`, adding the component when it has none.
fn add_link(node: &mut IxNode, link: IxSignalLink) {
    let existing = node.components.iter_mut().find_map(|c| match c {
        IxComponent::SignalLinks(links) => Some(links),
        _ => None,
    });
    match existing {
        Some(links) => links.push(link),
        None => node.components.push(IxComponent::SignalLinks(vec![link])),
    }
}

/// How close the connection is and why: what is wired, what the handler binds to, and the
/// measured difference (Info when there is none).
fn message(c: &FlatConnection, control: bool) -> (Severity, String) {
    let known = pointer_signal(c, control).or_else(|| {
        ENGINE_SIGNALS
            .iter()
            .find(|s| s.signal == c.signal)
            .copied()
    });
    let (severity, receives, note) = match known {
        Some(EngineSignal {
            receives,
            note: Same(why),
            ..
        }) => (Severity::Info, receives, why),
        Some(EngineSignal {
            receives,
            note: Bound(why),
            ..
        }) => (Severity::Approximated, receives, why),
        None => (
            Severity::Approximated,
            "a signal its translation emits",
            "the engine raises nothing for it",
        ),
    };
    let unbinds = match c.unbinds {
        Some(n) if n > 0 => format!("; it drops the last {n} arguments"),
        _ => String::new(),
    };
    let why = format!(
        "signal {} is linked to {}.{}() in the emitter's SignalLinks; the translated handler \
         binds to {receives}{unbinds}; {note}",
        c.signal, c.to, c.method
    );
    (severity, why)
}

/// The path of node names from `from` to `to` (both flattened paths, `.` the root).
pub(crate) fn relative_path(from: &str, to: &str) -> String {
    let parts = |p: &str| -> Vec<String> {
        p.split('/')
            .filter(|s| !s.is_empty() && *s != ".")
            .map(str::to_owned)
            .collect()
    };
    let (from, to) = (parts(from), parts(to));
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out: Vec<String> = vec!["..".to_owned(); from.len() - common];
    out.extend(to[common..].iter().cloned());
    match out.is_empty() {
        true => ".".to_owned(),
        false => out.join("/"),
    }
}

#[cfg(test)]
mod tests {
    use super::relative_path;

    #[test]
    fn relative_paths_climb_to_the_common_ancestor() {
        assert_eq!(relative_path(".", "."), ".");
        assert_eq!(relative_path("A/B", "."), "../..");
        assert_eq!(relative_path(".", "A/B"), "A/B");
        assert_eq!(relative_path("A/B", "A/C"), "../C");
        assert_eq!(relative_path("A", "A"), ".");
    }
}
