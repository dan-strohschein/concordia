//! K2 dump fragments for Blueprint tests (M5 5.12).

use serde_json::{Value, json};

/// A pin: `(name, direction, category, default, links as (node, pin))`.
pub fn pin(
    name: &str,
    dir: &str,
    category: &str,
    default: Option<&str>,
    links: &[(&str, &str)],
) -> Value {
    let sub = (category == "real").then_some("double");
    json!({
        "name": name,
        "direction": dir,
        "default": default,
        "links": links.iter().map(|(n, p)| json!({"node": n, "pin": p})).collect::<Vec<_>>(),
        "type": {"category": category, "container": "none", "object": null, "sub_category": sub},
    })
}

/// A node: `(class, id, member as (parent, name), pins, x)`.
pub fn node(
    class: &str,
    id: &str,
    member: Option<(&str, &str)>,
    pins: Vec<Value>,
    x: i64,
) -> Value {
    json!({
        "class": class,
        "id": id,
        "member": member.map(|(parent, name)| json!({"parent": parent, "name": name})),
        "pins": pins,
        "position": [x, 0],
    })
}

/// A one-graph Blueprint dump (`EventGraph`) of `nodes`, as JSON text.
pub fn dump_text(name: &str, graph: &str, nodes: Vec<Value>) -> String {
    json!({
        "kind": "blueprint",
        "object_path": format!("/Game/{name}.{name}"),
        "generated_class": format!("/Game/{name}.{name}_C"),
        "parent_class": "/Script/Engine.Actor",
        "references": [],
        "components": [],
        "variables": [],
        "timelines": [],
        "graphs": [{"kind": "ubergraph", "name": graph, "nodes": nodes}],
    })
    .to_string()
}
