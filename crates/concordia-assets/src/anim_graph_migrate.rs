//! `.animgraph.ron` version 1 → 2 in memory (ADR-0281): v1's behavior is kept by data, so there is
//! one evaluator. One-shots, transition inputs and state transitions end at a loop's wrap
//! (`break_loop_at_end: true`, also v2's default), a one-shot's `curve` becomes both of its
//! fade curves, and its reset stops a playing shot (`abort_on_reset: true`). State machines take
//! one transition a tick (`max_transitions_per_tick: 1`).

use concordia_reflect::{Reflect, validate_json};
use concordia_scene::SceneError;
use serde_json::{Map, Value};

use crate::anim_graph::{ANIMGRAPH_VERSION, AnimGraph, AnimGraphError};

/// Fields version 1 doesn't have; a v1 file using one is an error asking for `version: 2`.
const V2_ONLY: [&str; 15] = [
    "fade_in_curve",
    "fade_out_curve",
    "break_loop_at_end",
    "trigger_time",
    "auto_advance",
    "abort",
    "fade_out_request",
    "abort_on_reset",
    "autorestart",
    "autorestart_delay",
    "autorestart_random_delay",
    "expression",
    "max_transitions_per_tick",
    "mix",
    "reference",
];

/// A transition node's own fields version 1 doesn't have (M13 13.4).
const V2_TRANSITION: [&str; 2] = ["allow_transition_to_self", "request"];

/// The `version` the text declares (`None`: absent, so version 1).
pub(crate) fn text_version(text: &str) -> Result<Option<u64>, SceneError> {
    let json = concordia_scene::document_json::<AnimGraph>(text)?;
    Ok(json.get("version").and_then(Value::as_u64))
}

/// Reads version 1 text as a version 2 graph (not yet validated as a graph).
pub(crate) fn read_v1(text: &str) -> Result<AnimGraph, AnimGraphError> {
    let parse = |e: String| AnimGraphError::Parse(e);
    let mut json =
        concordia_scene::document_json::<AnimGraph>(text).map_err(|e| parse(e.to_string()))?;
    migrate(&mut json)?;
    validate_json(&json, AnimGraph::type_info()).map_err(|e| parse(format!("AnimGraph: {e}")))?;
    serde_json::from_value(json).map_err(|e| parse(format!("AnimGraph: {e}")))
}

/// Rewrites a version 1 graph's JSON as version 2.
fn migrate(json: &mut Value) -> Result<(), AnimGraphError> {
    let Some(graph) = json.as_object_mut() else {
        return Ok(());
    };
    if let Some(nodes) = graph.get_mut("nodes").and_then(Value::as_object_mut) {
        for (name, node) in nodes.iter_mut() {
            migrate_node(name, node)?;
        }
    }
    graph.insert("version".to_owned(), Value::from(ANIMGRAPH_VERSION));
    Ok(())
}

/// One node (`{"Kind": {fields}}`).
fn migrate_node(name: &str, node: &mut Value) -> Result<(), AnimGraphError> {
    let Some((kind, fields)) = node
        .as_object_mut()
        .and_then(|n| n.iter_mut().next())
        .and_then(|(k, v)| Some((k.clone(), v.as_object_mut()?)))
    else {
        return Ok(());
    };
    match kind.as_str() {
        "OneShot" => {
            reject_v2(name, fields)?;
            let curve = fields
                .remove("curve")
                .unwrap_or_else(|| Value::from("Linear"));
            fields.insert("fade_in_curve".to_owned(), curve.clone());
            fields.insert("fade_out_curve".to_owned(), curve);
            fields.insert("break_loop_at_end".to_owned(), Value::Bool(true));
            // v1's reset always stopped a playing shot (M13 13.2).
            fields.insert("abort_on_reset".to_owned(), Value::Bool(true));
        }
        "Transition" => {
            reject(name, fields, &V2_TRANSITION)?;
            for input in objects(fields.get_mut("inputs")) {
                reject_v2(name, input)?;
                input.insert("break_loop_at_end".to_owned(), Value::Bool(true));
            }
        }
        "StateMachine" => {
            reject_v2(name, fields)?;
            fields.insert("max_transitions_per_tick".to_owned(), Value::from(1));
            for t in objects(fields.get_mut("transitions")) {
                reject_v2(name, t)?;
                t.insert("break_loop_at_end".to_owned(), Value::Bool(true));
            }
        }
        "TimeSeek" => return Err(v2_only(name, "`TimeSeek` is a version 2 node")),
        _ => {}
    }
    Ok(())
}

/// The objects in a JSON array (none if it isn't one).
fn objects(list: Option<&mut Value>) -> impl Iterator<Item = &mut Map<String, Value>> {
    list.and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
}

fn reject_v2(node: &str, fields: &Map<String, Value>) -> Result<(), AnimGraphError> {
    reject(node, fields, &V2_ONLY)
}

/// An error naming `node` if `fields` has one of the version 2 fields `v2`.
fn reject(node: &str, fields: &Map<String, Value>, v2: &[&str]) -> Result<(), AnimGraphError> {
    match v2.iter().find(|f| fields.contains_key(**f)) {
        Some(field) => Err(v2_only(
            node,
            &format!("`{field}` is a version {ANIMGRAPH_VERSION} field"),
        )),
        None => Ok(()),
    }
}

/// Version 1 text using something only version 2 has (M13 13.7: also the `TimeSeek` node).
fn v2_only(node: &str, what: &str) -> AnimGraphError {
    AnimGraphError::Node {
        node: node.to_owned(),
        reason: format!("{what}; add `version: {ANIMGRAPH_VERSION}` to the graph"),
    }
}
