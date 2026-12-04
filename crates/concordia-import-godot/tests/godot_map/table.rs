//! The node table and the mapper registry: the shipped table is consistent, and later steps
//! add types and mappers without editing the mapper code (5.5, 5.6).

use std::sync::Arc;

use concordia_import_godot::map::{
    MapStatus, MapTarget, MappedNode, NodeEntry, NodeMapper, NodeTable, NodeView, TableError,
};
use concordia_interchange::*;
use serde_json::json;

use crate::support::*;

#[test]
fn node_table_parses_and_every_mapper_is_registered() {
    let f = format();
    let table = f.table();
    assert_eq!(table, &NodeTable::standard().unwrap());
    let registered: Vec<&str> = f.mappers().names().collect();
    for e in &table.nodes {
        if let Some(m) = &e.mapper {
            assert!(
                registered.contains(&m.as_str()),
                "{}: mapper {m} is not registered",
                e.godot_type
            );
        }
        if e.status == MapStatus::Unmapped {
            assert!(
                e.components.is_empty() && e.mapper.is_none(),
                "{} is unmapped",
                e.godot_type
            );
            assert!(
                !e.notes.is_empty(),
                "{}: unmapped types name the step that maps them",
                e.godot_type
            );
        }
    }
    for broken in [
        "(version: 1, nodes: [(godot_type: \"A\", inherits: Some(\"B\"), components: [], property_map: {}, status: Mapped, notes: \"\")])",
        "(version: 1, nodes: [(godot_type: \"A\", components: [], property_map: {}, status: Mapped, notes: \"\"), (godot_type: \"A\", components: [], property_map: {}, status: Mapped, notes: \"\")])",
        "(version: 1, nodes: [(godot_type: \"A\", inherits: Some(\"A\"), components: [], property_map: {}, status: Mapped, notes: \"\")])",
        "not a table",
    ] {
        assert!(NodeTable::parse(broken).is_err(), "{broken}");
    }
    assert!(matches!(
        NodeTable::parse(
            "(version: 1, nodes: [(godot_type: \"A\", inherits: Some(\"B\"), components: [], property_map: {}, status: Mapped, notes: \"\")])"
        ),
        Err(TableError::UnknownBase { .. })
    ));
}

/// A mapper from a later step: `Beacon3D` nodes become point lights.
struct Beacon;

impl NodeMapper for Beacon {
    fn name(&self) -> &'static str {
        "beacon"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let range = node
            .get("reach")
            .and_then(concordia_import_godot::map::value::number);
        out.components.push(IxComponent::Light(IxLight {
            kind: IxLightKind::Point {
                range: range.unwrap_or(1.0),
            },
            color: [1.0; 3],
            intensity: IxLightIntensity {
                value: 1.0,
                unit: IxLightUnit::Lumen,
            },
            shadows: false,
        }));
    }
}

#[test]
fn later_steps_add_types_and_mappers_without_editing_the_mapper_code() {
    let p = Project::new();
    p.write(
        "scenes/b.tscn",
        "[gd_scene format=3]\n\n[node name=\"B\" type=\"Beacon3D\"]\ntransform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 2, 0)\nreach = 3.0\nhue = 1\n",
    );
    let f = format()
        .with_mapper(Arc::new(Beacon))
        .with_entries([NodeEntry {
            godot_type: "Beacon3D".into(),
            inherits: Some("Node3D".into()),
            abstract_class: false,
            mapper: Some("beacon".into()),
            components: vec!["Light".into()],
            target: MapTarget::Node,
            property_map: [("reach".to_owned(), "Light range".to_owned())].into(),
            status: MapStatus::Partial,
            notes: String::new(),
        }])
        .unwrap();
    let doc = f.read(p.path()).unwrap();
    let b = node(scene(&doc, "scenes/b.tscn"), ".");
    assert_eq!(
        b.transform.translation,
        [0.0, 2.0, 0.0],
        "Node3D's mapper still runs"
    );
    assert_eq!(kinds(b), ["Light", "Unknown"]);
    assert_eq!(
        b.components[1],
        IxComponent::Unknown {
            source_type: "Beacon3D:properties".into(),
            raw: json!({"hue": 1})
        }
    );
}
