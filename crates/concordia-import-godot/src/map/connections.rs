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

/// Godot signals the engine raises itself, with what translated handlers receive instead.
const ENGINE_SIGNALS: &[(&str, &str)] = &[
    ("pressed", "the UiPressed signal on the emitter"),
    ("toggled", "the UiToggled signal on the emitter"),
    ("value_changed", "the UiValueChanged signal on the emitter"),
    ("tab_changed", "the UiSelected signal on the emitter"),
    ("focus_entered", "the UiFocusChanged signal on the emitter"),
    ("focus_exited", "the UiFocusChanged signal on the emitter"),
    ("timeout", "the emitter's Timer firing (Timer::fired)"),
    (
        "body_entered",
        "the OverlapBegan signal on an area emitter (ContactBegan on a body)",
    ),
    (
        "body_shape_entered",
        "the OverlapBegan signal on the emitter",
    ),
    (
        "area_entered",
        "the OverlapBegan signal on the emitter (other_sensor)",
    ),
    (
        "body_exited",
        "the OverlapEnded signal on an area emitter (ContactEnded on a body)",
    ),
    (
        "area_exited",
        "the OverlapEnded signal on the emitter (other_sensor)",
    ),
];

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
        add_link(&mut nodes[i], link(c));
        entries.push(entry(
            Severity::Approximated,
            ReportCategory::Script,
            at,
            "connection",
            message(c),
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

/// Why the connection is Approximated: what is wired and what the handler binds to.
fn message(c: &FlatConnection) -> String {
    let receives = ENGINE_SIGNALS
        .iter()
        .find(|(s, _)| *s == c.signal)
        .map_or("a signal its translation emits", |(_, e)| e);
    let unbinds = match c.unbinds {
        Some(n) if n > 0 => format!("; it drops the last {n} arguments"),
        _ => String::new(),
    };
    format!(
        "signal {} is linked to {}.{}() in the emitter's SignalLinks; the translated handler \
         binds to {receives}{unbinds}",
        c.signal, c.to, c.method
    )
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
